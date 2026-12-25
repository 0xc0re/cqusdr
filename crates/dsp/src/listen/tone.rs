//! Makes speech clearer: less rumble, a little more presence. And the limiter
//! that ends the chain.

use crate::filter::Biquad;

pub struct Tone {
    rumble: Biquad,
    presence: Biquad,
    mix: f32,
    step: f32,
}

impl Tone {
    pub fn new(rate: u32) -> Self {
        let hz = f64::from(rate);
        Self {
            rumble: Biquad::high_pass(hz, 200.0),
            presence: Biquad::lift(hz, 2000.0, 0.8, 4.0),
            mix: 0.0,
            step: 1.0 / (0.05 * rate as f32),
        }
    }

    pub fn run(&mut self, amount: u8, audio: &mut [f32]) {
        let aim = f32::from(amount) / 100.0;
        for x in audio {
            let treated = self.presence.step(self.rumble.step(*x));
            self.mix += (aim - self.mix).clamp(-self.step, self.step);
            *x += (treated - *x) * self.mix;
        }
    }
}

/// Leaves everything below 0.6 exactly alone and never reaches 1.
pub fn limit(audio: &mut [f32]) {
    const KNEE: f32 = 0.6;
    const ROOM: f32 = 0.38;
    for x in audio {
        let size = x.abs();
        if size > KNEE {
            *x = (KNEE + ROOM * ((size - KNEE) / ROOM).tanh()).copysign(*x);
        }
    }
}
