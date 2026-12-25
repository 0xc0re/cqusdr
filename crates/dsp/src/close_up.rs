//! The picture of one receiver's own signal, much finer than the view of the band.

use crate::{DspError, channelizer::Block, spectrum::Spectrum};
use cq_proto::{Epoch, RxSpec, frame::Kind};

/// Enough for every pixel of a large window.
const COLUMNS: u16 = 512;
/// Narrow modes are shown with something around them.
const NARROWEST_HZ: f64 = 6_000.0;
/// Width of the picture against that of the filter. A window shows about half
/// of it, so there is something to show when someone tunes along.
const WIDER: f64 = 3.6;

/// Follows a receiver as it is tuned. Designing a new picture takes time and
/// starts empty, so it keeps the old one while that still covers the window.
pub struct CloseUp {
    epoch: Epoch,
    middle_hz: f64,
    width_hz: f64,
    spectrum: Spectrum,
}

impl CloseUp {
    pub fn new(epoch: &Epoch, spec: &RxSpec) -> Result<Self, DspError> {
        let (middle_hz, width_hz) = wanted(spec);
        let (low_hz, high_hz) = (middle_hz - width_hz / 2.0, middle_hz + width_hz / 2.0);
        Ok(Self { epoch: *epoch, middle_hz, width_hz, spectrum: Spectrum::new(epoch, low_hz, high_hz, COLUMNS)? })
    }

    pub fn follow(&mut self, spec: &RxSpec) -> Result<(), DspError> {
        let (middle_hz, width_hz) = wanted(spec);
        let covered = (middle_hz - self.middle_hz).abs() + width_hz / 4.0 <= self.width_hz / 2.0;
        if !covered || self.width_hz > 1.6 * width_hz {
            *self = Self::new(&self.epoch, spec)?;
        }
        Ok(())
    }

    /// Append one complete frame to `out` if a row is due, and say whether it did.
    pub fn process(&mut self, block: &Block, out: &mut Vec<u8>) -> bool {
        let start = out.len();
        let ready = self.spectrum.process(block, out);
        if ready {
            out[start] = Kind::CloseUp as u8;
        }
        ready
    }
}

/// Middle and width.
fn wanted(spec: &RxSpec) -> (f64, f64) {
    let (low, high) = (f64::from(spec.low_hz), f64::from(spec.high_hz));
    (spec.freq_hz + (low + high) / 2.0, ((high - low) * WIDER).max(NARROWEST_HZ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::Mode;

    #[test]
    fn keeps_its_picture_during_small_steps_only() {
        let epoch = Epoch { id: 1, center_hz: 3_750_000.0, rate: 500_000, started_ms: 0 };
        let at = |hz: f64| RxSpec::new(hz, Mode::Lsb);
        let mut c = CloseUp::new(&epoch, &at(3_700_000.0)).expect("on the band");
        let middle = c.middle_hz;
        c.follow(&at(3_701_500.0)).expect("on the band");
        assert_eq!(c.middle_hz, middle);
        c.follow(&at(3_706_000.0)).expect("on the band");
        assert_eq!(c.middle_hz, middle + 6_000.0);
        c.follow(&RxSpec { low_hz: -5900.0, ..at(3_706_000.0) }).expect("on the band");
        assert!(c.width_hz > 20_000.0);
        c.follow(&at(3_706_000.0)).expect("on the band");
        assert!(c.width_hz < 10_000.0);
    }
}
