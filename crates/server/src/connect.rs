//! Connects the server to the real radio, signal processing, decoders and page.

use crate::{
    args::{self, Args, Source},
    config::Config,
    elsewhere::{directory::net::Net, kinds::Kinds},
    lock,
    parts::{
        Assets, Channel, Decoders, Dsp, Encoder, Opener, Parts, PathOutput, Radio, Read, Reader, SignalPath, Want,
        Wanted,
    },
    plan,
    programs::{self, Keeper, address},
    radios::{Device, Profile, RECORDING, Radios},
    traces::Spots,
    view::View,
    votes::ListenerId,
};
use anyhow::{Context, bail};
use cq_decoders::{
    RawLines, dab,
    voice::{self, Voice},
};
use cq_dsp::{AudioTap, Block, Channelizer, CloseUp, Finder, IqTap, Spectrum, Traces, adpcm};
use cq_proto::{
    At, Clarity, Decoder, DecoderInfo, Epoch, Input, Iq, IqChunk, IqSource, Mode, RxSpec, Samples, Signal, SourceError,
    source::Setup,
};
use cq_radio::{ConnectorSource, FileSource, Health, History, HistoryWriter, Options, Pace};
use cq_web::File;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

/// A radio that sends nothing for this long after starting is reported.
const FIRST_SAMPLES: Duration = Duration::from_secs(15);

pub fn build(args: &Args, config: &Config) -> anyhow::Result<Parts> {
    // What a crash left behind is removed here, before any decoder runs.
    cq_decoders::use_folder(&args.data.join("tmp")).context("cannot prepare the folder for decoder programs")?;
    match &args.speech {
        Some(named) => cq_decoders::give_speech_server(named.clone()),
        None => cq_decoders::set_speech_server(config.speech),
    }
    let opener = RealOpener { source: args.source.clone(), epochs: Arc::default() };
    let on_air = !matches!(args.source, Source::Files(_));
    Ok(Parts {
        history_bytes: (args.history_gb * 1e9) as u64,
        on_air,
        elsewhere: on_air.then(Kinds::remotes),
        directory: on_air.then(Net::fetch_lists),
        ..parts(Arc::new(opener))
    })
}

/// The real signal processing, decoders and page around these radios.
pub fn parts(opener: Arc<dyn Opener>) -> Parts {
    Parts {
        opener,
        dsp: Arc::new(RealDsp),
        decoders: Arc::new(RealDecoders),
        assets: Arc::new(Page),
        elsewhere: None,
        directory: None,
        history_bytes: 0,
        on_air: false,
    }
}

// Opening radios

struct RealOpener {
    /// From the command line, for the first radio whose settings don't say how
    /// to get at it. Recordings take the place of all radios, so that trying things out
    /// never touches a real one.
    source: Source,
    epochs: Arc<AtomicU32>,
}

const FILE: &str = "file:";

impl Opener for RealOpener {
    fn wanted(&self, radios: &Radios) -> Vec<Wanted> {
        wanted(&self.source, radios)
    }

    fn open(&self, device: &Device, way: &str, history_bytes: u64) -> Result<Arc<dyn Radio>, String> {
        self.start(device, way, history_bytes).map_err(|e| format!("{e:#}"))
    }
}

/// What a radio has for trouble as long as its settings don't say how to get at it, as the one on the first start.
pub(crate) const NOT_SET_UP: &str = "not set up yet. Add one that is plugged into this computer with “Find radios” under \
                                     “Radios and bands”, or say under “Its program” how to get at this one";

/// The radios that are in use, and the way to each.
pub(crate) fn wanted(source: &Source, radios: &Radios) -> Vec<Wanted> {
    let on = radios.on().cloned();
    if let Source::Files(files) = source {
        return recordings(files, radios);
    }
    let mut given = match source {
        Source::Radio { host, port, control: Some(control) } => Some(format!("{host}:{port}:{control}")),
        Source::Radio { host, port, control: None } => Some(format!("{host}:{port}")),
        Source::RtlTcp { host, port } => Some(format!("rtl_tcp:{host}:{port}")),
        _ => None,
    };
    let way = |d: Device| {
        if let Some(runs) = &d.runs {
            let way = runs.way();
            return (d, Ok(way));
        }
        let way = match (given.take(), d.needs_rtl_tcp()) {
            (None, _) => Err(NOT_SET_UP.into()),
            (Some(way), Some(what)) if !way.starts_with("rtl_tcp:") => Err(format!(
                "{what} needs rtl_tcp, and the command line names another program: choose it under Its program, \
                 or start with --radio rtl_tcp:HOST:PORT"
            )),
            (Some(way), _) => Ok(way),
        };
        (d, way)
    };
    on.map(way).collect()
}

/// A connection to a radio that is no recording, set up for its first band. The program that
/// was started for it, if any, ends when the second part is dropped.
pub(crate) fn reach(device: &Device, way: &str) -> anyhow::Result<(ConnectorSource, Option<Keeper>)> {
    let first = device.bands.first().context("there must be at least one band")?;
    let (mut source, keeper) = match &device.runs {
        Some(runs) => programs::reach(runs, device, first),
        None => given(way, device, first).map(|source| (source, None)),
    }
    .with_context(|| format!("{} can't go to {}, its first band", device.name, first.name))?;
    source.set_up(&device.setup(Some(first)));
    Ok((source, keeper))
}

/// Each recording is played by a radio that is on. Those that have no such radio
/// get a made-up one, which is kept nowhere.
fn recordings(files: &[PathBuf], radios: &Radios) -> Vec<Wanted> {
    let mut all = radios.clone();
    let mut wanted: Vec<Wanted> = Vec::new();
    let mut on = radios.on().cloned();
    for (n, file) in files.iter().enumerate() {
        let mut device = on.next().unwrap_or_else(|| Device {
            id: all.new_id(&format!("{RECORDING} {}", n + 1)),
            name: format!("Recording {}", n + 1),
            on: true,
            runs: None,
            rest: Vec::new(),
            bands: Vec::new(),
            ..radios.running().clone()
        });
        // The first may be of no known band, and is called just "Recording" then.
        if n > 0
            && let Some(name) = file.file_name().and_then(|n| n.to_str())
            && let Some((center_hz, rate)) = cq_radio::band_from_name(name)
            && !device.bands.iter().any(|b| b.center_hz == center_hz && b.rate == rate)
        {
            let known =
                radios.radios.iter().flat_map(|r| &r.bands).find(|b| b.center_hz == center_hz && b.rate == rate);
            let (low_hz, high_hz) = Epoch { id: 0, center_hz, rate, started_ms: 0 }.usable_hz();
            let unknown = || Profile {
                id: String::new(),
                name: format!("Recording {}", n + 1),
                low_hz,
                high_hz,
                center_hz,
                rate,
                owner_only: false,
                opens_with: None,
                gain: None,
                segments: None,
                background: Vec::new(),
                recorders: Vec::new(),
            };
            let band = known.cloned().unwrap_or_else(unknown);
            device.bands.insert(0, Profile { id: all.new_id(&band.name), ..band });
        }
        all.radios.retain(|r| r.id != device.id);
        all.radios.push(device.clone());
        wanted.push((device, Ok(format!("{FILE}{}", file.display()))));
    }
    wanted.extend(on.map(|device| (device, Err("there is no recording for it".into()))));
    wanted
}

impl RealOpener {
    fn numbered<S>(&self, source: S) -> Numbered<S> {
        Numbered { source, theirs: None, id: 0, next: self.epochs.clone() }
    }

    fn start(&self, device: &Device, way: &str, history_bytes: u64) -> anyhow::Result<Arc<dyn Radio>> {
        let first = device.bands.first().context("there must be at least one band")?;
        let writer = HistoryWriter::new(history_bytes as usize);
        let history = writer.history();
        let mut epoch = Epoch {
            id: self.epochs.fetch_add(1, Relaxed),
            center_hz: first.center_hz,
            rate: first.rate,
            started_ms: crate::hub::now_ms(),
        };
        if let Some(path) = way.strip_prefix(FILE) {
            let path = Path::new(path);
            let source = FileSource::open(path, Options { pace: Pace::RealTime, repeat: true })?;
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if let Some((center_hz, rate)) = cq_radio::band_from_name(name) {
                (epoch.center_hz, epoch.rate) = (center_hz, rate);
            }
            return Ok(RealRadio::around(cq_radio::Radio::spawn(self.numbered(source), writer)?, history, epoch, None));
        }
        let (source, keeper) = reach(device, way)?;
        let radio = cq_radio::Radio::spawn(self.numbered(source), writer)?;
        Ok(RealRadio::around(radio, history, epoch, keeper))
    }
}

/// A radio whose program runs where the command line says.
fn given(way: &str, device: &Device, first: &Profile) -> anyhow::Result<ConnectorSource> {
    Ok(match args::radio(way).map_err(anyhow::Error::msg)? {
        Source::Radio { host, port, control } => {
            let control = control.or(port.checked_add(1)).context("the control port is missing")?;
            let (data, control) = (address(&host, port)?, address(&host, control)?);
            ConnectorSource::new(data, control, first.center_hz, first.rate)?
        }
        Source::RtlTcp { host, port } => {
            ConnectorSource::stick(address(&host, port)?, device.stick, first.center_hz, first.rate)?
        }
        _ => bail!("not a radio"),
    })
}

/// Gives a radio's epochs numbers that no other radio has.
struct Numbered<S> {
    source: S,
    theirs: Option<u32>,
    id: u32,
    next: Arc<AtomicU32>,
}

impl<S: IqSource> IqSource for Numbered<S> {
    fn tune(&mut self, center_hz: f64, rate: u32) -> Result<(), SourceError> {
        self.source.tune(center_hz, rate)
    }

    fn set_up(&mut self, setup: &Setup) {
        self.source.set_up(setup);
    }

    fn read(&mut self) -> Result<IqChunk, SourceError> {
        let mut chunk = self.source.read()?;
        if self.theirs != Some(chunk.epoch.id) {
            self.theirs = Some(chunk.epoch.id);
            self.id = self.next.fetch_add(1, Relaxed);
        }
        chunk.epoch.id = self.id;
        Ok(chunk)
    }
}

// Radio

struct RealRadio {
    /// Taken when it is closed. Whoever talks to it holds it for a moment, not
    /// the lock, because tuning may take seconds.
    radio: Mutex<Option<Arc<cq_radio::Radio>>>,
    history: History,
    /// The first band, until its samples arrive.
    first: Epoch,
    /// Keeps its program running, if this server does.
    keeper: Option<Keeper>,
}

/// A radio that is running already. Waits for its first samples.
pub fn running(radio: cq_radio::Radio) -> anyhow::Result<Arc<dyn Radio>> {
    let (started, history) = (Instant::now(), radio.history().clone());
    loop {
        if let Some((_, newest)) = history.newest_band() {
            return Ok(RealRadio::around(radio, history, newest.epoch, None));
        }
        if started.elapsed() > FIRST_SAMPLES {
            bail!("the radio sends nothing: {:?}", radio.state().health);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

impl RealRadio {
    fn around(radio: cq_radio::Radio, history: History, first: Epoch, keeper: Option<Keeper>) -> Arc<dyn Radio> {
        Arc::new(Self { radio: Mutex::new(Some(Arc::new(radio))), history, first, keeper })
    }

    fn held(&self) -> Option<Arc<cq_radio::Radio>> {
        lock(&self.radio).clone()
    }
}

impl Radio for RealRadio {
    fn tune(&self, center_hz: f64, rate: u32) -> Result<(), String> {
        self.held().ok_or("the radio was turned off")?.tune(center_hz, rate).map_err(|e| e.to_string())
    }

    fn set_up(&self, setup: Setup) {
        if let Some(radio) = self.held() {
            radio.set_up(setup);
        }
    }

    fn epoch(&self) -> Epoch {
        self.history.newest_band().map_or(self.first, |(_, newest)| newest.epoch)
    }

    fn span(&self) -> (At, At) {
        let start = At { epoch: self.first.id, sample: 0 };
        self.history.newest_band().map_or((start, start), |(oldest, newest)| {
            let at = |p: cq_radio::Place| At { epoch: p.epoch.id, sample: p.sample };
            (at(oldest), at(newest))
        })
    }

    fn reader(&self, from: At) -> Box<dyn Reader> {
        let mut reader = self.history.reader();
        // When `from` is no longer held, it stands at the oldest sample after it.
        let _ = reader.seek(from);
        Box::new(RealReader { reader, at: from, held: Vec::new(), used: 0 })
    }

    fn waiting(&self, from: At) -> u64 {
        self.history.waiting(from)
    }

    fn trouble(&self) -> Option<String> {
        let Some(radio) = self.held() else { return Some("the radio was turned off".into()) };
        match radio.state().health {
            // The first samples are still being gathered.
            Health::Running if self.history.newest_band().is_none() => Some("the radio is starting".into()),
            Health::Running => None,
            Health::Starting => Some("the radio is starting".into()),
            Health::Lost => Some("the radio stopped sending".into()),
            Health::Reconnecting(why) => Some(format!("reconnecting to the radio: {why}")),
            Health::Stopped(why) => Some(format!("the radio stopped: {why}")),
        }
    }

    fn resize(&self, bytes: u64) {
        self.history.resize(bytes as usize);
    }

    fn held_bytes(&self) -> Option<u64> {
        Some(self.history.held().map_or(0, |held| held.bytes as u64))
    }

    fn program(&self) -> Option<&Keeper> {
        self.keeper.as_ref()
    }

    fn close(&self) {
        // On a line of its own, so that nobody waits for the lock while it ends.
        let radio = lock(&self.radio).take();
        if let Some(mut radio) = radio {
            // Dropping it takes up to three seconds, so nobody else should be the last to hold it.
            while Arc::get_mut(&mut radio).is_none() {
                thread::sleep(Duration::from_millis(20));
            }
        }
        if let Some(program) = &self.keeper {
            program.stop();
        }
    }
}

struct RealReader {
    reader: cq_radio::Reader,
    /// Samples read but not handed over yet, how many of them were, and the
    /// position of the next one.
    held: Vec<Iq>,
    used: usize,
    at: At,
}

impl Reader for RealReader {
    fn read(&mut self, out: &mut Vec<Iq>, max: usize, wait: Duration) -> Read {
        out.clear();
        while self.used == self.held.len() {
            match self.reader.read(&mut self.held, wait) {
                cq_radio::Read::Samples { epoch, first } => {
                    self.used = 0;
                    let moved = epoch.id != self.at.epoch;
                    self.at = At { epoch: epoch.id, sample: first };
                    if moved {
                        return Read::Moved(epoch);
                    }
                }
                // Shows as a jump in the position of the next samples.
                cq_radio::Read::Gap(_) => self.used = 0,
                cq_radio::Read::Waiting => {
                    self.used = 0;
                    return Read::Nothing;
                }
                cq_radio::Read::Closed => {
                    self.used = 0;
                    thread::sleep(wait);
                    return Read::Nothing;
                }
            }
        }
        let end = self.held.len().min(self.used + max.max(1));
        out.extend_from_slice(&self.held[self.used..end]);
        let at = self.at;
        self.at.sample += (end - self.used) as u64;
        self.used = end;
        Read::Samples(at)
    }
}

// Signal processing

pub struct RealDsp;

impl Dsp for RealDsp {
    fn path(&self, epoch: &Epoch) -> Box<dyn SignalPath> {
        let channelizer = Channelizer::new(*epoch)
            .inspect_err(|e| tracing::error!("cannot receive at {} samples per second: {e}", epoch.rate))
            .ok();
        Box::new(RealPath {
            epoch: *epoch,
            channelizer,
            blocks: Vec::new(),
            channels: Vec::new(),
            views: Vec::new(),
            traces: None,
            finder: None,
            audio: Vec::new(),
            side: Vec::new(),
            iq: Vec::new(),
        })
    }

    fn cost(&self, spec: &RxSpec) -> u32 {
        cq_dsp::cost_us(spec)
    }

    fn encoder(&self) -> Box<dyn Encoder> {
        Box::new(Compact(adpcm::Encoder::new(0)))
    }
}

struct Compact(adpcm::Encoder);

impl Encoder for Compact {
    fn frame(&mut self, at: At, audio: &[f32], out: &mut Vec<u8>) {
        self.0.frame(at, audio, out);
    }
    fn side(&mut self, side: &[f32], out: &mut Vec<u8>) {
        self.0.side(side, out);
    }
}

struct RealPath {
    epoch: Epoch,
    /// `None` when the sample rate is impossible, which is reported once.
    channelizer: Option<Channelizer>,
    blocks: Vec<Arc<Block>>,
    channels: Vec<(Channel, Feed)>,
    views: Vec<(ListenerId, Spectrum)>,
    /// While somebody wants any.
    traces: Option<Traces>,
    /// Started when someone first asks for signals.
    finder: Option<Finder>,
    audio: Vec<f32>,
    side: Vec<f32>,
    iq: Vec<Iq>,
}

/// Whether only amateurs can be heard here with a digital mode. A channel is
/// 12.5 kHz wide; some modes are given more than that.
pub fn is_amateur_talk(spec: &RxSpec) -> bool {
    let given = voice::diet(spec.mode, spec.freq_hz).map_or(0.0, |d| d.high_hz.max(-d.low_hz));
    plan::is_amateur(spec.freq_hz, given.max(6250.0))
}

/// Whether digital voice can go on in the same program after this change.
/// Names still on their way through it belong to the old place, and must not
/// come out under the rules of the new one.
pub fn same_program(old: &RxSpec, new: &RxSpec) -> bool {
    let place = |spec: &RxSpec| (spec.mode == Mode::Dab).then(|| dab::place(spec.freq_hz));
    old.mode == new.mode && is_amateur_talk(old) == is_amateur_talk(new) && place(old) == place(new)
}

/// Digital voice: a program speaks, the usual receiver only measures.
struct Spoken {
    freq_hz: f64,
    tap: IqTap,
    voice: Voice,
    gauge: Option<cq_dsp::Channel>,
    close_up: Option<CloseUp>,
    /// Samples per second its program makes, and that are wanted.
    made: u32,
    wanted: u32,
    talking: bool,
    ignored: Vec<f32>,
}

/// Only what the mode needs is given to its program, so nothing next door can come through.
fn fed(rate: u32, center_hz: f64, spec: &RxSpec) -> Result<IqTap, cq_dsp::DspError> {
    let diet = voice::diet(spec.mode, spec.freq_hz).ok_or(cq_dsp::DspError::BadSpec)?;
    IqTap::between(rate, center_hz, diet.center_hz, diet.rate, diet.low_hz, diet.high_hz)
}

/// The usual receiver that comes closest, to tell how strong the signal is.
fn measured(spec: &RxSpec) -> RxSpec {
    let mode = match spec.mode {
        hd if hd.is_hd_radio() => Mode::Wfm,
        Mode::Dab => Mode::Fm,
        Mode::Drm => Mode::Am,
        Mode::FreeDv | Mode::Rade if voice::diet(spec.mode, spec.freq_hz).is_some_and(|d| d.low_hz < 0.0) => Mode::Lsb,
        Mode::FreeDv | Mode::Rade | Mode::Nora | Mode::Nora1 | Mode::Mondrian => Mode::Usb,
        _ => Mode::Fm,
    };
    let as_asked = mode == Mode::Fm && spec.mode != Mode::Dab;
    let (low_hz, high_hz) = if as_asked { (spec.low_hz, spec.high_hz) } else { mode.default_passband() };
    RxSpec { mode, low_hz, high_hz, quiet_gaps: false, clarity: Clarity::RAW, stereo: false, ..*spec }
}

/// The same stretch of sound in `n` samples. Good enough for captions.
fn at_rate(sound: &[f32], n: usize) -> Vec<f32> {
    let step = sound.len() as f32 / n as f32;
    let part = |i: usize| {
        let (from, to) = ((i as f32 * step) as usize, ((i + 1) as f32 * step).ceil() as usize);
        let run = &sound[from.min(sound.len() - 1)..to.clamp(from + 1, sound.len())];
        run.iter().sum::<f32>() / run.len() as f32
    };
    (0..n).map(part).collect()
}

impl Spoken {
    /// `wanted` is the rate of the sound; people get what the program makes.
    fn new(epoch: &Epoch, spec: &RxSpec, listened_to: bool, wanted: u32) -> Result<Self, cq_dsp::DspError> {
        let (rate, center_hz) = (epoch.rate, epoch.center_hz);
        let measured = measured(spec);
        let gauge = listened_to.then(|| cq_dsp::Channel::new(rate, center_hz, measured)).transpose()?;
        Ok(Self {
            tap: fed(rate, center_hz, spec)?,
            freq_hz: spec.freq_hz,
            voice: Voice::new(spec.mode, spec.freq_hz).ok_or(cq_dsp::DspError::BadSpec)?,
            gauge,
            close_up: if listened_to { CloseUp::new(epoch, spec).ok() } else { None },
            made: spec.mode.audio_rate(),
            wanted,
            talking: false,
            ignored: Vec::new(),
        })
    }

    /// Tune somewhere else without starting the program again. False when it has to be.
    fn follow(&mut self, epoch: &Epoch, spec: &RxSpec) -> bool {
        if !same_program(&RxSpec { freq_hz: self.freq_hz, mode: self.voice.mode(), ..*spec }, spec) {
            return false;
        }
        let tap = fed(epoch.rate, epoch.center_hz, spec);
        let Ok(tap) = tap else { return false };
        let measured = measured(spec);
        let gauge = self.gauge.as_mut().is_none_or(|g| g.set_spec(measured).is_ok());
        let seen = self.close_up.as_mut().is_none_or(|c| c.follow(spec).is_ok());
        if !gauge || !seen {
            return false;
        }
        self.tap = tap;
        self.freq_hz = spec.freq_hz;
        self.voice.forget();
        true
    }

    fn process(&mut self, block: &Block, iq: &mut Vec<Iq>, audio: &mut Vec<f32>) -> At {
        iq.clear();
        let at = self.tap.process(block, iq);
        self.voice.push(iq);
        if let Some(gauge) = &mut self.gauge {
            self.ignored.clear();
            gauge.process(block, &mut self.ignored);
        }
        audio.resize(self.made as usize / 50, 0.0);
        self.talking = self.voice.speak(audio);
        if self.wanted != self.made {
            *audio = at_rate(audio, self.wanted as usize / 50);
        }
        at
    }
}

enum Feed {
    Spoken(Box<Spoken>),
    Ear(Box<cq_dsp::Channel>, Option<Box<CloseUp>>),
    Audio(Box<AudioTap>),
    Iq(Box<IqTap>),
}

impl Feed {
    fn new(epoch: &Epoch, want: &Want) -> Result<Self, cq_dsp::DspError> {
        let (rate, center_hz) = (epoch.rate, epoch.center_hz);
        Ok(match *want {
            Want::Listen(spec) if spec.mode.is_digital() => {
                Feed::Spoken(Box::new(Spoken::new(epoch, &spec, true, spec.mode.audio_rate())?))
            }
            Want::Decode { freq_hz, input: Input::Audio { mode, rate: wanted, .. } } if mode.is_digital() => {
                Feed::Spoken(Box::new(Spoken::new(epoch, &RxSpec::new(freq_hz, mode), false, wanted)?))
            }
            Want::Listen(spec) => {
                let close_up = CloseUp::new(epoch, &spec).inspect_err(|e| tracing::error!("no close-up: {e}")).ok();
                Feed::Ear(Box::new(cq_dsp::Channel::new(rate, center_hz, spec)?), close_up.map(Box::new))
            }
            Want::Record(spec) => Feed::Ear(Box::new(cq_dsp::Channel::new(rate, center_hz, spec)?), None),
            Want::Decode { freq_hz, input: Input::Audio { mode, rate: audio_rate, low_hz, high_hz } } => {
                let spec = RxSpec { low_hz, high_hz, ..RxSpec::new(freq_hz, mode) };
                Feed::Audio(Box::new(AudioTap::new(rate, center_hz, spec, audio_rate)?))
            }
            Want::Decode { freq_hz, input: Input::Iq { rate: out_rate } } => {
                Feed::Iq(Box::new(IqTap::new(rate, center_hz, freq_hz, out_rate)?))
            }
        })
    }
}

impl SignalPath for RealPath {
    fn open(&mut self, channel: Channel, want: &Want) {
        match Feed::new(&self.epoch, want) {
            Ok(feed) => self.channels.push((channel, feed)),
            Err(e) => tracing::error!("cannot open {want:?}: {e}"),
        }
    }

    fn change(&mut self, channel: Channel, spec: &RxSpec) {
        for (_, feed) in self.channels.iter_mut().filter(|(c, _)| *c == channel) {
            if let Feed::Spoken(spoken) = feed {
                if spoken.follow(&self.epoch, spec) {
                    continue;
                }
                match Feed::new(&self.epoch, &Want::Listen(*spec)) {
                    Ok(new) => *feed = new,
                    Err(e) => tracing::error!("cannot change to {spec:?}: {e}"),
                }
                continue;
            }
            if let Feed::Ear(ear, close_up) = feed {
                let followed = close_up.as_mut().map_or(Ok(()), |c| c.follow(spec));
                if let Err(e) = ear.set_spec(*spec).and(followed) {
                    tracing::error!("cannot change to {spec:?}: {e}");
                }
            }
        }
    }

    fn close(&mut self, channel: Channel) {
        self.channels.retain(|(c, _)| *c != channel);
    }

    fn level(&self, channel: Channel) -> Option<(f32, bool)> {
        self.channels.iter().find(|(c, _)| *c == channel).and_then(|(_, feed)| match feed {
            Feed::Ear(ear, _) => Some((ear.snr_db(), ear.is_active())),
            Feed::Spoken(s) => s.gauge.as_ref().map(|g| (g.snr_db(), s.talking)),
            _ => None,
        })
    }

    fn view(&mut self, who: ListenerId, view: Option<&View>) {
        self.views.retain(|(w, _)| *w != who);
        let Some(view) = view else { return };
        let (low_hz, high_hz) = view.edges(&self.epoch);
        match Spectrum::new(&self.epoch, low_hz, high_hz, view.columns()) {
            Ok(spectrum) => self.views.push((who, spectrum)),
            Err(e) => tracing::error!("cannot draw {view:?}: {e}"),
        }
    }

    fn traces(&mut self, who: ListenerId, wanted: Option<&Spots>) {
        if self.traces.is_none() && wanted.is_some() {
            self.traces = Traces::new(&self.epoch).inspect_err(|e| tracing::error!("no traces: {e}")).ok();
        }
        if let Some(traces) = &mut self.traces {
            traces.want(who, wanted.map_or(0, Spots::serial), wanted.map_or(&[], Spots::spots));
        }
        self.traces.take_if(|t| t.is_empty());
    }

    fn push(&mut self, first: u64, iq: &[Iq], out: &mut dyn PathOutput) {
        let Some(channelizer) = &mut self.channelizer else { return };
        channelizer.push(first, iq, &mut self.blocks);
        // The owner may say meanwhile that the station is somewhere else.
        let treble_us = plan::here().treble_us();
        for block in self.blocks.drain(..) {
            for (channel, feed) in &mut self.channels {
                self.audio.clear();
                let at = match feed {
                    Feed::Ear(ear, close_up) => {
                        let mut row = Vec::new();
                        if close_up.as_mut().is_some_and(|c| c.process(&block, &mut row)) {
                            out.close_up(*channel, row);
                        }
                        ear.set_treble(treble_us);
                        self.side.clear();
                        if let Some(at) = ear.process_both(&block, &mut self.audio, &mut self.side) {
                            out.sound(*channel, at.sample, &self.audio, &self.side);
                        }
                        continue;
                    }
                    Feed::Audio(tap) => tap.process(&block, &mut self.audio),
                    Feed::Spoken(spoken) => {
                        let mut row = Vec::new();
                        if spoken.close_up.as_mut().is_some_and(|c| c.process(&block, &mut row)) {
                            out.close_up(*channel, row);
                        }
                        let at = spoken.process(&block, &mut self.iq, &mut self.audio);
                        while let Some(talker) = spoken.voice.talker() {
                            out.talker(*channel, at.sample, talker);
                        }
                        if let Some(caught) = spoken.voice.caught() {
                            out.caught(*channel, caught);
                        }
                        Some(at)
                    }
                    Feed::Iq(tap) => {
                        self.iq.clear();
                        let at = tap.process(&block, &mut self.iq);
                        out.channel(*channel, at.sample, Samples::Iq(&self.iq));
                        continue;
                    }
                };
                if let Some(at) = at {
                    out.channel(*channel, at.sample, Samples::Audio(&self.audio));
                }
            }
            for (who, spectrum) in &mut self.views {
                let mut row = Vec::new();
                if spectrum.process(&block, &mut row) {
                    out.row(*who, row);
                }
            }
            if let Some(traces) = &mut self.traces {
                traces.process(&block, |who, frame| out.traces(who, frame));
            }
            if let Some(finder) = &mut self.finder {
                finder.push(&block);
            }
        }
    }

    fn reset(&mut self) {
        // Everything else notices the jump by itself; this one would mix two moments.
        self.finder = None;
    }

    fn signals(&mut self) -> Vec<Signal> {
        self.finder.get_or_insert_with(|| Finder::new(self.epoch)).signals()
    }
}

// Decoders

struct RealDecoders;

impl Decoders for RealDecoders {
    fn all(&self) -> Vec<DecoderInfo> {
        cq_decoders::registry()
    }

    fn unavailable(&self, id: &str) -> Option<String> {
        cq_decoders::unavailable(id)
    }

    fn fails(&self, id: &str) -> bool {
        cq_decoders::fails(id)
    }

    fn keeps_program(&self, id: &str) -> bool {
        cq_decoders::keeps_program(id)
    }

    fn digital_voice(&self) -> bool {
        voice::unavailable().is_none()
    }

    fn digital_missing(&self) -> &'static [&'static str] {
        voice::missing()
    }

    fn create(&self, id: &str, freq_hz: f64, epoch: Epoch) -> Result<Box<dyn Decoder>, String> {
        cq_decoders::create_in(id, freq_hz, epoch)
            .ok_or_else(|| self.unavailable(id).unwrap_or_else(|| "it did not say why".into()))
    }

    fn create_telling(&self, id: &str, freq_hz: f64, epoch: Epoch, raw: RawLines) -> Result<Box<dyn Decoder>, String> {
        cq_decoders::create_telling(id, freq_hz, epoch, raw)
            .ok_or_else(|| self.unavailable(id).unwrap_or_else(|| "it did not say why".into()))
    }
}

// Page

struct Page;

impl Assets for Page {
    fn get(&self, name: &str) -> Option<File> {
        cq_web::asset(name)
    }

    fn front(&self, station: &str, about: &str) -> Vec<(&'static str, File)> {
        cq_web::front(station, about)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_recording_gets_a_radio_and_ids_of_its_own() {
        let radios = Radios::default();
        let files = ["80m-3750kHz-500k.cs16", "x-7150kHz-500k.cs16", "y-9000kHz-250k.cs16", "z-9000kHz-250k.cs16"];
        let wanted = recordings(&files.map(PathBuf::from), &radios);
        assert_eq!(wanted[0], (radios.radios[0].clone(), Ok("file:80m-3750kHz-500k.cs16".into())));
        let band = |n: usize| &wanted[n].0.bands[0];
        assert_eq!((band(1).id.as_str(), band(1).name.as_str()), ("40m-2", "40 m"));
        assert_eq!((band(1).low_hz, band(1).high_hz), (7e6, 7.3e6));
        assert_eq!((band(2).id.as_str(), band(2).name.as_str()), ("recording3", "Recording 3"));
        assert_eq!(band(3).id, "recording4");
        let mut ids: Vec<&str> = wanted.iter().map(|(d, _)| d.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 4);
        assert_eq!(recordings(&files.map(PathBuf::from), &radios), wanted, "the same every time");
    }

    #[test]
    fn the_command_line_is_for_the_first_radio_that_says_nothing() {
        use programs::Runs;
        let program = programs::Program::RtlTcp;
        let there = Runs::There { program, host: "stick".into(), port: 1234, control: None };
        let here = Runs::Here { program, driver: None, serial: None };
        let mut radios = Radios::default();
        for (id, runs) in [("b", Some(there)), ("c", None)] {
            radios.radios.push(Device { id: id.into(), runs, ..radios.radios[0].clone() });
        }
        radios.radios[0].runs = Some(here);
        let ways = |source| {
            let opener = RealOpener { source, epochs: Arc::default() };
            opener.wanted(&radios).into_iter().map(|(_, way)| way.unwrap_or_else(|_| "?".into())).collect::<Vec<_>>()
        };
        let given = Source::Radio { host: "h".into(), port: 1, control: None };
        assert_eq!(ways(given), ["rtl_tcp started here", "rtl_tcp at stick:1234, None", "h:1"]);
        assert_eq!(ways(Source::Settings)[2], "?");
        assert_eq!(ways(Source::Files(vec!["x".into()])), ["file:x", "?", "?"]);
    }

    #[test]
    fn what_only_rtl_tcp_can_do_is_not_asked_of_another_program() {
        let mut radios = Radios::default();
        (radios.radios[0].kind, radios.radios[0].bias_tee) = (crate::radios::Kind::RtlSdr, true);
        let way = |source| wanted(&source, &radios).remove(0).1;
        let why = way(Source::Radio { host: "h".into(), port: 1, control: None }).expect_err("it can't");
        assert!(why.starts_with("the bias tee needs rtl_tcp"), "{why}");
        assert_eq!(way(Source::RtlTcp { host: "h".into(), port: 1 }).as_deref(), Ok("rtl_tcp:h:1"));
    }

    #[test]
    fn nobody_waits_for_a_radio_that_is_being_closed() {
        /// Notices only after a while that it should end.
        struct Hangs(Epoch, u64);
        impl IqSource for Hangs {
            fn tune(&mut self, _: f64, _: u32) -> Result<(), SourceError> {
                Ok(())
            }
            fn read(&mut self) -> Result<IqChunk, SourceError> {
                thread::sleep(Duration::from_secs(u64::from(self.1 > 0) * 2));
                self.1 += 10_000;
                Ok(IqChunk { epoch: self.0, first: self.1 - 10_000, samples: vec![Iq::default(); 10_000] })
            }
        }
        let epoch = Epoch { id: 0, center_hz: 1e6, rate: 100_000, started_ms: 0 };
        let radio = cq_radio::Radio::spawn(Hangs(epoch, 0), HistoryWriter::new(1 << 20)).expect("starts");
        let radio = running(radio).expect("samples arrive");
        thread::sleep(Duration::from_millis(100));
        let (closing, began) = (radio.clone(), Instant::now());
        let closes = thread::spawn(move || closing.close());
        thread::sleep(Duration::from_millis(300));
        assert!(radio.trouble().is_some());
        assert!(began.elapsed() < Duration::from_secs(1), "waited {:?}", began.elapsed());
        closes.join().expect("closes");
        assert!(began.elapsed() > Duration::from_secs(1), "it should have hung, or this proves nothing");
    }

    #[test]
    fn a_program_never_carries_names_to_other_people() {
        let goes_on = |mode, old, new| same_program(&RxSpec::new(old, mode), &RxSpec::new(new, mode));
        assert!(goes_on(Mode::Dmr, 146e6, 146.5e6));
        assert!(goes_on(Mode::Dmr, 449.993e6, 440e6));
        assert!(!goes_on(Mode::Dmr, 449.994e6, 440e6));
        // Twice as wide, so it hears others sooner.
        assert!(!goes_on(Mode::Tetra, 449.99e6, 440e6));
        assert!(goes_on(Mode::Dab, 202.5e6, 202.501e6));
        assert!(!goes_on(Mode::Dab, 202.5e6, 202.53e6));
        assert!(!same_program(&RxSpec::new(146e6, Mode::Dmr), &RxSpec::new(146e6, Mode::Nxdn)));
    }

    #[test]
    fn the_strength_is_measured_on_the_side_that_talks() {
        assert_eq!(measured(&RxSpec::new(7.177e6, Mode::FreeDv)).mode, Mode::Lsb);
        assert_eq!(measured(&RxSpec::new(7.174e6, Mode::Rade)).mode, Mode::Usb);
        assert!(measured(&RxSpec::new(202.5e6, Mode::Dab)).is_valid());
    }
}
