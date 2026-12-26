//! Reads one channel out of the private recordings. Tests may count and compare
//! what they decode but must never print it.

use super::RATE;
use cq_proto::Iq;
use std::{f64::consts::PI, fs, path::PathBuf};

pub struct Recording {
    pub rate: u32,
    center_hz: f64,
    bytes: Vec<u8>,
}

/// The folder with recordings, or None (and a note) when the tests run without them.
pub fn folder() -> Option<PathBuf> {
    let folder = std::env::var_os("CQ_RECORDINGS").map(PathBuf::from);
    if folder.is_none() {
        println!("skipped: CQ_RECORDINGS is not set");
    }
    folder
}

impl Recording {
    pub fn open(name: &str, center_hz: f64, rate: u32) -> Option<Self> {
        let bytes = fs::read(folder()?.join(name)).expect("recording is there");
        Some(Self { rate, center_hz, bytes })
    }

    fn at(&self, n: usize) -> Iq {
        let b = &self.bytes[n * 4..n * 4 + 4];
        let part = |i: usize| f32::from(i16::from_le_bytes([b[i], b[i + 1]])) / 32768.0;
        Iq::new(part(0), part(2))
    }

    /// The signal around `freq_hz` at the decoders' rate: a plain windowed-sinc
    /// filter worked out at each output sample.
    pub fn channel(&self, freq_hz: f64, cutoff_hz: f64) -> Vec<Iq> {
        self.channel_at(freq_hz, cutoff_hz, RATE)
    }

    /// The same at another rate.
    pub fn channel_at(&self, freq_hz: f64, cutoff_hz: f64, rate: u32) -> Vec<Iq> {
        const PHASES: usize = 64;
        let step = f64::from(self.rate) / f64::from(rate);
        let half = (step * 8.0) as i64;
        let table: Vec<Vec<Iq>> = (0..PHASES)
            .map(|p| {
                (-half..=half)
                    .map(|k| {
                        let t = k as f64 - p as f64 / PHASES as f64;
                        let x = 2.0 * cutoff_hz / f64::from(self.rate);
                        let sinc = if t == 0.0 { x } else { (PI * x * t).sin() / (PI * t) };
                        let window = (PI * t / (2 * half + 2) as f64).cos().powi(2);
                        let turn = -2.0 * PI * (freq_hz - self.center_hz) / f64::from(self.rate) * t;
                        Iq::from_polar((sinc * window) as f32, turn as f32)
                    })
                    .collect()
            })
            .collect();
        let len = self.bytes.len() / 4;
        let mut out = Vec::new();
        for m in 0.. {
            let t = m as f64 * step;
            let (n, phase) = (t as usize, (t.fract() * PHASES as f64) as usize);
            if n + half as usize >= len {
                return out;
            }
            let start = n as i64 - half;
            let sum: Iq = table[phase]
                .iter()
                .enumerate()
                .filter(|(i, _)| start + *i as i64 >= 0)
                .map(|(i, w)| w * self.at((start + i as i64) as usize))
                .sum();
            let turns = -(freq_hz - self.center_hz) / f64::from(self.rate) * t;
            out.push(sum * Iq::from_polar(1.0, (2.0 * PI * turns.fract()) as f32));
        }
        out
    }
}
