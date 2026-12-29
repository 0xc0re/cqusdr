//! Generated signals and helpers shared by the tests.
#![allow(dead_code)]

use cq_dsp::{Block, Channelizer};
use cq_proto::{Epoch, Iq};
use std::{f64::consts::TAU, path::PathBuf, sync::Arc};

pub const CENTER: f64 = 7_150_000.0;

pub fn epoch(rate: u32) -> Epoch {
    Epoch { id: 1, center_hz: CENTER, rate, started_ms: 0 }
}

/// Repeatable random numbers with a normal distribution.
pub struct Noise(pub u64);

impl Noise {
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    pub fn iq(&mut self, amplitude: f64) -> Iq {
        let size = amplitude * (-self.uniform().ln()).sqrt();
        let (sin, cos) = (TAU * self.uniform()).sin_cos();
        Iq::new((size * cos) as f32, (size * sin) as f32)
    }
}

/// Samples from a function of time giving (amplitude, phase in turns).
pub fn signal(rate: u32, seconds: f64, f: impl Fn(f64) -> (f64, f64)) -> Vec<Iq> {
    (0..(seconds * f64::from(rate)) as u64)
        .map(|n| {
            let (size, turns) = f(n as f64 / f64::from(rate));
            let (sin, cos) = (TAU * turns.fract()).sin_cos();
            Iq::new((size * cos) as f32, (size * sin) as f32)
        })
        .collect()
}

pub fn tone(rate: u32, seconds: f64, freq_hz: f64, amplitude: f64) -> Vec<Iq> {
    signal(rate, seconds, |t| (amplitude, (freq_hz - CENTER) * t))
}

pub fn add(to: &mut [Iq], other: &[Iq]) {
    to.iter_mut().zip(other).for_each(|(a, b)| *a += b);
}

pub fn blocks(rate: u32, iq: &[Iq]) -> Vec<Arc<Block>> {
    let mut out = Vec::new();
    Channelizer::new(epoch(rate)).expect("a good rate").push(0, iq, &mut out);
    out
}

pub fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

pub fn to_db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// Best fit of a sine at `hz`: amplitude, phase in radians, and rms of the rest.
pub fn fit(x: &[f32], rate: f64, hz: f64) -> (f64, f64, f64) {
    let (mut c, mut s) = (0.0, 0.0);
    // Whole cycles only, or the fit would be off.
    let cycles = (x.len() as f64 * hz / rate).floor();
    let x = &x[..(cycles * rate / hz).round() as usize];
    for (n, v) in x.iter().enumerate() {
        let a = TAU * hz * n as f64 / rate;
        c += f64::from(*v) * a.cos();
        s += f64::from(*v) * a.sin();
    }
    let (c, s) = (2.0 * c / x.len() as f64, 2.0 * s / x.len() as f64);
    let rest: f64 = x
        .iter()
        .enumerate()
        .map(|(n, v)| {
            let a = TAU * hz * n as f64 / rate;
            (f64::from(*v) - c * a.cos() - s * a.sin()).powi(2)
        })
        .sum();
    (c.hypot(s), (-s).atan2(c), (rest / x.len() as f64).sqrt())
}

/// A stretch of a recording as (epoch, samples), or `None` when tests run without them.
pub fn recording(name: &str, from_s: f64, seconds: f64) -> Option<(Epoch, Vec<Iq>)> {
    let Some(dir) = std::env::var_os("CQ_RECORDINGS") else {
        eprintln!("skipped: CQ_RECORDINGS is not set");
        return None;
    };
    let (center_hz, rate) = match name {
        "80m-3750kHz-500k.cs16" => (3_750_000.0, 500_000),
        "40m-7150kHz-500k.cs16" => (7_150_000.0, 500_000),
        "weather-162400kHz-250k.cs16" => (162_400_000.0, 250_000),
        "hd-102500kHz-2000k.cs16" => (102_500_000.0, 2_000_000),
        "fm-92400kHz-2000k.cs16" => (92_400_000.0, 2_000_000),
        "repeater-146920kHz-250k.cs16" => (146_920_000.0, 250_000),
        "aircraft-11080kHz-6M.cs16" => (11_080_000.0, 6_000_000),
        "acars-131500kHz-2M.cs16" => (131_500_000.0, 2_000_000),
        "vdl2-136800kHz-1000k.cs16" => (136_800_000.0, 1_000_000),
        "aprs-144390kHz-250k.cs16" => (144_390_000.0, 250_000),
        other => panic!("unknown recording {other}"),
    };
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(PathBuf::from(dir).join(name)).expect("recording opens");
    file.seek(SeekFrom::Start((from_s * f64::from(rate)) as u64 * 4)).expect("recording is long enough");
    let mut bytes = Vec::new();
    file.take((seconds * f64::from(rate)) as u64 * 4).read_to_end(&mut bytes).expect("recording reads");
    let part = |b: [u8; 2]| f32::from(i16::from_le_bytes(b)) / 32768.0;
    let samples = bytes.as_chunks::<4>().0.iter().map(|b| Iq::new(part([b[0], b[1]]), part([b[2], b[3]]))).collect();
    Some((Epoch { id: 1, center_hz, rate, started_ms: 0 }, samples))
}
