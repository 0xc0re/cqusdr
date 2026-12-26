//! The second channel of broadcast FM.
//!
//! A station that has one sends a quiet pilot tone at 19 kHz, and half the difference
//! between left and right at twice that pitch, on a carrier it leaves out. Noise in FM
//! grows with the pitch, so up there it is many times stronger than in the sum, and a
//! weak station would hiss where in mono it doesn't. So the noise is measured where
//! nothing is sent, a quarter turn away from the missing carrier, and the difference is
//! turned down until it adds no more hiss than the music covers. In a quiet moment that is
//! hardly any, and where both sides are the same there is no reason for any at all.

use crate::filter::Decimator;
use std::f32::consts::{FRAC_PI_2, PI};
use std::f64::consts::TAU;

const PILOT_HZ: f64 = 19_000.0;
/// How often the pilot is compared with ours.
const LOOKS_PER_SECOND: u32 = 3000;
/// How fast ours follows, in hertz: slow, so that music can't push it around.
const LOOP_HZ: f64 = 5.0;
/// The pilot is never this far off, nor a radio that receives anything.
const FARTHEST_HZ: f64 = 40.0;
/// Stations give it a tenth of the full swing.
const LEAST_PILOT: f32 = 0.04;
/// Highest pitch in the difference. Just above it is the text that stations send.
const HIGHEST_HZ: f64 = 15_500.0;
/// The slowest rate that holds all of it.
const LEAST_RATE: u32 = 120_000;

/// Hiss that the difference may add at any time, against the full swing and after the
/// treble cut: 62 dB down.
const QUIET: f32 = 8e-4;
/// And how loud it may be beside the music: 36 dB down.
const COVERED: f32 = 0.016;
/// What the treble cut leaves of noise that is even up to the highest pitch.
const AFTER_CUT: f32 = 0.44;
/// Less of the difference than this is not worth sending, and more than this is again.
const GONE: f32 = 0.1;
const BACK: f32 = 0.2;
/// What stays for a while when both sides are the same: no hiss, and no coming and going.
const KEPT: f32 = 0.03;
/// After so many blocks of that, 10 seconds, it is the news, and nothing is left to send.
const ALIKE_LONG: u32 = 500;
/// The sides are the same if they differ by less than this in power: 40 dB.
const ALIKE: f32 = 1e-4;
/// Most it moves in one block of 20 ms, up and down.
const UP: f32 = 0.05;
const DOWN: f32 = 0.2;

#[derive(Clone)]
pub struct Stereo {
    wanted: bool,
    rate: f64,
    /// Samples between two looks at the pilot.
    look: usize,
    /// Of our own copy of the pilot, in radians, and how far it is off per look.
    phase: f64,
    drift: f64,
    /// Strength of the pilot in step with ours, and at all.
    along: f32,
    size: f32,
    locked: bool,
    /// Makes up for what the discriminator loses at this height.
    gain: f32,
    difference: Decimator,
    /// The same a quarter turn away, where there is only noise. Enough of it to measure.
    noise: Decimator,
    hiss: f32,
    music: f32,
    /// Power of the difference with its noise, before the treble cut.
    apart: f32,
    /// Blocks since the sides last differed.
    alike: u32,
    /// How much of the difference is heard now, from 0 to 1.
    blend: f32,
    across: Vec<f32>,
    beside: Vec<f32>,
    heard: Vec<f32>,
}

/// One output sample in this many is enough to know how loud the noise is.
const SPARSE: usize = 4;

impl Stereo {
    /// `None` when the signal is cut too narrow to have the difference in it.
    pub fn new(iq_rate: u32, audio_rate: u32, delay: usize) -> Option<Self> {
        if iq_rate < LEAST_RATE || !iq_rate.is_multiple_of(LOOKS_PER_SECOND) {
            return None;
        }
        let factor = (iq_rate / audio_rate) as usize;
        let cutoff = HIGHEST_HZ / f64::from(audio_rate);
        let turn = PI * 2.0 * PILOT_HZ as f32 / iq_rate as f32;
        Some(Self {
            wanted: true,
            rate: iq_rate.into(),
            look: (iq_rate / LOOKS_PER_SECOND) as usize,
            phase: 0.0,
            drift: 0.0,
            along: 0.0,
            size: 0.0,
            locked: false,
            gain: turn / turn.sin(),
            difference: Decimator::new(factor, delay, cutoff),
            noise: Decimator::new(factor * SPARSE, delay / SPARSE, cutoff * SPARSE as f64),
            hiss: 1.0,
            music: 0.0,
            apart: 0.0,
            alike: ALIKE_LONG,
            blend: 0.0,
            across: Vec::new(),
            beside: Vec::new(),
            heard: Vec::new(),
        })
    }

    /// Fade the difference in or out.
    pub fn want(&mut self, wanted: bool) {
        self.wanted = wanted;
    }

    /// Go on from what another found out about the same station.
    pub fn take_over(&mut self, other: &Self) {
        (self.phase, self.drift) = (other.phase, other.drift);
        (self.along, self.size, self.locked) = (other.along, other.size, other.locked);
        (self.hiss, self.music) = (other.hiss, other.music);
        (self.apart, self.alike, self.blend) = (other.apart, other.alike, other.blend);
    }

    /// Take 20 ms of the demodulated signal and append half the difference between left
    /// and right to `out`, or nothing at all while there is only one channel. `sum` is the
    /// loudness of the other half.
    pub fn run(&mut self, signal: &[f32], sum: f32, out: &mut Vec<f32>) {
        if !self.wanted && self.blend == 0.0 {
            (self.locked, self.along, self.size) = (false, 0.0, 0.0);
            return;
        }
        self.across.clear();
        self.beside.clear();
        for part in signal.chunks_exact(self.look) {
            self.follow(part);
        }
        self.locked = self.along > LEAST_PILOT.max(self.size * if self.locked { 0.7 } else { 0.9 });

        self.heard.clear();
        self.noise.run(&self.beside, &mut self.heard);
        let hiss = power(&self.heard).sqrt() * AFTER_CUT;
        // Noise is believed at once, and quiet only when it lasts. Before the pilot is
        // found there is nothing to go on from.
        let follow = if !self.locked {
            1.0
        } else if hiss > self.hiss {
            0.5
        } else {
            0.08
        };
        self.hiss += (hiss - self.hiss) * follow;
        // The ear takes a while too after something loud, and between two syllables the
        // sides shouldn't come together.
        self.music += (sum - self.music) * if sum > self.music { 0.3 } else { 0.05 };
        let start = out.len();
        // Kept going while it isn't heard, so that there is never a jump.
        self.difference.run(&self.across, out);
        self.apart += (power(&out[start..]) - self.apart) * 0.3;

        let from = self.blend;
        let most = QUIET.max(COVERED * self.music) / self.hiss.max(1e-9);
        let enough = if from > 0.0 { GONE } else { BACK };
        let worth = 1.0 - 2.0 * (self.hiss / AFTER_CUT).powi(2) / self.apart.max(1e-12);
        let differ = self.locked && worth > 0.0 && self.apart > ALIKE * self.music.powi(2);
        self.alike = if differ { 0 } else { (self.alike + 1).min(ALIKE_LONG) };
        let aim = if self.wanted && self.locked && most > enough && self.alike < ALIKE_LONG {
            (most.min(1.0) * worth).max(KEPT)
        } else {
            0.0
        };
        self.blend = (from + (aim - from).clamp(-DOWN, UP)).clamp(0.0, 1.0);

        if from == 0.0 && self.blend == 0.0 {
            out.truncate(start);
            return;
        }
        let step = (self.blend - from) / (out.len() - start) as f32;
        for (i, x) in out[start..].iter_mut().enumerate() {
            *x *= from + step * (i + 1) as f32;
        }
    }

    /// Compare a moment with our copy of the pilot, and bring down what is around twice
    /// its pitch.
    fn follow(&mut self, part: &[f32]) {
        let speed = TAU * PILOT_HZ / self.rate + self.drift / part.len() as f64;
        let ((step_sin, step_cos), (sin, cos)) = (speed.sin_cos(), self.phase.sin_cos());
        let (step_sin, step_cos) = (step_sin as f32, step_cos as f32);
        let (mut sin, mut cos) = (sin as f32, cos as f32);
        let (mut along, mut aside) = (0.0, 0.0);
        let gain = 2.0 * self.gain;
        for x in part {
            along += x * sin;
            aside += x * cos;
            self.across.push(gain * x * 2.0 * sin * cos);
            self.beside.push(gain * x * (cos * cos - sin * sin));
            (sin, cos) = (sin * step_cos + cos * step_sin, cos * step_cos - sin * step_sin);
        }
        let scale = 2.0 / part.len() as f32;
        (along, aside) = (along * scale, aside * scale);
        let average = 1.0 / (0.05 * LOOKS_PER_SECOND as f32);
        self.along += (along - self.along) * average;
        self.size += (along.hypot(aside) - self.size) * average;

        let error = f64::from((aside / self.along.max(LEAST_PILOT)).clamp(-FRAC_PI_2, FRAC_PI_2));
        let looks = f64::from(LOOKS_PER_SECOND);
        let natural = TAU * LOOP_HZ / looks;
        let farthest = TAU * FARTHEST_HZ / looks;
        self.drift = (self.drift + natural * natural * error).clamp(-farthest, farthest);
        self.phase = (self.phase + speed * part.len() as f64 + 1.414 * natural * error) % TAU;
    }
}

fn power(x: &[f32]) -> f32 {
    x.iter().map(|x| x * x).sum::<f32>() / x.len().max(1) as f32
}
