//! When to search, and what to believe of the answers.

use super::{Fit, course::Course};
use crate::lineup::{Answer, Job, Line, RATE, WINDOW};
use std::ops::Range;

pub(super) const SECOND: u64 = RATE as u64;
/// Delays from here before to there after the first guess: the sound can't be earlier than
/// ours, but the guess can be late.
const GUESSED: [u64; 2] = [SECOND / 2, 4 * SECOND];
/// Around a line that was lost. Ours never lacks more than half a second at once.
const LOST: [u64; 2] = [SECOND * 3 / 4; 2];
/// And if it isn't found there.
const LONG_LOST: [u64; 2] = [SECOND * 9 / 4; 2];
/// Around a line that holds.
const HELD: u64 = SECOND / 5;
/// A place that has only just begun to send is searched once so many delays can be tried.
const FIRST_SPAN: u64 = SECOND * 3 / 2;
/// From one check of a line that holds to the next, so that a jump is noticed soon.
const CHECK: u64 = SECOND / 2;
/// How far to look around a tuning that is known, in hertz.
const TUNED_HZ: f64 = 3.0;
pub(super) const RETUNED_HZ: f64 = 10.0;
/// 4 ms, and what another path may add for a while.
const CLOSE: f64 = 0.004 * RATE as f64;
/// Beyond this it isn't the same line: 40 ms.
const ROUGH: f64 = 0.04 * RATE as f64;
/// Seconds to wait after that many misses in a row, for the sound to be another by then.
const WAITS: [u64; 7] = [0, 1, 1, 1, 2, 4, 8];
/// So many of them are quick looks near the old line.
const QUICK: usize = 4;

/// Decides for one place when to search and whether what was found is believed.
///
/// Until a line was found, it looks from half a second before the guess to four seconds
/// after it. So the guess has to be the line of sound that took no time to get here: this
/// sample of theirs came in when that one of ours was the newest.
pub struct Tracker {
    reach_hz: f64,
    guess: Option<Line>,
    course: Option<Course>,
    /// What the searches showed, if the course isn't lost.
    trust: Fit,
    /// Misses in a row, or None while there is a line to hold.
    lost: Option<usize>,
    /// Whether the course is only of use for finding a new one near it.
    jumped: bool,
    /// Whether there was a guess after that, which is better then.
    guessed_since: bool,
    tuning_known: bool,
    pub(super) pending: Option<Job>,
    /// The newest sample of ours, and which one has to be there for the next search.
    pub(super) newest: u64,
    due: u64,
    /// Where the last search began, so that the same sound never confirms itself.
    searched: u64,
    /// The end of ours in the search that lost the line. One that ends before can't
    /// bring the same line back.
    missed: u64,
}

impl Tracker {
    /// `reach_hz` is how far off the tuning of that place may be: 0 for AM and SAM, and
    /// at first [`crate::lineup::WIDEST_HZ`] for USB and LSB.
    pub fn new(reach_hz: f64) -> Self {
        Self {
            reach_hz,
            guess: None,
            course: None,
            trust: Fit::Guessed,
            lost: Some(0),
            jumped: false,
            guessed_since: false,
            tuning_known: false,
            pending: None,
            newest: 0,
            due: 0,
            searched: 0,
            missed: 0,
        }
    }

    /// The first guess, from when the sound arrived. After [`Tracker::jumped`] another one
    /// helps, but isn't needed if hardly anything is missing.
    pub fn guess(&mut self, line: Line) {
        self.guess = Some(line);
        self.guessed_since = true;
    }

    /// The next search that is due, if any, given which samples of each are kept.
    /// Until it is answered there is no other. Call this with every block: it is also how
    /// time passes for [`Tracker::fit`].
    pub fn job(&mut self, ours: Range<u64>, theirs: Range<u64>) -> Option<Job> {
        self.newest = ours.end;
        if self.pending.is_some() || self.newest < self.due {
            return None;
        }
        let (line, [before, after], reach_hz) = self.aim()?;
        let window = WINDOW as u64;
        // Where the moment of one of theirs is in ours, near enough.
        let back = |sample: u64| (line.ours as f64 + sample as f64 - line.theirs).max(0.0) as u64;
        let newest = back(theirs.end).saturating_sub(after).min(ours.end).checked_sub(window)?;
        // What has just begun is searched for the delays there are.
        let start = newest.max(back(theirs.start)).max(ours.start);
        let stale = self.lost.is_none() && start < self.searched + CHECK;
        if stale || start + window > ours.end {
            return None;
        }
        let middle = line.theirs_at(start).max(0.0) as u64;
        let from = middle.saturating_sub(before).max(theirs.start);
        let to = (middle + after + window).min(theirs.end);
        if to < from + window + (before + after).min(FIRST_SPAN) * 3 / 4 {
            return None;
        }
        let job = Job { ours: start, theirs: from..to, tuning_hz: line.tuning_hz, reach_hz };
        self.pending = Some(job.clone());
        self.searched = start;
        Some(job)
    }

    /// Around which line to look, how far before and after, and how far in tuning.
    fn aim(&self) -> Option<(Line, [u64; 2], f64)> {
        let near = |hz: f64| if self.tuning_known { hz.min(self.reach_hz) } else { self.reach_hz };
        let Some(misses) = self.lost else {
            let course = self.course?;
            let span = HELD + course.doubt(self.newest) as u64;
            return Some((course.line(), [span; 2], near(TUNED_HZ)));
        };
        let use_guess = self.jumped && self.guessed_since;
        if let Some(course) = self.course.filter(|_| !use_guess) {
            if misses < QUICK {
                return Some((course.line(), LOST, near(RETUNED_HZ)));
            }
            if misses % 2 == 0 || self.guess.is_none() {
                return Some((course.line(), LONG_LOST, near(RETUNED_HZ)));
            }
        }
        let tuning_hz = self.course.map_or(0.0, |c| c.line().tuning_hz);
        let guess = self.guess?;
        // Its own tuning counts if nothing better is known.
        let tuning_hz = if self.tuning_known { tuning_hz } else { guess.tuning_hz };
        let reach_hz = if misses < QUICK { near(RETUNED_HZ) } else { self.reach_hz };
        Some((Line { tuning_hz, ..guess }, GUESSED, reach_hz))
    }

    /// What came of the last job.
    pub fn answer(&mut self, job: &Job, answer: Answer) {
        // One from before a jump says nothing any more.
        if self.pending.as_ref() != Some(job) {
            return;
        }
        self.pending = None;
        self.due = self.newest + if self.lost.is_some() { SECOND } else { CHECK };
        match answer {
            Answer::Found(line) => self.found(line, job.ours + WINDOW as u64),
            Answer::Miss => {
                if self.lost.is_none() {
                    self.missed = job.ours + WINDOW as u64;
                }
                let misses = self.lost.map_or(0, |n| n + 1);
                self.lost = Some(misses);
                self.due = self.newest + WAITS[misses.min(WAITS.len() - 1)] * SECOND;
            }
            // A pause, or only one of them hears the talker.
            Answer::NoSpeech => {}
        }
    }

    /// `end` is that of ours in the search.
    fn found(&mut self, line: Line, end: u64) {
        let same = self.course.is_some_and(|c| c.off(&line).abs() <= CLOSE + c.doubt(line.ours));
        if self.lost.is_some() && !self.jumped && same && end < self.missed {
            return;
        }
        let was_lost = self.lost.take().is_some();
        let jumped = std::mem::take(&mut self.jumped);
        let tuning_known = std::mem::replace(&mut self.tuning_known, true);
        let Some(course) = &mut self.course else {
            self.course = Some(Course::new(line));
            self.trust = Fit::Guessed;
            self.due = self.newest + SECOND;
            return;
        };
        let tuned = !tuning_known || (line.tuning_hz - course.line().tuning_hz).abs() <= TUNED_HZ;
        if !jumped && tuned && same {
            // Sound that is nearly the same as last time adds nothing.
            if line.ours < course.line().ours + SECOND {
                return;
            }
            course.learn(&line);
            self.trust = Fit::Close;
            return;
        }
        let near = course.off(&line).abs() <= ROUGH;
        *course = course.again(line);
        self.trust = if !jumped && !was_lost && near { Fit::Rough } else { Fit::Guessed };
    }

    /// Something is missing in one of the two, or that place was tuned anew. Forgets
    /// the line but not how far the tunings are apart, unless `tuned`. The old line stays
    /// as a guess.
    pub fn jumped(&mut self, tuned: bool) {
        self.pending = None;
        self.lost = Some(0);
        self.jumped = true;
        self.guessed_since = false;
        self.searched = 0;
        self.missed = 0;
        self.tuning_known &= !tuned;
        self.trust = Fit::Guessed;
        self.due = 0;
    }

    /// What is believed now, with the drift that several searches showed. None before any
    /// guess. It can change with any call here, so ask for it with every block.
    pub fn line(&self) -> Option<Line> {
        let course = self.course.filter(|_| !(self.jumped && self.guessed_since));
        course.map(|c| c.line()).or(self.guess)
    }

    /// [`Fit::Guessed`] at most until two searches agreed. The longer none confirms the
    /// line, as in a pause, the further it may be off by a drift that isn't known exactly.
    /// Once that can be more than 4 ms, [`Fit::Close`] becomes [`Fit::Rough`], until
    /// the next search that finds it. The line itself goes on.
    pub fn fit(&self) -> Fit {
        match self.course {
            None if self.guess.is_none() => Fit::Missing,
            Some(course) if self.lost.is_none() => {
                let sure = if course.doubt(self.newest) <= CLOSE { Fit::Close } else { Fit::Rough };
                self.trust.min(sure)
            }
            _ => Fit::Guessed,
        }
    }
}
