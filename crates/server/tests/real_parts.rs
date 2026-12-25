//! The engine with the real history, signal processing and page, on a made-up radio.

use cq_proto::{
    At, Epoch, Iq, IqChunk, IqSource, Mode, Role, RxSpec, ServerMsg, SourceError,
    frame::{Header, Kind},
};
use cq_radio::{HistoryWriter, Radio};
use cq_server::{
    bands::{Bands, News},
    connect,
    desk::{Opening, Standing},
    engine::{Bench, Command, Engine, Kind as EngineKind, Workshop},
    gallery::Gallery,
    limits::{Slots, Who},
    outbox::{Item, Outbox},
    parts::{Opener, Radio as Tunable, Read, Wanted},
    radios::{Device, Radios},
    view::View,
};
use std::{
    f64::consts::TAU,
    sync::Arc,
    thread::sleep,
    time::{Duration, Instant},
};
use tokio::time::timeout;

const RATE: u32 = 250_000;
const HERE: f64 = 3_750_000.0;
const THERE: f64 = 7_150_000.0;

/// Sends one carrier 10 kHz above the center, in real time.
struct Carrier {
    epoch: Epoch,
    next: u64,
    started: Instant,
}

impl IqSource for Carrier {
    fn tune(&mut self, center_hz: f64, rate: u32) -> Result<(), SourceError> {
        self.epoch = Epoch { id: self.epoch.id + 1, center_hz, rate, started_ms: 0 };
        (self.next, self.started) = (0, Instant::now());
        Ok(())
    }

    fn read(&mut self) -> Result<IqChunk, SourceError> {
        let (first, count) = (self.next, u64::from(self.epoch.rate / 100));
        self.next += count;
        let turns = 10_000.0 / f64::from(self.epoch.rate);
        let samples = (first..self.next).map(|n| {
            let phase = (turns * n as f64).fract() * TAU;
            Iq::new(phase.cos() as f32, phase.sin() as f32) * 0.1
        });
        let samples = samples.collect();
        let due = self.started + Duration::from_secs_f64(self.next as f64 / f64::from(self.epoch.rate));
        sleep(due.saturating_duration_since(Instant::now()));
        Ok(IqChunk { epoch: self.epoch, first, samples })
    }
}

fn radio() -> Arc<dyn Tunable> {
    let epoch = Epoch { id: 0, center_hz: HERE, rate: RATE, started_ms: 0 };
    let source = Carrier { epoch, next: 0, started: Instant::now() };
    let radio = Radio::spawn(source, HistoryWriter::new(50_000_000)).expect("starts");
    connect::running(radio).expect("samples arrive")
}

/// Nothing here starts a radio by itself.
struct Nobody;

impl Opener for Nobody {
    fn wanted(&self, _: &Radios) -> Vec<Wanted> {
        Vec::new()
    }
    fn open(&self, _: &Device, _: &str, _: u64) -> Result<Arc<dyn Tunable>, String> {
        Err("not here".into())
    }
}

fn bench(radio: Arc<dyn Tunable>, decoders: usize, gallery: Arc<Gallery>) -> Bench {
    let shop = Workshop {
        reports: cq_server::reports::Reports::new(Default::default(), Default::default(), false),
        parts: Arc::new(connect::parts(Arc::new(Nobody))),
        decoder_slots: Slots::new(decoders, 1),
        gallery,
        voices: Default::default(),
        names: Default::default(),
        heard: Default::default(),
    };
    Bench { decoder_slots: shop.decoder_slots.on(1), radio, shop: Arc::new(shop) }
}

/// Sound and rows of one listener for a while.
async fn collect(out: &Outbox, seconds: f32) -> Vec<(Header, Vec<u8>)> {
    let end = Instant::now() + Duration::from_secs_f32(seconds);
    let mut all = Vec::new();
    while let Ok(item) = timeout(end.saturating_duration_since(Instant::now()), out.next()).await {
        if let Item::Frame(frame) = item {
            all.push((Header::read(&frame).expect("header"), frame.to_vec()));
        }
    }
    all
}

fn sound(frames: &[(Header, Vec<u8>)]) -> Vec<At> {
    let sound: Vec<At> = frames.iter().filter(|(h, _)| h.kind == Kind::Audio).map(|(h, _)| h.at).collect();
    let step = u64::from(RATE / 25);
    assert!(
        sound.windows(2).all(|w| w[0].epoch != w[1].epoch || (w[1].sample - w[0].sample).abs_diff(step) <= 1),
        "a gap"
    );
    sound
}

/// Where the brightest column of a row is, in hertz.
fn brightest(row: &[u8], count: usize) -> f64 {
    let (levels, edges) = row[20..].split_at(count);
    let edge = |i: usize| f64::from_le_bytes(edges[i..i + 8].try_into().expect("8 bytes"));
    let column = (0..count).max_by_key(|i| levels[*i]).expect("columns") as f64;
    edge(0) + (edge(8) - edge(0)) * (column + 0.5) / count as f64
}

#[tokio::test]
async fn listeners_follow_the_radio_to_another_band_and_into_the_past() {
    let radio = radio();
    let bands = Arc::new(Bands::new(Radios::default().running().bands(), radio.epoch(), News::default()));
    let bench = bench(radio.clone(), 1, Default::default());
    let kind = EngineKind::Live { bands: bands.clone(), memory: Default::default(), background: vec![] };
    let (live, thread) = Engine::start(bench.clone(), kind).expect("engine");
    let out = Arc::new(Outbox::new(Role::Visitor));
    let tap = out.new_tap();
    live.send(Command::Join { who: 1, tap: tap.clone(), view: View::new(HERE - 50_000.0, HERE + 50_000.0, 500) });
    for (rx, freq_hz) in [(1, HERE + 9_000.0), (2, THERE + 9_000.0)] {
        let spec = RxSpec::new(freq_hz, Mode::Usb);
        live.send(Command::Open(Opening {
            who: 1,
            rx,
            stream: rx,
            spec,
            decoder: None,
            tap: tap.clone(),
            payer: Who::Server,
        }));
    }

    let frames = collect(&out, 1.5).await;
    assert!(sound(&frames).len() >= 30);
    assert!(frames.iter().all(|(h, _)| h.kind == Kind::Spectrum || h.stream == 1));
    let (header, row) = frames.iter().rfind(|(h, _)| h.kind == Kind::Spectrum).expect("rows");
    assert!((brightest(row, header.count.into()) - HERE - 10_000.0).abs() < 200.0);

    // The other band: receiver 1 waits there and receiver 2 wakes up.
    radio.tune(THERE, RATE).expect("tunes");
    let frames = collect(&out, 1.5).await;
    let after = frames.iter().filter(|(h, _)| h.at.epoch == 1 && h.kind == Kind::Audio).collect::<Vec<_>>();
    assert!(after.len() >= 25 && after.iter().all(|(h, _)| h.stream == 2), "{} frames", after.len());
    assert_eq!(bands.now().epoch, radio.epoch());
    let (oldest, newest) = radio.span();
    assert_eq!((oldest, newest.epoch), (At { epoch: 1, sample: 0 }, 1));

    // Back in time on the new band, which starts exactly where asked.
    let slot = Slots::new(1, 1).take(Who::Server).expect("free");
    let from = At { epoch: 1, sample: 100_000 };
    let (past, past_thread) =
        Engine::start(bench, EngineKind::Past { bands: bands.clone(), from, slot }).expect("engine");
    let mine = Arc::new(Outbox::new(Role::Visitor));
    let tap = mine.new_tap();
    past.send(Command::Join { who: 2, tap: tap.clone(), view: None });
    let spec = RxSpec::new(THERE + 9_000.0, Mode::Usb);
    past.send(Command::Open(Opening { who: 2, rx: 1, stream: 1, spec, decoder: None, tap, payer: Who::Server }));
    let started = sound(&collect(&mine, 1.0).await)[0];
    assert!((100_000..150_000).contains(&started.sample), "{started:?}");

    for (engine, thread) in [(live, thread), (past, past_thread)] {
        engine.send(Command::Stop);
        thread.join().expect("ends cleanly");
    }
}

/// Someone talking for four seconds of every nine, 10 kHz above the center,
/// over a little noise.
struct Talker {
    epoch: Epoch,
    next: u64,
    started: Instant,
    noise: u32,
}

impl IqSource for Talker {
    fn tune(&mut self, _: f64, _: u32) -> Result<(), SourceError> {
        Ok(())
    }

    fn read(&mut self) -> Result<IqChunk, SourceError> {
        let (first, count, rate) = (self.next, u64::from(self.epoch.rate / 100), f64::from(self.epoch.rate));
        self.next += count;
        let samples = (first..self.next).map(|n| {
            let second = n as f64 / rate;
            let talks = (1.0..5.0).contains(&(second % 9.0));
            // Louder and softer, five times a second, like syllables.
            let loud = if talks { 0.12 + 0.1 * (second * 5.0 * TAU).sin() } else { 0.0 };
            let turn = |hz: f64| (hz / rate * n as f64).fract() * TAU;
            let voice = [10_700.0, 11_400.0].map(|hz| Iq::from_polar(loud as f32 / 2.0, turn(hz) as f32));
            let mut hiss = || {
                self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((self.noise >> 8) as f32 / 8_388_608.0 - 1.0) * 0.01
            };
            voice[0] + voice[1] + Iq::new(hiss(), hiss())
        });
        let samples = samples.collect();
        let due = self.started + Duration::from_secs_f64(self.next as f64 / rate);
        sleep(due.saturating_duration_since(Instant::now()));
        Ok(IqChunk { epoch: self.epoch, first, samples })
    }
}

#[tokio::test]
async fn a_transmission_is_recorded_from_beginning_to_end_for_the_owner() {
    let epoch = Epoch { id: 0, center_hz: HERE, rate: RATE, started_ms: 1_000_000 };
    let source = Talker { epoch, next: 0, started: Instant::now(), noise: 1 };
    let radio = Radio::spawn(source, HistoryWriter::new(50_000_000)).expect("starts");
    let radio = connect::running(radio).expect("samples arrive");
    let bands = Arc::new(Bands::new(Radios::default().running().bands(), radio.epoch(), News::default()));
    let dir = tempfile::tempdir().expect("a folder");
    let gallery = Arc::new(Gallery::open(dir.path(), 10_000_000).expect("opens"));
    // One where they talk, one where nobody does.
    let recorder = |freq_hz| Standing { decoder: cq_decoders::recorder::ID.into(), freq_hz, mode: Some(Mode::Usb) };
    let background = vec![recorder(HERE + 10_000.0), recorder(HERE - 40_000.0)];
    let kind = EngineKind::Live { bands, memory: Default::default(), background };
    let (live, thread) = Engine::start(bench(radio, 2, gallery.clone()), kind).expect("engine");
    let all = || gallery.list(Role::Owner, u64::MAX, 10, |_| true);
    let until = Instant::now() + Duration::from_secs(20);
    while all().is_empty() && Instant::now() < until {
        sleep(Duration::from_millis(100));
    }
    live.send(Command::Stop);
    thread.join().expect("ends cleanly");

    let found = all();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].freq_hz, found[0].mode), (HERE + 10_000.0, Some(Mode::Usb)));
    // The gate stays open a little longer, in case they go on.
    assert!((3.8..5.2).contains(&found[0].seconds) && found[0].at_ms.abs_diff(1_001_000) < 300, "{found:?}");
    assert!(gallery.list(Role::Visitor, u64::MAX, 10, |_| true).is_empty(), "only for the owner");
    let (_, path) = gallery.find(Role::Owner, found[0].id).expect("kept");
    let wav = std::fs::read(path).expect("reads");
    assert_eq!((&wav[..4], &wav[24..28]), (&b"RIFF"[..], &12_000u32.to_le_bytes()[..]));
}

/// Sends as [`Carrier`] does, but is gone for a while once. Positions go on by
/// the clock, and what follows comes in one burst.
struct Outage {
    carrier: Carrier,
    burst: usize,
}

impl IqSource for Outage {
    fn tune(&mut self, center_hz: f64, rate: u32) -> Result<(), SourceError> {
        self.carrier.tune(center_hz, rate)
    }

    fn read(&mut self) -> Result<IqChunk, SourceError> {
        let mut chunk = self.carrier.read()?;
        if chunk.first == u64::from(RATE / 2) {
            // Half a minute later by the clock, without the wait.
            self.carrier.next += 30 * u64::from(RATE);
            self.carrier.started -= Duration::from_secs(30);
        } else if chunk.first > 30 * u64::from(RATE) && self.burst > 0 {
            self.burst -= 1;
            // Enough for a block of the history at once.
            chunk.samples.resize(20_000, Iq::default());
            self.carrier.next = chunk.first + 20_000;
        }
        Ok(chunk)
    }
}

#[test]
fn a_radio_that_was_gone_did_not_make_us_too_slow() {
    for _ in 0..5 {
        let epoch = Epoch { id: 0, center_hz: HERE, rate: RATE, started_ms: 0 };
        let source = Outage { carrier: Carrier { epoch, next: 0, started: Instant::now() }, burst: 3 };
        let radio = connect::running(Radio::spawn(source, HistoryWriter::new(50_000_000)).expect("starts"));
        let radio = radio.expect("samples arrive");
        let bands = Arc::new(Bands::new(Radios::default().running().bands(), radio.epoch(), News::default()));
        let kind = EngineKind::Live { bands, memory: Default::default(), background: vec![] };
        let (live, thread) = Engine::start(bench(radio, 1, Default::default()), kind).expect("engine");
        let until = Instant::now() + Duration::from_secs(5);
        while live.position() < 31 * u64::from(RATE) && Instant::now() < until {
            sleep(Duration::from_millis(10));
        }
        assert!(live.position() >= 31 * u64::from(RATE), "it goes on after the gap");
        assert_eq!(live.skipped(), 0);
        live.send(Command::Stop);
        thread.join().expect("ends cleanly");
    }
}

/// Two broadcasters over a little noise, one second of them round and round.
struct Broadcasters {
    epoch: Epoch,
    second: Vec<Iq>,
    next: u64,
    started: Instant,
}

impl Broadcasters {
    fn new(epoch: Epoch, stations: [f64; 2]) -> Self {
        let (rate, mut noise) = (f64::from(epoch.rate), 1_u32);
        let mut hiss = move || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 8) as f32 / 8_388_608.0 - 1.0
        };
        let sample = |n: u32| {
            let t = f64::from(n) / rate;
            // Their sound: a few tones that come and go.
            let sound: f64 = (1..=12).map(|k| (TAU * 290.0 * f64::from(k) * t).sin() / 24.0).sum();
            let loud = 0.1 * (1.0 + sound * (TAU * 4.0 * t).sin().max(0.0));
            let of = |hz: f64| Iq::from_polar(loud as f32, (TAU * ((hz - epoch.center_hz) * t).fract()) as f32);
            of(stations[0]) + of(stations[1]) + Iq::new(hiss(), hiss()) * 0.004
        };
        Self { epoch, second: (0..epoch.rate).map(sample).collect(), next: 0, started: Instant::now() }
    }
}

impl IqSource for Broadcasters {
    fn tune(&mut self, _: f64, _: u32) -> Result<(), SourceError> {
        Ok(())
    }

    fn read(&mut self) -> Result<IqChunk, SourceError> {
        let (first, count) = (self.next, self.second.len() / 100);
        self.next += count as u64;
        let from = first as usize % self.second.len();
        let due = self.started + Duration::from_secs_f64(self.next as f64 / f64::from(self.epoch.rate));
        sleep(due.saturating_duration_since(Instant::now()));
        Ok(IqChunk { epoch: self.epoch, first, samples: self.second[from..from + count].to_vec() })
    }
}

#[tokio::test]
async fn a_strong_station_outside_the_band_is_not_offered() {
    // The radio hears from 6.905 to 7.395 MHz, but 40 m ends at 7.3.
    let epoch = Epoch { id: 0, center_hz: THERE, rate: 500_000, started_ms: 0 };
    let (inside, outside) = (7_200_000.0, 7_355_000.0);
    let source = Broadcasters::new(epoch, [inside, outside]);
    let radio = connect::running(Radio::spawn(source, HistoryWriter::new(50_000_000)).expect("starts"));
    let radio = radio.expect("samples arrive");
    let bands = Arc::new(Bands::new(Radios::default().running().bands(), epoch, News::default()));
    assert_eq!(bands.now().band.id, "40m");
    let bench = bench(radio, 1, Default::default());
    let live = EngineKind::Live { bands: bands.clone(), memory: Default::default(), background: vec![] };
    let slot = Slots::new(1, 1).take(Who::Server).expect("free");
    let past = EngineKind::Past { bands, from: At { epoch: 0, sample: 0 }, slot };
    for kind in [live, past] {
        let (engine, thread) = Engine::start(bench.clone(), kind).expect("engine");
        let out = Arc::new(Outbox::new(Role::Visitor));
        engine.send(Command::Join { who: 1, tap: out.new_tap(), view: None });
        let mut found = Vec::new();
        let until = Instant::now() + Duration::from_secs(20);
        while found.is_empty() && Instant::now() < until {
            if let Ok(Item::Text(text)) = timeout(Duration::from_secs(1), out.next()).await
                && let Ok(ServerMsg::Signals { signals, .. }) = serde_json::from_str(text.as_str())
            {
                found = signals;
            }
        }
        engine.send(Command::Stop);
        thread.join().expect("ends cleanly");
        let places: Vec<f64> = found.iter().map(|s| s.freq_hz).collect();
        assert!(places.iter().any(|hz| (hz - inside).abs() < 1000.0), "{places:?}");
        assert!(places.iter().all(|hz| *hz <= 7_300_000.0), "{places:?}");
    }
}

#[test]
fn readers_keep_to_the_size_asked_for_and_report_moves() {
    let radio = radio();
    let mut reader = radio.reader(radio.span().0);
    let (mut iq, mut next, mut moved) = (Vec::new(), 0, None);
    let until = Instant::now() + Duration::from_secs(3);
    let mut tuned = false;
    while moved.is_none() && Instant::now() < until {
        match reader.read(&mut iq, 1000, Duration::from_millis(100)) {
            Read::Samples(at) => {
                assert_eq!(at, At { epoch: 0, sample: next });
                assert!((1..=1000).contains(&iq.len()));
                next += iq.len() as u64;
            }
            Read::Moved(epoch) => moved = Some(epoch),
            Read::Nothing => {}
        }
        if next > 50_000 && !tuned {
            tuned = true;
            radio.tune(THERE, RATE).expect("tunes");
        }
    }
    assert_eq!(moved.map(|e| (e.id, e.center_hz)), Some((1, THERE)));
    // The first samples of the new band are not lost.
    assert_eq!(reader.read(&mut iq, 1000, Duration::from_secs(1)), Read::Samples(At { epoch: 1, sample: 0 }));
    assert_eq!(iq.len(), 1000);
}

#[test]
fn the_real_page_is_served() {
    let assets = connect::parts(Arc::new(Nobody)).assets;
    assert!(
        assets.front("Home", "").iter().any(|(name, file)| *name == "index.html" && file.kind.starts_with("text/html"))
    );
    assert!(assets.get("main.js").is_some_and(|file| file.gzip.is_some()));
}
