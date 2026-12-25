//! Radio teletype: one of two tones at a time, five bits per character with a
//! start and a stop bit, or in step with everything sent twice. The tuned frequency is halfway between the tones.
//!
//! Each tone is judged against its own strength, so the text survives when
//! fading takes away only one of them. Which tone means "mark" is found by
//! reading both ways and keeping the one whose start and stop bits fit.

mod baudot;
mod framing;
mod twice;

pub use baudot::Alphabet;
pub use twice::Meaning;

use crate::{
    history::History,
    text::{Char, Engine},
};
use cq_proto::Iq;
use framing::Framer;
use rustfft::{Fft, FftPlanner};
use std::{collections::VecDeque, f32::consts::PI, sync::Arc};

/// Samples per second inside this decoder.
pub const RATE: f32 = 1000.0;
const FFT: usize = 512;
/// Samples handled per step.
const STEP: usize = 250;
/// Steps of spectrum that are averaged to find the tones.
const SPECTRA: usize = 10;
/// How far the tuning looks ahead of the text, to have it right from the first letter.
const AHEAD: usize = 1000;
/// Samples looked at on each side to judge tone strength.
const AROUND: usize = 600;

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub baud: f32,
    pub shift_hz: f32,
    pub reach_hz: f32,
    pub code: Code,
}

/// How characters are made of bits.
#[derive(Debug, Clone, Copy)]
pub enum Code {
    /// With start and stop bits.
    Baudot(Alphabet),
    /// In step, with everything sent twice.
    Twice(Meaning),
}

enum Reads {
    Baudot(Framer),
    Twice(twice::Framer),
}

impl Reads {
    fn new(settings: &Settings) -> Self {
        let per_bit = RATE / settings.baud;
        match settings.code {
            Code::Baudot(alphabet) => Reads::Baudot(Framer::new(per_bit, alphabet)),
            Code::Twice(meaning) => Reads::Twice(twice::Framer::new(per_bit, meaning)),
        }
    }

    fn push(&mut self, bit: f32) {
        match self {
            Reads::Baudot(f) => f.push(bit),
            Reads::Twice(f) => f.push(bit),
        }
    }

    fn quality(&self) -> f32 {
        match self {
            Reads::Baudot(f) => f.quality(),
            Reads::Twice(f) => f.quality(),
        }
    }

    fn take(&mut self, wanted: bool) -> Vec<(usize, char)> {
        match self {
            Reads::Baudot(f) => f.take(wanted),
            Reads::Twice(f) => f.take(wanted),
        }
    }
}

pub struct Rtty {
    settings: Settings,
    fft: Arc<dyn Fft<f32>>,
    signal: History<Iq>,
    /// First sample of the next step.
    next: usize,
    spectra: VecDeque<Vec<f32>>,
    offset: f32,
    /// Strength of the low and high tone, smoothed over one bit.
    low: History<f32>,
    high: History<f32>,
    /// First sample whose bit value is not decided yet.
    undecided: usize,
    /// Low tone is mark, and high tone is mark.
    framers: [Reads; 2],
    /// Which of the two is believed.
    mark: usize,
}

impl Rtty {
    pub fn new(settings: Settings) -> Self {
        let framer = || Reads::new(&settings);
        Self {
            settings,
            fft: FftPlanner::new().plan_fft_forward(FFT),
            signal: History::new(),
            next: 0,
            spectra: VecDeque::new(),
            offset: 0.0,
            low: History::new(),
            high: History::new(),
            undecided: 0,
            framers: [framer(), framer()],
            mark: 1,
        }
    }

    fn step(&mut self, out: &mut Vec<Char>) {
        self.track();
        let len = (RATE / self.settings.baud).round() as usize;
        for (tone, strength) in [(-0.5, &mut self.low), (0.5, &mut self.high)] {
            let turn = -2.0 * PI * (self.offset + tone * self.settings.shift_hz) / RATE;
            let turns: Vec<Iq> = (0..len).map(|i| Iq::from_polar(1.0, turn * i as f32)).collect();
            for n in self.next..self.next + STEP {
                let bit = self.signal.slice((n + len / 2).saturating_sub(len), n + len / 2);
                let sum: Iq = bit.iter().zip(&turns).map(|(z, t)| z * t).sum();
                strength.push(sum.norm());
            }
        }
        self.next += STEP;
        self.signal.forget_before(self.next.saturating_sub(4 * FFT));
        while self.undecided + STEP + AROUND <= self.next {
            self.decide(out);
        }
    }

    /// Find the pair of tones the right distance apart.
    fn track(&mut self) {
        let end = self.next + STEP + AHEAD;
        let mut buf: Vec<Iq> = self.signal.slice(end.saturating_sub(FFT), end).to_vec();
        for (i, z) in buf.iter_mut().enumerate() {
            *z *= (PI * (i as f32 + 0.5) / FFT as f32).sin();
        }
        buf.resize(FFT, Iq::default());
        self.fft.process(&mut buf);
        self.spectra.push_back(buf.iter().map(|z| z.norm_sqr()).collect());
        if self.spectra.len() > SPECTRA {
            self.spectra.pop_front();
        }
        let bin_hz = RATE / FFT as f32;
        // Power near a frequency, weighted with the hump a keyed tone makes.
        let near = |hz: f32| {
            let wide = self.settings.baud * 0.8;
            let (from, to) = (((hz - wide) / bin_hz).ceil() as i32, ((hz + wide) / bin_hz) as i32);
            (from..=to)
                .map(|k| {
                    let weight = 1.0 - ((k as f32 * bin_hz - hz) / wide).powi(2);
                    let i = k.rem_euclid(FFT as i32) as usize;
                    weight * self.spectra.iter().map(|s| s[i]).sum::<f32>()
                })
                .sum::<f32>()
        };
        let half = self.settings.shift_hz / 2.0;
        // The square roots favor two tones over one strong one.
        let fit = |hz: f32| near(hz - half).sqrt() + near(hz + half).sqrt();
        let reach = self.settings.reach_hz as i32;
        let best = (-reach..=reach).map(|hz| hz as f32).max_by(|a, b| fit(*a).total_cmp(&fit(*b))).unwrap_or(0.0);
        // Jump to a new signal, but do not tremble on a steady one.
        self.offset += (best - self.offset) * if (best - self.offset).abs() > 4.0 { 1.0 } else { 0.2 };
    }

    fn decide(&mut self, out: &mut Vec<Char>) {
        let (from, to) = (self.undecided.saturating_sub(AROUND), self.undecided + STEP + AROUND);
        let (low, high) = (self.low.slice(from, to), self.high.slice(from, to));
        // The weaker tone at each moment is only noise, except while they change over.
        let weaker = low.iter().zip(high).map(|(l, h)| l.min(*h).powi(2)).collect();
        let noise = (ranked(weaker, 0.4) / 0.51).max(1e-20);
        let judge = [Tone::measure(low, noise), Tone::measure(high, noise)];
        let snr = (judge[0].power + judge[1].power) / 2.0 / noise;
        let snr_db = 10.0 * (snr.max(1e-3) * self.settings.baud / 2500.0).log10();
        let stronger: Vec<f32> = low.iter().zip(high).map(|(l, h)| l.max(*h).powi(2)).collect();
        // Of two tones that are only noise, the stronger has 1.5 times its power.
        let excess = |run: &[f32]| run.iter().sum::<f32>() / run.len().max(1) as f32 - 1.5 * noise;
        let usual = excess(&stronger).max(1e-20);
        let near = (2.5 * RATE / self.settings.baud) as usize;
        for n in self.undecided..self.undecided + STEP {
            let (l, h) = (self.low.get(n).unwrap_or(0.0), self.high.get(n).unwrap_or(0.0));
            // Both tones fading together only makes the evidence weaker, not different.
            let now = n - from;
            let around = &stronger[now.saturating_sub(near)..(now + near).min(stronger.len())];
            let level = (excess(around) / usual).clamp(0.01, 1.0);
            let mark = judge[0].evidence(l, level) - judge[1].evidence(h, level);
            self.framers[0].push(mark);
            self.framers[1].push(-mark);
        }
        self.undecided += STEP;
        self.low.forget_before(self.undecided.saturating_sub(AROUND));
        self.high.forget_before(self.undecided.saturating_sub(AROUND));
        // Both ways fit noise equally badly, so change over only for a clear reason.
        let (now, other) = (self.framers[self.mark].quality(), self.framers[1 - self.mark].quality());
        if other > now + 0.05 && other > 0.5 {
            self.mark = 1 - self.mark;
        }
        for (i, framer) in self.framers.iter_mut().enumerate() {
            let read = framer.take(i == self.mark);
            out.extend(read.into_iter().map(|(pos, text)| Char {
                pos: pos as f64,
                text,
                offset_hz: self.offset,
                snr_db: Some(snr_db),
            }));
        }
    }
}

/// How strong one tone is when it is on.
struct Tone {
    power: f32,
    noise: f32,
}

impl Tone {
    fn measure(strength: &[f32], noise: f32) -> Self {
        // The signal may begin or end within the window, so each half counts too.
        let quarter = strength.len() / 4;
        let top = [0, 1, 2]
            .into_iter()
            .map(|k| ranked(strength[k * quarter..(k + 2) * quarter].to_vec(), 0.8))
            .fold(0.0, f32::max);
        Self { power: (top * top - noise).max(0.0), noise }
    }

    /// Logarithm of how much likelier this strength is with the tone on than off,
    /// when both tones are at `level` times their usual power.
    fn evidence(&self, strength: f32, level: f32) -> f32 {
        // Trust no signal beyond this, so that sudden fades are not misread.
        let snr = (self.power * level / self.noise).min(40.0);
        let scale = (self.power * level + self.noise).max(1e-20).sqrt();
        let x = 2.0 * snr * strength / scale;
        // Close to ln(I0(x)) everywhere.
        let bessel = if x < 2.0 { x * x / 4.0 / (1.0 + x * x / 20.0) } else { x - 0.5 * (2.0 * PI * x).ln() + 0.06 };
        bessel - snr
    }
}

/// The value that this share of all values lies below.
fn ranked(mut values: Vec<f32>, share: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let at = (values.len() as f32 * share) as usize;
    *values.select_nth_unstable_by(at, f32::total_cmp).1
}

impl Engine for Rtty {
    fn feed(&mut self, samples: &[Iq], out: &mut Vec<Char>) {
        for part in samples.chunks(STEP) {
            self.signal.extend(part);
            while self.signal.end() >= self.next + STEP + AHEAD {
                self.step(out);
            }
        }
    }

    fn reset(&mut self) {
        *self = Self::new(self.settings);
    }
}

#[cfg(test)]
mod tests;
