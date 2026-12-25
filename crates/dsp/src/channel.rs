//! One receiver: channel filter, demodulator, listening aids and gate.

use crate::{
    CW_PITCH_HZ, DspError,
    channelizer::Block,
    demod::{Demod, delay},
    extract::Extractor,
    gauge::{Gate, Gauge},
    listen::Listen,
};
use cq_proto::{At, Iq, Mode, RxSpec};
use std::f32::consts::PI;

/// Filter and demodulator for one set of settings.
struct Path {
    offset_hz: f64,
    extractor: Extractor,
    demod: Demod,
    iq: Vec<Iq>,
    work: Vec<f32>,
}

impl Path {
    fn new(rate: u32, center_hz: f64, spec: &RxSpec, audio_rate: u32, flat: bool) -> Result<Self, DspError> {
        let iq_rate = check(rate, center_hz, spec, audio_rate)?;
        let (mut low, mut high) = (f64::from(spec.low_hz), f64::from(spec.high_hz));
        let mut offset_hz = spec.freq_hz - center_hz;
        if spec.mode == Mode::Cw {
            offset_hz -= CW_PITCH_HZ;
            // Below zero pitch the other side would fold back into the sound.
            low = (low + CW_PITCH_HZ).max(50.0);
            high = (high + CW_PITCH_HZ).max(low + 50.0);
        }
        Ok(Self {
            offset_hz,
            extractor: Extractor::new(rate, offset_hz, iq_rate, low, high)?,
            demod: Demod::new(spec.mode, iq_rate, audio_rate, flat),
            iq: Vec::new(),
            work: Vec::new(),
        })
    }

    fn run(&mut self, block: &Block, out: &mut Vec<f32>) {
        self.iq.clear();
        self.extractor.run(block, &mut self.iq);
        self.demod.run(block, self.offset_hz, &self.iq, &mut self.work, out);
    }
}

/// Whether these settings are possible, and the sample rate they need before
/// demodulation. Cheap, unlike designing the filters.
fn check(rate: u32, center_hz: f64, spec: &RxSpec, audio_rate: u32) -> Result<u32, DspError> {
    if !spec.is_valid() {
        return Err(DspError::BadSpec);
    }
    let (offset_hz, half) = (spec.freq_hz - center_hz, f64::from(rate) / 2.0);
    if offset_hz + f64::from(spec.low_hz) < -half || offset_hz + f64::from(spec.high_hz) > half {
        return Err(DspError::OutOfBand(spec.freq_hz));
    }
    let iq_rate = iq_rate(rate, spec, audio_rate)?;
    if iq_rate > rate { Err(DspError::BadOutputRate(iq_rate)) } else { Ok(iq_rate) }
}

/// About how many microseconds one 20 ms block of a [`Channel`] and its close-up take
/// with every listening aid on, measured on a Ryzen 5800X. For deciding how many fit.
pub fn cost_us(spec: &RxSpec) -> u32 {
    let audio_rate = spec.mode.audio_rate();
    // The capture may allow less, so this is the most it can be.
    let iq_rate = iq_rate(u32::MAX, spec, audio_rate).unwrap_or(audio_rate);
    // Most of the work happens in another program.
    if spec.mode.is_digital() {
        return if spec.mode.is_hd_radio() || spec.mode == Mode::Dab { 600 } else { 160 };
    }
    let lock_on = if spec.mode == Mode::Sam { 30 } else { 0 };
    audio_rate / 480 + iq_rate / 1000 + lock_on + 10
}

/// Modes that measure size or angle need room for more than the audio band.
fn iq_rate(rate: u32, spec: &RxSpec, audio_rate: u32) -> Result<u32, DspError> {
    if !(4_000..=48_000).contains(&audio_rate) || !audio_rate.is_multiple_of(100) {
        return Err(DspError::BadOutputRate(audio_rate));
    }
    if matches!(spec.mode, Mode::Usb | Mode::Lsb | Mode::Cw) {
        return Ok(audio_rate);
    }
    let reach = spec.low_hz.abs().max(spec.high_hz.abs());
    let wanted = ((2.2 * reach + 240.0) / audio_rate as f32).ceil() as u32;
    let factor = wanted.max(2).min(rate / audio_rate);
    if factor < 2 { Err(DspError::BadOutputRate(audio_rate)) } else { Ok(audio_rate * factor) }
}

/// Keeps track of positions: hides the first samples, which are only filter
/// delay, and says where the rest belongs.
struct Clock {
    delay: usize,
    skip: usize,
    expected: Option<At>,
}

impl Clock {
    fn new(delay: usize) -> Self {
        Self { delay, skip: delay, expected: None }
    }

    /// True when `block` doesn't follow on the last one.
    fn jumped(&mut self, block: &Block) -> bool {
        let at = block.at();
        let jumped = self.expected.is_some_and(|e| e != at);
        self.expected = Some(At { sample: at.sample + block.len() as u64, ..at });
        jumped
    }

    /// Move the usable part of `audio` to `out`.
    fn deliver(&mut self, block: &Block, audio: &[f32], audio_rate: u32, out: &mut Vec<f32>) -> Option<At> {
        let skip = self.skip.min(audio.len());
        self.skip -= skip;
        if skip == audio.len() {
            return None;
        }
        out.extend_from_slice(&audio[skip..]);
        let back = (self.delay - skip) as f64 * f64::from(block.rate()) / f64::from(audio_rate);
        Some(At { sample: block.at().sample.saturating_sub(back.round() as u64), ..block.at() })
    }
}

/// A receiver for listening.
pub struct Channel {
    rate: u32,
    center_hz: f64,
    spec: RxSpec,
    path: Path,
    gauge: Gauge,
    /// Settings being faded in, and whether their filters have filled up.
    next: Option<(Path, Gauge, bool)>,
    /// Settings that arrived during a fade.
    waiting: Option<RxSpec>,
    listen: Listen,
    gate: Gate,
    clock: Clock,
    audio: Vec<f32>,
    incoming: Vec<f32>,
}

impl Channel {
    pub fn new(rate: u32, center_hz: f64, spec: RxSpec) -> Result<Self, DspError> {
        let audio_rate = spec.mode.audio_rate();
        let listen = Listen::new(audio_rate);
        Ok(Self {
            rate,
            center_hz,
            spec,
            path: Path::new(rate, center_hz, &spec, audio_rate, false)?,
            gauge: Gauge::new(rate, center_hz, &spec),
            next: None,
            waiting: None,
            clock: Clock::new(delay(audio_rate) + listen.delay()),
            listen,
            gate: Gate::new(),
            audio: Vec::new(),
            incoming: Vec::new(),
        })
    }

    pub fn spec(&self) -> &RxSpec {
        &self.spec
    }

    pub fn audio_rate(&self) -> u32 {
        self.spec.mode.audio_rate()
    }

    /// Signal plus noise over noise in the passband, in dB.
    pub fn snr_db(&self) -> f32 {
        self.gauge.snr_db()
    }

    /// Strength in the passband, in dB below full scale.
    pub fn level_db(&self) -> f32 {
        self.gauge.level_db()
    }

    /// Whether something is being received, by the same measure as quiet gaps.
    pub fn is_active(&self) -> bool {
        self.gate.is_open()
    }

    /// Change anything about the receiver. The sound fades over within 40 ms. On
    /// an error the old settings stay. Moving to or from [`Mode::Wfm`] changes
    /// `audio_rate`, so that starts the receiver afresh.
    pub fn set_spec(&mut self, spec: RxSpec) -> Result<(), DspError> {
        if spec == self.spec {
            return Ok(());
        }
        if spec.mode.audio_rate() != self.audio_rate() {
            *self = Self::new(self.rate, self.center_hz, spec)?;
            return Ok(());
        }
        let sounds_alike =
            RxSpec { clarity: spec.clarity, quiet_gaps: spec.quiet_gaps, ..self.spec } == spec && spec.is_valid();
        if !sounds_alike {
            if self.next.is_some() {
                // Its filters are made when its turn comes; the ones between never are.
                check(self.rate, self.center_hz, &spec, self.audio_rate())?;
                self.waiting = Some(spec);
            } else {
                let path = Path::new(self.rate, self.center_hz, &spec, self.audio_rate(), false)?;
                self.next = Some((path, Gauge::new(self.rate, self.center_hz, &spec), false));
            }
        }
        self.spec = spec;
        Ok(())
    }

    /// Append the sound of one block to `out` and return the position of the
    /// first sample added, or `None` if the filters are still filling up.
    pub fn process(&mut self, block: &Block, out: &mut Vec<f32>) -> Option<At> {
        if self.clock.jumped(block)
            && let Ok(fresh) = Self::new(self.rate, self.center_hz, self.spec)
        {
            *self = fresh;
            self.clock.jumped(block);
        }
        self.audio.clear();
        self.path.run(block, &mut self.audio);
        self.gauge.update(block);
        self.fade_to_next(block);

        let mode = self.spec.mode;
        self.gate.update(mode, self.gauge.snr_db());
        self.listen.run(mode, self.spec.clarity, self.gauge.audio_noise(), &mut self.audio);
        self.gate.run(self.spec.quiet_gaps, &mut self.audio, mode.audio_rate());
        self.clock.deliver(block, &self.audio, mode.audio_rate(), out)
    }

    fn fade_to_next(&mut self, block: &Block) {
        let Some((mut path, mut gauge, warm)) = self.next.take() else { return };
        self.incoming.clear();
        path.run(block, &mut self.incoming);
        gauge.update(block);
        if !warm {
            self.next = Some((path, gauge, true));
            return;
        }
        let len = self.audio.len() as f32;
        for (i, (old, new)) in self.audio.iter_mut().zip(&self.incoming).enumerate() {
            let mix = 0.5 - 0.5 * (PI * (i as f32 + 0.5) / len).cos();
            *old += (new - *old) * mix;
        }
        self.path = path;
        self.gauge = gauge;
        if let Some(spec) = self.waiting.take()
            && let Ok(path) = Path::new(self.rate, self.center_hz, &spec, spec.mode.audio_rate(), false)
        {
            self.next = Some((path, Gauge::new(self.rate, self.center_hz, &spec), false));
        }
    }
}

/// Plain demodulated audio for decoders: no level control, no listening aids,
/// no gate, no treble cut. Full scale is an amplitude of 1, or for FM a swing of
/// 5 kHz (75 kHz for broadcast FM).
pub struct AudioTap {
    rate: u32,
    center_hz: f64,
    spec: RxSpec,
    audio_rate: u32,
    path: Path,
    clock: Clock,
    audio: Vec<f32>,
}

impl AudioTap {
    /// Uses frequency, mode and passband of `spec`. `audio_rate` must be a
    /// multiple of 100, from 4000 to 48000; positions are exact to the sample
    /// when it is a multiple of 1000.
    pub fn new(rate: u32, center_hz: f64, spec: RxSpec, audio_rate: u32) -> Result<Self, DspError> {
        let path = Path::new(rate, center_hz, &spec, audio_rate, true)?;
        let clock = Clock::new(delay(audio_rate));
        Ok(Self { rate, center_hz, spec, audio_rate, path, clock, audio: Vec::new() })
    }

    /// Like [`Channel::process`].
    pub fn process(&mut self, block: &Block, out: &mut Vec<f32>) -> Option<At> {
        if self.clock.jumped(block)
            && let Ok(fresh) = Self::new(self.rate, self.center_hz, self.spec, self.audio_rate)
        {
            *self = fresh;
            self.clock.jumped(block);
        }
        self.audio.clear();
        self.path.run(block, &mut self.audio);
        self.clock.deliver(block, &self.audio, self.audio_rate, out)
    }
}
