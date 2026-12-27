//! Two tones, one for each level. Radios send and pass them on with very different
//! strength, so several comparisons between the two run side by side.

use super::{
    frame::{AX25, Deframer},
    il2p::Il2p,
};
use num_complex::Complex32;
use std::f32::consts::TAU;

/// How the two tones carry bits.
pub struct Kind {
    pub baud: f32,
    pub low_hz: f32,
    pub high_hz: f32,
    /// How much stronger the higher tone is made before the two are compared.
    pub tilts: &'static [f32],
    /// Shortwave receivers are seldom tuned exactly.
    pub off_hz: &'static [f32],
    /// How much of the last sample is taken away from each: 0 leaves the sound alone, 1
    /// undoes what receivers for voice do to high tones.
    pub lifts: &'static [f32],
    /// Length of the filters, in bits.
    pub looks: &'static [f32],
}

/// One bit's worth of a tone, from the last samples.
struct Tone {
    turn: Complex32,
    now: Complex32,
}

struct Pair {
    lift: f32,
    tones: [Tone; 2],
    window: Vec<f32>,
    /// Written twice, so that the last ones always lie side by side.
    line: [Vec<Complex32>; 2],
    at: usize,
    slicers: Vec<Slicer>,
}

struct Slicer {
    tilt: f32,
    /// Position within the bit, 0 to 1.
    phase: f32,
    last: f32,
    frames: Deframer,
    newer: Il2p,
}

pub struct Modem {
    step: f32,
    past: f32,
    pairs: Vec<Pair>,
}

/// How far the clock moves towards a change of tone. More would follow noise, less
/// would miss the beginning.
const PULL: f32 = 0.15;

impl Modem {
    pub fn new(kind: &Kind, rate: f32) -> Self {
        let one = |lift: f32, off: f32, look: f32| {
            let len = (rate / kind.baud * look).round() as usize;
            let mut window: Vec<f32> =
                (0..len).map(|n| 0.54 - 0.46 * (TAU * (n as f32 + 0.5) / len as f32).cos()).collect();
            let sum: f32 = window.iter().sum();
            window.iter_mut().for_each(|w| *w /= sum);
            let tone = |hz: f32| Tone {
                turn: Complex32::from_polar(1.0, -TAU * (hz + off) / rate),
                now: Complex32::new(1.0, 0.0),
            };
            let line = || vec![Complex32::default(); len * 2];
            let slicer = |tilt: &f32| Slicer {
                tilt: *tilt,
                phase: 0.0,
                last: 0.0,
                frames: Deframer::new(&AX25),
                newer: Il2p::default(),
            };
            Pair {
                lift,
                tones: [tone(kind.low_hz), tone(kind.high_hz)],
                window,
                line: [line(), line()],
                at: 0,
                slicers: kind.tilts.iter().map(slicer).collect(),
            }
        };
        let mut pairs = Vec::new();
        for lift in kind.lifts {
            for off in kind.off_hz {
                pairs.extend(kind.looks.iter().map(|look| one(*lift, *off, *look)));
            }
        }
        Self { step: kind.baud / rate, past: 0.0, pairs }
    }

    /// Gives every packet found to `found`, some of them more than once.
    pub fn hear(&mut self, x: f32, mut found: impl FnMut(Vec<u8>)) {
        let past = std::mem::replace(&mut self.past, x);
        for pair in &mut self.pairs {
            let [low, high] = pair.hear(x - pair.lift * past);
            for slicer in &mut pair.slicers {
                if let Some(packet) = slicer.hear(low, high, self.step) {
                    found(packet);
                }
            }
        }
    }
}

impl Pair {
    fn hear(&mut self, x: f32) -> [f32; 2] {
        let len = self.window.len();
        let at = self.at;
        self.at = (at + 1) % len;
        let mut size = [0.0; 2];
        for ((tone, line), size) in self.tones.iter_mut().zip(&mut self.line).zip(&mut size) {
            tone.now *= tone.turn;
            if at == 0 {
                // Rounding would add up over the hours.
                tone.now /= tone.now.norm();
            }
            let new = tone.now * x;
            line[at] = new;
            line[at + len] = new;
            let sum: Complex32 = line[at + 1..=at + len].iter().zip(&self.window).map(|(z, w)| z * w).sum();
            *size = sum.norm();
        }
        size
    }
}

impl Slicer {
    fn hear(&mut self, low: f32, high: f32, step: f32) -> Option<Vec<u8>> {
        let high = high * self.tilt;
        // From -1 to 1, whatever the strength.
        let now = (low - high) / (low + high + 1e-9);
        let before = std::mem::replace(&mut self.last, now);
        self.phase += step;
        if (now > 0.0) != (before > 0.0) {
            // The tones change between two bits, a part of a sample ago.
            let ago = now / (now - before) * step;
            let off = self.phase - ago;
            self.phase -= (off - off.round()) * PULL;
        }
        if self.phase < 0.5 || self.phase - step >= 0.5 {
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            return None;
        }
        let newer = self.newer.hear(now > 0.0);
        self.frames.hear(now).or(newer)
    }
}
