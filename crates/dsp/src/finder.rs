//! Lists the signals on the band. It prefers saying nothing over guessing: a
//! signal is only listed when its shape, its rhythm and its place agree.

use crate::{
    bandplan::{Place, ft8_dials, is_broadcast, place},
    channelizer::{BIN_HZ, Block},
    comb::{self, Line},
};
use cq_proto::{Epoch, Mode, Signal};

/// Blocks looked at per half of the averaging time (4 to 8 seconds in all).
const HALF: u32 = 100;
const MIN_BLOCKS: u32 = 40;
const MAX_SIGNALS: usize = 40;
const MAX_LINES: usize = 600;

#[derive(Default)]
struct Sums {
    power: Vec<f32>,
    squares: Vec<f32>,
    blocks: u32,
}

/// Watches the whole capture. Feed it every block and ask about once a second.
pub struct Finder {
    epoch: Epoch,
    now: Sums,
    before: Sums,
    skip: bool,
}

/// The averaged band. Index 0 is the lowest frequency.
struct Picture {
    /// As received, only in the FM broadcast band.
    power: Vec<f32>,
    /// Power over the noise. Household interference is already painted over.
    excess: Vec<f32>,
    /// 1 for a steady tone, 2 for noise, more for anything that comes and goes.
    restless: Vec<f32>,
    first_hz: f64,
}

impl Finder {
    pub fn new(epoch: Epoch) -> Self {
        Self { epoch, now: Sums::default(), before: Sums::default(), skip: false }
    }

    pub fn push(&mut self, block: &Block) {
        // Blocks overlap, so every other one tells nearly everything.
        self.skip = !self.skip;
        if !self.skip {
            return;
        }
        if self.now.blocks == HALF {
            std::mem::swap(&mut self.now, &mut self.before);
            self.now.blocks = 0;
        }
        let power = block.power();
        let sums = &mut self.now;
        if sums.blocks == 0 {
            sums.power.clear();
            sums.squares.clear();
            sums.power.resize(power.len(), 0.0);
            sums.squares.resize(power.len(), 0.0);
        }
        for ((p, s), x) in sums.power.iter_mut().zip(&mut sums.squares).zip(power) {
            *p += x;
            *s += x * x;
        }
        sums.blocks += 1;
    }

    /// Strongest first. Empty until about two seconds have been seen.
    pub fn signals(&self) -> Vec<Signal> {
        let Some(picture) = self.picture() else { return Vec::new() };
        let mut found = Vec::new();
        let mut taken: Vec<(usize, usize)> = Vec::new();
        let (low, high) = self.epoch.usable_hz();
        for dial in ft8_dials(low, high) {
            if let Some(s) = picture.ft8(dial) {
                found.push(s);
                taken.push((picture.bin(dial), picture.bin(dial + 3000.0)));
            }
        }
        let usable = (picture.bin(low), picture.bin(high));
        picture.carriers(usable, &mut taken, &mut found);
        picture.stations(usable, &mut taken, &mut found);
        picture.wide(usable, &mut taken, &mut found);
        picture.morse(usable, &taken, &mut found);
        found.sort_by(|a, b| b.snr_db.total_cmp(&a.snr_db));
        found.truncate(MAX_SIGNALS);
        found
    }

    fn picture(&self) -> Option<Picture> {
        let blocks = self.now.blocks + self.before.blocks;
        if blocks < MIN_BLOCKS {
            return None;
        }
        let add = |a: &[f32], b: &[f32]| -> Vec<f32> {
            if a.len() == b.len() { a.iter().zip(b).map(|(a, b)| a + b).collect() } else { a.to_vec() }
        };
        let mut excess = add(&self.now.power, &self.before.power);
        let squares = add(&self.now.squares, &self.before.squares);
        let count = blocks as f32;
        let restless = excess.iter().zip(&squares).map(|(p, s)| s * count / (p * p).max(1e-30)).collect();
        // Broadcast FM fills its band so well that there is no noise beside a station.
        let power = if place(self.epoch.center_hz) == Place::BroadcastFm { excess.clone() } else { Vec::new() };
        let floor = noise_floor(&excess);
        excess.iter_mut().zip(&floor).for_each(|(p, f)| *p /= f.max(1e-30));

        let mut picture =
            Picture { excess, power, restless, first_hz: self.epoch.center_hz - f64::from(self.epoch.rate) / 2.0 };
        // Receivers of this kind leave a spike in the very middle.
        let middle = picture.excess.len() / 2;
        picture.paint_over(middle);
        for tooth in comb::teeth(&picture.thin_lines()) {
            let i = tooth.at.round() as usize;
            // Something much stronger than the other teeth is a real station.
            if i < picture.excess.len() && picture.excess[i] < 6.0 * tooth.excess {
                picture.paint_over(i);
            }
        }
        Some(picture)
    }
}

/// The level a quarter of the surrounding bins stay below. It follows slopes in
/// the receiver, but one wide station can't pass for noise.
fn noise_floor(power: &[f32]) -> Vec<f32> {
    const STEP: usize = 100;
    let mut work = Vec::new();
    let mut quarter = |middle: usize, reach: usize, thin: usize| {
        work.clear();
        let range = middle.saturating_sub(reach)..(middle + reach).min(power.len());
        work.extend(power[range].iter().step_by(thin));
        let i = work.len() / 4;
        *work.select_nth_unstable_by(i, f32::total_cmp).1
    };
    let spots: Vec<f32> =
        (0..=power.len() / STEP).map(|s| quarter(s * STEP, 400, 1).min(2.0 * quarter(s * STEP, 8000, 16))).collect();
    (0..power.len())
        .map(|i| {
            let (s, part) = (i / STEP, (i % STEP) as f32 / STEP as f32);
            spots[s] + (spots[(s + 1).min(spots.len() - 1)] - spots[s]) * part
        })
        .collect()
}

fn db(ratio: f32) -> f32 {
    10.0 * ratio.max(1e-10).log10()
}

fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len().max(1) as f32
}

fn overlaps(taken: &[(usize, usize)], from: usize, to: usize) -> bool {
    taken.iter().any(|t| from < t.1 && to > t.0)
}

fn round_to(hz: f64, step: f64) -> f64 {
    (hz / step).round() * step
}

impl Picture {
    fn hz(&self, bin: usize) -> f64 {
        self.first_hz + bin as f64 * BIN_HZ
    }

    fn bin(&self, hz: f64) -> usize {
        (((hz - self.first_hz) / BIN_HZ).round().max(0.0) as usize).min(self.excess.len() - 1)
    }

    /// Replace a thin line by what is on either side of it.
    fn paint_over(&mut self, middle: usize) {
        const REACH: usize = 4;
        if middle < REACH || middle + REACH >= self.excess.len() {
            return;
        }
        for values in [&mut self.excess, &mut self.restless] {
            let side = (values[middle - REACH] + values[middle + REACH]) / 2.0;
            values[middle - REACH + 1..middle + REACH].fill(side);
        }
    }

    fn is_peak(&self, i: usize) -> bool {
        self.excess[i] >= self.excess[i - 1] && self.excess[i] > self.excess[i + 1]
    }

    /// Peak position between bins.
    fn exact(&self, i: usize) -> f32 {
        let (l, c, r) = (db(self.excess[i - 1]), db(self.excess[i]), db(self.excess[i + 1]));
        i as f32 + ((r - l) / (2.0 * (2.0 * c - l - r)).max(1e-6)).clamp(-0.5, 0.5)
    }

    /// Faint, thin and lonely lines: candidates for interference.
    fn thin_lines(&self) -> Vec<Line> {
        let e = &self.excess;
        let mut lines: Vec<Line> = (90..e.len() - 90)
            .filter(|&i| e[i] > 2.5 && e[i] < 300.0 && self.is_peak(i))
            .filter(|&i| e[i] > 2.0 * e[i - 4].max(e[i + 4]))
            .filter(|&i| mean(&e[i - 80..i - 8]).min(mean(&e[i + 8..i + 80])) < 1.6)
            .map(|i| Line { at: self.exact(i), excess: e[i] })
            .collect();
        if lines.len() > MAX_LINES {
            lines.sort_by(|a, b| b.excess.total_cmp(&a.excess));
            lines.truncate(MAX_LINES);
            lines.sort_by(|a, b| a.at.total_cmp(&b.at));
        }
        lines
    }

    fn signal(&self, freq_hz: f64, pass: (f32, f32), snr_db: f32, mode: Option<Mode>, why: &[&str]) -> Signal {
        Signal {
            freq_hz,
            low_hz: pass.0,
            high_hz: pass.1,
            snr_db,
            mode,
            decoder: None,
            name: None,
            why: why.iter().map(|w| (*w).to_string()).collect(),
        }
    }

    fn ft8(&self, dial: f64) -> Option<Signal> {
        let part = &self.excess[self.bin(dial + 200.0)..self.bin(dial + 2900.0)];
        let tones = part.iter().filter(|e| **e > 4.0).count();
        if tones < 4 {
            return None;
        }
        let top = part.iter().fold(0.0_f32, |a, b| a.max(*b));
        let why = ["on the usual FT8 frequency", "narrow tones"];
        let signal = self.signal(dial, (100.0, 3000.0), db(top), Some(Mode::Usb), &why);
        Some(Signal { decoder: Some("ft8".to_string()), ..signal })
    }

    /// AM stations: a strong carrier with sound on both sides.
    fn carriers(&self, usable: (usize, usize), taken: &mut Vec<(usize, usize)>, found: &mut Vec<Signal>) {
        let e = &self.excess;
        let mut tops: Vec<usize> =
            (usable.0.max(200)..usable.1.min(e.len() - 200)).filter(|&i| e[i] > 20.0 && self.is_peak(i)).collect();
        tops.sort_by(|a, b| e[*b].total_cmp(&e[*a]));
        for i in tops {
            if overlaps(taken, i - 100, i + 100) {
                continue;
            }
            let hz = self.first_hz + f64::from(self.exact(i)) * BIN_HZ;
            let on_channel = (hz - round_to(hz, 5000.0)).abs() < 60.0;
            let aircraft = place(hz) == Place::Aircraft;
            if !aircraft && !(is_broadcast(hz) && on_channel) {
                continue;
            }
            let (left, right) = (mean(&e[i - 100..i - 10]), mean(&e[i + 10..i + 100]));
            let sound = left.min(right);
            if sound < 1.6 || left.max(right) > 8.0 * sound || e[i] < 8.0 * sound {
                continue;
            }
            let hz = if on_channel { round_to(hz, 5000.0) } else { round_to(hz, 100.0) };
            let place = if aircraft { "in the aircraft band" } else { "in a broadcast band" };
            let why = [place, "steady carrier with sound on both sides"];
            found.push(self.signal(hz, Mode::Am.default_passband(), db(e[i]), Some(Mode::Am), &why));
            taken.push((i - 200, i + 200));
        }
    }

    /// Broadcast FM. Stations are found by channel, because digital copies of
    /// the sound on both sides of many make them look much wider than they are.
    fn stations(&self, usable: (usize, usize), taken: &mut Vec<(usize, usize)>, found: &mut Vec<Signal>) {
        if self.power.is_empty() || usable.1 <= usable.0 {
            return;
        }
        let mut quiet = self.power[usable.0..usable.1].to_vec();
        let i = quiet.len() / 50;
        let floor = quiet.select_nth_unstable_by(i, f32::total_cmp).1.max(1e-30);
        let (first, last) = (self.hz(usable.0), self.hz(usable.1));
        let strength = |hz: f64, low: f64, high: f64| {
            let (from, to) = (hz + low, hz + high);
            (from >= first && to <= last).then(|| mean(&self.power[self.bin(from)..self.bin(to)]) / floor)
        };
        let core = |hz: f64| strength(hz, -60_000.0, 60_000.0).unwrap_or(0.0);
        let mut hz = (first / 100_000.0).ceil() * 100_000.0;
        while hz <= last {
            let here = core(hz);
            let beside = (1..=3).map(|n| f64::from(n) * 100_000.0);
            let stronger = beside.flat_map(|d| [(d, core(hz - d)), (d, core(hz + d))]).any(|(d, other)| {
                // Right beside a station lies its own edge, a little further its digital copy.
                if d < 150_000.0 { other >= here } else { other > here * 8.0 }
            });
            if place(hz) == Place::BroadcastFm && db(here) > 10.0 && !stronger {
                let side = |low: f64, high: f64| strength(hz, low, high).filter(|s| *s > 4.0 && *s < here / 4.0);
                let copies = (side(-190_000.0, -135_000.0), side(135_000.0, 190_000.0));
                let hd = matches!(copies, (Some(a), Some(b)) if a.max(b) < a.min(b) * 8.0);
                found.push(self.station(hz, here, hd));
            }
            hz += 100_000.0;
        }
        taken.extend(found.iter().filter(|s| s.mode == Some(Mode::Wfm)).map(|s| {
            let reach = |d: f64| self.bin((s.freq_hz + d).clamp(first, last));
            (reach(-200_000.0), reach(200_000.0))
        }));
    }

    fn station(&self, hz: f64, power: f32, hd: bool) -> Signal {
        let why = ["in the FM broadcast band", "as wide as a station", "sends HD Radio too"];
        self.signal(hz, Mode::Wfm.default_passband(), db(power), Some(Mode::Wfm), &why[..if hd { 3 } else { 2 }])
    }

    /// Voices and FM: stretches of band that are clearly above the noise.
    fn wide(&self, usable: (usize, usize), taken: &mut Vec<(usize, usize)>, found: &mut Vec<Signal>) {
        for (from, to) in self.stretches(usable) {
            if overlaps(taken, from, to) {
                continue;
            }
            let width = (to - from) as f64 * BIN_HZ;
            let part = &self.excess[from..to];
            let snr = db(mean(part));
            let middle_hz = (self.hz(from) + self.hz(to)) / 2.0;
            let signal = match place(middle_hz) {
                Place::Voice(mode) => self.voice(from, to, snr, mode),
                Place::TwoWay if (3_000.0..20_000.0).contains(&width) && snr > 6.0 => {
                    let total: f32 = part.iter().sum();
                    let balance: f32 = part.iter().enumerate().map(|(i, e)| i as f32 * e).sum::<f32>() / total;
                    let hz = self.hz(from) + f64::from(balance) * BIN_HZ;
                    let channel = round_to(hz, 5000.0);
                    let hz = if (hz - channel).abs() < 1200.0 { channel } else { round_to(hz, 2500.0) };
                    let why = ["as wide as a two-way radio", "FM is usual here"];
                    Some(self.signal(hz, Mode::Fm.default_passband(), snr, Some(Mode::Fm), &why))
                }
                _ => None,
            };
            if let Some(s) = signal {
                found.push(s);
                taken.push((from, to));
            }
        }
    }

    fn voice(&self, from: usize, to: usize, snr: f32, mode: Mode) -> Option<Signal> {
        let width = (to - from) as f64 * BIN_HZ;
        if !(1_200.0..4_000.0).contains(&width) || snr < 4.0 {
            return None;
        }
        // Weigh by strength, so quiet edges don't hide the rhythm.
        let part = || self.excess[from..to].iter().zip(&self.restless[from..to]);
        let rhythm = part().map(|(e, r)| e * r).sum::<f32>() / part().map(|(e, _)| e).sum::<f32>();
        if rhythm < 2.6 {
            return None;
        }
        // Speech starts some 200 Hz away from the dial frequency.
        let lower = mode == Mode::Lsb;
        let dial = if lower { self.hz(to) + 200.0 } else { self.hz(from) - 200.0 };
        // Most people tune to a whole kilohertz, some to a half.
        let whole = round_to(dial, 1000.0);
        let dial = if (dial - whole).abs() <= 300.0 { whole } else { round_to(dial, 500.0) };
        let reach = (width as f32 + 300.0).clamp(2400.0, 3500.0);
        let pass = if lower { (-reach, -100.0) } else { (100.0, reach) };
        let why = ["in the voice section", "as wide as a voice", "comes and goes like speech"];
        Some(self.signal(dial, pass, snr, Some(mode), &why))
    }

    /// Runs where the average over 300 Hz stays above the noise, bridging short gaps.
    fn stretches(&self, usable: (usize, usize)) -> Vec<(usize, usize)> {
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

    /// Morse: a thin line, switched on and off, in the Morse section.
    fn morse(&self, usable: (usize, usize), taken: &[(usize, usize)], found: &mut Vec<Signal>) {
        let e = &self.excess;
        for i in usable.0.max(20)..usable.1.min(e.len() - 20) {
            let hz = self.first_hz + f64::from(self.exact(i)) * BIN_HZ;
            if e[i] < 10.0 || !self.is_peak(i) || place(hz) != Place::Morse || overlaps(taken, i, i + 1) {
                continue;
            }
            let alone = e[i] > 5.0 * mean(&e[i - 14..i - 6]).max(mean(&e[i + 6..i + 14]));
            if alone && (1.6..8.0).contains(&self.restless[i]) {
                let why = ["in the Morse section", "thin tone switching on and off"];
                let pass = Mode::Cw.default_passband();
                found.push(self.signal(round_to(hz, 10.0), pass, db(e[i]), Some(Mode::Cw), &why));
            }
        }
    }
}
