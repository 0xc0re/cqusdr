//! Turns "the n-th sample we were given" into a position in the raw signal.

use cq_proto::At;

/// A jump larger than this between two pushes means samples are missing.
const GAP_S: f64 = 0.05;

/// The contract gives the position of each block but not the raw sample rate,
/// so unless the rate is known the clock measures it from successive blocks.
#[derive(Debug, Clone)]
pub struct Clock {
    input_rate: f64,
    known_ratio: Option<f64>,
    ratio: Option<f64>,
    first: Option<(At, u64)>,
    last: Option<(At, u64)>,
    count: u64,
}

impl Clock {
    /// `raw_rate` is the sample rate of the capture, when the caller knows it.
    pub fn new(input_rate: u32, raw_rate: Option<u32>) -> Self {
        let known_ratio = raw_rate.map(|r| f64::from(r) / f64::from(input_rate));
        Self { input_rate: input_rate.into(), known_ratio, ratio: known_ratio, first: None, last: None, count: 0 }
    }

    /// Record a block of `n` samples starting at `at`. Returns false when it does
    /// not follow the previous one; counting then starts again from zero.
    pub fn advance(&mut self, at: At, n: usize) -> bool {
        let follows = self.follows(at);
        if !follows {
            if self.last.is_some_and(|(l, _)| l.epoch != at.epoch) {
                self.ratio = self.known_ratio;
            }
            self.first = None;
            self.count = 0;
        }
        match self.first {
            None => self.first = Some((at, self.count)),
            Some((first, index)) if self.known_ratio.is_none() && self.count > index => {
                self.ratio = Some((at.sample - first.sample) as f64 / (self.count - index) as f64);
            }
            _ => {}
        }
        self.last = Some((at, self.count));
        self.count += n as u64;
        follows
    }

    fn follows(&self, at: At) -> bool {
        let Some((last, index)) = self.last else { return true };
        if at.epoch != last.epoch || at.sample < last.sample {
            return false;
        }
        let Some(ratio) = self.ratio else { return true };
        let expected = (self.count - index) as f64 * ratio;
        ((at.sample - last.sample) as f64 - expected).abs() <= GAP_S * self.input_rate * ratio
    }

    /// Position of an input sample, counted from the last start.
    pub fn at(&self, index: f64) -> At {
        let Some((last, last_index)) = self.last else { return At { epoch: 0, sample: 0 } };
        let moved = (index - last_index as f64) * self.ratio.unwrap_or(0.0);
        At { epoch: last.epoch, sample: (last.sample as f64 + moved).max(0.0) as u64 }
    }

    /// Input samples counted since the last start.
    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn reset(&mut self) {
        self.first = None;
        self.last = None;
        self.count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(sample: u64) -> At {
        At { epoch: 1, sample }
    }

    #[test]
    fn learns_the_raw_rate_from_blocks() {
        let mut c = Clock::new(12_000, None);
        assert!(c.advance(at(1_000_000), 1200));
        assert_eq!(c.at(600.0), at(1_000_000));
        assert!(c.advance(at(1_050_000), 1200));
        assert_eq!(c.at(600.0), at(1_025_000));
        assert_eq!(c.at(2400.0), at(1_100_000));
    }

    #[test]
    fn notices_gaps_and_band_changes() {
        let mut c = Clock::new(12_000, Some(500_000));
        assert!(c.advance(at(0), 12_000));
        assert!(!c.advance(at(600_000), 12_000));
        assert_eq!(c.at(0.0), at(600_000));
        assert!(!c.advance(At { epoch: 2, sample: 1_100_000 }, 10));
    }
}
