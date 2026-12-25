//! The radios that are on, as other programs hear them. A program knows only
//! frequencies, so each is served by the radio that hears the one it wants.

use crate::{bands::Bands, limits::RadioNumber, lock, parts::Radio, tuner::Tuner};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};

#[derive(Clone)]
pub struct Ear {
    pub number: RadioNumber,
    pub radio: Arc<dyn Radio>,
    pub bands: Arc<Bands>,
    pub well: Arc<AtomicBool>,
}

impl Ear {
    pub fn of(tuner: &Tuner) -> Self {
        let (radio, bands) = (tuner.bench.radio.clone(), tuner.bands.clone());
        Self { number: tuner.number, radio, bands, well: tuner.well.clone() }
    }

    /// How far this frequency is from what the radio hears, 0 if it is inside.
    fn away(&self, hz: f64) -> f64 {
        let (low, high) = self.radio.epoch().usable_hz();
        (low - hz).max(hz - high).max(0.0)
    }
}

#[derive(Default)]
pub struct Ears(Mutex<Vec<Ear>>);

impl Ears {
    pub fn set(&self, ears: Vec<Ear>) {
        *lock(&self.0) = ears;
    }

    pub fn count(&self) -> usize {
        lock(&self.0).len()
    }

    /// Those with these numbers first, in that order, then the others.
    pub fn from(&self, first: &[RadioNumber]) -> Vec<Ear> {
        let mut all = lock(&self.0).clone();
        all.sort_by_key(|e| first.iter().position(|n| *n == e.number).unwrap_or(first.len()));
        all
    }

    /// The one to hear this frequency with, or the nearest one. Where several
    /// hear it, the one that was used before.
    pub fn best(&self, hz: Option<f64>, before: Option<RadioNumber>) -> Option<Ear> {
        let all = lock(&self.0).clone();
        let rank = |e: &Ear| (!e.well.load(Relaxed), hz.map_or(0.0, |hz| e.away(hz)), before != Some(e.number));
        all.into_iter()
            .map(|e| (rank(&e), e))
            .min_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(_, e)| e)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{bands::News, parts::stand_in::SimRadio};
    use std::time::Duration;

    pub fn ear(number: RadioNumber, center_hz: f64) -> Ear {
        let radio = Arc::new(SimRadio::tones(center_hz, 96_000, &[], Duration::from_secs(1)));
        let bands = Arc::new(Bands::new(vec![], radio.epoch(), News::default()));
        Ear { number, radio, bands, well: Arc::new(AtomicBool::new(true)) }
    }

    #[test]
    fn each_frequency_is_heard_by_the_radio_that_has_it() {
        let ears = Ears::default();
        assert!(ears.best(Some(7e6), None).is_none());
        ears.set(vec![ear(1, 3.7e6), ear(2, 7.1e6), ear(3, 7.1e6)]);
        let best = |hz, before| ears.best(hz, before).expect("a radio").number;
        assert_eq!((best(Some(3.71e6), None), best(Some(7.11e6), None)), (1, 2));
        assert_eq!(best(Some(7.11e6), Some(3)), 3, "no change without need");
        assert_eq!(best(Some(7.11e6), Some(1)), 2);
        assert_eq!((best(None, None), best(None, Some(2))), (1, 2));
        assert_eq!(best(Some(14e6), Some(1)), 2, "none has it, and this is the nearest");
        lock(&ears.0)[1].well.store(false, Relaxed);
        assert_eq!(best(Some(7.11e6), Some(2)), 3, "its radio is in trouble");
        assert_eq!(ears.from(&[3, 9]).iter().map(|e| e.number).collect::<Vec<_>>(), [3, 1, 2]);
    }
}
