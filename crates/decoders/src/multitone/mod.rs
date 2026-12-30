//! MFSK16, MFSK32, DominoEX and THOR: one tone after another out of 16 or 18.
//!
//! In MFSK the place of a tone gives four bits, so tuning must be right to the tone:
//! every possibility within reach is tried at once, and only the one whose protected
//! bits agree with each other prints. In DominoEX and THOR the step from the last tone
//! counts, whatever the tuning. DominoEX has no protection; it prints while there is
//! clearly one tone at a time and its steps are ones that the mode has.
//!
//! Written from the descriptions by Murray Greenman ZL1BPU and Nino Porcino IZ8BLY.

mod code;
mod track;
mod varicode;

use crate::text::{Char, Engine};
use code::{Bit, SPREAD, Unspread, Viterbi};
use cq_proto::Iq;
use std::collections::VecDeque;
use track::{Tone, Tracker};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Mfsk,
    Domino,
    Thor,
}

#[derive(Debug, Clone, Copy)]
pub struct Plan {
    kind: Kind,
    baud: f32,
    /// Tone spacing in units of the baud rate.
    spread: usize,
    /// Whole tone spacings of mistuning to allow either way, and half a one on top.
    reach: usize,
    /// Input samples per sample used.
    pub factor: usize,
    open_at: f32,
}

const fn plan(kind: Kind, baud: f32, spread: usize, reach: usize, factor: usize, open_at: f32) -> Plan {
    Plan { kind, baud, spread, reach, factor, open_at }
}

/// Speeds are those of sound cards: 11,025 samples a second and 1024 to a tone are 10.77 baud.
pub const MFSK16: Plan = plan(Kind::Mfsk, 15.625, 1, 2, 12, 0.24);
pub const MFSK32: Plan = plan(Kind::Mfsk, 31.25, 1, 1, 6, 0.24);
pub const DOMINO8: Plan = plan(Kind::Domino, 7.8125, 2, 2, 12, 0.24);
pub const DOMINO11: Plan = plan(Kind::Domino, 11_025.0 / 1024.0, 1, 3, 17, 0.24);
pub const DOMINO16: Plan = plan(Kind::Domino, 15.625, 1, 2, 12, 0.24);
pub const DOMINO22: Plan = plan(Kind::Domino, 22_050.0 / 1024.0, 1, 2, 9, 0.24);
pub const THOR16: Plan = plan(Kind::Thor, 15.625, 1, 2, 12, 0.24);

impl Plan {
    fn rate(&self) -> f32 {
        crate::RATE as f32 / self.factor as f32
    }

    /// Everything the rate has room for: the tones lie well inside.
    pub fn cutoff_hz(&self) -> f32 {
        self.rate() / 2.0
    }

    fn tones(&self) -> usize {
        if self.kind == Kind::Mfsk { 16 } else { 18 }
    }

    /// Places where a tone is looked for: also half a spacing beyond reach and room to drift.
    fn places(&self) -> usize {
        self.tones() + 2 * self.reach + 2
    }
}

/// The lowest tone is 0000 and neighbors differ in one bit.
const fn gray(tone: usize) -> usize {
    tone ^ tone >> 1
}

/// How sure each of four bits is, from the strength of each group of four.
fn bits(strength: [f32; 16]) -> [f32; 4] {
    std::array::from_fn(|i| {
        let mut best = [0.0f32; 2];
        for (group, s) in strength.iter().enumerate() {
            let one = &mut best[group >> (3 - i) & 1];
            *one = one.max(*s);
        }
        best[1] - best[0]
    })
}

/// Bits before and after one over which it is judged whether they agree with each other,
/// and those over which both sides are looked at alone.
const BEFORE: usize = 40;
const AFTER: usize = 24;
const NEAR: usize = 12;
/// Share of what was received that must agree. Noise often reaches it, because the
/// closest text is chosen, but never as strongly as a signal does.
const AGREED: f32 = 0.9;
/// The same for a signal so clear, by the share of its strongest tone, that hardly a bit is misread.
const CLEAR: f32 = 0.35;
const AGREED_CLEAR: f32 = 0.965;

/// One way to read protected text: from which place, and which coded bit is first.
struct Reading {
    unspread: Unspread,
    late: bool,
    held: f32,
    viterbi: Viterbi,
    judged: VecDeque<Bit>,
    /// How strongly bits must agree on average, as a share of a tone's amplitude.
    sure_at: f32,
    letters: varicode::Bits,
}

impl Reading {
    fn new(late: bool, sure_at: f32) -> Self {
        Self {
            unspread: Unspread::new(),
            late,
            held: 0.0,
            viterbi: Viterbi::new(),
            judged: VecDeque::from(vec![Bit::default(); BEFORE + AFTER + 1]),
            sure_at,
            letters: varicode::Bits::default(),
        }
    }

    /// Bits from the first of a tone being sent to its being judged, in tones.
    const DELAY: usize = SPREAD + (code::DEPTH + AFTER) / 2;

    fn push(&mut self, tone: [f32; 4], pos: f64, share: f32, clear: bool, found: &mut Vec<(char, f64)>) {
        let level = if clear { AGREED_CLEAR } else { AGREED };
        let [a, b, c, d] = self.unspread.push(tone);
        let pairs = if self.late { [[std::mem::replace(&mut self.held, d), a], [b, c]] } else { [[a, b], [c, d]] };
        for pair in pairs {
            let Some(bit) = self.viterbi.push(pair) else { continue };
            self.judged.pop_front();
            self.judged.push_back(bit);
            let near = self.agrees(BEFORE - NEAR..BEFORE + 1, level, 0.0)
                || self.agrees(BEFORE..BEFORE + NEAR + 1, level, 0.0);
            if !near || !self.agrees(0..BEFORE + AFTER + 1, level, share) {
                self.letters.reset();
            } else {
                found.extend(self.letters.push(self.judged[BEFORE].one, pos));
            }
        }
    }

    /// Whether so much of what was received agrees, and strongly enough for a signal whose
    /// strongest tone has this share. A slower mode, read twice a tone, agrees but weakly.
    fn agrees(&self, range: std::ops::Range<usize>, level: f32, share: f32) -> bool {
        let bits = range.len() as f32;
        let (agreed, most) = self.judged.range(range).fold((0.0, 0.0), |(a, m), b| (a + b.agreed, m + b.most));
        agreed >= level * most && agreed >= self.sure_at.max(share) * bits
    }

    fn total(&self) -> f32 {
        self.judged.iter().map(|b| b.agreed).sum()
    }
}

/// Tones of DominoEX over which it is counted what the mode does not have: steps of
/// none or one, and groups that make no character. MFSK16 and THOR look just like it
/// otherwise. Half of the tones come after the one that is read.
const STEPS: usize = 32;
/// Those further back, and how many mistakes all may hold.
const EARLIER: usize = 32;
const WRONG: usize = 2;

pub struct MultiTone {
    plan: Plan,
    tracker: Tracker,
    tone: Tone,
    last: Vec<f32>,
    /// How much of late each place was used, for where in them the 18 tones of THOR lie.
    used: Vec<f32>,
    /// Two for each place where the lowest tone may be, or two alone.
    readings: Vec<Reading>,
    /// Share, lowest place in hertz and drift of the last tones, as far back as text lies.
    past: VecDeque<(f32, f32, i32)>,
    steps: VecDeque<Step>,
    letters: varicode::Groups,
    last_letter: char,
}

#[derive(Clone, Copy, Default)]
struct Step {
    pos: f64,
    group: Option<u8>,
    place: i32,
    clear: bool,
    /// Whether this tone alone stands out; only then its mistakes tell of another mode.
    distinct: bool,
    wrong: bool,
    share: f32,
    lowest_hz: f32,
}

impl MultiTone {
    pub fn new(plan: Plan) -> Self {
        // In ten minutes of noise the best reaches 0.26 in MFSK and 0.15 in THOR.
        let (places, sure_at) = match plan.kind {
            Kind::Mfsk => (2 * plan.reach + 1, 0.3),
            Kind::Thor => (1, 0.19),
            Kind::Domino => (0, 0.0),
        };
        Self {
            tracker: Tracker::new(&plan),
            plan,
            tone: Tone::default(),
            last: Vec::new(),
            used: vec![0.0; plan.places()],
            readings: (0..2 * places).map(|i| Reading::new(i % 2 == 1, sure_at)).collect(),
            past: VecDeque::from(vec![(0.0, 0.0, 0); Reading::DELAY + 1]),
            steps: VecDeque::from(vec![Step::default(); EARLIER + STEPS]),
            letters: varicode::Groups::default(),
            last_letter: ' ',
        }
    }

    /// In 2500 Hz of noise, from the share of the strongest among all places.
    fn snr_db(&self, share: f32) -> f32 {
        let share = share.min(0.999);
        let snr = ((share * self.plan.places() as f32 - 1.0) / (1.0 - share)).max(0.1);
        10.0 * (snr * self.plan.baud / 2500.0).log10()
    }

    fn say(&mut self, letter: char, pos: f64, offset_hz: f32, share: f32, out: &mut Vec<Char>) {
        // Some send both CR and LF at the end of a line.
        let last = std::mem::replace(&mut self.last_letter, letter);
        if letter != '\n' || last != '\n' {
            out.push(Char { pos, text: letter, offset_hz, snr_db: Some(self.snr_db(share)) });
        }
    }

    /// One tone, after the strengths became amplitudes that add up alike for all tones.
    fn protected(&mut self, out: &mut Vec<Char>) {
        let all = self.tone.levels.iter().sum::<f32>().max(1e-30);
        let now: Vec<f32> = self.tone.levels.iter().map(|l| (l / all).sqrt()).collect();
        self.past.push_back((self.tone.share, self.tone.lowest_hz, self.tone.moved));
        self.past.pop_front();
        let (share, lowest_hz, moved) = self.past[STEPS / 2];
        let pos = (self.tone.pos - Reading::DELAY as f64 * f64::from(self.plan.rate() / self.plan.baud)).max(0.0);
        let clear = self.past.iter().any(|p| p.0 > CLEAR);
        let spacing_hz = self.plan.baud * self.plan.spread as f32;
        let center = (self.plan.tones() - 1) as f32 / 2.0;
        // Easy stretches such as idling can suit several readings; the surest one counts.
        let mut surest = (0.0, 0.0, Vec::new());
        let mut read = |readings: &mut [Reading], strength: [f32; 16], hz: f32| {
            for reading in readings {
                let mut found = Vec::new();
                reading.push(bits(strength), pos, share, clear, &mut found);
                let total = reading.total();
                if total > surest.0 {
                    surest = (total, hz, found);
                }
            }
        };
        if self.plan.kind == Kind::Mfsk {
            for (i, pair) in self.readings.chunks_mut(2).enumerate() {
                let lowest = (i as i32 + 1 + self.tone.moved).max(0) as usize;
                let mut strength = [0.0; 16];
                for (tone, level) in now.iter().skip(lowest).take(16).enumerate() {
                    strength[gray(tone)] = *level;
                }
                let hz = lowest_hz + ((i as i32 + 1 + moved) as f32 + center) * spacing_hz;
                read(pair, strength, hz);
            }
        } else if self.last.len() == now.len() {
            let mut strength = [0.0f32; 16];
            for (from, before) in self.last.iter().enumerate() {
                for (group, best) in strength.iter_mut().enumerate() {
                    let up = now.get(from + group + 2);
                    let down = (from + group).checked_sub(16).and_then(|to| now.get(to));
                    let level = up.copied().unwrap_or(0.0).max(down.copied().unwrap_or(0.0));
                    *best = best.max(before + level);
                }
            }
            for (used, level) in self.used.iter_mut().zip(&now) {
                *used = *used * 0.99 + level * level;
            }
            let uses = self.used.windows(self.plan.tones()).map(|w| w.iter().sum::<f32>()).enumerate();
            let first = uses.max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |(first, _)| first);
            let hz = lowest_hz + (first as f32 + center) * spacing_hz;
            read(&mut self.readings, strength, hz);
        }
        self.last = now;
        let (_, hz, found) = surest;
        for (letter, began) in found {
            self.say(letter, began, hz, share, out);
        }
    }

    fn stepped(&mut self, out: &mut Vec<Char>) {
        let levels = &self.tone.levels;
        let place = (0..levels.len()).max_by(|a, b| levels[*a].total_cmp(&levels[*b])).unwrap_or(0) as i32;
        let place = place - self.tone.moved;
        let group = self.steps.back().filter(|last| last.share > 0.0).and_then(|last| match place - last.place {
            step @ 2..=17 => Some(step as u8 - 2),
            step @ -16..=-1 => Some((step + 16) as u8),
            _ => None,
        });
        let own = levels.iter().fold(0.0f32, |a, b| a.max(*b)) / levels.iter().sum::<f32>().max(1e-30);
        let distinct = own > self.plan.open_at;
        self.steps.push_back(Step {
            pos: self.tone.pos,
            group,
            place,
            // Next to a strong signal's beginning or end, noise shows by its own lack of one tone.
            clear: self.tracker.is_open() && self.tone.near > self.plan.open_at && own > 0.4 * self.tone.near,
            distinct,
            wrong: distinct && group.is_none() && self.steps.back().is_some_and(|last| last.distinct),
            share: self.tone.share,
            lowest_hz: self.tone.lowest_hz + self.tone.moved as f32 * self.plan.baud * self.plan.spread as f32,
        });
        self.steps.pop_front();
        let at = EARLIER + STEPS / 2;
        let step = self.steps[at];
        let mut letter = None;
        match step.group {
            Some(group) if step.clear && self.steps[at - 1].clear => match self.letters.push(group, step.pos) {
                Ok(found) => letter = found,
                Err(varicode::NoSuchCode) => self.steps[at].wrong = step.distinct,
            },
            _ => self.letters.reset(),
        }
        let wrong = self.steps.iter().filter(|s| s.wrong).count();
        if let Some((letter, began)) = letter.filter(|_| wrong <= WRONG) {
            // Not every tone may have been used yet: then the center nearest to the tuning.
            let used = self.steps.iter().filter(|s| s.clear).map(|s| s.place);
            let (low, high) = used.fold((i32::MAX, i32::MIN), |(l, h), p| (l.min(p), h.max(p)));
            let spacing_hz = self.plan.baud * self.plan.spread as f32;
            let center = -step.lowest_hz / spacing_hz;
            let half = (self.plan.tones() - 1) as f32 / 2.0;
            let (from, to) = (high as f32 - half, low as f32 + half);
            let center = if from < to { center.round_ties_even().clamp(from, to) } else { (from + to) / 2.0 };
            self.say(letter, began, step.lowest_hz + center * spacing_hz, step.share, out);
        }
    }
}

impl Engine for MultiTone {
    fn feed(&mut self, samples: &[Iq], out: &mut Vec<Char>) {
        for part in samples.chunks(256) {
            self.tracker.feed(part);
            while self.tracker.next(&mut self.tone) {
                if self.plan.kind == Kind::Domino {
                    self.stepped(out);
                } else {
                    self.protected(out);
                }
            }
        }
    }

    fn reset(&mut self) {
        self.tracker.reset();
        let plan = self.plan;
        let fresh = Self::new(plan);
        *self = fresh;
    }
}

#[cfg(test)]
mod tests;
