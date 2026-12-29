//! The sound of another place, read at the moments of ours.

use crate::lineup::{Line, RATE};
use std::{
    f64::consts::{PI, TAU},
    ops::Range,
};

/// Reaches of the filter that finds the other half of the sound for shifting it, and of
/// the one that reads between samples.
const QUARTER: usize = 127;
const BETWEEN: usize = 16;
/// Steps between two samples for which the second one is worked out beforehand.
const STEPS: usize = 128;
/// How much faster or slower than asked for, to reach a line smoothly.
const HURRY: f64 = 200e-6;
/// Length of the fade when a line is reached at once: 10 ms.
const FADE: u32 = RATE / 100;

/// Holds the last seconds of one place's sound and gives it out as if it were ours.
///
/// [`Follower::read`] needs [`Follower::AHEAD`] more samples of it than it gives out.
pub struct Follower {
    /// Both rings hold sample `n` at `n % len`.
    sound: Vec<f32>,
    /// The same, a quarter turn behind at every pitch.
    quarter: Vec<f32>,
    next: u64,
    turner: Vec<f32>,
    table: Vec<[f32; 2 * BETWEEN]>,
    playing: Option<Playing>,
    /// Where it was before, how many samples of that are still to be faded out.
    before: Option<(Playing, u32)>,
    /// The sample of ours that the next call of `read` should begin with.
    expected: u64,
    /// How far the pitch has been turned back, in turns.
    turned: f64,
}

/// A line and how far beside it we still are, in samples of theirs.
#[derive(Debug, Clone, Copy)]
struct Playing {
    line: Line,
    beside: f64,
}

impl Playing {
    fn at(&self, ours: u64) -> f64 {
        self.line.theirs_at(ours) + self.beside
    }

    fn approach(&mut self) {
        self.beside -= self.beside.clamp(-HURRY, HURRY);
    }
}

impl Follower {
    /// So many samples after the last one that is read have to be there already: 12 ms.
    pub const AHEAD: usize = QUARTER + BETWEEN + 1;

    /// `keep` is how many samples to hold, which has to be enough for a wide search:
    /// [`super::KEEP`]. Nothing allocates after this.
    pub fn new(keep: usize) -> Self {
        let keep = keep.max(2 * Self::AHEAD);
        Self {
            sound: vec![0.0; keep],
            quarter: vec![0.0; keep],
            next: 0,
            turner: turner(),
            table: (0..=STEPS).map(|n| between(n as f64 / STEPS as f64)).collect(),
            playing: None,
            before: None,
            expected: 0,
            turned: 0.0,
        }
    }

    /// The next samples as they came.
    pub fn push(&mut self, sound: &[f32]) {
        for x in sound {
            self.put(if x.is_finite() { *x } else { 0.0 });
        }
    }

    /// This many samples never came. They count, and are silent.
    pub fn skip(&mut self, samples: u64) {
        // What came before runs out of the filter. From there on both are silent, and nothing
        // has to be worked out.
        let first = samples.min(2 * QUARTER as u64 + 1);
        (0..first).for_each(|_| self.put(0.0));
        let rest = samples - first;
        let len = self.sound.len();
        let count = rest.min(len as u64) as usize;
        let at = (self.next % len as u64) as usize;
        silence(&mut self.sound, at, count);
        silence(&mut self.quarter, (at + len - QUARTER) % len, count);
        self.next = self.next.saturating_add(rest);
    }

    fn put(&mut self, x: f32) {
        let len = self.sound.len();
        let at = (self.next % len as u64) as usize;
        self.sound[at] = x;
        self.next = self.next.saturating_add(1);
        // The middle of the filter lies `QUARTER` samples back.
        let back = |n: usize| self.sound[(at + len - n) % len];
        let pairs = (0..).step_by(2).map(|n| back(QUARTER + 1 + n) - back(QUARTER - 1 - n));
        let sum = self.turner.iter().zip(pairs).map(|(w, x)| w * x).sum();
        self.quarter[(at + len - QUARTER) % len] = sum;
    }

    /// Which samples are held now.
    pub fn kept(&self) -> Range<u64> {
        self.next.saturating_sub(self.sound.len() as u64)..self.next
    }

    /// Append the untouched samples of `range`, for a search. False, and nothing added,
    /// if not all of them are held.
    pub fn copy(&self, range: Range<u64>, out: &mut Vec<f32>) -> bool {
        let kept = self.kept();
        if range.start < kept.start || range.end > kept.end || range.start > range.end {
            return false;
        }
        out.extend(range.map(|n| self.sound[(n % self.sound.len() as u64) as usize]));
        true
    }

    /// Follow this line from now on. Called with every block, and the same line again
    /// changes nothing. With `smoothly` it is reached by playing at most 200 millionths
    /// faster or slower than its drift asks for, otherwise at once, with a short fade.
    pub fn follow(&mut self, line: Line, smoothly: bool) {
        let Some(old) = self.playing else {
            self.playing = Some(Playing { line, beside: 0.0 });
            return;
        };
        if old.line == line {
            return;
        }
        let beside = if smoothly { old.at(self.expected) - line.theirs_at(self.expected) } else { 0.0 };
        self.playing = Some(Playing { line, beside });
        if !smoothly {
            self.before = Some((old, FADE));
        }
    }

    /// Fill `out` with what belongs to our samples from `ours` on, with the difference in
    /// tuning taken away. Calls follow each other without gaps. False if any of it isn't
    /// held or there is no line yet; `out` is silent there.
    pub fn read(&mut self, ours: u64, out: &mut [f32]) -> bool {
        self.expected = ours.saturating_add(out.len() as u64);
        let Some(mut playing) = self.playing else {
            out.fill(0.0);
            return false;
        };
        let turn = playing.line.tuning_hz / f64::from(RATE);
        let mut whole = true;
        for (at, out) in (ours..).zip(out) {
            let (sin, cos) = (self.turned * TAU).sin_cos();
            let (sin, cos) = (sin as f32, cos as f32);
            let new = self.sample(playing.at(at), sin, cos);
            whole &= new.is_some();
            *out = new.unwrap_or(0.0);
            if let Some((old, left)) = &mut self.before {
                let (old_at, part) = (old.at(at), *left as f32 / FADE as f32);
                old.approach();
                *left -= 1;
                let over = *left == 0;
                *out += part * (self.sample(old_at, sin, cos).unwrap_or(0.0) - *out);
                if over {
                    self.before = None;
                }
            }
            playing.approach();
            self.turned = (self.turned + turn).fract();
        }
        self.playing = Some(playing);
        whole
    }

    /// The sound at a place between two samples, with its pitch turned back.
    fn sample(&self, at: f64, sin: f32, cos: f32) -> Option<f32> {
        let kept = self.kept();
        // Also false if it isn't a number.
        let held = at >= (kept.start + BETWEEN as u64) as f64 && at + Self::AHEAD as f64 <= kept.end as f64;
        if !held {
            return None;
        }
        let part = at.fract() * STEPS as f64;
        let (near, rest) = (&self.table[part as usize..], part.fract() as f32);
        let len = self.sound.len();
        let mut place = ((at as u64 + 1 - BETWEEN as u64) % len as u64) as usize;
        let (mut plain, mut quarter) = (0.0, 0.0);
        for (a, b) in near[0].iter().zip(&near[1]) {
            let weight = a + (b - a) * rest;
            plain += weight * self.sound[place];
            quarter += weight * self.quarter[place];
            place = if place + 1 == len { 0 } else { place + 1 };
        }
        Some(plain * cos + quarter * sin)
    }
}

/// So many samples of a ring from `at` on, at most all.
fn silence(ring: &mut [f32], at: usize, count: usize) {
    let to_end = count.min(ring.len() - at);
    ring[at..at + to_end].fill(0.0);
    ring[..count - to_end].fill(0.0);
}

/// Every other weight of the filter that turns sound by a quarter, from its middle
/// outwards. Those in between are 0, and the other side is the same with a minus.
fn turner() -> Vec<f32> {
    let reach = QUARTER as f64 + 1.0;
    (1..=QUARTER)
        .step_by(2)
        .map(|n| {
            let x = n as f64 / reach;
            let window = 0.42 + 0.5 * (PI * x).cos() + 0.08 * (2.0 * PI * x).cos();
            (2.0 / (PI * n as f64) * window) as f32
        })
        .collect()
}

/// Weights of the samples around a place that lies `part` of the way from one to the next.
fn between(part: f64) -> [f32; 2 * BETWEEN] {
    let weights: [f64; 2 * BETWEEN] = std::array::from_fn(|n| {
        let far = n as f64 - (BETWEEN as f64 - 1.0) - part;
        let sinc = if far.abs() < 1e-9 { 1.0 } else { (PI * far).sin() / (PI * far) };
        sinc * (PI * far / (2 * BETWEEN) as f64).cos().powi(2)
    });
    let sum: f64 = weights.iter().sum();
    weights.map(|w| (w / sum) as f32)
}
