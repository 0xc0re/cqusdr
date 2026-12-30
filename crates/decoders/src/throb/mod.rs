//! Throb and ThrobX: each character is one or two tones that swell and fade.
//!
//! Nothing marks where a character begins and the tuning may be off, so every
//! beginning and every offset is tried all the time, and the one where the
//! tones hold most of what is received wins.
//!
//! Written from the description by Lionel Sear G3PPT; the alphabet and the
//! shape of the tones were measured on signals.

mod alphabet;

use crate::{
    held::{Row, Taker},
    text::{Char, Engine},
};
use alphabet::{Alphabet, IDLE, SHIFT, shifted};
use cq_proto::Iq;
use rustfft::{Fft, FftPlanner};
use std::{collections::VecDeque, f32::consts::PI, sync::Arc};

const RATE: f32 = 500.0;
/// Input samples per sample used.
pub const FACTOR: usize = (crate::RATE / RATE as u32) as usize;
/// Looks per character.
const LOOKS: usize = 16;
/// Offsets tried within the width of a tone.
const FINE: usize = 4;
/// How far the tuning may be off, in hertz.
const REACH_HZ: f32 = 30.0;

#[derive(Debug, Clone, Copy)]
pub struct Plan {
    /// Samples of a character.
    len: usize,
    spacing_hz: f32,
    x: bool,
    /// Share of the power that the tones of a character must have on average.
    open_at: f32,
}

const fn plan(len: usize, spacing_hz: f32, x: bool, open_at: f32) -> Plan {
    Plan { len, spacing_hz, x, open_at }
}

pub const THROB1: Plan = plan(512, 8.0, false, 0.2);
pub const THROB2: Plan = plan(256, 8.0, false, 0.3);
pub const THROB4: Plan = plan(128, 16.0, false, 0.38);
pub const THROBX1: Plan = plan(512, 7.8125, true, 0.19);
pub const THROBX2: Plan = plan(256, 7.8125, true, 0.28);
pub const THROBX4: Plan = plan(128, 15.625, true, 0.36);

impl Plan {
    fn half_width_hz(&self) -> f32 {
        self.spacing_hz * if self.x { 5.0 } else { 4.0 }
    }

    pub fn cutoff_hz(&self) -> f32 {
        self.half_width_hz() + REACH_HZ + 10.0
    }

    /// The strength of a tone over its length, 0 to 1. The fastest swell and fade all the time.
    fn shape(&self, n: usize) -> f32 {
        let part = (n as f32 + 0.5) / self.len as f32;
        let slope = if self.len == 128 { 0.5 } else { 0.2 };
        let edge = part.min(1.0 - part) / slope;
        if edge < 1.0 { 0.5 - 0.5 * (PI * edge).cos() } else { 1.0 }
    }
}

pub struct Throb {
    plan: Plan,
    alphabet: Alphabet,
    fft: Arc<dyn Fft<f32>>,
    shape: Vec<f32>,
    signal: VecDeque<Iq>,
    /// Samples since the start that left `signal`.
    gone: u64,
    looks: usize,
    /// For each beginning, one for each offset.
    rows: Vec<Vec<Row>>,
    /// The beginning and offset that were read last.
    now: (usize, usize),
    taker: Taker,
    shift: bool,
    last: char,
}

impl Throb {
    pub fn new(plan: Plan) -> Self {
        let fft = FftPlanner::new().plan_fft_forward(FINE * plan.len);
        let mut new = Self {
            alphabet: Alphabet::new(plan.x),
            fft,
            shape: (0..plan.len).map(|n| plan.shape(n)).collect(),
            signal: VecDeque::new(),
            gone: 0,
            looks: 0,
            rows: Vec::new(),
            now: (0, 0),
            taker: Taker::default(),
            shift: false,
            last: '\n',
            plan,
        };
        new.rows = vec![vec![Row::new(); 2 * new.reach() + 1]; LOOKS];
        new
    }

    fn bin_hz(&self) -> f32 {
        RATE / (FINE * self.plan.len) as f32
    }

    /// Offsets to either side.
    fn reach(&self) -> usize {
        (REACH_HZ / self.bin_hz()).ceil() as usize + 1
    }

    fn look(&mut self, out: &mut Vec<Char>) {
        let mut all: Vec<Iq> = self.signal.iter().zip(&self.shape).map(|(z, w)| z * w).collect();
        let power: f32 = self.signal.range(..self.plan.len).map(|z| z.norm_sqr()).sum();
        let full = power * self.shape.iter().map(|w| w * w).sum::<f32>();
        all.resize(FINE * self.plan.len, Iq::default());
        self.fft.process(&mut all);
        let begins = self.looks % LOOKS;
        let (tones, reach, bin_hz) = (self.alphabet.tones, self.reach() as i32, self.bin_hz());
        for (row, offset) in self.rows[begins].iter_mut().zip(-reach..) {
            let level = |tone: usize| {
                let hz = (tone as f32 - (tones - 1) as f32 / 2.0) * self.plan.spacing_hz;
                all[((hz / bin_hz).round() as i32 + offset).rem_euclid(all.len() as i32) as usize].norm()
            };
            let (mut a, mut b) = ((0.0, 0), (0.0, 0));
            for tone in 0..tones {
                let now = (level(tone), tone);
                if now.0 > a.0 {
                    (a, b) = (now, a);
                } else if now.0 > b.0 {
                    b = now;
                }
            }
            let (one, two) = (a.0 * a.0, (a.0 + b.0) * (a.0 + b.0) / 2.0);
            let (level, code) =
                if one > two { (one, self.alphabet.code(a.1, a.1)) } else { (two, self.alphabet.code(a.1, b.1)) };
            let share = if code.is_some() && full > 0.0 { (level / full).min(0.99) } else { 0.0 };
            // A signal leaves little beside its tones, unless some are not where they are looked for.
            row.push(share, -(1.0 - share.min(0.9)).ln(), code.unwrap_or(0));
        }
        self.looks += 1;
        if begins == LOOKS - 1 {
            self.read(out);
        }
    }

    /// Once per character, after every beginning was tried.
    fn read(&mut self, out: &mut Vec<Char>) {
        // While somebody only idles, other offsets fit as well. So the one in use
        // stays, with those next to it, unless another is clearly better.
        let near = |begins: usize, offset: usize| {
            let apart = begins.abs_diff(self.now.0);
            apart.min(LOOKS - apart) <= 1 && offset.abs_diff(self.now.1) <= FINE
        };
        let mut best = (0.0, self.now);
        let mut beside = best;
        for (begins, rows) in self.rows.iter().enumerate() {
            for (offset, row) in rows.iter().enumerate() {
                let fit = row.fit();
                if fit > best.0 {
                    best = (fit, (begins, offset));
                }
                if fit > beside.0 && near(begins, offset) {
                    beside = (fit, (begins, offset));
                }
            }
        }
        let (_, (begins, offset)) = if beside.0 > 0.95 * best.0 { beside } else { best };
        self.now = (begins, offset);

        let row = &self.rows[begins][offset];
        let sure = row.sure();
        let len = self.plan.len as f64;
        let newest = self.gone as f64 - (LOOKS - 1 - begins) as f64 * len / LOOKS as f64;
        let ready = self.taker.take(row, newest, len, self.plan.open_at);
        let offset_hz = (offset as f32 - self.reach() as f32) * self.bin_hz();
        // The noise is that within the filter.
        let snr = sure.min(0.999) / (1.0 - sure.min(0.999)) * 2.0 * self.plan.cutoff_hz() / 2500.0;
        for (code, pos) in ready {
            let text = match code {
                _ if std::mem::take(&mut self.shift) => shifted(code),
                SHIFT => {
                    self.shift = true;
                    None
                }
                IDLE | 0 => None,
                // The two spaces of ThrobX also mean that nobody types.
                b' ' if self.plan.x && self.last.is_whitespace() => None,
                code => Some(char::from(code)),
            };
            if let Some(text) = text {
                self.last = text;
                out.push(Char { pos, text, offset_hz, snr_db: Some(10.0 * snr.log10()) });
            }
        }
    }
}

impl Engine for Throb {
    fn feed(&mut self, samples: &[Iq], out: &mut Vec<Char>) {
        let step = self.plan.len / LOOKS;
        for z in samples {
            self.signal.push_back(*z);
            if self.signal.len() == self.plan.len {
                self.look(out);
                self.signal.drain(..step);
                self.gone += step as u64;
            }
        }
    }

    fn reset(&mut self) {
        *self = Self::new(self.plan);
    }
}

#[cfg(test)]
mod tests;
