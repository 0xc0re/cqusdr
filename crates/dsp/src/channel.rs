//! One receiver: channel filter, demodulator, listening aids and gate.

use crate::{
    CW_PITCH_HZ, DspError,
    channelizer::Block,
    demod::{Demod, Hearing, delay},
    extract::Extractor,
    gauge::{Gate, Gauge},
    listen::Listen,
};
use cq_proto::{At, Iq, Mode, RxSpec};
use std::f32::consts::PI;

/// The treble cut of the Americas, in microseconds. Elsewhere it is 50.
const TREBLE_US: u32 = 75;
/// Blocks of 20 ms for the second channel to run dry in the listening chain.
const RUNS_DRY: u32 = 5;

/// Filter and demodulator for one set of settings.
struct Path {
    offset_hz: f64,
    extractor: Extractor,
    demod: Demod,
    iq: Vec<Iq>,
    work: Vec<f32>,
}

impl Path {
    /// `treble_us` is for people. Decoders get the sound as it is.
    fn new(
        rate: u32,
        center_hz: f64,
        spec: &RxSpec,
        audio_rate: u32,
        treble_us: Option<u32>,
    ) -> Result<Self, DspError> {
        let iq_rate = check(rate, center_hz, spec, audio_rate)?;
        let (mut low, mut high) = (f64::from(spec.low_hz), f64::from(spec.high_hz));
        let mut offset_hz = spec.freq_hz - center_hz;
        if spec.mode == Mode::Cw {
            offset_hz -= CW_PITCH_HZ;
            // Below zero pitch the other side would fold back into the sound.
            low = (low + CW_PITCH_HZ).max(50.0);
            high = (high + CW_PITCH_HZ).max(low + 50.0);
        }
        let hearing = treble_us.map(|treble_us| Hearing { stereo: spec.stereo, treble_us });
        Ok(Self {
            offset_hz,
            extractor: Extractor::new(rate, offset_hz, iq_rate, low, high)?,
            demod: Demod::new(spec.mode, iq_rate, audio_rate, hearing),
            iq: Vec::new(),
            work: Vec::new(),
        })
    }

    /// The second channel goes to `side`, if there is one.
    fn run(&mut self, block: &Block, out: &mut Vec<f32>, side: &mut Vec<f32>) {
        self.iq.clear();
        self.extractor.run(block, &mut self.iq);
        self.demod.run(block, self.offset_hz, &self.iq, &mut self.work, out, side);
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
    let more = match spec.mode {
        Mode::Sam => 30,
        // The second channel. Said of everyone, because who shares a receiver may want it later.
        Mode::Wfm => 120,
        _ => 0,
    };
    audio_rate / 480 + iq_rate / 1000 + more + 10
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

    /// Move the usable part of `audio` to `out`, and that of a second channel likewise.
    fn deliver(
        &mut self,
        block: &Block,
        audio_rate: u32,
        (audio, out): (&[f32], &mut Vec<f32>),
        (side, side_out): (&[f32], &mut Vec<f32>),
    ) -> Option<At> {
        let skip = self.skip.min(audio.len());
        self.skip -= skip;
        if skip == audio.len() {
            return None;
        }
        out.extend_from_slice(&audio[skip..]);
        side_out.extend_from_slice(side.get(skip..).unwrap_or_default());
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
    treble_us: u32,
    audio: Vec<f32>,
    incoming: Vec<f32>,
    /// Half the difference between left and right, while there is one.
    side: Vec<f32>,
    side_incoming: Vec<f32>,
    /// Blocks until none of it is left in the listening chain.
    side_lasts: u32,
}

impl Channel {
    pub fn new(rate: u32, center_hz: f64, spec: RxSpec) -> Result<Self, DspError> {
        let audio_rate = spec.mode.audio_rate();
        let listen = Listen::new(audio_rate);
        Ok(Self {
            rate,
            center_hz,
            spec,
            path: Path::new(rate, center_hz, &spec, audio_rate, Some(TREBLE_US))?,
            gauge: Gauge::new(rate, center_hz, &spec),
            next: None,
            waiting: None,
            clock: Clock::new(delay(audio_rate) + listen.delay()),
            listen,
            gate: Gate::new(),
            treble_us: TREBLE_US,
            audio: Vec::new(),
            incoming: Vec::new(),
            side: Vec::new(),
            side_incoming: Vec::new(),
            side_lasts: 0,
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
            *self = self.afresh(spec)?;
            return Ok(());
        }
        let RxSpec { clarity, quiet_gaps, stereo, .. } = spec;
        let sounds_alike = RxSpec { clarity, quiet_gaps, stereo, ..self.spec } == spec && spec.is_valid();
        if !sounds_alike {
            if self.next.is_some() {
                // Its filters are made when its turn comes; the ones between never are.
                check(self.rate, self.center_hz, &spec, self.audio_rate())?;
                self.waiting = Some(spec);
            } else {
                let path = self.other_path(&spec)?;
                self.next = Some((path, Gauge::new(self.rate, self.center_hz, &spec), false));
            }
        }
        // Or whatever comes next is made with it.
        if stereo != self.spec.stereo && self.waiting.is_none() {
            let (path, rate) = (self.next.as_mut().map_or(&mut self.path, |(path, ..)| path), spec.mode.audio_rate());
            path.demod.want_stereo(path.extractor.out_rate(), rate, stereo);
        } else if let Some(waiting) = &mut self.waiting {
            waiting.stereo = stereo;
        }
        self.spec = spec;
        Ok(())
    }

    /// How stations here raise the treble: 75 microseconds in the Americas, 50 elsewhere.
    pub fn set_treble(&mut self, us: u32) {
        if us != self.treble_us {
            self.treble_us = us;
            let rate = self.audio_rate();
            self.path.demod.set_treble(rate, us);
            if let Some((path, ..)) = &mut self.next {
                path.demod.set_treble(rate, us);
            }
        }
    }

    fn afresh(&self, spec: RxSpec) -> Result<Self, DspError> {
        let mut fresh = Self::new(self.rate, self.center_hz, spec)?;
        fresh.set_treble(self.treble_us);
        Ok(fresh)
    }

    /// A path for other settings, that goes on with the second channel of the same station.
    fn other_path(&self, spec: &RxSpec) -> Result<Path, DspError> {
        let mut path = Path::new(self.rate, self.center_hz, spec, spec.mode.audio_rate(), Some(self.treble_us))?;
        if (path.offset_hz - self.path.offset_hz).abs() < 1.0 {
            path.demod.take_over(&self.path.demod);
        }
        Ok(path)
    }

    /// Append the sound of one block to `out` and return the position of the
    /// first sample added, or `None` if the filters are still filling up. Of a station
    /// with two channels this is their middle, as a radio with one loudspeaker plays it.
    pub fn process(&mut self, block: &Block, out: &mut Vec<f32>) -> Option<At> {
        self.process_both(block, out, &mut Vec::new())
    }

    /// The same with `side`, which gets as many samples as `out` while there are two
    /// channels and none otherwise. Left is `out` plus `side`, and right is `out` less `side`.
    pub fn process_both(&mut self, block: &Block, out: &mut Vec<f32>, side: &mut Vec<f32>) -> Option<At> {
        if self.clock.jumped(block)
            && let Ok(fresh) = self.afresh(self.spec)
        {
            *self = fresh;
            self.clock.jumped(block);
        }
        self.audio.clear();
        self.side.clear();
        self.path.run(block, &mut self.audio, &mut self.side);
        self.gauge.update(block);
        self.fade_to_next(block);
        if !self.side.is_empty() {
            self.side_lasts = RUNS_DRY;
        } else if self.side_lasts > 0 {
            self.side_lasts -= 1;
            self.side.resize(self.audio.len(), 0.0);
        }

        let mode = self.spec.mode;
        self.gate.update(mode, self.gauge.snr_db());
        self.listen.run(mode, self.spec.clarity, self.gauge.audio_noise(), &mut self.audio, &mut self.side);
        self.gate.run(self.spec.quiet_gaps, &mut self.audio, &mut self.side, mode.audio_rate());
        self.clock.deliver(block, mode.audio_rate(), (&self.audio, out), (&self.side, side))
    }

    fn fade_to_next(&mut self, block: &Block) {
        let Some((mut path, mut gauge, warm)) = self.next.take() else { return };
        self.incoming.clear();
        self.side_incoming.clear();
        path.run(block, &mut self.incoming, &mut self.side_incoming);
        gauge.update(block);
        if !warm {
            self.next = Some((path, gauge, true));
            return;
        }
        let len = self.audio.len();
        if !(self.side.is_empty() && self.side_incoming.is_empty()) {
            self.side.resize(len, 0.0);
            self.side_incoming.resize(len, 0.0);
        }
        for (old, new) in [(&mut self.audio, &self.incoming), (&mut self.side, &self.side_incoming)] {
            for (i, (old, new)) in old.iter_mut().zip(new).enumerate() {
                let mix = 0.5 - 0.5 * (PI * (i as f32 + 0.5) / len as f32).cos();
                *old += (new - *old) * mix;
            }
        }
        self.path = path;
        self.gauge = gauge;
        if let Some(spec) = self.waiting.take()
            && let Ok(path) = self.other_path(&spec)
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
        let path = Path::new(rate, center_hz, &spec, audio_rate, None)?;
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
        // What decoders get has no second channel.
        let mut none = Vec::new();
        self.path.run(block, &mut self.audio, &mut none);
        self.clock.deliver(block, self.audio_rate, (&self.audio, out), (&[], &mut none))
    }
}
