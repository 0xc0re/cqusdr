//! Whether something is PSK at all, and at which speed.
//!
//! A sender lets the strength sink to nothing at each reversal, so the strength
//! ripples in step with the bits. Squared, the signal has a line at twice its
//! frequency, and that ripple puts a fainter copy of it on each side, as far
//! away as there are bits in a second. Fading blurs all three alike, so the
//! copies are compared with the line itself. FT8 and voices have no such copies.
//! PSK of twice the speed has them twice as far away, and Morse, which ripples in
//! many ways, has a carrier, which reversals leave nothing of.

use super::PER_BIT;
use crate::history::History;
use cq_proto::Iq;
use rustfft::{Fft, FftPlanner};
use std::{f32::consts::PI, sync::Arc};

/// Bits in one measurement, three and a half seconds of PSK31.
const WINDOW: usize = 112;
/// Bits between two of them.
const STEP: usize = 16;
/// So many are averaged.
const AVERAGED: usize = 5;
const FFT: usize = 4096;
/// From the line to each copy, in bins, whatever the speed.
const COPY: i32 = (FFT / PER_BIT) as i32;
/// So far to each side a line may be blurred.
const BLUR: i32 = 12;
/// Places without a copy, for comparison.
/// The carrier is looked for this close to the middle, in bins of the signal as it is.
const CARRIER: i32 = 8;
/// More than this part of the power there is a carrier.
const MOST_CARRIER: f32 = 0.25;
const ELSEWHERE: [i32; 12] = [48, 80, 112, 144, 176, 208, 304, 336, 368, 400, 432, 464];

#[derive(Debug, Clone, Copy, Default)]
pub struct Measured {
    /// How much the copies stand out, in power. Around 1 without any.
    pub clear: f32,
    pub offset_hz: f32,
}

pub struct Reversals {
    bin_hz: f32,
    reach: i32,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    signal: History<Iq>,
    /// The same with what is beside it, where PSK of twice the speed shows.
    wide: History<Iq>,
    next: usize,
    latest: History<Measured>,
}

impl Reversals {
    pub fn new(baud: f32, reach_hz: f32) -> Self {
        // Twice the frequency, so half of it for each bin.
        let bin_hz = baud * PER_BIT as f32 / FFT as f32 / 2.0;
        let len = WINDOW * PER_BIT;
        Self {
            bin_hz,
            reach: (reach_hz / bin_hz) as i32,
            fft: FftPlanner::new().plan_fft_forward(FFT),
            window: (0..len).map(|i| (PI * (i as f32 + 0.5) / len as f32).sin()).collect(),
            signal: History::new(),
            wide: History::new(),
            next: 0,
            latest: History::new(),
        }
    }

    /// The next samples of the signal alone, and of all that is near it.
    pub fn hear(&mut self, alone: &[Iq], wide: &[Iq]) {
        self.signal.extend(alone);
        self.wide.extend(wide);
        while self.signal.end().min(self.wide.end()) >= self.next + self.window.len() {
            let measured = self.measure();
            self.latest.push(measured);
            self.next += STEP * PER_BIT;
        }
        self.signal.forget_before(self.next);
        self.wide.forget_before(self.next);
        self.latest.forget_before(self.latest.end().saturating_sub(64));
    }

    /// The spectrum of one window, of the signal as it is or squared. None when it is empty.
    fn spectrum(&self, of: &History<Iq>, squared: bool) -> Option<Vec<Iq>> {
        let run = of.slice(self.next, self.next + self.window.len());
        let loudest = run.iter().map(|z| z.norm()).fold(0.0, f32::max);
        if !(loudest > 0.0 && loudest.is_finite()) {
            return None;
        }
        let mut buf = vec![Iq::default(); FFT];
        for ((b, z), w) in buf.iter_mut().zip(run).zip(&self.window) {
            let z = z / loudest;
            *b = if squared { z * z * w } else { z * w };
        }
        self.fft.process(&mut buf);
        Some(buf)
    }

    fn measure(&self) -> Measured {
        let all = [(&self.signal, false), (&self.signal, true), (&self.wide, true)];
        let [Some(plain), Some(alone), Some(wide)] = all.map(|(of, squared)| self.spectrum(of, squared)) else {
            return Measured::default();
        };
        let power = |k: i32| at(&alone, k).norm_sqr();
        let line = (-self.reach..=self.reach).max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap_or(0);
        let offset_hz = line as f32 * self.bin_hz;
        let carrier: f32 = (line / 2 - CARRIER..=line / 2 + CARRIER).map(|k| at(&plain, k).norm_sqr()).sum();
        if carrier > MOST_CARRIER * plain.iter().map(|z| z.norm_sqr()).sum::<f32>() {
            return Measured { clear: 0.0, offset_hz };
        }
        let clear = copies(&alone, line, COPY) - (copies(&wide, line, 2 * COPY) - 1.0).max(0.0);
        Measured { clear: if clear.is_finite() { clear } else { 0.0 }, offset_hz }
    }

    /// What the last seconds gave.
    pub fn last(&self) -> Measured {
        self.around(self.latest.end().saturating_sub(1), AVERAGED - 1, 0)
    }

    /// What was measured around this sample.
    pub fn at(&self, pos: f64) -> Measured {
        let middle = pos.max(0.0) as usize + STEP * PER_BIT / 2;
        let n = middle.saturating_sub(self.window.len() / 2) / (STEP * PER_BIT);
        self.around(n.min(self.latest.end().saturating_sub(1)), AVERAGED / 2, AVERAGED / 2)
    }

    /// The average of some measurements, and the place in the clearest.
    fn around(&self, n: usize, before: usize, after: usize) -> Measured {
        let some = self.latest.slice(n.saturating_sub(before), n + after + 1);
        let best = some.iter().max_by(|a, b| a.clear.total_cmp(&b.clear)).copied().unwrap_or_default();
        Measured { clear: some.iter().map(|m| m.clear).sum::<f32>() / some.len().max(1) as f32, ..best }
    }
}

fn at(spectrum: &[Iq], k: i32) -> Iq {
    spectrum[k.rem_euclid(FFT as i32) as usize]
}

/// How much two copies of a line, so far away, stand out from what is elsewhere.
fn copies(squared: &[Iq], line: i32, far: i32) -> f32 {
    let alike =
        |far: i32| (-BLUR..=BLUR).map(|d| at(squared, line + far + d) * at(squared, line + d).conj()).sum::<Iq>();
    let usual = ELSEWHERE.iter().map(|d| alike(*d).norm_sqr() + alike(-d).norm_sqr()).sum::<f32>()
        / (2 * ELSEWHERE.len()) as f32;
    // The two copies turn against each other, so their product has a fixed phase.
    (alike(far) * alike(-far)).re / usual.max(1e-30)
}
