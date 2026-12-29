//! Puts the sound of all places together, block by block, and sends it.

use super::{other::Other, ours::Ours, stage::Stage};
use crate::{audio::Framer, elsewhere::MOST_AT_ONCE, parts::Dsp};
use cq_dsp::{
    blend::{Input, MOST, Mixed, Mixer, Way},
    finish::Finish,
    follow::Fit,
    lineup::{BLOCK, RATE},
};
use cq_proto::RxSpec;

/// Room for the lumps in which sound comes, beyond how late it is: 0.5 s.
const SPARE: u64 = RATE as u64 / 2;
/// Ours is never held back less than this, or more than that.
const LEAST_LATE: u64 = RATE as u64;
const MOST_LATE: u64 = 5 * RATE as u64;
/// Beyond what is needed when it has to be later, so that it isn't again soon: 0.3 s.
const RESERVE: u64 = RATE as u64 * 3 / 10;
/// While nothing is lined up, nobody knows how late they are.
const UNKNOWN_LATE: u64 = RATE as u64 * 3 / 2;
/// What is played to nobody before the start, so that the noise is known by then: 2.5 s.
const WARM_UP: u64 = RATE as u64 * 5 / 2;
/// So many blocks that came too late are too many: 0.4 s.
const STARVED: f64 = 20.0;
/// Longest to wait for a pause before ours is held back more: 3 s.
const PATIENCE: u32 = 150;

pub type Others = [Option<Other>; MOST_AT_ONCE];

/// How late ours has to be for those that are lined up, and at least for those that aren't.
fn late_for(others: &Others) -> u64 {
    let one = |other: &Other| {
        let late = (other.is_late().as_secs_f64() * f64::from(RATE)) as u64 + SPARE;
        if other.lined_up() >= Fit::Rough { late } else { late.max(UNKNOWN_LATE) }
    };
    let most = others.iter().flatten().filter(|o| o.sounds()).map(one).max();
    most.unwrap_or(LEAST_LATE).clamp(LEAST_LATE, MOST_LATE)
}

pub struct Mix {
    mixer: Mixer,
    finish: Finish,
    framer: Framer,
    /// The next sample of ours that goes in.
    at: u64,
    /// How many samples before our newest that is at least.
    late: u64,
    /// Blocks since it has to be later.
    waits: u32,
    /// How much further back to go after the next block, and whether that just happened.
    back: u64,
    went_back: bool,
    pub mixed: Option<Mixed>,
    ours: Vec<f32>,
    out: Vec<f32>,
    side: Vec<f32>,
}

impl Mix {
    /// Ready to be heard: the first frame it sends is of [`Mix::late_s`] ago. None for
    /// settings it can't do.
    pub fn begin(
        spec: &RxSpec,
        dsp: &dyn Dsp,
        ours: &Ours,
        others: &mut Others,
        way: &dyn Fn(&Others) -> Way,
    ) -> Option<Self> {
        let (late, range) = (late_for(others), ours.range());
        let start = range.end.saturating_sub(late).max(range.start);
        let mut this = Self {
            mixer: Mixer::new(MOST_AT_ONCE)?,
            finish: Finish::new(spec).ok()?,
            framer: Framer::new(dsp, RATE, ours.rate()),
            at: start.saturating_sub(WARM_UP).max(range.start),
            late,
            waits: 0,
            back: 0,
            went_back: false,
            mixed: None,
            ours: Vec::with_capacity(BLOCK),
            out: Vec::with_capacity(BLOCK),
            side: Vec::with_capacity(BLOCK),
        };
        while this.at < start && this.block(ours, others, way, false) {}
        for other in others.iter_mut().flatten() {
            other.starved = 0.0;
        }
        Some(this)
    }

    /// Other listening aids.
    pub fn set_spec(&mut self, spec: &RxSpec) {
        if let Err(e) = self.finish.set_spec(spec) {
            tracing::error!("cannot listen from elsewhere like that: {e}");
        }
    }

    /// What was known of the sound of this place is worth nothing any more. 0 is ours.
    pub fn reset(&mut self, place: usize) {
        self.mixer.reset(place);
    }

    /// The moment of ours that goes in next.
    pub fn at(&self) -> u64 {
        self.at
    }

    /// How far what is heard is behind now.
    pub fn late_s(&self) -> f64 {
        (self.late as usize + self.mixer.delay() + self.finish.delay()) as f64 / f64::from(RATE)
    }

    /// Whether a mix begun now would be clearly less late.
    pub fn is_later_than_needed(&self, others: &Others) -> bool {
        self.late > late_for(others) + SPARE
    }

    /// Send all that is due by now.
    pub fn play(&mut self, ours: &Ours, others: &mut Others, way: &dyn Fn(&Others) -> Way, stage: &Stage) {
        // Ours was opened anew after this fell behind.
        let kept = ours.range();
        if self.at < kept.start || self.at > kept.end {
            self.at = kept.end.saturating_sub(self.late).max(kept.start);
            self.mixer.reset(0);
        }
        while self.at + BLOCK as u64 + self.late <= kept.end {
            if !self.block(ours, others, way, stage.takes_two()) {
                return;
            }
            self.send(ours, stage);
            self.hold_back_more(others);
        }
    }

    /// Mix one block into `out` and `side`. False if ours isn't there.
    fn block(&mut self, ours: &Ours, others: &mut Others, way: &dyn Fn(&Others) -> Way, two: bool) -> bool {
        let at = self.at;
        self.ours.clear();
        if !ours.copy(at..at + BLOCK as u64, &mut self.ours) {
            return false;
        }
        let mut theirs = [[0.0; BLOCK]; MOST_AT_ONCE];
        let mut fits = [Fit::Missing; MOST_AT_ONCE];
        for ((other, sound), fit) in others.iter_mut().zip(&mut theirs).zip(&mut fits) {
            if let Some(other) = other {
                *fit = other.read(at, sound);
            }
        }
        // A jump is only heard as a short dip.
        let (falls, rises) = (self.back > 0, std::mem::take(&mut self.went_back));
        if falls || rises {
            for sound in std::iter::once(&mut self.ours[..]).chain(theirs.iter_mut().map(|t| &mut t[..])) {
                for (n, x) in sound.iter_mut().enumerate() {
                    let part = n as f32 / BLOCK as f32;
                    *x *= if falls { 1.0 - part } else { part };
                }
            }
        }
        self.at = at + BLOCK as u64;
        if falls {
            let back = std::mem::take(&mut self.back);
            self.at = self.at.saturating_sub(back).max(ours.range().start);
            // Only now, or the next block would have to wait.
            self.late += back;
            self.went_back = true;
        }

        self.mixer.play(way(others));
        let mut inputs = [Input { sound: &self.ours, fit: Fit::Close }; MOST];
        for (input, (sound, fit)) in inputs[1..].iter_mut().zip(theirs.iter().zip(fits)) {
            *input = Input { sound, fit };
        }
        self.out.clear();
        self.side.clear();
        self.mixed = self.mixer.run(&inputs, &mut self.out, &mut self.side);
        let Some(mixed) = &self.mixed else { return false };
        self.finish.run(mixed.noise, mixed.speaking, &mut self.out, &mut self.side);
        if !two && !self.side.is_empty() {
            // The middle alone would be a plain sum of two places. The left is ours.
            self.out.iter_mut().zip(&self.side).for_each(|(middle, side)| *middle += side);
            self.side.clear();
        }
        true
    }

    fn send(&mut self, ours: &Ours, stage: &Stage) {
        let delay = BLOCK + self.mixer.delay() + self.finish.delay();
        let first = ours.at(self.at.saturating_sub(delay as u64));
        self.framer.push(first, &self.out, &self.side, |frame| stage.frame(frame));
    }

    /// If a place turns out to be later than was thought, go back a little further, in a
    /// pause if one comes soon.
    fn hold_back_more(&mut self, others: &mut Others) {
        let wanted = late_for(others);
        if !others.iter().flatten().any(|o| o.starved > STARVED) || wanted <= self.late + self.back {
            self.waits = 0;
            return;
        }
        self.waits += 1;
        let pause = self.mixed.as_ref().is_some_and(|m| !m.speaking);
        if pause || self.waits > PATIENCE {
            self.back = (wanted + RESERVE).min(MOST_LATE) - self.late;
            self.waits = 0;
            // What came too late until now says nothing about the new delay.
            others.iter_mut().flatten().for_each(|o| o.starved = 0.0);
        }
    }
}
