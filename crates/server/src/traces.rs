//! The places one browser asked to see fine traces of.

use cq_proto::{MOST_TRACES, message::TraceSpot};
use std::sync::Arc;

/// Above what any radio receives.
const HIGHEST_HZ: f64 = 1e12;
const NARROWEST_HZ: f32 = 50.0;
const WIDEST_HZ: f32 = 4000.0;

/// At least one of them, and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Spots {
    serial: u32,
    spots: Arc<[TraceSpot]>,
}

impl Spots {
    /// None if there are none, which ends them. The error is for the browser.
    pub fn new(serial: u32, spots: Vec<TraceSpot>) -> Result<Option<Self>, String> {
        if spots.len() > MOST_TRACES {
            return Err(format!("{} traces were asked for; at most {MOST_TRACES} are drawn at once.", spots.len()));
        }
        for (n, TraceSpot { freq_hz, width_hz }) in (1..).zip(&spots) {
            if !(0.0..=HIGHEST_HZ).contains(freq_hz) {
                return Err(format!("Trace {n} is at {freq_hz:e} Hz; it must be from 0 to {HIGHEST_HZ:e} Hz."));
            }
            if !(NARROWEST_HZ..=WIDEST_HZ).contains(width_hz) {
                return Err(format!(
                    "Trace {n} is {width_hz} Hz wide; it must be from {NARROWEST_HZ} to {WIDEST_HZ} Hz."
                ));
            }
        }
        Ok((!spots.is_empty()).then(|| Self { serial, spots: spots.into() }))
    }

    pub fn serial(&self) -> u32 {
        self.serial
    }

    pub fn spots(&self) -> &[TraceSpot] {
        &self.spots
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(spots: &[(f64, f32)]) -> Result<Option<Spots>, String> {
        Spots::new(
            1,
            spots.iter().map(|(freq_hz, width_hz)| TraceSpot { freq_hz: *freq_hz, width_hz: *width_hz }).collect(),
        )
    }

    #[test]
    fn hostile_places_are_refused_with_the_reason() {
        assert_eq!(made(&[]), Ok(None));
        assert!(made(&[(7e6, 50.0), (0.0, 4000.0)]).is_ok_and(|s| s.is_some_and(|s| s.spots().len() == 2)));
        assert!(made(&[(7e6, 100.0); MOST_TRACES]).is_ok());
        let why = |spots: &[(f64, f32)]| made(spots).expect_err("refused");
        assert_eq!(why(&[(7e6, 100.0); 33]), "33 traces were asked for; at most 32 are drawn at once.");
        assert_eq!(why(&[(7e6, 100.0), (7e6, 4001.0)]), "Trace 2 is 4001 Hz wide; it must be from 50 to 4000 Hz.");
        assert_eq!(why(&[(-1.0, 100.0)]), "Trace 1 is at -1e0 Hz; it must be from 0 to 1e12 Hz.");
        for (freq_hz, width_hz) in [
            (f64::NAN, 100.0),
            (f64::INFINITY, 100.0),
            (1e308, 100.0),
            (7e6, f32::NAN),
            (7e6, f32::INFINITY),
            (7e6, 0.0),
        ] {
            assert!(made(&[(freq_hz, width_hz)]).is_err(), "{freq_hz} {width_hz}");
        }
    }
}
