//! Lists the signals on the band. It prefers saying nothing over guessing: a
//! signal is only listed when its shape, its rhythm and its place agree.

mod others;
mod voice;

use crate::{
    bandplan::{Place, ft8_dials, place},
    channelizer::{BIN_HZ, Block},
    comb::{self, Line},
};
use cq_proto::{Epoch, Mode, Signal};
use voice::Voices;

/// Blocks looked at per half of the averaging time (4 to 8 seconds in all).
const HALF: u32 = 100;
const MIN_BLOCKS: u32 = 40;
/// Voices are looked for once a second, whoever asks for the list and when.
const LOOK: u32 = 25;
const MAX_SIGNALS: usize = 40;
const MAX_LINES: usize = 600;

#[derive(Default)]
struct Sums {
    power: Vec<f32>,
    squares: Vec<f32>,
    /// Squared steps from one block to the next.
    steps: Vec<f32>,
    blocks: u32,
}

/// Watches the whole capture. Feed it every block and ask about once a second.
pub struct Finder {
    epoch: Epoch,
    now: Sums,
    before: Sums,
    last: Vec<f32>,
    skip: bool,
    voices: Voices,
    until_look: u32,
}

/// The averaged band. Index 0 is the lowest frequency.
struct Picture {
    /// As received, only in the FM broadcast band.
    power: Vec<f32>,
    /// Power over the noise. Household interference is already painted over.
    excess: Vec<f32>,
    /// 1 for a steady tone, 2 for noise, more for anything that comes and goes.
    restless: Vec<f32>,
    /// Where a steady line stands, painted over or not.
    lines: Vec<bool>,
    /// How much of that is between one block and the next: about 0.1 when a steady
    /// tone fades, 1 for noise, and 0.25 or more for Morse.
    flutter: Vec<f32>,
    first_hz: f64,
}

impl Finder {
    pub fn new(epoch: Epoch) -> Self {
        Self {
            epoch,
            now: Sums::default(),
            before: Sums::default(),
            last: Vec::new(),
            skip: false,
            voices: Voices::new(&epoch),
            until_look: LOOK,
        }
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
            sums.steps.clear();
            sums.steps.resize(power.len(), 0.0);
        }
        if self.last.len() != power.len() {
            self.last = power.to_vec();
        }
        for ((p, s), x) in sums.power.iter_mut().zip(&mut sums.squares).zip(power) {
            *p += x;
            *s += x * x;
        }
        for ((d, l), x) in sums.steps.iter_mut().zip(&mut self.last).zip(power) {
            *d += (x - *l) * (x - *l);
            *l = *x;
        }
        sums.blocks += 1;
        self.voices.push(block);
        self.until_look -= 1;
        if self.until_look == 0 {
            self.until_look = LOOK;
            if self.voices.wanted()
                && let Some(picture) = self.picture()
            {
                self.voices.look(&picture);
            }
        }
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
        self.voices.list(&picture, &mut taken, &mut found);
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
        let steps = add(&self.now.steps, &self.before.steps);
        let count = blocks as f32;
        let relative = |sums: &[f32], scale: f32| -> Vec<f32> {
            excess.iter().zip(sums).map(|(p, s)| s * scale / (p * p).max(1e-30)).collect()
        };
        let (restless, flutter) = (relative(&squares, count), relative(&steps, count / 2.0));
        // Broadcast FM fills its band so well that there is no noise beside a station.
        let power = if place(self.epoch.center_hz) == Place::BroadcastFm { excess.clone() } else { Vec::new() };
        let floor = noise_floor(&excess);
        excess.iter_mut().zip(&floor).for_each(|(p, f)| *p /= f.max(1e-30));
        let lines = excess.iter().zip(&restless).map(|(e, r)| *e > 1.5 && *r < 1.5).collect();

        let mut picture = Picture {
            lines,
            excess,
            power,
            restless,
            flutter,
            first_hz: self.epoch.center_hz - f64::from(self.epoch.rate) / 2.0,
        };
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
        for values in [&mut self.excess, &mut self.restless, &mut self.flutter] {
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

    /// FM: stretches of band that are clearly above the noise.
    fn wide(&self, usable: (usize, usize), taken: &mut Vec<(usize, usize)>, found: &mut Vec<Signal>) {
        for (from, to) in self.stretches(usable) {
            if overlaps(taken, from, to) {
                continue;
            }
            let snr = db(mean(&self.excess[from..to]));
            let middle_hz = (self.hz(from) + self.hz(to)) / 2.0;
            let signal = match place(middle_hz) {
                Place::TwoWay => self.two_way(from, to, snr),
                _ => None,
            };
            if let Some(s) = signal {
                found.push(s);
                taken.push((from, to));
            }
        }
    }
}
