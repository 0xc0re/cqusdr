//! The listening chain, in the order the sound passes through it.
//!
//! Broadcast FM may have a second channel: half the difference between left and right.
//! Everything is decided by the first one, their middle, and done to both, so that nothing
//! moves from side to side and the middle sounds the same with and without it.

mod agc;
mod noise;
mod tone;
mod whistle;

use agc::Agc;
use cq_proto::{Clarity, Mode};
use noise::NoiseReducer;
use tone::{Tone, limit, limit_both};
use whistle::WhistleFilter;

pub struct Listen {
    whistle: WhistleFilter,
    noise: NoiseReducer,
    agc: Agc,
    tone: Tone,
}

impl Listen {
    pub fn new(rate: u32) -> Self {
        Self {
            whistle: WhistleFilter::new(rate),
            noise: NoiseReducer::new(rate),
            agc: Agc::new(rate),
            tone: Tone::new(rate),
        }
    }

    /// Delay in samples; the same whatever is switched on.
    pub fn delay(&self) -> usize {
        self.noise.delay()
    }

    /// Treat one 20 ms block in place. `noise` is the loudness of the noise in it, and `side`
    /// is as long as `audio` or empty.
    pub fn run(&mut self, mode: Mode, clarity: Clarity, noise: f32, audio: &mut [f32], side: &mut [f32]) {
        // In Morse the whistle is the message.
        self.whistle.run(clarity.whistle && mode != Mode::Cw, audio, side);
        self.noise.run(clarity.noise, audio, side);
        // Half of what noise reduction took away may go into making weak voices louder.
        let lowered = 10.0_f32.powf(-6.0 * f32::from(clarity.noise) / 100.0 / 20.0);
        self.agc.run(mode, clarity.level, noise * lowered, audio, side);
        self.tone.run(clarity.tone, audio, side);
        if side.is_empty() { limit(audio) } else { limit_both(audio, side) }
    }
}
