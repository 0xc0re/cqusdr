//! From the site's sample rate, which is whatever its crystal makes of 12,000 or 20,250,
//! to exactly [`RATE`].

use cq_dsp::lineup::RATE;
use std::f64::consts::PI;

/// Samples that each new one is made of.
const TAPS: usize = 32;
/// Of those, how many lie before it, with the one that it is at.
const BEFORE: usize = TAPS / 2;
/// Places between two samples for which the weights are ready. In between, a straight line
/// is good to -90 dB.
const PLACES: usize = 256;
/// What is let through, as a part of the lower rate.
const CUTOFF: f64 = 0.45;
/// Shape of the window, for -60 dB.
const BETA: f64 = 5.65;

type Weights = [f32; TAPS];

/// A rate this much off, as a part of it, needs no other filter.
const SAME: f64 = 100e-6;

pub struct Resampler {
    rate: f64,
    /// The rate that the weights are for.
    made_for: f64,
    weights: Vec<Weights>,
    /// The last samples, and those of now.
    line: Vec<f32>,
    /// Where in `line` the next new sample is.
    at: f64,
}

impl Resampler {
    pub fn new(rate: f64) -> Self {
        let width = 2.0 * CUTOFF * (f64::from(RATE) / rate).min(1.0);
        let weights = (0..=PLACES).map(|place| weights(place as f64 / PLACES as f64, width)).collect();
        let mut this = Self { rate, made_for: rate, weights, line: Vec::new(), at: 0.0 };
        this.begin_anew();
        this
    }

    /// Its clock was measured again. The sound goes on without a gap. False, and nothing
    /// changed, if that is another rate and needs another resampler.
    pub fn correct(&mut self, rate: f64) -> bool {
        let is_same = (rate / self.made_for - 1.0).abs() <= SAME;
        if is_same {
            self.rate = rate;
        }
        is_same
    }

    /// What comes next doesn't follow what came last. The first new sample is at the first
    /// that comes.
    pub fn begin_anew(&mut self) {
        self.line.clear();
        self.line.resize(BEFORE - 1, 0.0);
        self.at = self.line.len() as f64;
    }

    /// Seconds of what came that nothing was made of yet, since it needs what comes next.
    pub fn held(&self) -> f64 {
        (self.line.len() as f64 - self.at).max(0.0) / self.rate
    }

    /// Appends what can be made by now to `out`.
    pub fn push(&mut self, samples: impl Iterator<Item = f32>, out: &mut Vec<f32>) {
        self.line.extend(samples);
        let step = self.rate / f64::from(RATE);
        while self.at as usize + BEFORE < self.line.len() {
            let first = self.at as usize + 1 - BEFORE;
            let place = self.at.fract() * PLACES as f64;
            let (low, part) = (place as usize, place.fract() as f32);
            let (a, b) = (&self.weights[low], &self.weights[low + 1]);
            let some = &self.line[first..first + TAPS];
            out.push(some.iter().zip(a.iter().zip(b)).map(|(s, (a, b))| s * (a + part * (b - a))).sum());
            self.at += step;
        }
        let used = (self.at as usize + 1 - BEFORE).min(self.line.len());
        self.line.drain(..used);
        self.at -= used as f64;
    }
}

/// For a new sample this far after the one before it.
fn weights(after: f64, width: f64) -> Weights {
    let all: [f64; TAPS] = std::array::from_fn(|n| {
        let x = n as f64 + 1.0 - BEFORE as f64 - after;
        sinc(width * x) * window(x / BEFORE as f64)
    });
    let sum: f64 = all.iter().sum();
    all.map(|w| (w / sum) as f32)
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) }
}

/// Kaiser's, from -1 to 1.
fn window(x: f64) -> f64 {
    bessel(BETA * (1.0 - x * x).max(0.0).sqrt()) / bessel(BETA)
}

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..25 {
        term *= (x / 2.0 / f64::from(k)).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [f64; 5] = [11_000.0, 12_000.0, 12_001.3, 20_250.0, 21_000.0];

    fn sine(hz: f64, rate: f64, count: usize) -> impl Iterator<Item = f32> {
        (0..count).map(move |n| (2.0 * PI * hz * n as f64 / rate).sin() as f32)
    }

    #[test]
    fn a_tone_keeps_its_place_in_time() {
        for rate in RATES {
            let mut all = Vec::new();
            Resampler::new(rate).push(sine(1000.0, rate, (60.0 * rate) as usize), &mut all);
            // Sample by sample, also after a minute: neither the pitch nor the count is off.
            let want = sine(1000.0, f64::from(RATE), all.len());
            let worst = all.iter().zip(want).skip(50).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 0.005, "{rate}: {worst}");
            assert!((all.len() as f64 - 720_000.0).abs() < 20.0, "{rate}: {}", all.len());
        }
    }

    #[test]
    fn what_the_lower_rate_can_not_hold_is_gone() {
        let mut all = Vec::new();
        Resampler::new(20_250.0).push(sine(7000.0, 20_250.0, 20_250), &mut all);
        assert!(all[50..].iter().all(|s| s.abs() < 0.005));
    }

    #[test]
    fn it_may_come_in_pieces_of_any_size() {
        let samples: Vec<f32> = sine(700.0, 12_001.3, 9000).collect();
        let mut whole = Vec::new();
        Resampler::new(12_001.3).push(samples.iter().copied(), &mut whole);
        for size in [1, 7, 512, 4096] {
            let (mut resampler, mut all) = (Resampler::new(12_001.3), Vec::new());
            samples.chunks(size).for_each(|piece| resampler.push(piece.iter().copied(), &mut all));
            assert_eq!(all.len(), whole.len(), "{size}");
            assert!(all.iter().zip(&whole).all(|(a, b)| (a - b).abs() < 1e-4), "{size}");
            assert!(resampler.line.len() < 2 * TAPS, "it doesn't grow");
        }
    }

    #[test]
    fn a_corrected_rate_makes_no_gap_and_another_one_is_refused() {
        let (mut resampler, mut all) = (Resampler::new(12_000.0), Vec::new());
        let samples: Vec<f32> = sine(700.0, 12_001.0, 24_002).collect();
        resampler.push(samples[..6000].iter().copied(), &mut all);
        assert!(resampler.correct(12_001.0));
        resampler.push(samples[6000..].iter().copied(), &mut all);
        let steepest = 2.0 * PI * 700.0 / f64::from(RATE) * 1.01;
        assert!(all[50..].windows(2).all(|two| f64::from((two[1] - two[0]).abs()) < steepest));
        // Not by many small steps either.
        assert!((1..100).any(|n| !resampler.correct(12_001.0 + 0.5 * f64::from(n))));
        assert!((resampler.rate - 12_000.0).abs() < 1.3);
    }

    #[test]
    fn what_it_holds_is_what_is_missing() {
        let (mut resampler, mut all) = (Resampler::new(20_250.0), Vec::new());
        assert_eq!(resampler.held(), 0.0);
        resampler.push(sine(700.0, 20_250.0, 20_250), &mut all);
        let time = all.len() as f64 / f64::from(RATE) + resampler.held();
        assert!((time - 1.0).abs() < 1e-6, "{time}");
        resampler.begin_anew();
        assert_eq!(resampler.held(), 0.0);
    }
}
