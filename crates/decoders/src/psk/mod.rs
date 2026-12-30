//! PSK31, PSK63 and PSK125: each bit either reverses the phase (0) or keeps it (1).
//!
//! The signal squared has a steady line at twice its frequency, which gives the
//! fine tuning; the ripple in its strength gives the bit timing. Both are
//! measured over two seconds around each bit, so the text comes a second late
//! but the first letters after a signal appears are not lost.

mod reversals;
mod varicode;

pub use reversals::{Measured, Reversals};

use crate::{
    history::History,
    text::{Char, Engine},
};
use cq_proto::Iq;
use rustfft::{Fft, FftPlanner};
use std::{collections::VecDeque, f32::consts::PI, sync::Arc};

/// Samples per bit.
pub const PER_BIT: usize = 16;
/// Bits looked at to find frequency and timing.
const WINDOW: usize = 64;
/// Bits decided between two measurements.
const STEP: usize = 8;
const FFT: usize = 4 * WINDOW * PER_BIT;
/// Bits over which signal quality is judged.
const JUDGED: usize = 48;
const OPEN: f32 = 0.62;
const CLOSE: f32 = 0.46;

pub struct Psk {
    rate: f32,
    baud: f32,
    /// How far from the tuned frequency to look, in hertz.
    reach_hz: f32,
    fft: Arc<dyn Fft<f32>>,
    signal: History<Iq>,
    /// First sample of the next step.
    next: usize,
    /// Middle of the next bit.
    bit_at: f64,
    last_at: f64,
    freq: f32,
    strayed: u32,
    phase: f32,
    reference: Iq,
    bits: VecDeque<Bit>,
    open: bool,
    reader: varicode::Reader,
    char_at: Option<f64>,
}

#[derive(Clone, Copy)]
struct Bit {
    pos: f64,
    one: bool,
    /// 1 when the phase was exactly on or opposite the last one, around 0 for noise.
    fit: f32,
    /// Power in phase and at right angles to what was expected.
    along: f32,
    across: f32,
    freq: f32,
}

impl Psk {
    pub fn new(baud: f32, reach_hz: f32) -> Self {
        Self {
            rate: baud * PER_BIT as f32,
            baud,
            reach_hz,
            fft: FftPlanner::new().plan_fft_forward(FFT),
            signal: History::new(),
            next: 0,
            bit_at: 0.0,
            last_at: 0.0,
            freq: 0.0,
            strayed: 0,
            phase: 0.0,
            reference: Iq::default(),
            bits: VecDeque::new(),
            open: false,
            reader: varicode::Reader::new(),
            char_at: None,
        }
    }

    fn step(&mut self, out: &mut Vec<Char>) {
        let step_end = self.next + STEP * PER_BIT;
        let middle = self.next + STEP * PER_BIT / 2;
        let half = WINDOW * PER_BIT / 2;
        let measured = self.find_freq(middle.saturating_sub(half), middle + half);
        self.follow(measured);
        let lead = self.find_timing(middle.saturating_sub(half), middle + half);
        let period = PER_BIT as f64;
        let mut error = (lead - self.bit_at).rem_euclid(period);
        if error > period / 2.0 {
            error -= period;
        }
        self.bit_at += if self.open { error * 0.3 } else { error };
        while self.bit_at < step_end as f64 {
            self.decide(out);
        }
        self.next = step_end;
        self.signal.forget_before(self.next.saturating_sub(half + 4 * PER_BIT));
    }

    /// Follow slow drift; ignore a different signal unless it stays.
    fn follow(&mut self, measured: f32) {
        let off = measured - self.freq;
        if !self.open || self.strayed >= 6 {
            self.freq = measured;
            self.strayed = 0;
        } else if off.abs() < self.baud / 16.0 {
            self.freq += off * 0.5;
            self.strayed = 0;
        } else {
            self.strayed += 1;
        }
    }

    fn find_freq(&self, from: usize, to: usize) -> f32 {
        let mut buf = vec![Iq::default(); FFT];
        let run = self.signal.slice(from, to);
        let len = run.len().max(1) as f32;
        for (i, (b, z)) in buf.iter_mut().zip(run).enumerate() {
            *b = z * z * (PI * (i as f32 + 0.5) / len).sin();
        }
        self.fft.process(&mut buf);
        let bin_hz = self.rate / FFT as f32 / 2.0;
        let reach = (self.reach_hz / bin_hz) as i32;
        let power = |k: i32| buf[k.rem_euclid(FFT as i32) as usize].norm();
        let best = (-reach..=reach).max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap_or(0);
        let (l, m, r) = (power(best - 1), power(best), power(best + 1));
        let bend = l - 2.0 * m + r;
        let part = if bend < 0.0 { 0.5 * (l - r) / bend } else { 0.0 };
        (best as f32 + part) * bin_hz
    }

    /// Position of the middle of some bit near `from`.
    fn find_timing(&self, from: usize, to: usize) -> f64 {
        let from = from.max(self.signal.first());
        let turn = -2.0 * PI * self.freq / self.rate;
        // A light filter two thirds of a bit long, centered on the signal.
        let run: Vec<Iq> = self
            .signal
            .slice(from, to)
            .iter()
            .enumerate()
            .map(|(i, z)| z * Iq::from_polar(1.0, turn * (i % (1 << 16)) as f32))
            .collect();
        const LIGHT: usize = 11;
        let ripple: Iq = run
            .windows(LIGHT)
            .enumerate()
            .map(|(i, w)| {
                let power = w.iter().sum::<Iq>().norm_sqr();
                Iq::from_polar(power, -2.0 * PI * ((i + LIGHT / 2) % PER_BIT) as f32 / PER_BIT as f32)
            })
            .sum();
        // Strongest where the ripple peaks.
        from as f64 + f64::from(-ripple.arg() / (2.0 * PI)) * PER_BIT as f64
    }

    /// The raised-cosine pulse of the mode, corrected so neighbors cancel.
    fn matched(&self, center: f64) -> Iq {
        let reach = 2 * PER_BIT;
        let from = (center - reach as f64).ceil().max(0.0) as usize;
        let to = (center + reach as f64).floor().max(0.0) as usize + 1;
        let first = from.max(self.signal.first());
        let turn = -2.0 * PI * self.freq / self.rate;
        let pulse = |x: f32| if x.abs() < 1.0 { 0.5 * (1.0 + (PI * x).cos()) } else { 0.0 };
        let mut sum = Iq::default();
        for (i, z) in self.signal.slice(from, to).iter().enumerate() {
            let n = ((first + i) as f64 - center) as f32;
            let x = n / PER_BIT as f32;
            let weight = pulse(x) - (pulse(x - 1.0) + pulse(x + 1.0)) / 6.0;
            sum += z * Iq::from_polar(weight, turn * n);
        }
        sum
    }

    fn decide(&mut self, out: &mut Vec<Char>) {
        let turn = 2.0 * PI * self.freq / self.rate;
        self.phase = (self.phase + turn * (self.bit_at - self.last_at) as f32) % (2.0 * PI);
        self.last_at = self.bit_at;
        let y = self.matched(self.bit_at) * Iq::from_polar(1.0, -self.phase);
        let d = y * self.reference.conj();
        let size = d.norm().max(1e-30);
        let one = d.re >= 0.0;
        let unit = d / size;
        let power = y.norm_sqr();
        self.bits.push_back(Bit {
            pos: self.bit_at,
            one,
            fit: (unit * unit).re,
            along: power * unit.re * unit.re,
            across: power * unit.im * unit.im,
            freq: self.freq,
        });
        // Remember the phase over a few bits: less noisy than the last bit alone.
        self.reference = self.reference * if one { 0.6 } else { -0.6 } + y;
        self.bit_at += PER_BIT as f64;
        if self.bits.len() >= JUDGED {
            self.judge(out);
            self.bits.pop_front();
        }
    }

    /// Decide on the bit in the middle of the window, knowing what came after it.
    fn judge(&mut self, out: &mut Vec<Char>) {
        let n = self.bits.len() as f32;
        let fit = self.bits.iter().map(|b| b.fit).sum::<f32>() / n;
        self.open = fit > if self.open { CLOSE } else { OPEN };
        // Right after the signal starts or before it ends only half the window holds it.
        let half = JUDGED / 2;
        let near = |r: std::ops::Range<usize>| self.bits.range(r.clone()).map(|b| b.fit).sum::<f32>() / r.len() as f32;
        let bit = self.bits[half];
        if !self.open || near(half - 8..half + 1).max(near(half..half + 9)) < CLOSE {
            self.reader.reset();
            self.char_at = None;
            return;
        }
        if bit.one && self.char_at.is_none() {
            self.char_at = Some(bit.pos);
        }
        let before = self.char_at;
        if let Some(text) = self.reader.push(bit.one) {
            let along: f32 = self.bits.iter().map(|b| b.along).sum();
            let across: f32 = self.bits.iter().map(|b| b.across).sum::<f32>().max(1e-30);
            let snr = ((along - across) / (2.0 * across)).max(1e-3);
            out.push(Char {
                pos: before.unwrap_or(bit.pos) - PER_BIT as f64 / 2.0,
                text,
                offset_hz: bit.freq,
                snr_db: Some(10.0 * (snr * self.baud / 2500.0).log10()),
            });
        }
        if !bit.one && self.reader.at_gap() {
            self.char_at = None;
        }
    }
}

impl Engine for Psk {
    fn feed(&mut self, samples: &[Iq], out: &mut Vec<Char>) {
        for part in samples.chunks(PER_BIT * STEP) {
            self.signal.extend(part);
            while self.signal.end() >= self.next + (STEP + WINDOW) * PER_BIT / 2 + 3 * PER_BIT {
                self.step(out);
            }
        }
    }

    fn reset(&mut self) {
        *self = Self { fft: self.fft.clone(), ..Self::new(self.baud, self.reach_hz) };
    }
}

#[cfg(test)]
pub mod tests;
