//! The dial frequency of a single-sideband voice, from its pitch.
//!
//! Spoken vowels are harmonics: whole multiples of the pitch, counted from the
//! dial. One vowel leaves many dials possible, all a pitch apart. But the pitch
//! moves all the time, and only the true dial fits every vowel.

use crate::channelizer::{BIN_HZ, Block};
use num_complex::Complex32;
use std::{
    f64::consts::{PI, TAU},
    ops::Range,
};

/// Bins looked at on the voice's side of the dial, and on the other.
const DEEP: i64 = 120;
const BEYOND: i64 = 20;
pub const BINS: usize = (DEEP + BEYOND) as usize;

/// Pitch periods tried, in tenths of a millisecond: 80 to 290 Hz.
const SHORTEST: usize = 34;
const PERIODS: usize = 92;
const PERIOD_STEP: f64 = 1e-4;
/// A period that explains less of the sound than this has no vote.
const CLEAR: f32 = 0.4;
/// Bins on either side that a bin is held against.
const SIDE: usize = 6;

const STEP_HZ: f64 = 10.0;
/// Dials tried on either side of the first guess.
const REACH: usize = 70;
const DIALS: usize = 2 * REACH + 1;
/// Part of the older votes kept with each new one: about 15 seconds of vowels.
const KEEP: f32 = 0.997;

/// Tables that are the same for every voice.
pub struct Waves {
    /// What each bin adds to each period.
    bins: Vec<[Complex32; PERIODS]>,
    /// Makes up for longer periods fitting less often into a block, but not quite:
    /// twice the pitch period fits as well, and says less.
    window: [f32; PERIODS],
    smooth: [f32; 2 * SIDE + 1],
}

impl Waves {
    pub fn new() -> Self {
        let seconds = |period: usize| (SHORTEST + period) as f64 * PERIOD_STEP;
        let wave = |bin: usize, period: usize| {
            Complex32::from_polar(1.0, (TAU * (bin as f64 * BIN_HZ * seconds(period)).fract()) as f32)
        };
        let window = |period: usize| {
            let there = (PI / 2.0 * seconds(period) * 2.0 * BIN_HZ).cos().powi(2);
            ((1.0 - 0.3 * seconds(period) / seconds(PERIODS)) / there) as f32
        };
        // A Hann window again; its sum is half its length.
        let smooth =
            |i: usize| ((PI * (i + 1) as f64 / (2 * SIDE + 2) as f64).sin().powi(2) / (SIDE + 1) as f64) as f32;
        Self {
            bins: (0..BINS).map(|b| std::array::from_fn(|p| wave(b, p))).collect(),
            window: std::array::from_fn(window),
            smooth: std::array::from_fn(smooth),
        }
    }
}

/// Votes of the vowels heard so far for the dials around a first guess.
pub struct Votes {
    guess_hz: f64,
    /// The first bin looked at, counted from the center of the capture.
    first: i64,
    /// Offset of that bin from the guess.
    first_hz: f64,
    dials: [f32; DIALS],
    /// Sum of the squared weights: how far the votes stray by chance.
    chance: f32,
}

impl Votes {
    pub fn new(guess_hz: f64, center_hz: f64, upper: bool) -> Self {
        let bin = ((guess_hz - center_hz) / BIN_HZ).round() as i64;
        let first = bin - if upper { BEYOND } else { DEEP };
        let first_hz = center_hz + first as f64 * BIN_HZ - guess_hz;
        Self { guess_hz, first, first_hz, dials: [0.0; DIALS], chance: 0.0 }
    }

    pub fn guess_hz(&self) -> f64 {
        self.guess_hz
    }

    /// Which of the bins looked at stands for a frequency.
    pub fn bin(&self, hz: f64) -> usize {
        ((hz - self.guess_hz - self.first_hz) / BIN_HZ).round().clamp(0.0, BINS as f64) as usize
    }

    /// The first bin looked at, counted from the lowest of the picture.
    pub fn first_bin(&self, bins: usize) -> i64 {
        self.first + bins as i64 / 2
    }

    /// Hear one block, and tell how loud it is in `band`. `gains` times `gain`
    /// turns the power of each bin into power over the noise.
    pub fn add(&mut self, block: &Block, gains: &[f32; BINS], gain: f32, waves: &Waves, band: &Range<usize>) -> f32 {
        let bins = block.bins();
        let n = bins.len() as i64;
        let scale = gain / (n as f32 * n as f32);
        let bin = |k: i64| bins[k.rem_euclid(n) as usize];
        let mut loud = 0.0;
        let mut parts = [0.0; BINS + 2 * SIDE];
        for (i, gain) in gains.iter().enumerate() {
            let k = self.first + i as i64;
            // A Hann window, which tells low voices' harmonics apart better than the usual one.
            let power = (bin(k) - (bin(k - 1) + bin(k + 1)) * 0.5).norm_sqr() * scale * gain;
            if band.contains(&i) {
                loud += power;
            }
            parts[SIDE + i] = power.sqrt();
        }
        let mut sums = [Complex32::default(); PERIODS];
        let mut all = 0.0;
        for (near, wave) in parts.windows(2 * SIDE + 1).zip(&waves.bins) {
            // Only the ripple of the harmonics counts, not the shape of the vowel they are in.
            let usual: f32 = near.iter().zip(&waves.smooth).map(|(p, s)| p * s).sum();
            let part = near[SIDE] - usual;
            all += part.abs();
            sums.iter_mut().zip(wave).for_each(|(s, w)| *s += w * part);
        }
        let fits = sums.iter().zip(&waves.window).map(|(s, w)| s.norm() * w / all.max(1e-9)).enumerate();
        let Some((period, fit)) = fits.max_by(|a, b| a.1.total_cmp(&b.1)) else { return loud };
        let (sum, weight) = (sums[period], fit - CLEAR);
        if weight <= 0.0 {
            return loud;
        }
        let seconds = (SHORTEST + period) as f64 * PERIOD_STEP;
        let angle = |hz: f64| (TAU * (hz * seconds).fract()) as f32;
        let mut turn = Complex32::from_polar(weight, angle(-(REACH as f64) * STEP_HZ - self.first_hz) - sum.arg());
        let step = Complex32::from_polar(1.0, angle(STEP_HZ));
        for dial in &mut self.dials {
            *dial = *dial * KEEP + turn.re;
            turn *= step;
        }
        self.chance = self.chance * KEEP * KEEP + weight * weight;
        loud
    }

    /// How much better than chance a dial fits, in standard deviations. Dials
    /// are told 50 Hz apart, so the next few count as the same one.
    pub fn support(&self, dial_hz: f64) -> f32 {
        const NEAR: usize = 2;
        let i = ((dial_hz - self.guess_hz) / STEP_HZ).round() + REACH as f64;
        if !(NEAR as f64..(DIALS - NEAR) as f64).contains(&i) || self.chance < 0.05 {
            return 0.0;
        }
        let near = &self.dials[i as usize - NEAR..=i as usize + NEAR];
        near.iter().fold(f32::MIN, |a, b| a.max(*b)) / (self.chance / 2.0).sqrt()
    }
}
