//! Morse code from 5 to 45 words per minute, by hand or machine.
//!
//! 1. Find the tone and the noise around it ([`tone`]).
//! 2. Work out, moment by moment, how likely it is that the key is down.
//! 3. Explain that as dots, dashes and gaps at each of several speeds
//!    ([`keying`]) and believe the speed that fits best.

pub mod code;
mod keying;
mod tone;

use crate::{
    history::History,
    text::{Char, Engine},
};
use cq_proto::Iq;
use keying::{Keying, Part, Piece};
use std::{collections::VecDeque, f32::consts::PI};
use tone::{HOP, ToneFinder};

/// Samples per second coming in.
pub const RATE: f32 = 1000.0;
/// Of those, every so many makes one strength value.
const THIN: usize = 4;
const STRENGTH_RATE: f32 = RATE / THIN as f32;
/// Speeds tried, in words per minute, each a sixth faster than the last.
const SLOWEST: f32 = 5.0;
const SPEEDS: usize = 15;
const FASTER: f32 = 1.17;
/// Strength values between looking for finished letters.
const LOOK_EVERY: usize = 25;
/// Looks over which speeds are compared, about ten seconds.
const COMPARED: usize = 100;
/// How much better another speed must explain the signal to take over.
const SWITCH_COST: f64 = 6.0;
/// Letters wait this many dots, at most three seconds, before they are printed.
/// Dots at one speed look like dashes at three times that speed, and it takes
/// some more letters to tell.
const HOLD_DOTS: usize = 32;
const LONGEST_HOLD: usize = 3 * STRENGTH_RATE as usize;

/// For speeds up to so many words per minute: the length of the smoothing filter
/// in input samples, and how far around each moment the usual strength of the
/// signal and its strength right now are looked for, in strength values.
const FILTERS: [(f32, usize, usize, usize); 3] = [(11.0, 129, 300, 120), (22.0, 65, 200, 60), (100.0, 33, 125, 30)];
const FURTHEST: usize = FILTERS[0].2;
const WIDEST: usize = FILTERS.len() - 1;
/// Strength values between measurements of the level.
const LEVEL_EVERY: usize = 5;
/// Below this power ratio in the widest filter, slow speeds need their own.
const WEAK: f32 = 20.0;
/// Letters remembered to tell Morse from chance.
const RECENT: usize = 12;
/// Marks per letter. Real text has about 2.5; noise and wrong speeds mostly give E and T.
const LEAST_MARKS: f32 = 1.6;

pub struct Morse {
    finder: ToneFinder,
    signal: History<Iq>,
    hopped: usize,
    strengths: Vec<Strength>,
    speeds: Vec<Speed>,
    /// Noise per hertz for each strength value.
    noise: History<f32>,
    tones: History<f32>,
    /// Signal compared to the noise in 2500 Hz.
    snr: History<f32>,
    judged: usize,
    chosen: usize,
    /// Everything before this has been printed or given up, in strength values.
    told: usize,
    printed: bool,
}

/// The tone's strength after one of the filters.
struct Strength {
    taps: Vec<f32>,
    around: usize,
    near: usize,
    values: History<f32>,
    /// Slowly falling memory of how strong the signal was.
    remembered: f32,
    /// Strength of the marks over a second or two.
    usual: f32,
    /// Strength of the marks right now, which fading may have changed.
    level: f32,
}

struct Speed {
    filter: usize,
    keying: Keying,
    scores: VecDeque<f64>,
    letter: Vec<Piece>,
    ready: Vec<Letter>,
    /// Marks in each of the latest letters; none for one that does not exist.
    recent: VecDeque<usize>,
    /// The next letter begins a word.
    new_word: bool,
}

struct Letter {
    from: usize,
    to: usize,
    text: Option<char>,
    /// The letters around it look like real text.
    plausible: bool,
    space_before: bool,
    sure: f32,
}

impl Morse {
    /// Listens to a tone at most so far from the middle.
    pub fn new(reach_hz: f32) -> Self {
        let speeds = (0..SPEEDS)
            .map(|i| {
                let wpm = SLOWEST * FASTER.powi(i as i32);
                let filter = FILTERS.iter().position(|(fastest, ..)| wpm < *fastest).unwrap_or(FILTERS.len() - 1);
                Speed {
                    filter,
                    // The standard word PARIS is 50 dots long.
                    keying: Keying::new(1.2 / wpm * STRENGTH_RATE),
                    scores: VecDeque::new(),
                    letter: Vec::new(),
                    ready: Vec::new(),
                    recent: VecDeque::new(),
                    new_word: false,
                }
            })
            .collect();
        Self {
            finder: ToneFinder::new(RATE, reach_hz),
            signal: History::new(),
            hopped: 0,
            strengths: FILTERS.iter().map(|(_, len, around, near)| Strength::new(*len, *around, *near)).collect(),
            speeds,
            noise: History::new(),
            tones: History::new(),
            snr: History::new(),
            judged: 0,
            chosen: SPEEDS / 2,
            told: 0,
            printed: false,
        }
    }

    /// Measure strength for one more hop. The finder is a second ahead.
    fn hop(&mut self) {
        let ahead = self.hopped + AHEAD;
        self.finder.push(self.signal.slice(ahead - 2 * HOP, ahead));
        let tone = self.finder.find();
        let noise = self.finder.noise(tone, 2 * AHEAD / HOP);
        let turn = -2.0 * PI * tone / RATE;
        for n in (self.hopped..self.hopped + HOP).step_by(THIN) {
            for s in &mut self.strengths {
                let half = s.taps.len() / 2;
                let run = self.signal.slice(n.saturating_sub(half), n + half + 1);
                let skipped = s.taps.len() - run.len();
                let sum: Iq = run
                    .iter()
                    .zip(&s.taps[skipped..])
                    .enumerate()
                    .map(|(i, (z, t))| z * Iq::from_polar(*t, turn * i as f32))
                    .sum();
                s.values.push(sum.norm());
            }
            self.noise.push(noise);
            self.tones.push(tone);
        }
        self.hopped += HOP;
        self.signal.forget_before(self.hopped.saturating_sub(256));
    }

    fn judge(&mut self, out: &mut Vec<Char>) {
        let n = self.judged;
        let noise_per_hz = self.noise.get(n).unwrap_or(0.0).max(1e-30);
        let mut evidence = [0.0; FILTERS.len()];
        for (s, e) in self.strengths.iter_mut().zip(&mut evidence) {
            *e = s.evidence(n, noise_per_hz);
        }
        let widest = &self.strengths[WIDEST];
        let snr = widest.snr(noise_per_hz);
        self.snr.push((snr - 1.0) * widest.width() / 2500.0);
        let weak = snr < WEAK;
        for speed in &mut self.speeds {
            let own = evidence[speed.filter];
            speed.keying.push(own, if weak { own } else { evidence[WIDEST] });
        }
        self.judged += 1;
        if self.judged.is_multiple_of(LOOK_EVERY) {
            self.look(out);
        }
        for s in &mut self.strengths {
            s.values.forget_before(self.judged.saturating_sub(s.around));
        }
        let keep = self.judged.saturating_sub(12 * STRENGTH_RATE as usize);
        self.noise.forget_before(keep);
        self.tones.forget_before(keep);
        self.snr.forget_before(keep);
    }

    fn look(&mut self, out: &mut Vec<Char>) {
        for speed in &mut self.speeds {
            speed.look();
        }
        let gain = |s: &Speed| s.scores.back().unwrap_or(&0.0) - s.scores.front().unwrap_or(&0.0);
        let best = (0..SPEEDS).max_by(|a, b| gain(&self.speeds[*a]).total_cmp(&gain(&self.speeds[*b])));
        let (best, current) = (best.unwrap_or(0), gain(&self.speeds[self.chosen]));
        // Switching costs, so that neighbors do not take turns.
        if gain(&self.speeds[best]) > current + SWITCH_COST {
            self.chosen = best;
        }
        let explained = gain(&self.speeds[self.chosen]);
        let speed = &mut self.speeds[self.chosen];
        let dot = speed.keying.dot as usize;
        let settled = self.judged.saturating_sub((HOLD_DOTS * dot).min(LONGEST_HOLD));
        let waiting = speed.ready.iter().position(|l| l.to > settled).unwrap_or(speed.ready.len());
        for letter in speed.ready.drain(..waiting) {
            // Another speed may have told this one already.
            if (letter.from + letter.to) / 2 < self.told {
                continue;
            }
            self.told = letter.to;
            let Some(text) = letter.text else { continue };
            if !letter.plausible || explained < LEAST_EXPLAINED || letter.sure < LEAST_SURE {
                continue;
            }
            let make = |text, from: usize| Char {
                pos: (from * THIN) as f64,
                text,
                offset_hz: self.tones.get(letter.from).unwrap_or(0.0),
                snr_db: self.snr.get(letter.from).map(|snr| 10.0 * snr.max(1e-3).log10()),
            };
            if letter.space_before && self.printed {
                out.push(make(' ', letter.from));
            }
            out.push(make(text, letter.from));
            self.printed = true;
        }
        let from = self.judged.saturating_sub(10 * STRENGTH_RATE as usize);
        for speed in &mut self.speeds {
            speed.ready.retain(|l| l.to > from);
        }
    }
}

/// How far the tone finder runs ahead of the text, in input samples.
const AHEAD: usize = 1024;
/// How much better than "only noise" the last seconds must be explained.
const LEAST_EXPLAINED: f64 = 25.0;
/// The same for the marks of a single letter.
const LEAST_SURE: f32 = 9.0;

impl Strength {
    fn new(len: usize, around: usize, near: usize) -> Self {
        let mut taps: Vec<f32> = (0..len).map(|i| (PI * (i as f32 + 1.0) / (len + 1) as f32).sin().powi(2)).collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Self { taps, around, near, values: History::new(), remembered: 0.0, usual: 0.0, level: 0.0 }
    }

    /// Power of the marks compared to the noise after this filter.
    fn snr(&self, noise_per_hz: f32) -> f32 {
        self.usual * self.usual / (noise_per_hz * self.width())
    }

    fn width(&self) -> f32 {
        self.taps.iter().map(|t| t * t).sum::<f32>() * RATE
    }

    /// The strength that only the strongest part of the values around `n` exceeds.
    fn top(&self, n: usize, reach: usize, share: f32) -> f32 {
        let mut near = self.values.slice(n.saturating_sub(reach), n + reach).to_vec();
        if near.is_empty() {
            return 0.0;
        }
        let at = (near.len() as f32 * share) as usize;
        *near.select_nth_unstable_by(at, f32::total_cmp).1
    }

    /// Logarithm of how much likelier the strength at `n` is with the key down than up.
    fn evidence(&mut self, n: usize, noise_per_hz: f32) -> f32 {
        let width = self.width();
        let noise = noise_per_hz * width;
        if n.is_multiple_of(LEVEL_EVERY) {
            let least = noise.sqrt() * 2.5;
            let around = self.top(n, self.around, 0.93);
            self.remembered = (self.remembered * 0.998).max(around);
            self.usual = around.max(self.remembered * 0.15).max(least);
            // Only a signal well above the noise can be followed closely.
            let floor = (self.usual * 0.25).max(least * 2.0).min(self.usual);
            self.level = self.top(n, self.near, 0.85).clamp(floor, self.usual);
        }
        // Never expect more than this, or a click would outweigh everything else.
        // In proportion to the width, so that all filters weigh the same per second.
        let most = 2000.0 / width;
        let snr = (self.level * self.level / noise).min(most);
        let x = 2.0 * snr * self.values.get(n).unwrap_or(0.0) / self.level;
        let bessel = if x < 2.0 { x * x / 4.0 / (1.0 + x * x / 20.0) } else { x - 0.5 * (2.0 * PI * x).ln() + 0.06 };
        // Neighboring values are not independent; share the evidence among them.
        (bessel - snr).clamp(-most / 4.0, most / 4.0) * width / STRENGTH_RATE
    }
}

impl Speed {
    fn look(&mut self) {
        self.scores.push_back(self.keying.score());
        if self.scores.len() > COMPARED {
            self.scores.pop_front();
        }
        let mut pieces = Vec::new();
        self.keying.settle(&mut pieces);
        for piece in pieces {
            match piece.part {
                Part::Dot | Part::Dash => {
                    // Longer than any letter already: only where it ends still counts.
                    if self.letter.len() > code::LONGEST {
                        self.letter.pop();
                    }
                    self.letter.push(piece);
                }
                Part::Gap => {}
                Part::Drone => {
                    self.letter.clear();
                    self.new_word = true;
                }
                Part::LetterGap => self.finish(),
                Part::WordGap => {
                    self.finish();
                    self.new_word = true;
                }
            }
        }
    }

    fn finish(&mut self) {
        let letter = std::mem::take(&mut self.letter);
        let (Some(first), Some(last)) = (letter.first(), letter.last()) else { return };
        let marks: Vec<bool> = letter.iter().map(|p| p.part == Part::Dash).collect();
        let text = if marks.len() <= code::LONGEST { code::decode(&marks) } else { None };
        self.recent.push_back(if text.is_some() { marks.len() } else { 0 });
        if self.recent.len() > RECENT {
            self.recent.pop_front();
        }
        let per_letter = self.recent.iter().sum::<usize>() as f32 / self.recent.len() as f32;
        self.ready.push(Letter {
            from: first.from,
            to: last.to,
            text,
            plausible: self.recent.len() < RECENT / 2 || per_letter >= LEAST_MARKS,
            space_before: std::mem::take(&mut self.new_word),
            sure: letter.iter().map(|p| p.sure).sum(),
        });
    }
}

impl Engine for Morse {
    fn feed(&mut self, samples: &[Iq], out: &mut Vec<Char>) {
        for part in samples.chunks(HOP) {
            self.signal.extend(part);
            while self.signal.end() >= self.hopped + AHEAD {
                self.hop();
                while self.judged + FURTHEST < self.noise.end() {
                    self.judge(out);
                }
            }
        }
    }

    fn reset(&mut self) {
        *self = Self::new(self.finder.reach_hz);
    }
}

#[cfg(test)]
pub mod tests;
