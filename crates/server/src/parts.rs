//! What the server needs from the other crates. [`crate::connect`] fills these
//! in for real use; the crude [`stand_in`]s let the server be tested on its own.

use crate::{
    elsewhere::{Remotes, directory::Fetch},
    programs::Keeper,
    radios::{Device, Radios},
    traces::Spots,
    view::View,
    votes::ListenerId,
};
use cq_decoders::{
    RawLines,
    voice::{Caught, Talker},
};
use cq_proto::{At, Decoder, DecoderInfo, Epoch, Input, Iq, RxSpec, Samples, Signal, source::Setup};
use cq_web::File;
use std::{sync::Arc, time::Duration};

/// What all radios share.
pub struct Parts {
    pub opener: Arc<dyn Opener>,
    pub dsp: Arc<dyn Dsp>,
    pub decoders: Arc<dyn Decoders>,
    pub assets: Arc<dyn Assets>,
    /// Receivers of other people. None without a real antenna, so tests and recordings
    /// never connect to any.
    pub elsewhere: Option<Arc<dyn Remotes>>,
    /// The lists of receivers for the map. None without a real antenna either.
    pub directory: Option<Arc<dyn Fetch>>,
    /// Memory for going back in time, for all radios together.
    pub history_bytes: u64,
    /// Hears real antennas right now, not recordings.
    pub on_air: bool,
}

/// A radio to run and the way to reach it, in words that only its [`Opener`]
/// understands. Or why there is no way, for the owner.
pub type Wanted = (Device, Result<String, String>);

/// Starts radios. Used again whenever the owner turns one on.
pub trait Opener: Send + Sync {
    /// The radios to run with these settings, in their order. One whose way
    /// changes is started again.
    fn wanted(&self, radios: &Radios) -> Vec<Wanted>;
    /// Start one on its first band, without waiting for its samples. The error
    /// is for the owner. No two epochs of all the radios may have the same id.
    fn open(&self, device: &Device, way: &str, history_bytes: u64) -> Result<Arc<dyn Radio>, String>;
}

/// The radio with its history. Shared by all threads.
pub trait Radio: Send + Sync {
    /// Move to another band. Always starts a new epoch, which readers report
    /// when they reach it. May block for a moment.
    fn tune(&self, center_hz: f64, rate: u32) -> Result<(), String>;
    /// Set gain, antenna and filters.
    fn set_up(&self, setup: Setup);
    fn epoch(&self) -> Epoch;
    /// Oldest and newest sample still kept of the current epoch.
    fn span(&self) -> (At, At);
    /// An independent reader starting at `from`, or at the oldest sample kept.
    fn reader(&self, from: At) -> Box<dyn Reader>;
    /// How many samples after this one are kept of its epoch. What was never
    /// received, because the radio was gone, doesn't count.
    fn waiting(&self, from: At) -> u64 {
        let newest = self.span().1;
        if newest.epoch == from.epoch { newest.sample.saturating_sub(from.sample) } else { 0 }
    }
    /// What is wrong, if anything. May wait for the radio, so never ask it
    /// while others wait for you.
    fn trouble(&self) -> Option<String>;
    /// The program that drives it, if this server started that.
    fn program(&self) -> Option<&Keeper> {
        None
    }
    /// Use this much memory for the history from now on.
    fn resize(&self, _bytes: u64) {}
    /// What the history takes of that now, if anyone counts.
    fn held_bytes(&self) -> Option<u64> {
        None
    }
    /// The owner turned it off. May block for a few seconds. What still uses it
    /// gets no more samples.
    fn close(&self) {}
}

/// Stands where a radio should be that could not be started.
pub struct NoRadio {
    /// Where it would be.
    pub epoch: Epoch,
    pub why: String,
}

impl Radio for NoRadio {
    fn tune(&self, _: f64, _: u32) -> Result<(), String> {
        Err(self.why.clone())
    }
    fn set_up(&self, _: Setup) {}
    fn epoch(&self) -> Epoch {
        self.epoch
    }
    fn span(&self) -> (At, At) {
        let at = At { epoch: self.epoch.id, sample: 0 };
        (at, at)
    }
    fn reader(&self, _: At) -> Box<dyn Reader> {
        Box::new(Silence)
    }
    fn trouble(&self) -> Option<String> {
        Some(self.why.clone())
    }
}

struct Silence;

impl Reader for Silence {
    fn read(&mut self, out: &mut Vec<Iq>, _: usize, wait: Duration) -> Read {
        out.clear();
        std::thread::sleep(wait);
        Read::Nothing
    }
}

pub trait Reader: Send {
    /// Replace `out` with up to `max` samples, waiting at most `wait` for the
    /// first. A reader that fell out of the history skips ahead, which shows
    /// as a jump in the returned position.
    fn read(&mut self, out: &mut Vec<Iq>, max: usize, wait: Duration) -> Read;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Read {
    /// Position of the first sample.
    Samples(At),
    /// Nothing yet.
    Nothing,
    /// The band changed here. The next read returns samples of this epoch.
    Moved(Epoch),
}

pub trait Dsp: Send + Sync {
    /// Shared processing for one playhead.
    fn path(&self, epoch: &Epoch) -> Box<dyn SignalPath>;
    /// Microseconds a receiver needs for one block of 20 ms, roughly, with every
    /// listening aid on.
    fn cost(&self, spec: &RxSpec) -> u32;
    /// For one receiver's sound.
    fn encoder(&self) -> Box<dyn Encoder>;
}

pub trait Encoder: Send {
    /// Append one complete audio frame for stream 0.
    fn frame(&mut self, at: At, audio: &[f32], out: &mut Vec<u8>);
    /// Append half the difference between left and right to the frame just written, which
    /// was their middle. One that knows only one channel appends nothing.
    fn side(&mut self, _side: &[f32], _out: &mut Vec<u8>) {}
}

/// Chosen by the engine, unique within one [`SignalPath`].
pub type Channel = u32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Want {
    /// Audio for people, at `spec.mode.audio_rate()`, with everything in the spec applied.
    Listen(RxSpec),
    /// The clean signal a decoder asked for.
    Decode { freq_hz: f64, input: Input },
    /// Sound to keep: like `Listen`, but nobody looks at it.
    Record(RxSpec),
}

/// The shared FFT and everything hanging off it. Used by a single thread.
pub trait SignalPath: Send {
    /// Cannot fail: the server only asks for valid channels inside the usable
    /// part of the epoch.
    fn open(&mut self, channel: Channel, want: &Want);
    /// Retune without a click if possible. The audio rate stays the same.
    fn change(&mut self, channel: Channel, spec: &RxSpec);
    fn close(&mut self, channel: Channel);
    /// Strength above the noise in dB, and whether someone is transmitting.
    /// `None` for decoder feeds.
    fn level(&self, channel: Channel) -> Option<(f32, bool)>;
    /// Draw this part of the band for a listener, or stop drawing.
    fn view(&mut self, who: ListenerId, view: Option<&View>);
    /// Draw fine traces for a listener in place of the last ones, or stop drawing.
    fn traces(&mut self, _: ListenerId, _: Option<&Spots>) {}
    /// Process samples that follow the last ones. `first` is their position.
    fn push(&mut self, first: u64, iq: &[Iq], out: &mut dyn PathOutput);
    /// Forget the past: the next samples do not follow the last ones.
    fn reset(&mut self);
    /// What is on the band now. Called about once a second.
    fn signals(&mut self) -> Vec<Signal>;
}

/// Where a [`SignalPath`] puts its results.
pub trait PathOutput {
    /// A complete spectrum frame for one listener's view, 10 to 25 times a second.
    fn row(&mut self, who: ListenerId, frame: Vec<u8>);
    /// A complete frame of traces for one listener, 8 times a second.
    fn traces(&mut self, _: ListenerId, _: Vec<u8>) {}
    /// Samples for one channel, full scale 1.0. `sample` is the position of the first.
    fn channel(&mut self, channel: Channel, sample: u64, samples: Samples<'_>);
    /// Sound for people, like `channel`. `side` is half the difference between left and
    /// right where there are two channels, and empty otherwise. `audio` is their middle.
    fn sound(&mut self, channel: Channel, sample: u64, audio: &[f32], _side: &[f32]) {
        self.channel(channel, sample, Samples::Audio(audio));
    }
    /// A complete frame showing what is around a channel people listen to, 20 times a second.
    fn close_up(&mut self, _: Channel, _: Vec<u8>) {}
    /// Someone started to talk on a digital channel people listen to.
    fn talker(&mut self, _: Channel, _sample: u64, _: Talker) {}
    /// How strong a digital signal is that a channel people listen to follows, about once a second.
    fn caught(&mut self, _: Channel, _: Caught) {}
}

pub trait Decoders: Send + Sync {
    fn all(&self) -> Vec<DecoderInfo>;
    fn info(&self, id: &str) -> Option<DecoderInfo> {
        self.all().into_iter().find(|info| info.id == id)
    }
    /// Why this one can't run here, in words for the listener.
    fn unavailable(&self, id: &str) -> Option<String>;
    /// Whether its program is there and fails every time.
    fn fails(&self, _id: &str) -> bool {
        false
    }
    /// Whether this one keeps a program running that needs a moment to end.
    fn keeps_program(&self, _id: &str) -> bool {
        false
    }
    /// Whether digital voice can be turned into speech here.
    fn digital_voice(&self) -> bool {
        false
    }
    /// The kinds of it that can't, although others can.
    fn digital_missing(&self) -> &'static [&'static str] {
        &[]
    }
    /// Called on the thread that will run the decoder. May start a program.
    fn create(&self, id: &str, freq_hz: f64, epoch: Epoch) -> Result<Box<dyn Decoder>, String>;
    /// The same, for one whose program's own lines are wanted too.
    fn create_telling(&self, id: &str, freq_hz: f64, epoch: Epoch, _: RawLines) -> Result<Box<dyn Decoder>, String> {
        self.create(id, freq_hz, epoch)
    }
}

pub trait Assets: Send + Sync {
    /// A file of the web app, such as "main.js".
    fn get(&self, name: &str) -> Option<File>;
    /// Those that name the station, "index.html" among them, with the owner's sentence or none.
    fn front(&self, station: &str, about: &str) -> Vec<(&'static str, File)>;
}

pub mod stand_in {
    //! Crude replacements for tests.

    use super::*;
    use crate::lock;
    use cq_proto::{
        Decoded, Mode, Payload,
        frame::{Header, Kind, db_to_byte},
        privacy::Topic,
    };
    use std::{
        collections::HashMap,
        f64::consts::TAU,
        sync::{
            Mutex,
            atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
        },
        time::{Instant, SystemTime, UNIX_EPOCH},
    };

    /// Whatever the first radio in the settings is, it is this one.
    pub fn parts(radio: SimRadio) -> Parts {
        several(vec![("", Arc::new(radio))])
    }

    /// Radios by their id in the settings.
    pub fn several(radios: Vec<(&str, Arc<SimRadio>)>) -> Parts {
        let radios = radios.into_iter().map(|(id, radio)| (id.into(), radio)).collect();
        Parts {
            opener: Arc::new(SimOpener { radios, opened: Mutex::default() }),
            dsp: Arc::new(SimpleDsp),
            decoders: Arc::new(TestDecoders),
            assets: Arc::new(OnePage),
            elsewhere: None,
            directory: None,
            history_bytes: 1 << 30,
            on_air: false,
        }
    }

    struct SimOpener {
        radios: HashMap<String, Arc<SimRadio>>,
        opened: Mutex<Vec<String>>,
    }

    impl Opener for SimOpener {
        fn wanted(&self, radios: &Radios) -> Vec<Wanted> {
            let way = |(n, device): (usize, &Device)| {
                let id = if n == 0 && self.radios.contains_key("") { "" } else { &device.id };
                let runs = device.runs.as_ref().map(|r| r.way()).unwrap_or_default();
                let known = self.radios.contains_key(id).then(|| format!("{id} {runs}"));
                (device.clone(), known.ok_or_else(|| "there is no stand-in for it".into()))
            };
            radios.on().enumerate().map(way).collect()
        }

        fn open(&self, device: &Device, way: &str, history_bytes: u64) -> Result<Arc<dyn Radio>, String> {
            let id = way.split(' ').next().unwrap_or_default();
            let radio = self.radios.get(id).ok_or("no such stand-in")?.clone();
            radio.kept.store(history_bytes, Relaxed);
            let mut opened = lock(&self.opened);
            if opened.iter().any(|o| o == id) {
                let first = device.bands.first().ok_or("no bands")?;
                radio.tune(first.center_hz, first.rate)?;
            }
            opened.push(id.into());
            Ok(radio)
        }
    }

    /// A radio whose signal is a function of the clock, so history needs no memory.
    pub struct SimRadio {
        /// Steady carriers at these offsets from the center.
        tones: Arc<[f64]>,
        now: Arc<Mutex<(Epoch, Instant)>>,
        history: Duration,
        pub setups: Arc<Mutex<Vec<Setup>>>,
        /// Set it to make trouble.
        pub trouble: Mutex<Option<String>>,
        /// That many times, whoever reads from it next crashes.
        pub crashes: Arc<AtomicU32>,
        /// The memory it was told to use.
        pub kept: AtomicU64,
        /// Where it was once told to use none, and so forgot everything.
        forgot: Mutex<Option<At>>,
    }

    impl SimRadio {
        pub fn tones(center_hz: f64, rate: u32, offsets: &[f64], history: Duration) -> Self {
            let now = Arc::new(Mutex::new((epoch(1, center_hz, rate), Instant::now())));
            let (trouble, kept) = (Mutex::default(), AtomicU64::new(0));
            let crashes = Arc::default();
            let (setups, forgot) = (Arc::default(), Mutex::default());
            Self { tones: offsets.into(), now, history, setups, trouble, crashes, kept, forgot }
        }

        /// It began this long ago.
        pub fn on_for(self, time: Duration) -> Self {
            {
                let mut now = lock(&self.now);
                now.1 = now.1.checked_sub(time).unwrap_or(now.1);
            }
            self
        }

        /// Count epochs from here, so that several radios never have the same.
        pub fn numbered(self, first: u32) -> Self {
            lock(&self.now).0.id = first;
            self
        }
    }

    fn epoch(id: u32, center_hz: f64, rate: u32) -> Epoch {
        let started_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        Epoch { id, center_hz, rate, started_ms }
    }

    fn head(now: &(Epoch, Instant)) -> u64 {
        (now.1.elapsed().as_secs_f64() * f64::from(now.0.rate)) as u64
    }

    impl Radio for SimRadio {
        fn tune(&self, center_hz: f64, rate: u32) -> Result<(), String> {
            let mut now = lock(&self.now);
            *now = (epoch(now.0.id + 1, center_hz, rate), Instant::now());
            Ok(())
        }
        fn set_up(&self, setup: Setup) {
            lock(&self.setups).push(setup);
        }
        fn epoch(&self) -> Epoch {
            lock(&self.now).0
        }
        fn span(&self) -> (At, At) {
            let now = lock(&self.now);
            let newest = head(&now);
            let kept = (self.history.as_secs_f64() * f64::from(now.0.rate)) as u64;
            let at = |sample| At { epoch: now.0.id, sample };
            let oldest = at(newest.saturating_sub(kept));
            let forgot = lock(&self.forgot).filter(|f| f.epoch == now.0.id);
            (forgot.map_or(oldest, |f| f.max(oldest)), at(newest))
        }
        fn reader(&self, from: At) -> Box<dyn Reader> {
            let oldest = self.span().0;
            let next = if from.epoch == oldest.epoch { from.max(oldest) } else { oldest };
            Box::new(SimReader {
                tones: self.tones.clone(),
                now: self.now.clone(),
                crashes: self.crashes.clone(),
                next,
            })
        }
        fn trouble(&self) -> Option<String> {
            lock(&self.trouble).clone()
        }
        fn resize(&self, bytes: u64) {
            if bytes == 0 {
                let newest = self.span().1;
                *lock(&self.forgot) = Some(newest);
            }
            self.kept.store(bytes, Relaxed);
        }
    }

    struct SimReader {
        tones: Arc<[f64]>,
        now: Arc<Mutex<(Epoch, Instant)>>,
        crashes: Arc<AtomicU32>,
        next: At,
    }

    impl Reader for SimReader {
        fn read(&mut self, out: &mut Vec<Iq>, max: usize, wait: Duration) -> Read {
            let crashes = self.crashes.load(Relaxed);
            if crashes > 0 && self.crashes.compare_exchange(crashes, crashes - 1, Relaxed, Relaxed).is_ok() {
                panic!("crashing as asked");
            }
            let deadline = Instant::now() + wait;
            loop {
                let now = *lock(&self.now);
                if now.0.id != self.next.epoch {
                    self.next = At { epoch: now.0.id, sample: 0 };
                    return Read::Moved(now.0);
                }
                let ready = head(&now).saturating_sub(self.next.sample).min(max as u64) as usize;
                if ready > 0 && (ready == max || Instant::now() >= deadline) {
                    let at = self.next;
                    fill(&self.tones, at.sample, now.0.rate, ready, out);
                    self.next.sample += ready as u64;
                    return Read::Samples(at);
                }
                if Instant::now() >= deadline {
                    return Read::Nothing;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    fn fill(tones: &[f64], first: u64, rate: u32, count: usize, out: &mut Vec<Iq>) {
        out.clear();
        out.resize(count, Iq::default());
        for hz in tones {
            let turns = hz / f64::from(rate);
            for (i, s) in out.iter_mut().enumerate() {
                let phase = (turns * (first + i as u64) as f64).fract() * TAU;
                *s += Iq::new(phase.cos() as f32, phase.sin() as f32) * 0.1;
            }
        }
    }

    /// Mix, average, take the real part. No filters worth the name.
    pub struct SimpleDsp;

    impl Dsp for SimpleDsp {
        fn path(&self, epoch: &Epoch) -> Box<dyn SignalPath> {
            Box::new(SimplePath { epoch: *epoch, channels: Vec::new(), views: Vec::new(), last_row: None })
        }
        fn cost(&self, _: &RxSpec) -> u32 {
            40
        }
        fn encoder(&self) -> Box<dyn Encoder> {
            Box::new(Plain)
        }
    }

    struct Plain;

    impl Encoder for Plain {
        fn frame(&mut self, at: At, audio: &[f32], out: &mut Vec<u8>) {
            Header { kind: Kind::Audio, codec: 0, count: audio.len() as u16, stream: 0, at }.write(out);
            out.extend(audio.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
        }
    }

    struct SimplePath {
        epoch: Epoch,
        channels: Vec<Mixer>,
        views: Vec<(ListenerId, View)>,
        last_row: Option<u64>,
    }

    struct Mixer {
        channel: Channel,
        freq_hz: f64,
        rate: u32,
        iq: bool,
        sum: Iq,
        count: u32,
        due: f64,
    }

    impl SignalPath for SimplePath {
        fn open(&mut self, channel: Channel, want: &Want) {
            let (freq_hz, rate, iq) = match *want {
                Want::Listen(spec) | Want::Record(spec) => (spec.freq_hz, spec.mode.audio_rate(), false),
                Want::Decode { freq_hz, input: Input::Audio { rate, .. } } => (freq_hz, rate, false),
                Want::Decode { freq_hz, input: Input::Iq { rate } } => (freq_hz, rate, true),
            };
            self.channels.push(Mixer { channel, freq_hz, rate, iq, sum: Iq::default(), count: 0, due: 0.0 });
        }
        fn change(&mut self, channel: Channel, spec: &RxSpec) {
            for c in self.channels.iter_mut().filter(|c| c.channel == channel) {
                c.freq_hz = spec.freq_hz;
            }
        }
        fn close(&mut self, channel: Channel) {
            self.channels.retain(|c| c.channel != channel);
        }
        fn level(&self, _: Channel) -> Option<(f32, bool)> {
            None
        }
        fn view(&mut self, who: ListenerId, view: Option<&View>) {
            self.views.retain(|(w, _)| *w != who);
            self.views.extend(view.map(|v| (who, *v)));
        }
        fn push(&mut self, first: u64, iq: &[Iq], out: &mut dyn PathOutput) {
            let rate = f64::from(self.epoch.rate);
            for c in &mut self.channels {
                let turns = (self.epoch.center_hz - c.freq_hz) / rate;
                let mut made = Vec::new();
                for (i, s) in iq.iter().enumerate() {
                    let phase = (turns * (first + i as u64) as f64).fract() * TAU;
                    c.sum += s * Iq::new(phase.cos() as f32, phase.sin() as f32);
                    c.count += 1;
                    c.due += f64::from(c.rate) / rate;
                    if c.due >= 1.0 {
                        c.due -= 1.0;
                        made.push(c.sum / c.count as f32);
                        (c.sum, c.count) = (Iq::default(), 0);
                    }
                }
                if c.iq {
                    out.channel(c.channel, first, Samples::Iq(&made));
                } else {
                    let audio: Vec<f32> = made.iter().map(|s| s.re).collect();
                    out.channel(c.channel, first, Samples::Audio(&audio));
                }
            }
            let step = u64::from(self.epoch.rate / 15);
            if !iq.is_empty() && self.last_row.is_none_or(|last| first >= last + step) {
                self.last_row = Some(first);
                let power = iq.iter().map(Iq::norm_sqr).sum::<f32>() / iq.len() as f32;
                let level = db_to_byte(10.0 * power.max(1e-15).log10());
                for (who, view) in &self.views {
                    let (low, high) = view.edges(&self.epoch);
                    let mut frame = Vec::new();
                    let at = At { epoch: self.epoch.id, sample: first };
                    Header { kind: Kind::Spectrum, codec: 0, count: view.columns(), stream: 0, at }.write(&mut frame);
                    frame.resize(frame.len() + usize::from(view.columns()), level);
                    frame.extend(low.to_le_bytes());
                    frame.extend(high.to_le_bytes());
                    out.row(*who, frame);
                }
            }
        }
        fn reset(&mut self) {
            self.last_row = None;
        }
        fn signals(&mut self) -> Vec<Signal> {
            let (low_hz, high_hz) = Mode::Usb.default_passband();
            let why = vec!["made up by the stand-in".into()];
            let freq_hz = self.epoch.center_hz;
            vec![Signal {
                freq_hz,
                low_hz,
                high_hz,
                snr_db: 20.0,
                mode: Some(Mode::Usb),
                decoder: None,
                name: None,
                why,
            }]
        }
    }

    /// One decoder, "test", that says something public and something private
    /// every quarter of a second, and one, "test-picture", that draws.
    pub struct TestDecoders;

    fn test_info() -> DecoderInfo {
        DecoderInfo {
            id: "test",
            name: "Test",
            about: "Says something public and something private",
            topic: Topic::HamContact,
            input: Input::Audio { mode: Mode::Usb, rate: 12_000, low_hz: 100.0, high_hz: 2800.0 },
        }
    }

    impl Decoders for TestDecoders {
        fn all(&self) -> Vec<DecoderInfo> {
            vec![
                test_info(),
                DecoderInfo { id: "test-owner", topic: Topic::Aircraft, ..test_info() },
                DecoderInfo { id: "test-picture", ..test_info() },
            ]
        }
        fn unavailable(&self, _: &str) -> Option<String> {
            None
        }
        fn create(&self, id: &str, freq_hz: f64, _: Epoch) -> Result<Box<dyn Decoder>, String> {
            let info = self.info(id).ok_or("no such decoder")?;
            if id == "test-picture" {
                return Ok(Box::new(TestPictures { info, freq_hz, line: 0 }));
            }
            Ok(Box::new(TestDecoder { info, freq_hz, heard: 0 }))
        }
    }

    struct TestDecoder {
        info: DecoderInfo,
        freq_hz: f64,
        heard: usize,
    }

    impl Decoder for TestDecoder {
        fn info(&self) -> &DecoderInfo {
            &self.info
        }
        fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
            let Samples::Audio(samples) = samples else { return };
            self.heard += samples.len();
            if self.heard < 3000 {
                return;
            }
            self.heard = 0;
            for (topic, text) in [(Topic::HamContact, "public"), (Topic::PrivateSpeech, "private")] {
                out.push(Decoded {
                    decoder: self.info.id.into(),
                    at,
                    freq_hz: self.freq_hz,
                    snr_db: None,
                    drift: None,
                    topic,
                    payload: Payload::Stream { text: text.into() },
                });
            }
        }
        fn reset(&mut self) {
            self.heard = 0;
        }
    }

    /// Pictures of 70 lines, one line for every block of sound.
    struct TestPictures {
        info: DecoderInfo,
        freq_hz: f64,
        line: u32,
    }

    impl Decoder for TestPictures {
        fn info(&self) -> &DecoderInfo {
            &self.info
        }
        fn push(&mut self, _: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
            let (id, line) = (self.line / 70, (self.line % 70) as u16);
            self.line += 1;
            out.push(Decoded {
                decoder: self.info.id.into(),
                at,
                freq_hz: self.freq_hz,
                snr_db: None,
                drift: None,
                topic: self.info.topic,
                payload: Payload::Picture { id, width: 4, line, rgb: vec![0, 0, 0, 255, 255, 255, 9, 9, 9, 9, 9, 9] },
            });
        }
        fn reset(&mut self) {}
    }

    pub struct OnePage;

    impl Assets for OnePage {
        fn get(&self, name: &str) -> Option<File> {
            (name == "main.js").then(|| File::new(name, "// A script for tests.\n".repeat(20)))
        }

        fn front(&self, station: &str, about: &str) -> Vec<(&'static str, File)> {
            vec![(cq_web::PAGE, File::new(cq_web::PAGE, format!("<!doctype html><title>{station}</title><p>{about}")))]
        }
    }
}
