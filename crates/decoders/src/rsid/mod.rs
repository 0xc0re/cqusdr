//! RSID, the short burst with which a station says in what mode it goes on.
//!
//! From the published description by its author Patrick Lindecker: 15 tones out
//! of 16, one after the other, spell a code word of a Reed-Solomon code, and
//! the frequency of the burst is that of the signal it announces. Every start
//! and every frequency in 3 kHz is compared with every code on the list.

mod codes;

use crate::clock::Clock;
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Payload, Samples};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::sync::Arc;

pub const RATE: u32 = 12_000;
/// Between two tones, and tones per second.
const SPACING: f32 = 11_025.0 / 1024.0;
/// Samples of one tone.
const SYMBOL: f64 = RATE as f64 / SPACING as f64;
const LEN: usize = 15;
const TONES: usize = 16;
/// Looks per tone, and steps per distance between two tones.
const FINE: usize = 4;
const FFT: usize = 8192;
/// Where the middle of what is announced lies above the lowest tone, in tones.
const MIDDLE: f32 = 7.0;
/// Where the lowest tone is looked for, in hertz.
const LOW_HZ: f32 = 100.0;
const HIGH_HZ: f32 = 3000.0;
/// Tones that may be wrong. With more, noise would now and then say something.
const WRONG: u32 = 2;
/// Looks without a better one after which a burst is believed.
const SETTLED: usize = 2 * FINE;
const ROWS: usize = LEN * FINE;

struct Burst {
    code: usize,
    step: usize,
    look: usize,
    fit: f32,
    snr_db: f32,
    offset: f32,
}

pub struct Rsid {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    words: Vec<u64>,
    fft: Arc<dyn Fft<f32>>,
    work: Vec<Complex32>,
    audio: Vec<f32>,
    /// Samples before those in `audio`.
    gone: usize,
    look: usize,
    steps: usize,
    /// Power at each step in frequency, for the last looks.
    power: Vec<f32>,
    /// The last tones at each step in frequency, four bits each, for each part of a tone.
    heard: Vec<u64>,
    bursts: Vec<Burst>,
}

/// Which four-bit groups differ.
fn wrong(a: u64, b: u64) -> u32 {
    let x = a ^ b;
    ((x | x >> 1 | x >> 2 | x >> 3) & 0x1111_1111_1111_1111).count_ones()
}

impl Rsid {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>) -> Self {
        let steps = ((HIGH_HZ - LOW_HZ) / SPACING * FINE as f32) as usize;
        Self {
            info,
            freq_hz,
            clock: Clock::new(RATE, raw_rate),
            words: codes::ALL.iter().map(|(code, _)| codes::word(*code)).collect(),
            fft: FftPlanner::new().plan_fft_forward(FFT),
            work: vec![Complex32::default(); FFT],
            audio: Vec::new(),
            gone: 0,
            look: 0,
            steps,
            power: vec![0.0; steps * ROWS],
            heard: vec![0; (steps - (TONES - 1) * FINE) * FINE],
            bursts: Vec::new(),
        }
    }

    fn restart(&mut self) {
        self.audio.clear();
        self.gone = 0;
        self.look = 0;
        self.heard.fill(0);
        self.bursts.clear();
    }

    fn begins(look: usize) -> usize {
        (look as f64 * SYMBOL / FINE as f64) as usize
    }

    fn hz(step: f32) -> f32 {
        LOW_HZ + step * SPACING / FINE as f32
    }

    /// Look at one tone's time.
    fn listen(&mut self, from: usize) {
        self.work.fill(Complex32::default());
        for (w, x) in self.work.iter_mut().zip(&self.audio[from..from + SYMBOL as usize]) {
            w.re = *x;
        }
        self.fft.process(&mut self.work);
        let row = self.look % ROWS * self.steps;
        for (step, p) in self.power[row..row + self.steps].iter_mut().enumerate() {
            *p = self.work[(Self::hz(step as f32) * FFT as f32 / RATE as f32).round() as usize].norm_sqr();
        }
        let (power, part) = (&self.power[row..row + self.steps], self.look % FINE);
        let mut found = Vec::new();
        for (step, heard) in self.heard.iter_mut().skip(part).step_by(FINE).enumerate() {
            let (mut tone, mut most) = (0, 0.0);
            for t in 0..TONES {
                let p = power[step + t * FINE];
                if p > most {
                    (tone, most) = (t, p);
                }
            }
            *heard = (*heard << 4 | tone as u64) & ((1 << (4 * LEN)) - 1);
            if self.look + FINE >= ROWS {
                let codes = self.words.iter().enumerate().filter(|(_, word)| wrong(**word, *heard) <= WRONG);
                found.extend(codes.map(|(code, _)| (code, step)));
            }
        }
        for (code, step) in found {
            self.consider(code, step);
        }
    }

    /// The share of the power that is in the tones of a code, and the rest.
    fn powers(&self, code: usize, step: usize) -> (f32, f32) {
        let (mut sent, mut all) = (0.0, 0.0);
        for n in 0..LEN {
            let row = (self.look + ROWS - n * FINE) % ROWS * self.steps + step;
            let tone = (self.words[code] >> (4 * n) & 15) as usize;
            sent += self.power[row + tone * FINE];
            all += (0..TONES).map(|t| self.power[row + t * FINE]).sum::<f32>();
        }
        (sent, all - sent)
    }

    /// Usual power at one place and time while the burst lasted, which its own
    /// tones hardly change.
    fn noise(&self) -> f32 {
        let mut all = self.power.clone();
        let middle = all.len() / 2;
        *all.select_nth_unstable_by(middle, f32::total_cmp).1 / std::f32::consts::LN_2
    }

    fn consider(&mut self, code: usize, step: usize) {
        let share = |step: usize| {
            let (sent, rest) = self.powers(code, step);
            if sent > 0.0 { sent / (sent + rest) } else { 0.0 }
        };
        let fit = share(step);
        let old = self.bursts.iter().position(|b| b.code == code && b.step.abs_diff(step) <= 2 * FINE);
        if old.is_some_and(|n| self.bursts[n].fit >= fit) {
            return;
        }
        let mut offset = 0.0;
        if step > 0 && step + 1 < self.steps - (TONES - 1) * FINE {
            let (l, r) = (share(step - 1), share(step + 1));
            let bend = l - 2.0 * fit + r;
            offset = if bend < 0.0 { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) } else { 0.0 };
        }
        let ratio = self.powers(code, step).0 / LEN as f32 / self.noise().max(1e-30) - 1.0;
        let snr_db = 10.0 * (ratio.clamp(1e-3, 1e6) * SPACING / 2500.0).log10();
        let burst = Burst { code, step, look: self.look, fit, snr_db, offset };
        match old {
            Some(n) => self.bursts[n] = burst,
            None => self.bursts.push(burst),
        }
    }

    fn deliver(&mut self, out: &mut Vec<Decoded>) {
        let look = self.look;
        for burst in self.bursts.extract_if(.., |b| look >= b.look + SETTLED) {
            let first = Self::begins(burst.look + FINE - ROWS);
            let above = Self::hz(burst.step as f32 + burst.offset) + MIDDLE * SPACING;
            out.push(Decoded {
                decoder: self.info.id.into(),
                at: self.clock.at(first as f64),
                freq_hz: self.freq_hz + f64::from(above),
                snr_db: Some(burst.snr_db),
                drift: None,
                topic: self.info.topic,
                payload: Payload::Message {
                    text: codes::ALL[burst.code].1.into(),
                    from: None,
                    to: None,
                    position: None,
                },
            });
        }
    }
}

impl Decoder for Rsid {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Audio(audio) = samples else { return };
        if !self.clock.advance(at, audio.len()) {
            self.restart();
        }
        self.audio.extend_from_slice(audio);
        loop {
            let from = Self::begins(self.look) - self.gone;
            if from + SYMBOL as usize > self.audio.len() {
                let done = from.min(self.audio.len());
                self.audio.drain(..done);
                self.gone += done;
                break;
            }
            self.listen(from);
            self.look += 1;
            self.deliver(out);
        }
    }

    fn reset(&mut self) {
        self.clock.reset();
        self.restart();
    }
}

#[cfg(test)]
mod tests;
