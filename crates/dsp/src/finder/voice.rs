//! Single-sideband voices.
//!
//! A look at the band gives stretches that stand out of the noise. Each is
//! followed from look to look, which tells three things one look can't: whether
//! it is loud and quiet like speech, which dial its pitch fits, and whether a
//! silence is only a pause.

mod pitch;

use super::{Picture, db, mean, overlaps, round_to};
use crate::{
    bandplan::{Place, place},
    channelizer::Block,
};
use cq_proto::{Epoch, Mode, Signal};
use pitch::{BINS, Votes, Waves};

const MAX_VOICES: usize = 60;
/// Looks a voice stays listed in a pause, at most. It also has to have been
/// heard for as long.
const PAUSE: u32 = 10;
/// Two voices with dials closer together than this are one.
const SAME_HZ: f64 = 1500.0;
/// Blocks in one measured loudness, a fifth of a second, and how many are kept.
const SYLLABLE: u32 = 5;
const LEVELS: usize = 40;
/// A quarter of the bins of one block of white noise stay below this part of its
/// mean, and the window the votes use lets a little less of it through.
const QUARTER: f32 = 0.288;
const WINDOWS: f32 = 2.004 / 1.5;

/// Everything on the band that may be a voice.
pub struct Voices {
    epoch: Epoch,
    usable: (f64, f64),
    wanted: bool,
    waves: Waves,
    voices: Vec<Voice>,
    work: Vec<f32>,
}

struct Voice {
    mode: Mode,
    /// Where it ends on the side of the dial, and how far it reaches from there.
    edge_hz: f64,
    width_hz: f64,
    dial_hz: f64,
    snr_db: f32,
    votes: Votes,
    /// For each bin the votes look at: 1, or 0 where a steady line stands.
    gains: [f32; BINS],
    loudness: Loudness,
    /// Looks in which it sounded like speech, looks since the last of those, and
    /// looks since anything was there.
    heard: u32,
    quiet: u32,
    missed: u32,
}

/// The loudness of the last eight seconds over the noise around it.
struct Loudness {
    levels: [f32; LEVELS],
    count: usize,
    sum: f32,
    blocks: u32,
}

impl Loudness {
    fn new() -> Self {
        Self { levels: [0.0; LEVELS], count: 0, sum: 0.0, blocks: 0 }
    }

    fn push(&mut self, level: f32) {
        self.sum += level;
        self.blocks += 1;
        if self.blocks == SYLLABLE {
            self.levels.rotate_left(1);
            self.levels[LEVELS - 1] = self.sum / SYLLABLE as f32;
            self.count = (self.count + 1).min(LEVELS);
            (self.sum, self.blocks) = (0.0, 0);
        }
    }

    /// How much it changes, compared with the noise and with its own strength.
    fn changes(&self) -> (f32, f32) {
        let levels = &self.levels[LEVELS - self.count..];
        if levels.len() < 8 {
            return (0.0, 0.0);
        }
        let middle = mean(levels);
        // From one syllable to the next, because hum that wanders changes as well, but slowly.
        let steps = levels.windows(2).map(|w| (w[1] - w[0]).powi(2) / 2.0).sum::<f32>();
        let spread = (steps / (levels.len() - 1) as f32).sqrt();
        (spread / middle.max(1e-9), spread / (middle - 1.0).max(0.1))
    }
}

/// Speech starts some 100 Hz away from the dial frequency.
fn votes(mode: Mode, edge_hz: f64, epoch: &Epoch) -> Votes {
    let upper = mode == Mode::Usb;
    Votes::new(edge_hz + if upper { -100.0 } else { 100.0 }, epoch.center_hz, upper)
}

/// A part of the band that may be a voice: first and last bin.
type Part = (usize, usize);

impl Voice {
    fn new(mode: Mode, edge_hz: f64, epoch: &Epoch) -> Self {
        Self {
            mode,
            edge_hz,
            width_hz: 0.0,
            dial_hz: 0.0,
            snr_db: 0.0,
            votes: votes(mode, edge_hz, epoch),
            gains: [0.0; BINS],
            loudness: Loudness::new(),
            heard: 0,
            quiet: 0,
            missed: 0,
        }
    }

    /// The band it was last heard in, from low to high.
    fn band(&self) -> (f64, f64) {
        match self.mode {
            Mode::Usb => (self.edge_hz, self.edge_hz + self.width_hz),
            _ => (self.edge_hz - self.width_hz, self.edge_hz),
        }
    }

    fn listed(&self) -> bool {
        self.heard > 0 && self.quiet <= self.heard.min(PAUSE)
    }

    fn learn_lines(&mut self, picture: &Picture) {
        let first = self.votes.first_bin(picture.lines.len());
        let line = |i: i64| usize::try_from(i).ok().and_then(|i| picture.lines.get(i)).is_none_or(|l| *l);
        for (i, gain) in self.gains.iter_mut().enumerate() {
            let bin = first + i as i64;
            *gain = if (-1..=1).any(|n| line(bin + n)) { 0.0 } else { 1.0 };
        }
    }

    /// Whether it sounded like speech in the last seconds. The clearer the pitch,
    /// the less else is asked for: it alone tells a voice from hum and data.
    fn speaks(&self, picture: &Picture, part: Part) -> bool {
        let (change, depth) = self.loudness.changes();
        let pitch = self.votes.support(self.dial_hz);
        let (least_hz, least_change, least_depth) = match pitch {
            5.0.. => (450.0, 0.15, 0.25),
            4.0.. => (500.0, 0.25, 0.45),
            2.5.. => (900.0, 0.25, 0.45),
            _ => return false,
        };
        // A carrier, or a tone that takes itself for the dial, is no voice.
        let (line_hz, share) = picture.strongest(part);
        let voiced = share < 0.48 && (line_hz - self.dial_hz).abs() > 100.0;
        voiced && self.width_hz > least_hz && self.snr_db > 2.5 && change > least_change && depth > least_depth
    }

    /// The dial its pitch and its edge fit best. A dial once chosen stays until
    /// another one is clearly better.
    fn tune(&mut self) {
        let away = if self.mode == Mode::Usb { -1.0 } else { 1.0 };
        let fit = |dial: f64| {
            let gap = (dial - self.edge_hz) * away;
            let odd = ((gap - 100.0) / 200.0) as f32;
            // Most people tune to a whole kilohertz, some to a half.
            let habit = if dial % 1000.0 == 0.0 {
                3.0
            } else if dial % 500.0 == 0.0 {
                1.0
            } else {
                0.0
            };
            self.votes.support(dial) + habit - odd * odd
        };
        let start = round_to(self.edge_hz + away * 100.0, 50.0);
        let best = (-10..=10).map(|n| start + 50.0 * f64::from(n)).map(|d| (d, fit(d)));
        let Some((dial, score)) = best.max_by(|a, b| a.1.total_cmp(&b.1)) else { return };
        if (self.dial_hz - self.edge_hz).abs() > 700.0 || score > fit(self.dial_hz) + 1.0 {
            self.dial_hz = dial;
        }
    }
}

impl Voices {
    pub fn new(epoch: &Epoch) -> Self {
        let usable = epoch.usable_hz();
        let mut hz = usable.0;
        let mut wanted = false;
        while hz < usable.1 && !wanted {
            wanted = matches!(place(hz), Place::Voice(_));
            hz += 5_000.0;
        }
        Self { epoch: *epoch, usable, wanted, waves: Waves::new(), voices: Vec::new(), work: Vec::new() }
    }

    /// Whether people talk on side bands anywhere in this part of the spectrum.
    pub fn wanted(&self) -> bool {
        self.wanted
    }

    /// Listen to every candidate for one block.
    pub fn push(&mut self, block: &Block) {
        if self.voices.is_empty() {
            return;
        }
        let power = block.power();
        for v in &mut self.voices {
            let first = v.votes.first_bin(power.len());
            // Static crashes lift the noise along with everything else.
            let near = |i: i64| (0..power.len() as i64).contains(&i).then(|| power[i as usize]);
            self.work.clear();
            self.work.extend((-110..150).filter_map(|n| near(first + n * 3)));
            let i = self.work.len() / 4;
            if self.work.is_empty() {
                continue;
            }
            let quiet = *self.work.select_nth_unstable_by(i, f32::total_cmp).1;
            let gain = WINDOWS * QUARTER / quiet.max(1e-30);
            let (low, high) = v.band();
            let band = v.votes.bin(low)..v.votes.bin(high);
            let loud = v.votes.add(block, &v.gains, gain, &self.waves, &band);
            v.loudness.push(loud / band.len().max(1) as f32);
        }
    }

    /// Look at the averaged band: once a second.
    pub fn look(&mut self, picture: &Picture) {
        let usable = (picture.bin(self.usable.0), picture.bin(self.usable.1));
        for v in &mut self.voices {
            v.missed += 1;
            v.quiet += 1;
        }
        let mut parts = Vec::new();
        for stretch in picture.stretches(usable) {
            let Place::Voice(mode) = place((picture.hz(stretch.0) + picture.hz(stretch.1)) / 2.0) else { continue };
            parts.extend(picture.parts(stretch, mode).into_iter().map(|p| (p, mode)));
        }
        for (part, mode) in picture.join(parts) {
            self.meet(picture, part, mode);
        }
        for v in &mut self.voices {
            v.learn_lines(picture);
            let (low, high) = v.band();
            let (from, to) = (picture.bin(low), picture.bin(high));
            v.snr_db = db(mean(&picture.excess[from..to.max(from + 1)]));
            if v.missed == 0 {
                // What wandered off is past the dials the votes are for.
                if (v.votes.guess_hz() - v.edge_hz).abs() > 500.0 {
                    v.votes = votes(v.mode, v.edge_hz, &self.epoch);
                }
                v.tune();
                if v.speaks(picture, (from, to)) {
                    v.heard += 1;
                    v.quiet = 0;
                }
            }
        }
        self.voices.retain(|v| v.missed <= v.heard.clamp(2, PAUSE));
    }

    fn meet(&mut self, picture: &Picture, part: Part, mode: Mode) {
        let (low, high) = (picture.hz(part.0), picture.hz(part.1));
        let edge = if mode == Mode::Usb { low } else { high };
        let away = |v: &Voice| (v.edge_hz - edge).abs();
        let known = self.voices.iter_mut().filter(|v| v.mode == mode && v.missed > 0 && away(v) < 400.0);
        if let Some(v) = known.min_by(|a, b| away(a).total_cmp(&away(b))) {
            v.edge_hz += (edge - v.edge_hz) * 0.3;
            v.width_hz += (high - low - v.width_hz) * 0.3;
            v.missed = 0;
        } else if self.voices.len() < MAX_VOICES {
            let mut v = Voice::new(mode, edge, &self.epoch);
            v.width_hz = high - low;
            self.voices.push(v);
        }
    }

    /// Add those that are voices to what was found.
    pub fn list(&self, picture: &Picture, taken: &mut Vec<Part>, found: &mut Vec<Signal>) {
        let mut listed: Vec<&Voice> = Vec::new();
        for v in self.voices.iter().filter(|v| v.listed()) {
            // Somebody who moved a little, or whose voice has a gap, is there only once.
            match listed.iter_mut().find(|l| (l.dial_hz - v.dial_hz).abs() < SAME_HZ) {
                Some(l) if (v.quiet, -v.snr_db) < (l.quiet, -l.snr_db) => *l = v,
                Some(_) => {}
                None => listed.push(v),
            }
        }
        let others = taken.len();
        for v in listed {
            let (low, high) = v.band();
            let part = (picture.bin(low), picture.bin(high));
            if overlaps(&taken[..others], part.0, part.1) {
                continue;
            }
            taken.push(part);
            let reach = (v.width_hz as f32 + 300.0).clamp(2400.0, 3500.0);
            let pass = if v.mode == Mode::Usb { (100.0, reach) } else { (-reach, -100.0) };
            let why = ["in the voice section", "has the pitch of a voice", "comes and goes like speech"];
            found.push(picture.signal(v.dial_hz, pass, v.snr_db, Some(v.mode), &why));
        }
    }
}

impl Picture {
    /// A stretch too wide for one voice may be neighbours that touch. Voices end
    /// sharply on the side of the dial, so each new one shows as a step.
    fn parts(&self, (from, to): Part, mode: Mode) -> Vec<Part> {
        const VOICE: usize = 152; // 3.8 kHz
        const APART: usize = 92; // 2.3 kHz
        const LEAST: usize = 32;
        let e = &self.excess;
        let upper = mode == Mode::Usb;
        let mut parts = Vec::new();
        let (mut from, mut to) = (from, to);
        while to - from > VOICE {
            let step = |i: usize| {
                let (below, above) = (capped(&e[i - 12..i]), capped(&e[i + 1..i + 7]));
                if upper { above / below } else { below / above }
            };
            let next = if upper {
                (from + APART..to - LEAST).map(|i| (i, step(i))).max_by(|a, b| a.1.total_cmp(&b.1))
            } else {
                (from + LEAST..to - APART).map(|i| (i, step(i))).max_by(|a, b| a.1.total_cmp(&b.1))
            };
            let Some((i, _)) = next.filter(|(_, s)| *s > 2.0) else { break };
            if upper {
                parts.push((from, i));
                from = i;
            } else {
                parts.push((i, to));
                to = i;
            }
        }
        parts.push((from, to));
        parts
    }

    /// The strongest line in a part, and how much of the power it holds.
    fn strongest(&self, (from, to): Part) -> (f64, f32) {
        const LINE: usize = 5;
        let e = &self.excess[from..to];
        let all: f32 = e.iter().sum();
        let lines = e.windows(LINE).map(|w| w.iter().sum::<f32>()).enumerate();
        let (at, power) = lines.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0));
        (self.hz(from + at + LINE / 2), power / all.max(1e-9))
    }

    /// A voice may have gaps. What lies within reach of a stronger part is its rest.
    fn join(&self, mut parts: Vec<(Part, Mode)>) -> Vec<(Part, Mode)> {
        const REACH: usize = 104; // 2.6 kHz
        let strength = |p: Part| mean(&self.excess[p.0..p.1]);
        parts.sort_by(|a, b| strength(b.0).total_cmp(&strength(a.0)));
        let mut joined: Vec<(Part, Mode)> = Vec::new();
        for (part, mode) in parts {
            let home = joined.iter_mut().find(|(p, m)| {
                *m == mode
                    && match mode {
                        Mode::Usb => part.0 > p.0 && part.0 < p.0 + REACH,
                        _ => part.1 < p.1 && part.1 + REACH > p.1,
                    }
            });
            match home {
                Some((p, Mode::Usb)) => p.1 = p.1.max(part.1),
                Some((p, _)) => p.0 = p.0.min(part.0),
                None => joined.push((part, mode)),
            }
        }
        joined
    }

    /// Runs where the average over 300 Hz stays above the noise, bridging short gaps.
    pub(super) fn stretches(&self, usable: (usize, usize)) -> Vec<(usize, usize)> {
        const BOX: usize = 12;
        const BRIDGE: usize = 14;
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let start = usable.0.max(BOX);
        // Capped, so one strong line doesn't look like a wide signal.
        let mut sum: f32 = self.excess[start - BOX..start].iter().map(|e| e.min(12.0)).sum();
        for i in start..usable.1 {
            sum += self.excess[i].min(12.0) - self.excess[i - BOX].min(12.0);
            let middle = i - BOX / 2;
            if sum > 1.7 * BOX as f32 {
                match runs.last_mut() {
                    Some(run) if middle <= run.1 + BRIDGE => run.1 = middle,
                    _ => runs.push((middle, middle + 1)),
                }
            }
        }
        runs
    }
}

/// The mean, in which no single line counts for much.
fn capped(e: &[f32]) -> f32 {
    e.iter().map(|e| e.min(12.0)).sum::<f32>() / e.len() as f32
}
