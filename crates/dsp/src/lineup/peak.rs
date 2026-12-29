//! The search itself: how alike two bands are at every delay and every tuning.
//!
//! Fading and a side band's own tuning turn the phase all the time. So likeness is
//! measured in short pieces, whose powers are added up.

use super::band::{NARROW, power};
use crate::fft::Transform;
use cq_proto::Iq;
use std::f32::consts::TAU;

/// For so long the phase has to hold: half a second.
const PIECE: usize = NARROW / 2;
/// The peak is compared with whatever is further away than this: 50 ms.
const APART: usize = NARROW / 20;
/// Delays around the peak that may belong to it as other paths, and are averaged: 4 ms.
const PATHS: usize = 12;
/// The tuning is known to 1 Hz at first and is looked for in steps this small.
const STEP_HZ: f32 = 0.1;
/// Samples that are added up before that: 60 a second are left.
const FEW: usize = 50;
/// Likeness of the last speech, on a scale where different sound reaches 5 at most and
/// the same sound, as strong as the noise and fading, has at least 24.
const SAME: f32 = 9.0;

pub struct Peak {
    /// In samples of the band, and what it is away from the tuning looked around.
    lag: usize,
    tuning_hz: f32,
    pub power: f32,
    /// The highest elsewhere, and the average of everything.
    pub next: f32,
    pub average: f32,
}

pub struct Fine {
    pub lag: f64,
    pub tuning_hz: f64,
}

/// `theirs` is longer than `ours` by the span of delays, and `reach` is in hertz.
pub fn find(ours: &[Iq], theirs: &[Iq], reach: usize) -> Peak {
    let span = theirs.len() - ours.len();
    // Whole hertz are whole bins then.
    let len = (span + PIECE).next_multiple_of(NARROW);
    let per_hz = len / NARROW;
    let mut forward = Transform::forward(len);
    let mut back = Transform::inverse(len);
    let mut spectrum = |x: &[Iq]| {
        let mut data = x.to_vec();
        data.resize(len, Iq::default());
        forward.run(&mut data);
        data
    };
    let pieces: Vec<_> = (ours.as_chunks::<PIECE>().0.iter().zip(theirs.windows(PIECE + span).step_by(PIECE)))
        .map(|(a, b)| (spectrum(a), spectrum(b)))
        .collect();
    let mut highest = vec![(0f32, 0f32); span + 1];
    let mut sums = vec![0f32; span + 1];
    let mut data = vec![Iq::default(); len];
    let mut average = 0.0;
    for tuning in 0..=2 * reach {
        let shift = (len + tuning * per_hz - reach * per_hz) % len;
        sums.fill(0.0);
        for (a, b) in &pieces {
            let (before, from) = b.split_at(shift);
            for ((to, a), b) in data.iter_mut().zip(a).zip(from.iter().chain(before)) {
                *to = a.conj() * b;
            }
            back.run(&mut data);
            sums.iter_mut().zip(&data).for_each(|(sum, x)| *sum += x.norm_sqr());
        }
        average += sums.iter().sum::<f32>() / (sums.len() * (2 * reach + 1)) as f32;
        for (high, sum) in highest.iter_mut().zip(&sums) {
            if *sum > high.0 {
                *high = (*sum, tuning as f32 - reach as f32);
            }
        }
    }
    let top = highest.iter().enumerate().max_by(|a, b| a.1.0.total_cmp(&b.1.0));
    let (lag, (power, tuning_hz)) = top.map_or((0, (0.0, 0.0)), |(lag, high)| (lag, *high));
    let far = highest.iter().enumerate().filter(|(n, _)| n.abs_diff(lag) > APART);
    Peak { lag, tuning_hz, power, next: far.map(|(_, high)| high.0).fold(0.0, f32::max), average }
}

/// The same more exactly.
pub fn refine(ours: &[Iq], theirs: &[Iq], peak: &Peak, tune: bool) -> Fine {
    let alike = |lag: usize, hz: f32, piece: usize| -> f32 {
        let thin: Vec<Iq> = (ours.as_chunks::<FEW>().0.iter().zip(theirs[lag..].as_chunks::<FEW>().0).enumerate())
            .map(|(n, (a, b))| product(a, b, hz) * turn(hz, n * FEW))
            .collect();
        thin.chunks_exact(piece / FEW).map(|part| part.iter().sum::<Iq>().norm_sqr()).sum()
    };
    let mut tuning_hz = peak.tuning_hz;
    if tune {
        let steps = (-15..=15).map(|n| peak.tuning_hz + n as f32 * STEP_HZ);
        let best = steps.map(|hz| (alike(peak.lag, hz, 2 * PIECE), hz)).max_by(|a, b| a.0.total_cmp(&b.0));
        tuning_hz = best.map_or(tuning_hz, |(_, hz)| hz);
    }
    let last = theirs.len() - ours.len();
    let lags = peak.lag.saturating_sub(PATHS)..=(peak.lag + PATHS).min(last);
    let powers: Vec<_> = lags.map(|lag| (lag, alike(lag, tuning_hz, PIECE))).collect();
    let half = powers.iter().map(|p| p.1).fold(0.0, f32::max) / 2.0;
    let (mut sum, mut weight) = (0.0, 0.0);
    for (lag, power) in powers {
        let over = f64::from((power - half).max(0.0));
        sum += over * lag as f64;
        weight += over;
    }
    Fine { lag: if weight > 0.0 { sum / weight } else { peak.lag as f64 }, tuning_hz: tuning_hz.into() }
}

/// Whether the sound is still the same from sample `from` of the band to its end. The
/// speech there is known to be enough to tell.
pub fn holds(ours: &[Iq], theirs: &[Iq], fine: &Fine, from: usize) -> bool {
    const SHORT: usize = PIECE / 4;
    const NEAR: usize = PATHS / 2;
    let hz = fine.tuning_hz as f32;
    let middle = fine.lag.round() as usize;
    let ours = &ours[from..];
    let last = theirs.len() - from - ours.len();
    (middle.saturating_sub(NEAR)..=(middle + NEAR).min(last)).any(|lag| {
        let theirs = &theirs[from + lag..][..ours.len()];
        let sum: f32 = ours.chunks(SHORT).zip(theirs.chunks(SHORT)).map(|(a, b)| product(a, b, hz).norm_sqr()).sum();
        sum > SAME * power(ours) * power(theirs) * ours.len() as f32
    })
}

/// How alike two short stretches are, with `b` higher by `hz`.
fn product(a: &[Iq], b: &[Iq], hz: f32) -> Iq {
    let step = turn(hz, 1);
    let mut angle = Iq::new(1.0, 0.0);
    let mut sum = Iq::default();
    for (a, b) in a.iter().zip(b) {
        sum += a.conj() * b * angle;
        angle *= step;
    }
    sum
}

fn turn(hz: f32, samples: usize) -> Iq {
    Iq::cis(-TAU * (hz * samples as f32 / NARROW as f32).fract())
}
