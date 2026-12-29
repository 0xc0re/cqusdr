//! How the spectrum of one place is turned against that of another, bin by bin.
//!
//! On a side band the same voice has any phase at each place, and a small difference in
//! tuning keeps turning it. A small difference in time turns high pitches more than low
//! ones. All three are followed here, by what the two have in common around a moment.

use super::lanes::{HELD, Lanes};
use crate::{
    clearness::{BINS, Clearness},
    lineup::RATE,
};
use cq_proto::Iq;
use std::f32::consts::{PI, TAU};

/// Frames looked at before and after the one in question.
pub const REACH: usize = 14;
/// Bins to either side that share a phase, but for the difference in time.
const NEAR: usize = 3;
/// What unrelated sound seems to have in common by chance stays below this.
const CHANCE: f32 = 0.25;
/// The two are not the same moment if they are further apart than this, in samples. It
/// is past what [`crate::follow::Fit::Close`] promises.
const APART: f32 = 0.0055 * RATE as f32;

/// Bins of 300 to 2700 Hz.
const VOICE: std::ops::Range<usize> = 12..108;

pub struct Phases {
    /// How much further each bin is turned than in the reference.
    pub turned: Vec<Iq>,
    /// How surely both have the same in each bin, 0 to 1.
    pub trust: Vec<f32>,
    /// How far everything turns from one frame to the next.
    spin: Iq,
    /// How much further each bin is turned than the one below.
    slope: Iq,
    /// Common power, and that of the two by themselves.
    common: Vec<Iq>,
    powers: [Vec<f32>; 2],
}

fn unit(z: Iq) -> Iq {
    let size = z.norm();
    if size > 1e-20 { z / size } else { Iq::new(1.0, 0.0) }
}

/// Sum over the bins next to `k`.
fn around(bins: &[f32], k: usize) -> f32 {
    bins[k.saturating_sub(NEAR)..(k + NEAR + 1).min(BINS)].iter().sum()
}

impl Phases {
    pub fn new() -> Self {
        Self {
            turned: vec![Iq::new(1.0, 0.0); BINS],
            trust: vec![0.0; BINS],
            spin: Iq::default(),
            slope: Iq::default(),
            common: vec![Iq::default(); BINS],
            powers: [vec![0.0; BINS], vec![0.0; BINS]],
        }
    }

    /// Know nothing, as when the reference is another or one of the two jumped.
    pub fn clear(&mut self) {
        self.turned.fill(Iq::new(1.0, 0.0));
        self.trust.fill(0.0);
        (self.spin, self.slope) = (Iq::default(), Iq::default());
    }

    /// Whether the two are the same moment, as far as can be told.
    pub fn together(&self) -> bool {
        self.slope.arg().abs() < TAU / (2 * BINS) as f32 * APART
    }

    /// Look at the `frames` around `frame` of a place and of the reference, of which only
    /// those count that `good` says.
    pub fn follow(
        &mut self,
        lanes: &Lanes,
        [reference, place]: [usize; 2],
        frame: usize,
        good: impl Fn(usize) -> bool,
        [noise, other_noise]: [&Clearness; 2],
    ) {
        const { assert!(2 * REACH + 2 <= HELD) }
        let last = frame + REACH;
        if last > 0 && good(last) && good(last - 1) {
            self.watch_spin(lanes, reference, place, last);
        }
        let spin = self.spin.arg();
        self.common.fill(Iq::default());
        self.powers.iter_mut().for_each(|p| p.fill(0.0));
        let mut frames = 0.0;
        for at in (frame.saturating_sub(REACH)..=last).filter(|&at| good(at)) {
            let from = at as f32 - frame as f32;
            let weight = 0.5 + 0.5 * (PI * from / (REACH + 1) as f32).cos();
            let back = Iq::from_polar(weight, -spin * from);
            frames += weight;
            let [ours, theirs] = &mut self.powers;
            let sums = self.common.iter_mut().zip(ours).zip(theirs);
            let spectra = lanes.frame(reference, at).iter().zip(lanes.frame(place, at));
            for (((common, p), q), (a, b)) in sums.zip(spectra) {
                *common += b * a.conj() * back;
                *p += weight * a.norm_sqr();
                *q += weight * b.norm_sqr();
            }
        }
        let pairs = self.common[VOICE].iter().zip(&self.common[VOICE.start - 1..]);
        let slope: Iq = pairs.map(|(z, below)| z * below.conj()).sum();
        let all = self.common[VOICE].iter().map(|z| z.norm_sqr()).sum::<f32>().max(1e-30);
        self.slope += (slope / all - self.slope) * 0.1;
        let step = unit(self.slope);
        for k in 0..BINS {
            let (low, high) = (k.saturating_sub(NEAR), (k + NEAR).min(BINS - 1));
            // From the far end to the near one, a step of the slope at a time.
            let below = self.common[low..k].iter().fold(Iq::default(), |sum, z| (sum + z) * step);
            let above = self.common[k + 1..=high].iter().rev().fold(Iq::default(), |sum, z| (sum + z) * step.conj());
            let common = below + self.common[k] + above;
            let (p, q) = (around(&self.powers[0], k), around(&self.powers[1], k));
            let alike = common.norm() / (p * q).sqrt().max(1e-20);
            // What it would be if all that isn't noise were the same.
            let count = frames * (high - low + 1) as f32;
            let voice = |power: f32, noise: f32| (1.0 - noise * count / power.max(1e-20)).max(0.0);
            let could_be = (voice(p, noise.noise_at(k)) * voice(q, other_noise.noise_at(k))).sqrt();
            self.turned[k] = if alike > CHANCE { unit(common) } else { self.turned[k] * unit(self.spin) };
            // In a pause nothing speaks for or against it.
            if could_be > 0.35 {
                let sure = ((alike / could_be - 0.4) / 0.35).clamp(0.0, 1.0);
                self.trust[k] += (sure - self.trust[k]) * 0.2;
            }
        }
    }

    fn watch_spin(&mut self, lanes: &Lanes, reference: usize, place: usize, frame: usize) {
        let [a, b] = [reference, place].map(|p| &lanes.frame(p, frame)[VOICE]);
        let [c, d] = [reference, place].map(|p| &lanes.frame(p, frame - 1)[VOICE]);
        let (mut turn, mut all) = (Iq::default(), 1e-30);
        for ((a, b), (c, d)) in a.iter().zip(b).zip(c.iter().zip(d)) {
            let step = b * a.conj() * (d * c.conj()).conj();
            turn += step;
            all += step.norm();
        }
        self.spin += (turn / all - self.spin) * 0.03;
    }
}
