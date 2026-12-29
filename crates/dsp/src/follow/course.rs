//! Where the other sound is, from many searches that are each a little off: an estimate
//! of place and drift that knows how far wrong it may be (a Kalman filter).

use crate::lineup::{Line, RATE};

/// How far off a single search is, in samples, when each second has another that shares
/// most of its sound with the last: 1.5 ms.
const SEARCH: f64 = 0.0015 * RATE as f64;
/// Difference of two clocks before anything is known.
const CLOCKS: f64 = 50e-6;
/// What the place moves by itself in a second, as when another path gets stronger: 0.04 ms.
const WANDERS: f64 = 0.00004 * RATE as f64;
/// And the drift, as when a radio gets warm.
const WARMS: f64 = 0.1e-6;
/// The first searches count alike for the tuning, later ones at least this much.
const LEAST_PART: f64 = 0.1;

#[derive(Debug, Clone, Copy)]
pub struct Course {
    line: Line,
    /// Variances of place and drift, and what they have in common.
    place: f64,
    drift: f64,
    both: f64,
    /// Searches that the tuning is the average of.
    searches: f64,
}

impl Course {
    pub fn new(found: Line) -> Self {
        let line = Line { drift: 0.0, ..found };
        Self { line, place: SEARCH * SEARCH, drift: CLOCKS * CLOCKS, both: 0.0, searches: 1.0 }
    }

    /// The other place is somewhere else now, but its clock is the same.
    pub fn again(&self, found: Line) -> Self {
        let line = Line { drift: self.line.drift, ..found };
        Self { line, drift: self.drift, ..Self::new(found) }
    }

    pub fn line(&self) -> Line {
        self.line
    }

    fn seconds_to(&self, ours: u64) -> f64 {
        (ours as f64 - self.line.ours as f64) / f64::from(RATE)
    }

    /// Variance of the place at another moment.
    fn place_at(&self, ours: u64) -> f64 {
        let samples = ours as f64 - self.line.ours as f64;
        let wandered = WANDERS * WANDERS * self.seconds_to(ours).abs();
        self.place + 2.0 * samples * self.both + samples * samples * self.drift + wandered
    }

    /// How many samples it may be off by then, 19 times out of 20.
    pub fn doubt(&self, ours: u64) -> f64 {
        2.0 * self.place_at(ours).max(0.0).sqrt()
    }

    /// How many samples later than expected this is.
    pub fn off(&self, found: &Line) -> f64 {
        found.theirs - self.line.theirs_at(found.ours)
    }

    /// Take in what another search found.
    pub fn learn(&mut self, found: &Line) {
        let samples = found.ours as f64 - self.line.ours as f64;
        let off = self.off(found);
        let place = self.place_at(found.ours);
        let both = self.both + samples * self.drift;
        let drift = self.drift + WARMS * WARMS * self.seconds_to(found.ours).abs();
        let all = place + SEARCH * SEARCH;
        self.searches += 1.0;
        self.line = Line {
            ours: found.ours,
            theirs: self.line.theirs_at(found.ours) + off * place / all,
            tuning_hz: self.line.tuning_hz
                + (found.tuning_hz - self.line.tuning_hz) * (1.0 / self.searches).max(LEAST_PART),
            drift: self.line.drift + off * both / all,
        };
        self.place = place * SEARCH * SEARCH / all;
        self.both = both * SEARCH * SEARCH / all;
        self.drift = drift - both * both / all;
    }
}
