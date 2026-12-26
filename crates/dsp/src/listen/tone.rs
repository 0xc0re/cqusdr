//! Makes speech clearer: less rumble, a little more presence. And the limiter
//! that ends the chain.

use crate::filter::Biquad;

pub struct Tone {
    /// Two filters in a row, for each channel.
    filters: [[Biquad; 2]; 2],
    mix: f32,
    step: f32,
}

impl Tone {
    pub fn new(rate: u32) -> Self {
        let hz = f64::from(rate);
        Self {
            filters: [[Biquad::high_pass(hz, 200.0), Biquad::lift(hz, 2000.0, 0.8, 4.0)]; 2],
            mix: 0.0,
            step: 1.0 / (0.05 * rate as f32),
        }
    }

    pub fn run(&mut self, amount: u8, audio: &mut [f32], side: &mut [f32]) {
        let (aim, step, from) = (f32::from(amount) / 100.0, self.step, self.mix);
        for ([rumble, presence], channel) in self.filters.iter_mut().zip([audio, side]) {
            let mut mix = from;
            for x in channel.iter_mut() {
                let treated = presence.step(rumble.step(*x));
                mix += (aim - mix).clamp(-step, step);
                *x += (treated - *x) * mix;
            }
            if !channel.is_empty() {
                self.mix = mix;
            }
        }
    }
}

const KNEE: f32 = 0.6;
const ROOM: f32 = 0.38;

/// The size that something larger than the knee is brought down to.
fn soft(size: f32) -> f32 {
    KNEE + ROOM * ((size - KNEE) / ROOM).tanh()
}

/// Leaves everything below 0.6 exactly alone and never reaches 1.
pub fn limit(audio: &mut [f32]) {
    for x in audio {
        let size = x.abs();
        if size > KNEE {
            *x = soft(size).copysign(*x);
        }
    }
}

/// The same for the left and right that are made of these, both by as much as the louder needs.
pub fn limit_both(middle: &mut [f32], side: &mut [f32]) {
    for (m, s) in middle.iter_mut().zip(side) {
        let size = m.abs() + s.abs();
        if size > KNEE {
            let gain = soft(size) / size;
            *m *= gain;
            *s *= gain;
        }
    }
}
