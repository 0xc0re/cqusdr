//! Made-up voices and the ways they take to another place, for tests. Repeatable.

use super::RATE;
use crate::{adpcm, fft::Transform};
use cq_proto::{At, Iq};
use std::f64::consts::{PI, TAU};

const FS: f64 = RATE as f64;

pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        let mut dice = Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        (0..8).for_each(|_| _ = dice.uniform());
        dice
    }

    pub fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    pub fn within(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.uniform()
    }

    pub fn normal(&mut self) -> f64 {
        (-2.0 * self.uniform().ln()).sqrt() * (TAU * self.uniform()).cos()
    }
}

/// Somebody talking: syllables with a pitch that moves and formants that glide, hisses,
/// and a short pause after some words. As loud as RMS 0.1.
pub fn voice(seconds: f64, seed: u64) -> Vec<f32> {
    let mut dice = Dice::new(seed);
    let count = (seconds * FS) as usize;
    let mut out = Vec::with_capacity(count + RATE as usize);
    let base = dice.within(90.0, 220.0);
    let (mut turn, mut pitch) = (0.0, base);
    let mut formants = [500.0, 1500.0, 2500.0];
    let mut memory = [[0.0f64; 2]; 3];
    let mut phrase = dice.within(1.2, 3.0) * FS;
    while out.len() < count {
        let length = (dice.within(0.10, 0.30) * FS) as usize;
        let hiss = if dice.uniform() < 0.4 { (dice.within(0.04, 0.09) * FS) as usize } else { 0 };
        let goal = [dice.within(280.0, 800.0), dice.within(900.0, 2200.0), dice.within(2300.0, 2900.0)];
        let (goal_pitch, loud) = (base * dice.within(0.8, 1.25), dice.within(0.4, 1.0));
        let mut last = 0.0;
        for _ in 0..hiss {
            let x = dice.normal();
            out.push((0.12 * loud * (x - last)) as f32);
            last = x;
        }
        let (from_pitch, from) = (pitch, formants);
        for n in 0..length {
            let part = n as f64 / length as f64;
            pitch = from_pitch + (goal_pitch - from_pitch) * part;
            turn += pitch / FS;
            let mut push = 0.02 * dice.normal();
            if turn >= 1.0 {
                turn -= 1.0;
                push += 1.0;
            }
            let glide = (part * 2.5).min(1.0);
            let mut sum = 0.0;
            for (k, y) in memory.iter_mut().enumerate() {
                formants[k] = from[k] + (goal[k] - from[k]) * glide;
                let r = (-PI * [70.0, 100.0, 150.0][k] / FS).exp();
                let new = push + 2.0 * r * (TAU * formants[k] / FS).cos() * y[0] - r * r * y[1];
                *y = [new, y[0]];
                sum += new * (TAU * formants[k] / FS).sin() * [1.0, 0.6, 0.35][k];
            }
            out.push((loud * (PI * part).sin().sqrt() * sum) as f32);
        }
        phrase -= (length + hiss) as f64;
        let rest = if phrase < 0.0 {
            phrase = dice.within(1.2, 3.0) * FS;
            dice.within(0.25, 0.7)
        } else if dice.uniform() < 0.3 {
            dice.within(0.03, 0.12)
        } else {
            0.0
        };
        out.resize(out.len() + (rest * FS) as usize, 0.0);
    }
    out.truncate(count);
    let gain = 0.1 / rms(&out);
    out.iter_mut().for_each(|x| *x *= gain);
    out
}

pub fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|x| x * x).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// What a side band filter lets through, as both parts of a complex signal.
fn filtered(x: &[f32]) -> Vec<Iq> {
    let len = x.len().next_multiple_of(RATE as usize);
    let mut data: Vec<Iq> = x.iter().map(|x| Iq::new(*x, 0.0)).collect();
    data.resize(len, Iq::default());
    Transform::forward(len).run(&mut data);
    for (n, bin) in data.iter_mut().enumerate() {
        let hz = n as f64 * FS / len as f64;
        *bin *= if (200.0..2900.0).contains(&hz) { 2.0 / len as f32 } else { 0.0 };
    }
    Transform::inverse(len).run(&mut data);
    data.truncate(x.len());
    data
}

/// Noise as such a filter leaves it, with this RMS.
pub fn noise(count: usize, loud: f32, seed: u64) -> Vec<f32> {
    let mut dice = Dice::new(seed);
    let white: Vec<f32> = (0..count).map(|_| dice.normal() as f32).collect();
    let out: Vec<f32> = filtered(&white).iter().map(|x| x.re).collect();
    let gain = loud / rms(&out);
    out.iter().map(|x| x * gain).collect()
}

/// Runs each seed on one of several threads.
pub fn each<T: Send>(runs: u64, one: impl Fn(u64) -> T + Sync) -> Vec<T> {
    let one = &one;
    std::thread::scope(|scope| {
        let hands: Vec<_> =
            (0..6).map(|hand| scope.spawn(move || (hand..runs).step_by(6).map(one).collect::<Vec<_>>())).collect();
        hands.into_iter().flat_map(|hand| hand.join().expect("a run")).collect()
    })
}

pub fn add(to: &mut [f32], other: &[f32]) {
    to.iter_mut().zip(other).for_each(|(a, b)| *a += b);
}

/// How the sound gets to the other place.
#[derive(Clone, Copy, Default)]
pub struct Way {
    /// In samples.
    pub delay: f64,
    pub tuning_hz: f64,
    pub drift: f64,
    /// Two paths up to 2 ms apart that each change this fast. 0 for one steady path.
    pub fading_hz: f64,
    pub seed: u64,
}

impl Way {
    pub fn theirs_at(&self, ours: f64) -> f64 {
        self.delay + ours * (1.0 + self.drift)
    }

    /// `count` samples as heard there. Before and after the sound there is silence.
    pub fn take(&self, sound: &[f32], count: usize) -> Vec<f32> {
        let mut dice = Dice::new(self.seed ^ 0xFAD);
        let whole = filtered(sound);
        let start = dice.uniform();
        let spread = dice.within(0.0005, 0.002) * FS;
        let mut path = || {
            let waves: Vec<[f64; 2]> =
                (0..12).map(|_| [dice.normal() * self.fading_hz / 2.0, dice.uniform()]).collect();
            move |t: f64| {
                let sum: num_complex::Complex<f64> =
                    waves.iter().map(|[hz, at]| num_complex::Complex::cis(TAU * (hz * t + at))).sum();
                sum / 12f64.sqrt()
            }
        };
        let paths = [path(), path()];
        let mut gains = [num_complex::Complex::new(1.0, 0.0); 2];
        (0..count)
            .map(|n| {
                let at = (n as f64 - self.delay) / (1.0 + self.drift);
                let t = n as f64 / FS;
                let mut x = between(&whole, at);
                if self.fading_hz > 0.0 {
                    if n % 24 == 0 {
                        gains = [paths[0](t), paths[1](t)];
                    }
                    // The middle of the two is what counts as the delay.
                    x = (between(&whole, at + spread / 2.0) * gains[0] + between(&whole, at - spread / 2.0) * gains[1])
                        / 2f64.sqrt();
                }
                (x * num_complex::Complex::cis(TAU * (self.tuning_hz * t + start))).re as f32
            })
            .collect()
    }
}

fn between(x: &[Iq], at: f64) -> num_complex::Complex<f64> {
    let first = at.floor() as i64 - 7;
    (first..first + 16)
        .filter_map(|n| {
            let far = at - n as f64;
            let sinc = if far.abs() < 1e-9 { 1.0 } else { (PI * far).sin() / (PI * far) };
            let weight = sinc * (PI * far / 16.0).cos().powi(2);
            let x = x.get(usize::try_from(n).ok()?)?;
            Some(num_complex::Complex::new(f64::from(x.re), f64::from(x.im)) * weight)
        })
        .sum()
}

/// A level control that is quick to turn down and slow to turn up, then four bits a sample.
pub fn levelled_and_packed(sound: &[f32]) -> Vec<f32> {
    let mut level = 0.01f32;
    let even: Vec<f32> = sound
        .iter()
        .map(|x| {
            let speed = if x.abs() > level { 0.02 } else { 0.0003 };
            level += speed * (x.abs() - level);
            (0.25 * x / level.max(1e-4)).clamp(-1.0, 1.0)
        })
        .collect();
    let mut encoder = adpcm::Encoder::new(1);
    even.chunks(2002)
        .flat_map(|part| {
            let mut frame = Vec::new();
            encoder.frame(At { epoch: 1, sample: 0 }, part, &mut frame);
            adpcm::decode(&frame).expect("our own frame").1
        })
        .map(|x| f32::from(x) / 32768.0)
        .collect()
}
