//! Made-up signals, noise and fading for the tests.

pub mod recording;

use cq_proto::{At, Decoded, Decoder, Iq, Payload, Samples};
use std::f32::consts::PI;

pub const RATE: u32 = 12_000;
/// Raw samples per test sample, to check that positions are converted.
pub const RAW_RATIO: u64 = 40;
pub const TEXT: &str = "the quick brown fox jumps over the lazy dog 1234567890 ";

/// A small random generator (SplitMix64), so runs repeat exactly.
pub struct Rng(pub u64);

impl Rng {
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Complex noise with average power 1.
    pub fn noise(&mut self) -> Iq {
        let r = (-(1.0 - self.unit()).ln()).sqrt();
        Iq::from_polar(r, 2.0 * PI * self.unit())
    }
}

/// Add noise so the signal (power 1 when on) has this SNR in 2500 Hz.
pub fn add_noise(signal: &mut [Iq], snr_db: f32, rng: &mut Rng) {
    let level = (10f32.powf(-snr_db / 10.0) * RATE as f32 / 2500.0).sqrt();
    signal.iter_mut().for_each(|z| *z += rng.noise() * level);
}

pub fn noise(seconds: f32, rng: &mut Rng) -> Vec<Iq> {
    (0..(seconds * RATE as f32) as usize).map(|_| rng.noise() * 0.1).collect()
}

pub fn shift(signal: &mut [Iq], hz: f32) {
    let turn = f64::from(hz) / f64::from(RATE);
    for (n, z) in signal.iter_mut().enumerate() {
        *z *= Iq::from_polar(1.0, (2.0 * std::f64::consts::PI * (turn * n as f64).fract()) as f32);
    }
}

/// One Rayleigh fading path with the given Doppler spread and average power 1.
fn path(len: usize, spread_hz: f32, rng: &mut Rng) -> impl Fn(usize) -> Iq + use<> {
    let waves: Vec<(f32, Iq)> =
        (0..16).map(|_| (rng.noise().re * spread_hz * 0.7, Iq::from_polar(0.25, 2.0 * PI * rng.unit()))).collect();
    let _ = len;
    move |n| waves.iter().map(|(f, a)| a * Iq::from_polar(1.0, 2.0 * PI * f * n as f32 / RATE as f32)).sum()
}

/// Two equal paths a little apart in time, as on shortwave (Watterson model).
pub fn fade(signal: &mut [Iq], spread_hz: f32, delay_ms: f32, rng: &mut Rng) {
    let (a, b) = (path(signal.len(), spread_hz, rng), path(signal.len(), spread_hz, rng));
    let delay = (delay_ms * RATE as f32 / 1000.0) as usize;
    for n in (0..signal.len()).rev() {
        let late = if n >= delay { signal[n - delay] } else { Iq::default() };
        signal[n] = (signal[n] * a(n) + late * b(n)) * 0.5f32.sqrt();
    }
}

/// Feed in blocks of 50 ms, as the host would.
pub fn run(decoder: &mut dyn Decoder, signal: &[Iq]) -> Vec<Decoded> {
    let mut out = Vec::new();
    let mut n = 0;
    for block in signal.chunks(600) {
        decoder.push(Samples::Iq(block), At { epoch: 1, sample: n * RAW_RATIO }, &mut out);
        n += block.len() as u64;
    }
    out
}

pub fn text(items: &[Decoded]) -> String {
    items.iter().map(|d| if let Payload::Stream { text } = &d.payload { text.as_str() } else { "" }).collect()
}

/// Share of characters wrong, missing or extra.
pub fn error_rate(sent: &str, got: &str) -> f32 {
    let (sent, got): (Vec<char>, Vec<char>) = (sent.trim().chars().collect(), got.trim().chars().collect());
    let mut row: Vec<usize> = (0..=got.len()).collect();
    for (i, s) in sent.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, g) in got.iter().enumerate() {
            let best = (diagonal + usize::from(s != g)).min(row[j] + 1).min(row[j + 1] + 1);
            diagonal = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[got.len()] as f32 / sent.len() as f32
}

/// Sound at 12 kHz in a WAV file as raw signal, with `center_hz` in its middle and silence after it.
pub fn wav(path: &std::path::Path, center_hz: f32) -> Vec<Iq> {
    let bytes = std::fs::read(path).expect("sample is there");
    let start = bytes.windows(4).position(|w| w == b"data").expect("a WAV file") + 8;
    let mut signal: Vec<Iq> = bytes[start..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| Iq::new(f32::from(i16::from_le_bytes(*b)) / 32768.0, 0.0))
        .collect();
    signal.extend(vec![Iq::default(); 10 * RATE as usize]);
    shift(&mut signal, -center_hz);
    signal
}

/// The folder of signals that others made, unless `CQ_SAMPLES` is not set.
pub fn samples(folder: &str) -> Option<std::path::PathBuf> {
    let found = std::env::var_os("CQ_SAMPLES").map(|f| std::path::PathBuf::from(f).join("text").join(folder));
    if found.is_none() {
        println!("skipped: CQ_SAMPLES is not set");
    }
    found
}
