//! The part of the band one browser asked to see.

use cq_proto::Epoch;

const MAX_COLUMNS: u16 = 4096;
const MIN_WIDTH_HZ: f64 = 100.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    low_hz: f64,
    high_hz: f64,
    columns: u16,
}

impl View {
    pub fn new(low_hz: f64, high_hz: f64, columns: u16) -> Option<Self> {
        let fine = low_hz.is_finite()
            && high_hz.is_finite()
            && high_hz - low_hz >= MIN_WIDTH_HZ
            && (1..=MAX_COLUMNS).contains(&columns);
        fine.then_some(Self { low_hz, high_hz, columns })
    }

    /// The part of this view the radio can hear, or all of it after a band
    /// change left the view somewhere else.
    pub fn edges(&self, epoch: &Epoch) -> (f64, f64) {
        let half = f64::from(epoch.rate) / 2.0;
        let (low, high) = (epoch.center_hz - half, epoch.center_hz + half);
        let edges = (self.low_hz.max(low), self.high_hz.min(high));
        if edges.1 - edges.0 >= MIN_WIDTH_HZ { edges } else { epoch.usable_hz() }
    }

    pub fn columns(&self) -> u16 {
        self.columns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPOCH: Epoch = Epoch { id: 1, center_hz: 10_000.0, rate: 1000, started_ms: 0 };

    #[test]
    fn views_are_kept_inside_the_capture() {
        let edges = |low, high| View::new(low, high, 8).expect("valid").edges(&EPOCH);
        assert_eq!(edges(9_900.0, 10_200.0), (9_900.0, 10_200.0));
        assert_eq!(edges(0.0, 1e12), (9500.0, 10_500.0));
        assert_eq!(edges(1.0, 200.0), EPOCH.usable_hz());
    }

    #[test]
    fn hostile_views_are_refused() {
        for (low, high, columns) in
            [(f64::NAN, 1.0, 9), (0.0, f64::INFINITY, 9), (9.0, 1.0, 9), (0.0, 1e6, 0), (0.0, 1e6, 60_000)]
        {
            assert_eq!(View::new(low, high, columns), None);
        }
    }
}
