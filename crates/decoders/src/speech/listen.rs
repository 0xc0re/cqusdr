//! Tells speech from what lies between: static, the hiss of an empty FM channel, the
//! hum of a carrier, or nothing at all. It goes by two parts of the voice's own range,
//! each against the quiet it remembers, so tones and noise outside of it hide no pause.

use super::RATE;
use std::{collections::VecDeque, f32::consts::TAU};

/// 20 ms.
pub const FRAME: usize = RATE as usize / 50;
/// Vowels are mostly in the lower one, and what is left of an S in the upper one.
const PARTS_HZ: [(f32, f32); 2] = [(300.0, 1000.0), (1000.0, 2600.0)];
/// How far back the quiet is remembered, in frames: longer than anybody talks without
/// a gap between two words.
const MEMORY: usize = 10 * 50;
/// So many percent of that are taken to be quiet.
const QUIET: usize = 5;
/// This far above the quiet it can be speech, in dB. Static stays below in 999 of
/// 1000 frames, and a voice on shortwave that can be understood reaches 15.
const ABOVE: f32 = 8.5;
/// This is enough once somebody speaks, for the soft ends of words.
const STILL_ABOVE: f32 = 6.0;
/// So many of the last [`FEW`] frames have to be loud before it counts, or each crackle would.
const ENOUGH: usize = 4;
const FEW: usize = 6;
/// What moves by no more than so many dB for so many frames is no speech, however loud it
/// is. In a second FM hiss moves by 1 to 2, static by 3 to 5, and speech by 9 or more,
/// but for a long "er".
const EVEN: [(usize, f32); 2] = [(50, 3.0), (100, 5.5)];
/// Above the voice. Only FM lets it through, and there an empty channel hisses in it as
/// loudly as below, all the time. An S does so for a tenth of a second.
const TOP_HZ: (f32, f32) = (3500.0, 7500.0);
const HISS: usize = 10;
const HISS_DB: f32 = -1.0;
const HISS_MOVES_DB: f32 = 4.0;
/// Falling this far below the quiet means that something else is quiet now: the hiss
/// ended because somebody pressed the button.
const FALL: f32 = 6.0;
/// The quiet is taken to be no further than this below the loudest, in dB. After true
/// silence the faintest hum would be speech otherwise.
const DEEPEST: f32 = 28.0;

/// What was found out about the newest frame.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Verdict {
    pub is_speech: bool,
    /// So many frames before this one were speech, too, or were not after all.
    pub also_before: usize,
}

#[derive(Default)]
pub struct Ear {
    parts: [Part; 2],
    top: Part,
    /// So many frames in a row sounded like an empty FM channel.
    hiss: usize,
    hisses: bool,
    /// Whether each of the last few frames was loud.
    loud: VecDeque<bool>,
    talking: bool,
}

#[derive(Default)]
struct Part {
    filter: [Biquad; 2],
    /// Power of the last three frames: one alone jumps about too much in static.
    last: VecDeque<f32>,
    /// Loudness of those three together, for as long as the quiet is remembered.
    levels: VecDeque<f32>,
    quiet: f32,
}

impl Ear {
    /// Takes one frame of sound.
    pub fn hear(&mut self, frame: &[f32]) -> Verdict {
        for (part, hz) in self.parts.iter_mut().zip(PARTS_HZ) {
            part.hear(frame, hz);
        }
        self.top.hear(frame, TOP_HZ);
        if self.is_hiss() {
            return self.nobody(HISS);
        }
        let limit = if self.talking { STILL_ABOVE } else { ABOVE };
        let is_loud = self.parts.iter().any(|p| p.above() >= limit);
        self.loud.push_back(is_loud);
        if self.loud.len() > FEW {
            self.loud.pop_front();
        }
        let even = EVEN.iter().find(|(frames, db)| self.parts.iter().all(|p| p.is_even(*frames, *db)));
        if let Some((frames, _)) = even {
            self.parts.iter_mut().for_each(|p| p.settle(*frames));
            return self.nobody(*frames);
        }
        if self.talking {
            self.talking = self.loud.contains(&true);
            return Verdict { is_speech: is_loud, also_before: 0 };
        }
        self.talking = self.loud.iter().filter(|l| **l).count() >= ENOUGH;
        let first = self.loud.iter().position(|l| *l).unwrap_or(0);
        let also_before = if self.talking { self.loud.len() - 1 - first } else { 0 };
        Verdict { is_speech: self.talking, also_before }
    }

    fn is_hiss(&mut self) -> bool {
        if self.top.level() - self.level() < HISS_DB {
            self.hiss = 0;
            self.hisses = false;
            return false;
        }
        self.hiss += 1;
        // It says nothing of how quiet it is while somebody transmits, so it is forgotten.
        let mut new = 1;
        if !self.hisses {
            self.hisses = self.hiss >= HISS
                && self.top.above() >= ABOVE
                && self.parts.iter().all(|p| p.is_even(HISS, HISS_MOVES_DB));
            new = HISS;
        }
        if self.hisses {
            self.parts.iter_mut().for_each(|p| p.levels.truncate(p.levels.len().saturating_sub(new)));
        }
        self.hisses
    }

    /// The last frames turn out not to have been speech.
    fn nobody(&mut self, frames: usize) -> Verdict {
        self.loud.clear();
        let was_talking = std::mem::take(&mut self.talking);
        Verdict { is_speech: false, also_before: if was_talking { frames - 1 } else { 0 } }
    }

    /// Loudness of the newest frame, in dB.
    pub fn level(&self) -> f32 {
        self.parts.iter().map(Part::level).fold(f32::MIN, f32::max)
    }

    /// How far the newest frame is above the quiet, in dB.
    pub fn above(&self) -> f32 {
        self.parts.iter().map(Part::above).fold(0.0, f32::max)
    }
}

impl Part {
    fn hear(&mut self, frame: &[f32], (low_hz, high_hz): (f32, f32)) {
        if self.levels.is_empty() {
            self.filter = [Biquad::high_pass(low_hz), Biquad::low_pass(high_hz)];
        }
        let [high, low] = &mut self.filter;
        let power = frame.iter().map(|x| low.run(high.run(*x)).powi(2)).sum::<f32>() / frame.len() as f32;
        // A sample that is no number would stay in the filter for good.
        if !power.is_finite() {
            *self = Self::default();
            return;
        }
        self.last.push_back(power);
        if self.last.len() > 3 {
            self.last.pop_front();
        }
        let level = 10.0 * (self.last.iter().sum::<f32>() / self.last.len() as f32 + 1e-12).log10();
        if level < self.quiet - FALL {
            self.levels.clear();
        }
        self.levels.push_back(level);
        if self.levels.len() > MEMORY {
            self.levels.pop_front();
        }
        let (quiet, loud) = self.range(MEMORY, QUIET);
        self.quiet = quiet.max(loud - DEEPEST);
    }

    fn level(&self) -> f32 {
        self.levels.back().copied().unwrap_or(-120.0)
    }

    fn above(&self) -> f32 {
        self.levels.back().map_or(0.0, |l| l - self.quiet)
    }

    /// The level of the quiet and of the loud among the last frames.
    fn range(&self, frames: usize, quiet: usize) -> (f32, f32) {
        let mut some: Vec<f32> = self.levels.iter().rev().take(frames).copied().collect();
        let (low, high) = (some.len() * quiet / 100, some.len() * 9 / 10);
        let quiet = *some.select_nth_unstable_by(low, f32::total_cmp).1;
        (quiet, *some.select_nth_unstable_by(high, f32::total_cmp).1)
    }

    fn is_even(&self, frames: usize, db: f32) -> bool {
        if self.levels.len() < frames {
            return false;
        }
        let (quiet, loud) = self.range(frames, 10);
        loud - quiet <= db
    }

    /// Takes the last stretch for the quiet, and forgets what was before if that was
    /// another kind.
    fn settle(&mut self, frames: usize) {
        let (now, _) = self.range(frames, QUIET);
        if now > self.quiet + ABOVE / 2.0 {
            self.levels.drain(..self.levels.len() - frames);
            self.quiet = now;
        }
    }
}

#[derive(Default)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    s: [f32; 2],
}

impl Biquad {
    fn low_pass(hz: f32) -> Self {
        let (sin, cos) = (TAU * hz / RATE as f32).sin_cos();
        Self::new([(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0], sin, cos)
    }

    fn high_pass(hz: f32) -> Self {
        let (sin, cos) = (TAU * hz / RATE as f32).sin_cos();
        Self::new([(1.0 + cos) / 2.0, -1.0 - cos, (1.0 + cos) / 2.0], sin, cos)
    }

    fn new(b: [f32; 3], sin: f32, cos: f32) -> Self {
        let slope = sin * std::f32::consts::FRAC_1_SQRT_2;
        let all = 1.0 + slope;
        Self { b: b.map(|b| b / all), a: [-2.0 * cos / all, (1.0 - slope) / all], s: [0.0; 2] }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.s[0];
        self.s[0] = self.b[1] * x - self.a[0] * y + self.s[1];
        self.s[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}
