//! Lowers the sample rate of a complex signal, keeping only its middle.

use cq_proto::Iq;
use std::f32::consts::PI;

pub struct Decimator {
    taps: Vec<f32>,
    factor: usize,
    /// The last `taps.len() - 1` inputs plus those not used yet.
    tail: Vec<Iq>,
}

impl Decimator {
    /// Keeps `-cutoff_hz..cutoff_hz`, half power at the edges.
    pub fn new(rate: f32, factor: usize, cutoff_hz: f32) -> Self {
        Self::with_length(rate, factor, cutoff_hz, factor * 12 + 1)
    }

    /// The same with a filter of so many samples: longer is steeper.
    pub fn with_length(rate: f32, factor: usize, cutoff_hz: f32, len: usize) -> Self {
        let mid = (len / 2) as f32;
        let mut taps: Vec<f32> = (0..len)
            .map(|i| {
                let t = i as f32 - mid;
                let x = 2.0 * cutoff_hz / rate * t;
                let sinc = if t == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) };
                let w = i as f32 / (len - 1) as f32;
                sinc * (0.42 - 0.5 * (2.0 * PI * w).cos() + 0.08 * (4.0 * PI * w).cos())
            })
            .collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        let mut d = Self { taps, factor, tail: Vec::new() };
        d.reset();
        d
    }

    /// Start as if silence came before, so output `k` stands for input `k * factor`.
    pub fn reset(&mut self) {
        self.tail.clear();
        self.tail.resize(self.taps.len() / 2, Iq::default());
    }

    pub fn push(&mut self, input: &[Iq], out: &mut Vec<Iq>) {
        self.tail.extend_from_slice(input);
        let mut start = 0;
        while start + self.taps.len() <= self.tail.len() {
            let run = &self.tail[start..start + self.taps.len()];
            out.push(run.iter().zip(&self.taps).map(|(z, t)| z * t).sum());
            start += self.factor;
        }
        self.tail.drain(..start.min(self.tail.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain(hz: f32) -> f32 {
        let input: Vec<Iq> = (0..12_000).map(|n| Iq::from_polar(1.0, 2.0 * PI * hz * n as f32 / 12_000.0)).collect();
        let mut out = Vec::new();
        Decimator::new(12_000.0, 12, 250.0).push(&input, &mut out);
        assert!(out.len().abs_diff(1000) < 10);
        out[100..900].iter().map(|z| z.norm()).sum::<f32>() / 800.0
    }

    #[test]
    fn keeps_the_middle_and_drops_the_rest() {
        assert!((gain(50.0) - 1.0).abs() < 0.02);
        assert!(gain(700.0) < 0.001);
        assert!(gain(1040.0) < 0.001);
    }
}
