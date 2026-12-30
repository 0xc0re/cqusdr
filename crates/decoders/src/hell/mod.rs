//! Hellschreiber: letters sent as a picture, column by column, for the eye to read.
//!
//! A column is 14 dots from the bottom to the top. In Feld Hell the transmitter
//! is on for ink; in the others ink and paper are two tones, ink the lower one.
//! Nothing marks where a column begins. So each is drawn twice, one above the
//! other, and one of the two is always whole, as on the machines of Rudolf Hell.
//!
//! The picture is told lying on its side: each of its lines is a column, and
//! the first dot of a line is the top.
//!
//! Written from the descriptions by Murray Greenman ZL1BPU.

use crate::{clock::Clock, filter::Decimator};
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Iq, Payload, Samples};
use rustfft::{Fft, FftPlanner};
use std::{collections::VecDeque, f32::consts::PI, sync::Arc};

/// Dots in a column.
const DOTS: usize = 14;
/// Columns in a picture. The page and the gallery take 4000 lines.
const COLUMNS: u16 = 3840;
/// Seconds over which the strength of ink and paper is measured.
const MEASURED_S: f32 = 3.0;
/// Seconds of white after a signal, before nothing more is told.
const WHITE_S: f32 = 2.0;
const FFT: usize = 2048;
/// Every fourth sample is enough.
const FACTOR: usize = 4;
const RATE: u32 = crate::RATE / FACTOR as u32;

#[derive(Debug, Clone, Copy)]
pub struct Kind {
    columns_per_s: f32,
    /// Between the tones of ink and paper, or none if ink is all there is.
    shift_hz: Option<f32>,
    /// How far the tuning may be off with two tones.
    reach_hz: f32,
    /// Seconds that make up what is seen of one dot, which are those of two:
    /// none is ever sent alone.
    seen_s: f32,
}

pub const FELD: Kind = Kind { columns_per_s: 17.5, shift_hz: None, reach_hz: 0.0, seen_s: 0.008 };
pub const FM105: Kind = Kind { columns_per_s: 17.5, shift_hz: Some(55.0), reach_hz: 25.0, seen_s: 0.0095 };
pub const FM245: Kind = Kind { columns_per_s: 17.5, shift_hz: Some(122.5), reach_hz: 40.0, seen_s: 0.008 };
pub const HELL80: Kind = Kind { columns_per_s: 35.0, shift_hz: Some(300.0), reach_hz: 60.0, seen_s: 0.004 };

pub struct Hell {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    filter: Decimator,
    kind: Kind,
    window: Vec<f32>,
    /// How far two tones differ at most in what is heard of them, 0 to 1.
    apart: f32,
    /// What share of all that passes the filter noise has where one tone is.
    noise: f32,
    fft: Arc<dyn Fft<f32>>,
    slow: Vec<Iq>,
    signal: VecDeque<Iq>,
    gone: u64,
    /// Dots since the start.
    dots: u64,
    /// The latest strengths, or for two tones the share that the stronger one has.
    past: VecDeque<f32>,
    column: Vec<f32>,
    /// Power at each place where the tone of paper may be.
    paper: Vec<f32>,
    off_hz: f32,
    picture: u32,
    line: u16,
    white: f32,
}

impl Hell {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>, kind: Kind) -> Self {
        let seen = (kind.seen_s * RATE as f32).round() as usize;
        let window: Vec<f32> = (0..seen).map(|n| (PI * (n as f32 + 0.5) / seen as f32).sin().powi(2)).collect();
        let shift_hz = kind.shift_hz.unwrap_or(0.0);
        // Wide enough to tell a signal from the noise beside it.
        let cutoff_hz: f32 = 600.0;
        // How much of one tone is heard where the other is.
        let turn = |n: usize| Iq::from_polar(window[n], 2.0 * PI * shift_hz * n as f32 / RATE as f32);
        let leaks = (0..seen).map(turn).sum::<Iq>().norm_sqr() / window.iter().sum::<f32>().powi(2);
        let noise = NOISE / (seen as f32 * 2.0 * cutoff_hz / RATE as f32).max(1.0);
        Self {
            info,
            freq_hz,
            clock: Clock::new(crate::RATE, raw_rate),
            filter: Decimator::new(crate::RATE as f32, FACTOR, cutoff_hz),
            apart: (1.0 - leaks) / (1.0 + leaks),
            noise,
            kind,
            window,
            fft: FftPlanner::new().plan_fft_forward(FFT),
            slow: Vec::new(),
            signal: VecDeque::new(),
            gone: 0,
            dots: 0,
            past: VecDeque::new(),
            column: Vec::with_capacity(DOTS),
            paper: vec![0.0; 2 * (kind.reach_hz / BIN_HZ) as usize + 1],
            off_hz: 0.0,
            picture: 1,
            line: 0,
            white: f32::INFINITY,
        }
    }

    fn restart(&mut self) {
        let (clock, picture) = (self.clock.clone(), self.picture + 1);
        *self = Self { clock, picture, ..Self::new(self.info, self.freq_hz, None, self.kind) };
    }

    fn dots_per_s(&self) -> f32 {
        self.kind.columns_per_s * DOTS as f32
    }

    /// Strength of a tone where the next dot is.
    fn tone(&self, from: usize, hz: f32) -> f32 {
        let turn = Iq::from_polar(1.0, -2.0 * PI * hz / RATE as f32);
        let mut now = Iq::new(1.0, 0.0);
        let mut sum = Iq::default();
        for (z, w) in self.signal.range(from..from + self.window.len()).zip(&self.window) {
            sum += z * now * w;
            now *= turn;
        }
        sum.norm()
    }

    /// Paper is most of the picture, so its tone is the strongest on the whole.
    fn tune(&mut self, shift_hz: f32) {
        let mut all: Vec<Iq> = self.signal.range(self.signal.len() - FFT..).copied().collect();
        self.fft.process(&mut all);
        let reach = (self.paper.len() / 2) as i32;
        let middle = (shift_hz / 2.0 / BIN_HZ).round() as i32;
        for (power, place) in self.paper.iter_mut().zip(middle - reach..) {
            *power = 0.6 * *power + all[place.rem_euclid(FFT as i32) as usize].norm_sqr();
        }
        let best = (0..self.paper.len()).max_by(|a, b| self.paper[*a].total_cmp(&self.paper[*b])).unwrap_or(0);
        self.off_hz = (best as i32 - reach) as f32 * BIN_HZ;
    }

    /// How dark the next dot is, 0 to 1. Noise alone stays pale.
    fn dot(&mut self, from: usize) -> f32 {
        let Some(shift_hz) = self.kind.shift_hz else {
            let now = self.tone(from, 0.0);
            self.remember(now);
            let (paper, ink) = (self.level(0.5), self.level(0.95).max(1e-20));
            // In noise it is 2.1 times as strong.
            let there = ((ink / paper.max(ink * 1e-3) - 2.2) / 0.8).clamp(0.0, 1.0);
            return there * ((now - paper) / (ink - paper).max(ink * 1e-3) * 1.2 - 0.1).clamp(0.0, 1.0);
        };
        let paper = self.tone(from, self.off_hz + shift_hz / 2.0).powi(2);
        let ink = self.tone(from, self.off_hz - shift_hz / 2.0).powi(2);
        let both = (paper + ink).max(1e-30);
        let power: f32 = self.signal.range(from..from + self.window.len()).map(|z| z.norm_sqr()).sum();
        self.remember(paper.max(ink) / power.max(1e-30) * self.window.iter().map(|w| w * w).sum::<f32>().recip());
        let share = self.past.iter().sum::<f32>() / (self.past.len() as f32).max(self.dots_per_s() / 2.0);
        let there = ((share / self.noise - 1.4) / 0.6).clamp(0.0, 1.0);
        there * ((ink - paper) / both / self.apart * 0.7 + 0.5).clamp(0.0, 1.0)
    }

    fn remember(&mut self, value: f32) {
        self.past.push_back(value);
        if self.past.len() > (MEASURED_S * self.dots_per_s()) as usize {
            self.past.pop_front();
        }
    }

    /// What this share of the latest strengths is below.
    fn level(&self, share: f32) -> f32 {
        let mut all: Vec<f32> = self.past.iter().copied().collect();
        let place = ((all.len() - 1) as f32 * share) as usize;
        *all.select_nth_unstable_by(place, f32::total_cmp).1
    }

    fn told(&mut self, out: &mut Vec<Decoded>) {
        let dark = self.column.iter().fold(0.0f32, |a, b| a.max(*b));
        self.white = if dark > 0.25 { 0.0 } else { self.white + 1.0 };
        if self.white > WHITE_S * self.kind.columns_per_s {
            return;
        }
        let once = self.column.iter().rev().map(|ink| (255.0 * (1.0 - ink)) as u8);
        let rgb = once.clone().chain(once).flat_map(|gray| [gray; 3]).collect();
        let pos = self.gone as f64 - f64::from(RATE) / f64::from(self.kind.columns_per_s);
        out.push(Decoded {
            decoder: self.info.id.into(),
            at: self.clock.at(pos.max(0.0) * FACTOR as f64),
            freq_hz: self.freq_hz + f64::from(self.off_hz),
            snr_db: None,
            drift: None,
            topic: self.info.topic,
            payload: Payload::Picture { id: self.picture, width: 2 * DOTS as u16, line: self.line, rgb },
        });
        self.line += 1;
        if self.line == COLUMNS {
            self.line = 0;
            self.picture += 1;
        }
    }
}

/// The stronger of two tones in noise, over the average of one.
const NOISE: f32 = 1.4;
const BIN_HZ: f32 = RATE as f32 / FFT as f32;

impl Decoder for Hell {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Iq(iq) = samples else { return };
        if !self.clock.advance(at, iq.len()) {
            self.restart();
        }
        self.slow.clear();
        self.filter.push(iq, &mut self.slow);
        self.signal.extend(&self.slow);
        loop {
            let begins = (self.dots as f64 * f64::from(RATE) / f64::from(self.dots_per_s())) as u64;
            // Two tones are only looked at once there is enough to find them.
            let before = if self.kind.shift_hz.is_some() { FFT as u64 } else { 0 };
            let from = (begins + before).saturating_sub(self.gone) as usize;
            if self.signal.len() < from + self.window.len() {
                return;
            }
            if let Some(shift_hz) = self.kind.shift_hz
                && self.dots.is_multiple_of(DOTS as u64 * 8)
            {
                self.tune(shift_hz);
            }
            let ink = self.dot(from);
            self.column.push(ink);
            self.dots += 1;
            if self.column.len() == DOTS {
                let over = from.saturating_sub(before as usize);
                self.signal.drain(..over);
                self.gone += over as u64;
                self.told(out);
                self.column.clear();
            }
        }
    }

    fn reset(&mut self) {
        self.clock.reset();
        self.restart();
    }
}

#[cfg(test)]
mod tests;
