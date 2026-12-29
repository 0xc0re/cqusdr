//! Takes the sound of the places apart into overlapping frames of spectrum, and puts
//! it together again by the shares of a [`Plan`]. As the frames overlap, any change
//! from one plan to the next is a fade of 20 ms.

use super::MOST;
use crate::{
    clearness::{BINS, FRAME, window},
    fft::Transform,
    lineup::BLOCK,
};
use cq_proto::Iq;

/// Frames held of each place.
pub const HELD: usize = 32;

/// What to do with one frame of every place.
pub struct Plan {
    /// A factor for each bin of each place, one place after the other.
    pub factors: Vec<Iq>,
    /// With two channels, a factor for each place in the second one.
    pub side: Option<[f32; MOST]>,
    pub shares: [f32; MOST],
    /// Mean power of the noise in the result.
    pub noise: Option<f32>,
}

impl Plan {
    pub fn silence() -> Self {
        Self { factors: vec![Iq::default(); MOST * BINS], side: None, shares: [0.0; MOST], noise: None }
    }

    pub fn clear(&mut self) {
        self.factors.fill(Iq::default());
        (self.side, self.shares, self.noise) = (None, [0.0; MOST], None);
    }

    pub fn of(&self, place: usize) -> &[Iq] {
        &self.factors[place * BINS..][..BINS]
    }

    pub fn of_mut(&mut self, place: usize) -> &mut [Iq] {
        &mut self.factors[place * BINS..][..BINS]
    }
}

pub struct Lanes {
    window: Vec<f32>,
    forward: Transform,
    inverse: Transform,
    work: Vec<Iq>,
    /// The last two blocks of each place.
    recent: Vec<f32>,
    spectra: Vec<Iq>,
    /// The second half of the last frame, for each channel.
    tails: [Vec<f32>; 2],
}

impl Lanes {
    pub fn new(places: usize) -> Self {
        Self {
            window: window(),
            forward: Transform::forward(FRAME),
            inverse: Transform::inverse(FRAME),
            work: vec![Iq::default(); FRAME],
            recent: vec![0.0; places * FRAME],
            spectra: vec![Iq::default(); places * HELD * BINS],
            tails: [vec![0.0; BLOCK], vec![0.0; BLOCK]],
        }
    }

    /// Block number `frame` of a place, which makes a frame with the one before. None if
    /// there is no sound.
    pub fn push(&mut self, place: usize, frame: usize, sound: Option<&[f32]>) {
        let recent = &mut self.recent[place * FRAME..][..FRAME];
        recent.copy_within(BLOCK.., 0);
        match sound {
            Some(sound) => {
                for (kept, x) in recent[BLOCK..].iter_mut().zip(sound) {
                    *kept = if x.is_finite() { x.clamp(-4.0, 4.0) } else { 0.0 };
                }
            }
            None => recent[BLOCK..].fill(0.0),
        }
        for ((z, x), w) in self.work.iter_mut().zip(&*recent).zip(&self.window) {
            *z = Iq::new(x * w, 0.0);
        }
        self.forward.run(&mut self.work);
        self.spectra[(place * HELD + frame % HELD) * BINS..][..BINS].copy_from_slice(&self.work[..BINS]);
    }

    pub fn frame(&self, place: usize, frame: usize) -> &[Iq] {
        &self.spectra[(place * HELD + frame % HELD) * BINS..][..BINS]
    }

    /// Add this frame to the last one, and give out the block that is complete now.
    pub fn mix(&mut self, frame: usize, plan: &Plan, out: &mut [f32], side: &mut [f32]) {
        let places = self.recent.len() / FRAME;
        for (channel, out) in [out, side].into_iter().enumerate() {
            self.work.fill(Iq::default());
            for place in 0..places {
                let at = (place * HELD + frame % HELD) * BINS;
                let spectrum = &self.spectra[at..at + BINS];
                if channel == 0 {
                    for ((sum, z), factor) in self.work.iter_mut().zip(spectrum).zip(plan.of(place)) {
                        *sum += z * factor;
                    }
                } else if let Some(factors) = plan.side {
                    for (sum, z) in self.work.iter_mut().zip(spectrum) {
                        *sum += z * factors[place];
                    }
                }
            }
            // The other half of the spectrum mirrors this one, so the real part will do.
            self.work[0] *= 0.5;
            self.inverse.run(&mut self.work);
            let part = |i: usize| self.work[i].re * self.window[i] * 2.0 / FRAME as f32;
            let tail = &mut self.tails[channel];
            for (i, (x, tail)) in out.iter_mut().zip(tail).enumerate() {
                *x = *tail + part(i);
                *tail = part(BLOCK + i);
            }
        }
    }
}
