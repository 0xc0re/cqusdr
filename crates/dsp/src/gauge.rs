//! How strong a channel is compared with the noise around it, and the gate
//! that silences the gaps between transmissions.

use crate::channelizer::{BIN_HZ, Block, NOISE_BINS};
use cq_proto::{Mode, RxSpec};

/// Blocks until louder noise is believed.
const LASTING: u32 = 25;

/// Strength of one channel. The noise level comes from the quiet bins around
/// it, so it is known at once and doesn't depend on the station pausing.
#[derive(Clone)]
pub struct Gauge {
    mode: Mode,
    pass: (i64, i64),
    around: (i64, i64),
    /// Which share of the bins around the channel is surely noise.
    quiet_share: f32,
    bins: Vec<f32>,
    /// Mean power per bin.
    noise: Option<f32>,
    /// Blocks in a row that were much louder than that.
    louder_for: u32,
    signal: f32,
}

impl Gauge {
    pub fn new(rate: u32, center_hz: f64, spec: &RxSpec) -> Self {
        let offset = spec.freq_hz - center_hz;
        let bin = |hz: f64| (hz / BIN_HZ).round() as i64;
        let edge = bin(f64::from(rate) * 0.45);
        let pass = (bin(offset + f64::from(spec.low_hz)), bin(offset + f64::from(spec.high_hz)));
        let pass = (pass.0, pass.1.max(pass.0 + 1));
        let reach = if spec.mode == Mode::Wfm { bin(500_000.0) } else { bin(10_000.0).max(2 * (pass.1 - pass.0)) };
        let middle = (pass.0 + pass.1) / 2;
        let low = (middle - reach).clamp(-edge, edge - 100);
        let around = (low, (middle + reach).clamp(low + 100, edge));
        // A broadcast FM station can fill nearly all of the capture.
        let quiet_share = if spec.mode == Mode::Wfm { 0.05 } else { 0.25 };
        Self { mode: spec.mode, pass, around, quiet_share, bins: Vec::new(), noise: None, louder_for: 0, signal: 0.0 }
    }

    pub fn update(&mut self, block: &Block) {
        let noise = self.share(block, self.around, self.quiet_share);
        // Power of noise bins is spread exponentially, which gives the mean.
        let noise = noise / -(1.0 - self.quiet_share).ln();
        self.noise = Some(self.settle(noise));

        let signal = match self.mode {
            // Speech fills most of the passband; a lone whistle must not count.
            Mode::Usb | Mode::Lsb => self.share(block, self.pass, 0.75) / -(0.25_f32).ln(),
            _ => self.mean(block),
        };
        // FM must notice the end of a carrier before its noise is heard, and its
        // passband is wide enough for a steady reading.
        let fm = matches!(self.mode, Mode::Fm | Mode::Wfm);
        self.signal += (signal - self.signal) * if fm { 1.0 } else { 0.35 };
    }

    /// The new noise level, given a fresh reading.
    fn settle(&mut self, now: f32) -> f32 {
        let Some(before) = self.noise else { return now.max(1e-20) };
        self.louder_for = if now > 2.0 * before { self.louder_for.saturating_add(1) } else { 0 };
        // A crash of static is no new noise level: until it has lasted, move only a little.
        let most = if self.louder_for > LASTING { f32::MAX } else { 1.03 * before };
        (before + (now - before) * 0.05).min(most).max(1e-20)
    }

    fn share(&mut self, block: &Block, (low, high): (i64, i64), share: f32) -> f32 {
        self.bins.clear();
        // A sample of a very wide range tells as much as all of it.
        let step = ((high - low) / 800).max(1);
        self.bins.extend((low..high).step_by(step as usize).map(|k| block.power_at(k)));
        let i = ((self.bins.len() - 1) as f32 * share) as usize;
        *self.bins.select_nth_unstable_by(i, f32::total_cmp).1
    }

    fn mean(&self, block: &Block) -> f32 {
        let (low, high) = self.pass;
        (low..high).map(|k| block.power_at(k)).sum::<f32>() / (high - low) as f32
    }

    /// Signal plus noise over noise, in dB.
    pub fn snr_db(&self) -> f32 {
        10.0 * (self.signal / self.noise.unwrap_or(1.0)).max(1e-3).log10()
    }

    /// Strength in the passband, in dB below full scale.
    pub fn level_db(&self) -> f32 {
        10.0 * (self.signal * self.pass_bins()).max(1e-20).log10()
    }

    /// Loudness of the noise after demodulation.
    pub fn audio_noise(&self) -> f32 {
        let noise = self.noise.unwrap_or(1e-20);
        match self.mode {
            Mode::Fm | Mode::Wfm => {
                // Not much left to tell once the carrier sinks into the noise.
                let carrier = (self.signal - noise).max(noise) * self.pass_bins();
                fm_hiss(self.mode) * (noise / (NOISE_BINS * BIN_HZ as f32) / carrier).sqrt()
            }
            _ => (noise * self.pass_bins() / 2.0).sqrt(),
        }
    }

    fn pass_bins(&self) -> f32 {
        (self.pass.1 - self.pass.0) as f32 / NOISE_BINS
    }
}

/// How loud FM hisses for noise of 1 per hertz beside a carrier of 1. It grows with
/// the pitch until the treble cut of the demodulator holds it level.
fn fm_hiss(mode: Mode) -> f32 {
    // Corner and gain of that cut, highest pitch, and the swing that reads as 1.
    let (corner, gain, top, full) =
        if mode == Mode::Wfm { (2122.0, 1.0, 17_000.0, 75_000.0) } else { (300.0, 3.48, 5500.0, 5000.0) };
    let (corner, top): (f32, f32) = (corner, top);
    corner * gain / full * (top - corner * (top / corner).atan()).sqrt()
}

/// Opens as soon as a signal rises above the noise and stays open through short pauses.
#[derive(Clone)]
pub struct Gate {
    open_for: u32,
    gain: f32,
}

impl Gate {
    pub fn new() -> Self {
        Self { open_for: 0, gain: 0.0 }
    }

    /// Decide once per block.
    pub fn update(&mut self, mode: Mode, snr_db: f32) {
        let fm = matches!(mode, Mode::Fm | Mode::Wfm);
        // FM falls into loud noise when the carrier goes, so it can't wait long.
        let (open_db, hold_db, hang) = if fm { (6.0, 4.0, 2) } else { (3.0, 2.0, 40) };
        if snr_db > open_db || (self.open_for > 0 && snr_db > hold_db) {
            self.open_for = hang;
        } else {
            self.open_for = self.open_for.saturating_sub(1);
        }
    }

    pub fn is_open(&self) -> bool {
        self.open_for > 0
    }

    pub fn run(&mut self, active: bool, audio: &mut [f32], side: &mut [f32], rate: u32) {
        let open = !active || self.is_open();
        if open && self.gain == 1.0 {
            return;
        }
        let step = if open { 1.0 / (0.01 * rate as f32) } else { -1.0 / (0.04 * rate as f32) };
        let from = self.gain;
        for channel in [side, audio] {
            self.gain = from;
            for x in channel {
                self.gain = (self.gain + step).clamp(0.0, 1.0);
                *x *= self.gain;
            }
        }
    }
}
