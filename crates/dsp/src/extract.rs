//! Cutting one channel out of a block: pick bins, filter, small inverse FFT.

use crate::{
    BLOCKS_PER_SECOND, DspError,
    channelizer::{BIN_HZ, Block},
    fft::Transform,
    filter::{HALF_TRANSITION_HZ, band_pass},
};
use cq_proto::{At, Iq};
use num_complex::Complex64;
use std::f64::consts::TAU;

/// Moves one frequency to zero and brings the sample rate down.
#[derive(Clone)]
pub struct Extractor {
    out_rate: u32,
    /// Nearest bin to the tuned frequency, counted from the center.
    bin: i64,
    /// What is left after moving by whole bins.
    rest_hz: f64,
    gains: Vec<f32>,
    inverse: Transform,
    work: Vec<Iq>,
}

impl Extractor {
    /// `offset_hz` is measured from the center of the capture. The passband is
    /// clamped to what `out_rate` can carry.
    pub fn new(rate: u32, offset_hz: f64, out_rate: u32, low_hz: f64, high_hz: f64) -> Result<Self, DspError> {
        if out_rate > rate {
            return Err(DspError::BadOutputRate(out_rate));
        }
        Self::wide(offset_hz, out_rate, low_hz, high_hz)
    }

    /// The same without asking whether the capture can fill `out_rate`.
    pub(crate) fn wide(offset_hz: f64, out_rate: u32, low_hz: f64, high_hz: f64) -> Result<Self, DspError> {
        if !out_rate.is_multiple_of(100) || out_rate == 0 {
            return Err(DspError::BadOutputRate(out_rate));
        }
        let len = (out_rate / BLOCKS_PER_SECOND * 2) as usize;
        let edge = (f64::from(out_rate) / 2.0 - HALF_TRANSITION_HZ).max(f64::from(out_rate) / 4.0);
        let low = low_hz.clamp(-edge, edge - 50.0);
        let high = high_hz.clamp(low + 50.0, edge);
        let bin = (offset_hz / BIN_HZ).round();
        let rest_hz = offset_hz - bin * BIN_HZ;
        Ok(Self {
            out_rate,
            bin: bin as i64,
            rest_hz,
            gains: band_pass(len, f64::from(out_rate), low + rest_hz, high + rest_hz),
            inverse: Transform::inverse(len),
            work: vec![Iq::default(); len],
        })
    }

    /// The same filter elsewhere. `offset_hz` must be a whole number of bins away.
    pub(crate) fn at(&self, offset_hz: f64) -> Self {
        Self { bin: self.bin + (offset_hz / BIN_HZ).round() as i64, ..self.clone() }
    }

    pub fn out_rate(&self) -> u32 {
        self.out_rate
    }

    /// Append 20 ms of the channel. The first sample belongs exactly at `block.at()`.
    pub fn run(&mut self, block: &Block, out: &mut Vec<Iq>) {
        let bins = block.bins();
        let n = bins.len() as i64;
        let len = self.work.len();
        let half = len / 2;
        // Frequencies beyond the capture are silent; they must not wrap around.
        for (i, (w, g)) in self.work.iter_mut().zip(&self.gains).enumerate() {
            let k = self.bin + if i < half { i as i64 } else { i as i64 - len as i64 };
            *w = if (-n / 2..n / 2).contains(&k) { bins[k.rem_euclid(n) as usize] * *g } else { Iq::default() };
        }
        self.inverse.run(&mut self.work);

        // The mixer's phase follows from the absolute position alone.
        let start = (i128::from(block.at().sample) - i128::from(n / 4)).rem_euclid(i128::from(n));
        let whole = (i128::from(self.bin) * start).rem_euclid(i128::from(n)) as f64 / n as f64;
        let rest = (self.rest_hz * block.at().sample as f64 / f64::from(block.rate())).fract();
        let first = Complex64::from_polar(1.0 / n as f64, -TAU * (whole + rest));
        let step = Complex64::from_polar(1.0, -TAU * self.rest_hz / f64::from(self.out_rate));
        let mut turn = first;
        out.extend(self.work[len / 4..len / 4 + half].iter().map(|s| {
            let t = Iq::new(turn.re as f32, turn.im as f32);
            turn *= step;
            s * t
        }));
    }
}

/// Raw signal around one frequency, for decoders that want it unprocessed.
pub struct IqTap {
    extractor: Extractor,
}

impl IqTap {
    /// `out_rate` must be a multiple of 100. The signal is flat to 110 Hz short
    /// of each edge, or 45 percent of `out_rate` if that is less.
    pub fn new(rate: u32, center_hz: f64, freq_hz: f64, out_rate: u32) -> Result<Self, DspError> {
        let offset = freq_hz - center_hz;
        if !offset.is_finite() || offset.abs() > f64::from(rate) / 2.0 {
            return Err(DspError::OutOfBand(freq_hz));
        }
        let edge = f64::from(out_rate) * 0.45;
        Ok(Self { extractor: Extractor::new(rate, offset, out_rate, -edge, edge)? })
    }

    /// The same, but silent outside these offsets, so that nothing next door can
    /// be decoded by mistake.
    pub fn between(
        rate: u32,
        center_hz: f64,
        freq_hz: f64,
        out_rate: u32,
        low_hz: f64,
        high_hz: f64,
    ) -> Result<Self, DspError> {
        Self::new(rate, center_hz, freq_hz, out_rate)?;
        Ok(Self { extractor: Extractor::new(rate, freq_hz - center_hz, out_rate, low_hz, high_hz)? })
    }

    /// Append 20 ms of samples; returns the position of the first one.
    pub fn process(&mut self, block: &Block, out: &mut Vec<Iq>) -> At {
        self.extractor.run(block, out);
        block.at()
    }
}

/// Raw signal for another program, at the rate that program wants. Where it looks
/// beyond the capture there is silence. Tuning is cheap, so it can follow a hand.
pub struct ShiftedIq {
    center_hz: f64,
    extractor: Extractor,
}

impl ShiftedIq {
    /// `out_rate` must be a multiple of 100 up to 20000000, and may be more than the capture's.
    pub fn new(center_hz: f64, freq_hz: f64, out_rate: u32) -> Result<Self, DspError> {
        if out_rate > 20_000_000 {
            return Err(DspError::BadOutputRate(out_rate));
        }
        let half = f64::from(out_rate) / 2.0;
        let mut shifted = Self { center_hz, extractor: Extractor::wide(0.0, out_rate, -half, half)? };
        shifted.tune(freq_hz);
        Ok(shifted)
    }

    /// Anything that is no frequency becomes the center.
    pub fn tune(&mut self, freq_hz: f64) {
        let offset_hz = if freq_hz.is_finite() { (freq_hz - self.center_hz).clamp(-1e12, 1e12) } else { 0.0 };
        // The filter is as wide as the output, so it needn't move along.
        let bin = (offset_hz / BIN_HZ).round();
        (self.extractor.bin, self.extractor.rest_hz) = (bin as i64, offset_hz - bin * BIN_HZ);
    }

    /// Append 20 ms of samples.
    pub fn process(&mut self, block: &Block, out: &mut Vec<Iq>) {
        self.extractor.run(block, out);
    }
}
