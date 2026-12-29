//! Made-up sound for tests: voices, noise, static and whistles, the same for the same seed.

use crate::{fft::Transform, lineup::RATE};
use cq_proto::Iq;
use std::f32::consts::TAU;

pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5851_f42d_4c95_7f2d)
    }

    /// 0 to 1, by xorshift.
    pub fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.roll()
    }

    fn normal(&mut self) -> f32 {
        (-2.0 * (1.0 - self.roll()).ln()).sqrt() * (TAU * self.roll()).cos()
    }
}

/// Somebody talking, before a radio gave it a phase: both parts of every wave.
pub struct Take(pub Vec<Iq>);

impl Take {
    /// Syllables with gaps, words with pauses. Loudness (RMS) 1 over all of it.
    pub fn new(seed: u64, len: usize) -> Self {
        let mut dice = Dice::new(seed);
        let mut wave = vec![Iq::default(); len];
        let base = dice.between(95.0, 200.0);
        let mut at = 0;
        while at < len {
            for _ in 0..3 + (dice.roll() * 6.0) as usize {
                at += syllable(&mut dice, base, &mut wave[at.min(len)..]);
                at += (dice.between(0.02, 0.09) * RATE as f32) as usize;
            }
            at += (dice.between(0.25, 0.9) * RATE as f32) as usize;
        }
        // Only what passes the filter of a side band.
        let mut wave = filtered(wave, |hz| (300.0..2700.0).contains(&hz));
        let loud = (wave.iter().map(|z| z.re * z.re).sum::<f32>() / len as f32).sqrt();
        wave.iter_mut().for_each(|z| *z /= loud);
        Self(wave)
    }

    pub fn plain(&self) -> Vec<f32> {
        self.0.iter().map(|z| z.re).collect()
    }

    /// As another radio has it: `late` samples later, `hz` higher, and turned by `phase`.
    pub fn heard(&self, late: usize, hz: f32, phase: f32) -> Vec<f32> {
        (0..self.0.len()).map(|i| (self.0[i.saturating_sub(late)] * turn(i, hz, phase)).re).collect()
    }

    /// Over two paths, the second `late` samples longer, with their strengths moving.
    pub fn faded(&self, seed: u64, late: usize, hz: f32) -> Vec<f32> {
        let mut dice = Dice::new(seed);
        let waves: Vec<_> = (0..6).map(|_| (dice.between(-hz, hz), dice.between(0.0, TAU))).collect();
        let path = |i: usize, waves: &[(f32, f32)]| waves.iter().map(|(hz, p)| turn(i, *hz, *p)).sum::<Iq>() * 0.4;
        (0..self.0.len())
            .map(|i| (self.0[i] * path(i, &waves[..3]) + self.0[i.saturating_sub(late)] * path(i, &waves[3..])).re)
            .collect()
    }
}

fn turn(i: usize, hz: f32, phase: f32) -> Iq {
    let turns = (f64::from(hz) * i as f64 / f64::from(RATE)).fract() as f32;
    Iq::from_polar(1.0, TAU * turns + phase)
}

/// Adds one to the beginning of `wave` and says how long it is.
fn syllable(dice: &mut Dice, base: f32, wave: &mut [Iq]) -> usize {
    let len = (dice.between(0.09, 0.28) * RATE as f32) as usize;
    let loud = dice.between(0.4, 1.0);
    let hiss = dice.roll() < 0.2;
    let formants = [dice.between(300.0, 800.0), dice.between(900.0, 2200.0), dice.between(2300.0, 2900.0)];
    let formants = if hiss { [2300.0, 2500.0, 2800.0] } else { formants };
    let (from, to) = (base * dice.between(0.85, 1.25), base * dice.between(0.85, 1.25));
    let waves = if hiss { 50 } else { (2900.0 / base) as usize };
    for h in 1..=waves {
        let scatter = if hiss { dice.between(1500.0, 2900.0) } else { 0.0 };
        let mut phase = dice.between(0.0, TAU);
        for (i, z) in wave.iter_mut().take(len).enumerate() {
            let part = i as f32 / len as f32;
            let hz = if hiss { scatter } else { h as f32 * (from + (to - from) * part) };
            phase = (phase + TAU * hz / RATE as f32) % TAU;
            let shape: f32 =
                formants.iter().zip([1.0, 0.5, 0.25]).map(|(f, a)| a / (1.0 + ((hz - f) / 90.0).powi(2))).sum();
            let swell = (part * 8.0).min((1.0 - part) * 5.0).min(1.0);
            let much = if hiss { 0.15 * loud } else { loud };
            *z += Iq::from_polar(much * swell * shape, phase);
        }
    }
    len
}

/// Leaves only what is asked for, and nothing below zero hertz.
fn filtered(mut wave: Vec<Iq>, keep: impl Fn(f32) -> bool) -> Vec<Iq> {
    let len = wave.len();
    Transform::forward(len).run(&mut wave);
    for (k, z) in wave.iter_mut().enumerate() {
        let passes = k <= len / 2 && keep(k as f32 * RATE as f32 / len as f32);
        *z = if passes { *z / len as f32 } else { Iq::default() };
    }
    Transform::inverse(len).run(&mut wave);
    wave
}

fn through_the_filter(sound: Vec<f32>) -> Vec<f32> {
    let wave = sound.into_iter().map(|x| Iq::new(2.0 * x, 0.0)).collect();
    filtered(wave, |hz| (300.0..2700.0).contains(&hz)).iter().map(|z| z.re).collect()
}

/// Noise in the passband of a side band. Loudness (RMS) 1.
pub fn noise(seed: u64, len: usize) -> Vec<f32> {
    let mut dice = Dice::new(seed ^ 0xabcd_ef00);
    let sound = through_the_filter((0..len).map(|_| dice.normal()).collect());
    let loud = power(&sound).sqrt();
    scaled(&sound, 1.0 / loud)
}

/// Two or three crashes of static a second, `loud` at their peak, dying away fast.
pub fn crashes(seed: u64, len: usize, loud: f32) -> Vec<f32> {
    let mut dice = Dice::new(seed ^ 0x1234_5678);
    let mut sound = vec![0.0; len];
    let mut at = 0;
    while at < len {
        let (peak, lasts) = (loud * dice.between(0.3, 1.0), dice.between(0.003, 0.03) * RATE as f32);
        for (i, x) in sound[at..].iter_mut().take((6.0 * lasts) as usize).enumerate() {
            *x += peak * (-(i as f32) / lasts).exp() * dice.normal();
        }
        at += (dice.between(0.1, 0.8) * RATE as f32) as usize;
    }
    through_the_filter(sound)
}

pub fn whistle(len: usize, hz: f32, loud: f32) -> Vec<f32> {
    (0..len).map(|i| loud * std::f32::consts::SQRT_2 * turn(i, hz, 0.0).re).collect()
}

pub fn sum(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}

pub fn scaled(sound: &[f32], by: f32) -> Vec<f32> {
    sound.iter().map(|x| x * by).collect()
}

pub fn power(sound: &[f32]) -> f32 {
    sound.iter().map(|x| x * x).sum::<f32>() / sound.len().max(1) as f32
}
