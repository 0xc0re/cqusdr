//! Finds the Morse tone near the tuned frequency, and how loud the noise is.

use cq_proto::Iq;
use rustfft::{Fft, FftPlanner};
use std::{collections::VecDeque, f32::consts::PI, sync::Arc};

const FFT: usize = 128;
/// Samples between two spectra.
pub const HOP: usize = 64;
/// Spectra kept, about four seconds.
const KEPT: usize = 64;

pub struct ToneFinder {
    rate: f32,
    /// How far from the tuned frequency to look.
    pub reach_hz: f32,
    fft: Arc<dyn Fft<f32>>,
    spectra: VecDeque<Vec<f32>>,
    tone: Option<f32>,
    /// Hops for which another tone was clearly stronger.
    rival: u32,
}

impl ToneFinder {
    pub fn new(rate: f32, reach_hz: f32) -> Self {
        let fft = FftPlanner::new().plan_fft_forward(FFT);
        Self { rate, reach_hz, fft, spectra: VecDeque::new(), tone: None, rival: 0 }
    }

    pub fn push(&mut self, run: &[Iq]) {
        let mut buf: Vec<Iq> = run.iter().enumerate().map(|(i, z)| z * window(i)).collect();
        buf.resize(FFT, Iq::default());
        self.fft.process(&mut buf);
        self.spectra.push_back(buf.iter().map(|z| z.norm_sqr()).collect());
        if self.spectra.len() > KEPT {
            self.spectra.pop_front();
        }
    }

    fn mean(&self, bin: i32, from: usize) -> f32 {
        let i = bin.rem_euclid(FFT as i32) as usize;
        let run = self.spectra.range(from.min(self.spectra.len())..);
        let n = run.len().max(1) as f32;
        run.map(|s| s[i]).sum::<f32>() / n
    }

    /// Noise power per hertz around the tone during the latest `hops` spectra.
    pub fn noise(&self, tone: f32, hops: usize) -> f32 {
        let bin_hz = self.rate / FFT as f32;
        let reach = (200.0 / bin_hz) as i32;
        let at = (tone / bin_hz).round() as i32;
        let from = self.spectra.len().saturating_sub(hops);
        let mut around: Vec<f32> =
            (-reach..=reach).filter(|k| (k - at).abs() > 4).map(|k| self.mean(k, from)).collect();
        let middle = around.len() / 2;
        let median = *around.select_nth_unstable_by(middle, f32::total_cmp).1;
        median / (self.rate * (0..FFT).map(|i| window(i).powi(2)).sum::<f32>())
    }

    /// The tone to listen to. Prefers what is near the middle, and stays with a
    /// tone unless another is much stronger for a while.
    pub fn find(&mut self) -> f32 {
        let bin_hz = self.rate / FFT as f32;
        let reach = (self.reach_hz / bin_hz) as i32;
        let power = |k: i32| self.mean(k, 0) * 10f32.powf(-(k as f32 * bin_hz / 50.0).powi(2) / 10.0);
        let peak = |low: i32, high: i32| {
            let k = (low..=high).max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap_or(0);
            // Between bins, a parabola through the logarithms is exact enough.
            let (l, m, r) = (self.mean(k - 1, 0).ln(), self.mean(k, 0).ln(), self.mean(k + 1, 0).ln());
            let bend = l - 2.0 * m + r;
            let part = if bend < 0.0 { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) } else { 0.0 };
            ((k as f32 + part) * bin_hz, power(k))
        };
        let (best, strongest) = peak(-reach, reach);
        let tone = match self.tone {
            None => best,
            Some(old) => {
                let k = (old / bin_hz).round() as i32;
                let (near, strength) = peak((k - 2).max(-reach), (k + 2).min(reach));
                self.rival = if strongest > strength * 2.0 { self.rival + 1 } else { 0 };
                if self.rival > 12 {
                    self.rival = 0;
                    best
                } else {
                    old + (near - old) * 0.2
                }
            }
        };
        self.tone = Some(tone);
        tone
    }
}

fn window(i: usize) -> f32 {
    (PI * (i as f32 + 0.5) / FFT as f32).sin().powi(2)
}
