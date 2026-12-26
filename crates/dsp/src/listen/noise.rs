//! Noise reduction after Ephraim and Malah (log-spectral amplitude), with the
//! noise followed by Gerkmann and Hendriks' speech-presence method. It turns
//! each frequency down by 12 dB at most, so the band never goes dead.

use crate::fft::Transform;
use cq_proto::Iq;
use std::f32::consts::PI;

const DEEPEST_DB: f32 = 12.0;
/// Frames used for a first idea of the noise.
const LEARN: u32 = 12;

#[derive(Clone, Copy, Default)]
struct Bin {
    noise: f32,
    presence: f32,
    /// Cleaned power of the last frame.
    clean: f32,
    gain: f32,
    /// What is done with it, which is never less than the floor.
    applied: f32,
}

/// The sound of one channel on its way through.
struct Lane {
    input: Vec<f32>,
    /// Overlapping frames being added up.
    output: Vec<f32>,
}

impl Lane {
    fn take(&mut self, part: &[f32]) {
        let keep = self.input.len() - part.len();
        self.input.copy_within(part.len().., 0);
        self.input[keep..].copy_from_slice(part);
    }

    fn give(&mut self, part: &mut [f32]) {
        let keep = self.output.len() - part.len();
        part.copy_from_slice(&self.output[..part.len()]);
        self.output.copy_within(part.len().., 0);
        self.output[keep..].fill(0.0);
    }

    fn pass(&mut self, window: &[f32]) {
        for ((o, x), w) in self.output.iter_mut().zip(&self.input).zip(window) {
            *o += x * w * w * 0.5;
        }
    }
}

pub struct NoiseReducer {
    hop: usize,
    window: Vec<f32>,
    /// The middle, which decides what is noise, and the side.
    lanes: [Lane; 2],
    forward: Transform,
    inverse: Transform,
    work: Vec<Iq>,
    bins: Vec<Bin>,
    frames: u32,
}

impl NoiseReducer {
    pub fn new(rate: u32) -> Self {
        let len = (rate / 25) as usize;
        Self {
            hop: len / 4,
            window: (0..len).map(|i| (PI * i as f32 / len as f32).sin()).collect(),
            lanes: [0; 2].map(|_| Lane { input: vec![0.0; len], output: vec![0.0; len] }),
            forward: Transform::forward(len),
            inverse: Transform::inverse(len),
            work: vec![Iq::default(); len],
            bins: vec![Bin::default(); len / 2 + 1],
            frames: 0,
        }
    }

    pub fn delay(&self) -> usize {
        self.window.len() - self.hop
    }

    /// `amount` 0 passes the sound through unchanged, only delayed.
    pub fn run(&mut self, amount: u8, audio: &mut [f32], side: &mut [f32]) {
        let floor = 10.0_f32.powf(-DEEPEST_DB * f32::from(amount) / 100.0 / 20.0);
        let mut sides = side.chunks_exact_mut(self.hop);
        for part in audio.chunks_exact_mut(self.hop) {
            if amount == 0 {
                self.frames = 0;
            }
            for (lane, part) in [Some(part), sides.next()].into_iter().enumerate() {
                let Some(part) = part else { continue };
                self.lanes[lane].take(part);
                if amount == 0 {
                    self.lanes[lane].pass(&self.window)
                } else {
                    self.clean_frame(lane, floor)
                }
                self.lanes[lane].give(part);
            }
        }
    }

    fn clean_frame(&mut self, lane: usize, floor: f32) {
        let len = self.window.len();
        for ((z, x), w) in self.work.iter_mut().zip(&self.lanes[lane].input).zip(&self.window) {
            *z = Iq::new(x * w, 0.0);
        }
        self.forward.run(&mut self.work);
        if lane == 0 {
            self.learn(floor);
        }
        for (k, bin) in self.bins.iter().enumerate() {
            self.work[k] *= bin.applied;
            if k > 0 && k < len / 2 {
                self.work[len - k] *= bin.applied;
            }
        }
        self.inverse.run(&mut self.work);
        let scale = 0.5 / len as f32;
        for ((o, z), w) in self.lanes[lane].output.iter_mut().zip(&self.work).zip(&self.window) {
            *o += z.re * w * scale;
        }
    }

    /// How much to keep of each frequency in this frame.
    fn learn(&mut self, floor: f32) {
        for (k, bin) in self.bins.iter_mut().enumerate() {
            let power = self.work[k].norm_sqr();
            bin.applied = if self.frames < LEARN {
                if self.frames == 0 {
                    *bin = Bin::default();
                }
                bin.noise += (power - bin.noise) / (self.frames + 1) as f32;
                bin.gain = 1.0;
                1.0
            } else {
                bin.step(power).max(floor)
            };
        }
        self.frames = self.frames.saturating_add(1);
    }
}

impl Bin {
    fn step(&mut self, power: f32) -> f32 {
        // How likely it is that this bin holds speech, assuming 15 dB if it does.
        const SPEECH: f32 = 31.6;
        let noise = self.noise.max(1e-20);
        let odds = (1.0 + SPEECH) * (-(power / noise).min(80.0) * SPEECH / (1.0 + SPEECH)).exp();
        let mut p = 1.0 / (1.0 + odds);
        self.presence += (p - self.presence) * 0.1;
        if self.presence > 0.99 {
            p = p.min(0.99);
        }
        let seen = p * noise + (1.0 - p) * power;
        self.noise = (noise + (seen - noise) * 0.1).max(1e-20);

        let posterior = (power / self.noise).min(1e4);
        let prior = (0.96 * self.clean / self.noise + 0.04 * (posterior - 1.0).max(0.0)).max(0.003);
        let ratio = prior / (1.0 + prior);
        self.gain = (ratio * (0.5 * exp_integral((ratio * posterior).max(1e-6))).exp()).min(1.0);
        self.clean = self.gain * self.gain * power;
        self.gain
    }
}

/// The exponential integral E1, after Abramowitz and Stegun 5.1.53 and 5.1.56.
fn exp_integral(x: f32) -> f32 {
    if x < 1.0 {
        let c = [-0.577_215_7, 0.999_991_9, -0.249_910_55, 0.055_199_68, -0.009_760_04, 0.001_078_57];
        c.iter().rev().fold(0.0, |a, c| a * x + c) - x.ln()
    } else {
        let top = (x * x + 2.334_733 * x + 0.250_621) / (x * x + 3.330_657 * x + 1.681_534);
        top * (-x.min(80.0)).exp() / x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exponential_integral_matches_tables() {
        for (x, want) in [(0.1, 1.822_924), (0.5, 0.559_774), (1.0, 0.219_384), (2.0, 0.048_901)] {
            assert!((exp_integral(x) - want).abs() < 1e-4, "{x}");
        }
    }
}
