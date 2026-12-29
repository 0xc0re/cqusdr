//! Sound made ready for a search: only the part of the spectrum that voices use, with
//! few samples a second, and levelled so that no pitch and no moment outweighs the rest.

use super::RATE;
use crate::fft::Transform;
use cq_proto::Iq;
use std::f32::consts::{FRAC_PI_2, TAU};

/// Complex samples per second.
pub const NARROW: usize = 3000;
/// Samples of sound to one of those.
pub const THIN: usize = RATE as usize / NARROW;
const LOW_HZ: usize = 300;
const HIGH_HZ: usize = 2700;
/// This pitch is 0 Hz afterwards.
const MIDDLE_HZ: usize = 1500;
/// The spectrum is levelled in steps of this.
const LEVEL_HZ: usize = 25;
/// No line of the spectrum counts for more than so many ordinary ones: whistles.
const TALLEST: f32 = 3.0;
/// Samples of sound: 0.1 s.
const SOFT: f32 = RATE as f32 / 10.0;
/// Where a filter let nothing through, there is nothing to level.
const LEAST: f32 = 0.03;

/// The band, with everything lower by `down_hz`.
pub fn of(sound: &[f32], down_hz: f64) -> Vec<Iq> {
    let len = sound.len().next_multiple_of(RATE as usize);
    // A soft beginning and end, or a loud whistle would show at every pitch.
    let edge = |n: usize| (n.min(sound.len() - n) as f32 / SOFT).min(1.0);
    let mut wide: Vec<Iq> =
        (sound.iter().enumerate()).map(|(n, x)| Iq::new(x * (FRAC_PI_2 * edge(n)).sin().powi(2), 0.0)).collect();
    wide.resize(len, Iq::default());
    Transform::forward(len).run(&mut wide);

    let per_hz = len / RATE as usize;
    let voices = &wide[LOW_HZ * per_hz..HIGH_HZ * per_hz];
    let mut sizes = Vec::new();
    let least = LEAST * middle(voices.iter().map(|x| x.norm()), &mut sizes) + f32::MIN_POSITIVE;
    let mut thin = vec![Iq::default(); len / THIN];
    let first = thin.len() - (MIDDLE_HZ - LOW_HZ) * per_hz;
    let step = LEVEL_HZ * per_hz;
    for (n, part) in voices.chunks(step).enumerate() {
        let level = middle(part.iter().map(|x| x.norm()), &mut sizes).max(least);
        for (k, x) in part.iter().enumerate() {
            let at = (first + n * step + k) % thin.len();
            thin[at] = x * (TALLEST / x.norm().max(level * TALLEST));
        }
    }
    Transform::inverse(thin.len()).run(&mut thin);
    thin.truncate(sound.len() / THIN);
    let scale = 1.0 / (len as f32).sqrt();
    let turn = -down_hz / NARROW as f64;
    for (n, x) in thin.iter_mut().enumerate() {
        *x *= Iq::from_polar(scale, (turn * n as f64).fract() as f32 * TAU);
    }
    thin
}

/// Makes every 50 ms count for about as much, except where it is very quiet. Undoes
/// level controls and keeps a crash of static from deciding anything.
pub fn even(band: &mut [Iq]) {
    let quiet = 0.1 * power(band) + f32::MIN_POSITIVE;
    for part in band.chunks_mut(NARROW / 20) {
        let gain = (power(part) + quiet).sqrt().recip();
        part.iter_mut().for_each(|x| *x *= gain);
    }
}

pub fn power(x: &[Iq]) -> f32 {
    x.iter().map(|x| x.norm_sqr()).sum::<f32>() / x.len().max(1) as f32
}

/// The median. `room` is only for working in.
pub fn middle(values: impl Iterator<Item = f32>, room: &mut Vec<f32>) -> f32 {
    room.clear();
    room.extend(values);
    let at = room.len() / 2;
    if room.is_empty() { 0.0 } else { *room.select_nth_unstable_by(at, f32::total_cmp).1 }
}
