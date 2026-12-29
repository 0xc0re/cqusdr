//! Finds the same talk in the sound of two places: how much later the other one has
//! it, and how far their tunings differ.
//!
//! All sound here and in [`crate::follow`], [`crate::clearness`], [`crate::blend`] and
//! [`crate::finish`] is mono at [`RATE`], full scale 1.0, demodulated but not treated.
//! Places in it are counted in samples since its stream began: `ours` in our own
//! sound, `theirs` in that of the other place, by that place's own clock.
//!
//! A search is long and allocates. It belongs on a thread of its own, one at a time,
//! and never on the path of the sound.

use std::ops::Range;

mod band;
mod peak;
mod speech;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod voices;

/// Samples per second.
pub const RATE: u32 = 12_000;
/// 20 ms, the step in which sound is mixed.
pub const BLOCK: usize = 240;
/// Our sound for one search: 4 s.
pub const WINDOW: usize = 4 * RATE as usize;
/// The fewest delays to try, in samples: 0.3 s.
pub const LEAST_SPAN: usize = RATE as usize * 3 / 10;
/// A radio without a good clock may be this far off, in hertz, before anything is known.
pub const WIDEST_HZ: f64 = 200.0;

/// Which moments belong together, and how far the tunings are apart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    /// This sample of ours...
    pub ours: u64,
    /// ...is the same moment as this one of theirs.
    pub theirs: f64,
    /// How much higher everything sounds in theirs, in hertz. To take it away at the
    /// place itself, raise its dial by this much in USB and lower it in LSB. AM and SAM
    /// have none.
    pub tuning_hz: f64,
    /// How many samples of theirs there are to one of ours, minus 1: 0.00002 if their
    /// clock is 20 millionths faster. 0 while that isn't known, as after a single search,
    /// which is too short to tell.
    pub drift: f64,
}

impl Line {
    /// Where another sample of ours is in theirs.
    pub fn theirs_at(&self, ours: u64) -> f64 {
        self.theirs + (ours as f64 - self.ours as f64) * (1.0 + self.drift)
    }
}

/// One search, as [`crate::follow::Tracker`] wants it.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    /// The first of [`WINDOW`] samples of ours.
    pub ours: u64,
    /// The stretch of theirs to look in. What it is longer than [`WINDOW`] is the span of
    /// delays that is tried, at least [`LEAST_SPAN`]: a peak needs something to stand out from.
    pub theirs: Range<u64>,
    /// The difference in tuning to look around, in hertz.
    pub tuning_hz: f64,
    /// How far to either side of that. 0 for AM and SAM, whose pitch can't differ.
    pub reach_hz: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    /// The peak stands out clearly.
    Found(Line),
    /// Both have speech at the same time, and not the same, or no longer the same at the
    /// end of the window: something is missing in one of them.
    Miss,
    /// Too little speech at one place or both to tell. No reason to doubt anything.
    NoSpeech,
}

/// How much higher the peak must be than anything at another delay, as power.
const STANDS_OUT: f32 = 2.0;
/// And than the average, for searches so small that chance has few other places.
const STANDS_HIGH: f32 = 6.0;
/// So many frames with speech at both places are enough to miss a match.
const ENOUGH: usize = 24;
/// Not worth a long search with fewer frames than this at either place.
const A_TRACE: usize = 3;

/// Does the searches, one after the other.
#[derive(Default)]
pub struct Searcher {}

impl Searcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// `ours` and `theirs` are the sound that `job` names, as long as it says.
    /// Anything shorter is [`Answer::NoSpeech`], and so is sound that isn't finite.
    pub fn search(&mut self, job: &Job, ours: &[f32], theirs: &[f32]) -> Answer {
        let long = job.theirs.end.saturating_sub(job.theirs.start);
        let fits = ours.len() >= WINDOW && theirs.len() as u64 >= long && long >= (WINDOW + LEAST_SPAN) as u64;
        let numbers = job.tuning_hz.is_finite() && job.reach_hz.is_finite();
        if !fits || !numbers || ours.iter().chain(theirs).any(|x| !x.is_finite()) {
            return Answer::NoSpeech;
        }
        let (mut ours, mut theirs) =
            (band::of(&ours[..WINDOW], 0.0), band::of(&theirs[..long as usize], job.tuning_hz));
        let talk = [speech::Talk::of(&ours), speech::Talk::of(&theirs)];
        if talk.iter().any(|t| t.traces() < A_TRACE) {
            return Answer::NoSpeech;
        }
        band::even(&mut ours);
        band::even(&mut theirs);
        let reach = job.reach_hz.clamp(0.0, 1.5 * WIDEST_HZ).ceil() as usize;
        let peak = peak::find(&ours, &theirs, reach);
        if peak.power < STANDS_OUT * peak.next || peak.power < STANDS_HIGH * peak.average {
            let most =
                (0..=theirs.len() - ours.len()).step_by(speech::HOP).map(|lag| talk[0].with(&talk[1], lag).count());
            return if most.max() >= Some(ENOUGH) { Answer::Miss } else { Answer::NoSpeech };
        }
        let fine = peak::refine(&ours, &theirs, &peak, reach > 0);
        if let Some(last) = talk[0].last_with(&talk[1], fine.lag.round() as usize)
            && !peak::holds(&ours, &theirs, &fine, last)
        {
            return Answer::Miss;
        }
        // What was measured is the average of the window, so it belongs to its middle.
        let middle = WINDOW as u64 / 2;
        Answer::Found(Line {
            ours: job.ours + middle,
            theirs: (job.theirs.start + middle) as f64 + fine.lag * band::THIN as f64,
            tuning_hz: job.tuning_hz + fine.tuning_hz,
            drift: 0.0,
        })
    }
}
