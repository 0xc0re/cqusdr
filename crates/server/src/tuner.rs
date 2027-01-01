//! One radio that is on: its engine, its history, and the band it is on. If it
//! hangs or vanishes, only the listeners it has notice.

use crate::{
    bands::{Bands, News, is_here},
    connect::NOT_SET_UP,
    desk::Standing,
    engine::{Bench, Command, Engine, Kind, Workshop},
    gallery::Gallery,
    limits::RadioNumber,
    lock,
    memory::Memory,
    parts::{Decoders, NoRadio, Radio},
    radios::{Device, Profile},
};
use cq_decoders::recorder;
use cq_proto::{At, Band, Epoch};
use serde::Serialize;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Samples that stop for less than this are not worth a word.
const HICCUP: Duration = Duration::from_secs(1);
/// Silence of the engine that counts as trouble whatever the radio says.
const SILENCE: Duration = Duration::from_secs(5);
/// Trouble that lasts this long is told to those who listen.
const WORTH_TELLING: Duration = Duration::from_secs(5);

/// A radio and the way it was reached, or why it could not be started.
pub type Opened = Result<(Arc<dyn Radio>, String), String>;

pub struct Tuner {
    pub number: RadioNumber,
    pub bench: Bench,
    pub live: Engine,
    pub bands: Arc<Bands>,
    pub memory: Arc<Memory>,
    device: Mutex<Device>,
    /// Held while the radio is sent to a band.
    moving: Mutex<()>,
    /// How it was reached. None when it could not be started.
    way: Option<String>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Whether it can be offered to listeners.
    pub well: Arc<AtomicBool>,
    trouble: Mutex<Trouble>,
    /// The memory it has for its history.
    history_bytes: Mutex<u64>,
}

#[derive(Default)]
struct Trouble {
    since: Option<Instant>,
    why: Option<String>,
    told: bool,
}

/// What new settings ask of the radio itself.
pub enum Follow {
    Nothing,
    /// Gain, antenna and filters may differ.
    SetUp,
    /// The band that was on has changed its place or is gone.
    Move(Band),
}

/// How a radio is doing, for the owner and for `/healthz`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadioReport"))]
pub struct Report {
    pub id: String,
    pub trouble: Option<String>,
    /// Nobody has said yet how to get at it, as with the example on the first start.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional, as = "Option<bool>"))]
    pub not_set_up: bool,
    /// Left out when that is nobody's business.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub band: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional, as = "Option<cq_proto::types::Hz>"))]
    pub center_hz: Option<f64>,
    #[serde(skip)]
    owner_only: bool,
    pub rate: u32,
    pub epoch: u32,
    pub silent_s: f32,
    pub history_s: u64,
    pub skipped_samples: u64,
    /// Times its engine crashed and was started again.
    pub crashes: u64,
    pub busy: f32,
}

impl Report {
    /// The reasons for trouble can name computers and programs, so others get a fixed word.
    pub fn for_strangers(self) -> Self {
        let own = self.owner_only;
        Self {
            trouble: self.trouble.map(|_| "not working".into()),
            not_set_up: false,
            band: self.band.filter(|_| !own),
            center_hz: self.center_hz.filter(|_| !own),
            ..self
        }
    }
}

impl Tuner {
    /// With an `Err` it stands for a radio that could not be started, whose
    /// bands are still known but can't be used.
    pub fn start(
        shop: &Arc<Workshop>,
        number: RadioNumber,
        device: Device,
        radio: Opened,
        history_bytes: u64,
        news: &News,
    ) -> std::io::Result<Arc<Self>> {
        let (radio, way): (Arc<dyn Radio>, _) = match radio {
            Ok((radio, way)) => (radio, Some(way)),
            Err(why) => (Arc::new(NoRadio { epoch: nowhere(&device, number), why }), None),
        };
        let bands = Arc::new(Bands::new(device.bands(), radio.epoch(), news.clone()));
        let memory = Arc::new(Memory::with_log(shop.heard.clone(), bands.clone()));
        let bench = Bench { shop: shop.clone(), radio, decoder_slots: shop.decoder_slots.on(number) };
        let background = background(&*shop.parts.decoders, &shop.gallery, &device.bands);
        let kind = Kind::Live { bands: bands.clone(), memory: memory.clone(), background };
        let (live, thread) = Engine::start(bench.clone(), kind)?;
        let why = bench.radio.trouble();
        Ok(Arc::new(Self {
            well: Arc::new(AtomicBool::new(why.is_none())),
            number,
            bench,
            live,
            bands,
            memory,
            device: Mutex::new(device),
            moving: Mutex::default(),
            way,
            thread: Mutex::new(Some(thread)),
            trouble: Mutex::new(Trouble { why, ..Trouble::default() }),
            history_bytes: Mutex::new(history_bytes),
        }))
    }

    pub fn device(&self) -> Device {
        lock(&self.device).clone()
    }

    pub fn is(&self, id: &str) -> bool {
        lock(&self.device).id == id
    }

    pub fn way(&self) -> Option<&str> {
        self.way.as_deref()
    }

    /// Whether the band with this id is on here, for anyone to join.
    pub fn is_on(&self, band: &str) -> bool {
        self.is_well() && self.bands.now().band.id == band
    }

    pub fn is_well(&self) -> bool {
        self.well.load(Relaxed)
    }

    pub fn trouble(&self) -> Option<String> {
        if !self.engine_is_running() {
            return Some("the live engine has stopped".into());
        }
        let silent = self.live.silent_for() > SILENCE;
        self.live
            .down()
            .or_else(|| self.bench.radio.trouble())
            .or_else(|| silent.then(|| "no samples are arriving".into()))
    }

    /// The trouble it had at the last look. Never waits for the radio.
    pub fn known_trouble(&self) -> Option<String> {
        lock(&self.trouble).why.clone()
    }

    /// The highest sample rate its bands can need, which changes only with the settings.
    pub fn most_rate(&self) -> u32 {
        self.bands.all().iter().map(|b| b.rate).max().unwrap_or(1)
    }

    /// See how the radio is doing. The first says whether that changed for the
    /// listeners, the second whether to tell those who listen to it.
    pub fn look(&self) -> (bool, bool) {
        let why = self.trouble();
        let bad = why.is_some();
        let mut trouble = lock(&self.trouble);
        if !bad {
            *trouble = Trouble::default();
        }
        trouble.why = why;
        self.memory.follow();
        self.forget_old_messages();
        if !bad {
            let now = self.bands.now();
            self.bench.shop.heard.listens(&self.device().id, &now.band.id, now.epoch.center_hz);
        }
        let since = if bad { trouble.since.get_or_insert_with(Instant::now).elapsed() } else { Duration::ZERO };
        let well = !bad || self.is_well() && since < HICCUP;
        let tell = since >= WORTH_TELLING && !std::mem::replace(&mut trouble.told, since >= WORTH_TELLING);
        (self.well.swap(well, Relaxed) != well, tell)
    }

    pub fn report(&self) -> Report {
        let (now, trouble) = (self.bands.now(), self.trouble());
        Report {
            id: self.device().id,
            not_set_up: trouble.as_deref() == Some(NOT_SET_UP),
            trouble,
            owner_only: now.band.owner_only,
            band: Some(now.band.id),
            center_hz: Some(now.epoch.center_hz),
            rate: now.epoch.rate,
            epoch: now.epoch.id,
            silent_s: self.live.silent_for().as_secs_f32(),
            history_s: self.reaches_s(),
            skipped_samples: self.live.skipped(),
            crashes: self.live.crashes(),
            busy: self.live.busy(),
        }
    }

    /// Go to a band. May block for a few seconds. Listeners hear about it when
    /// the radio has really moved. Nothing happens if it was sent elsewhere since this `wish`.
    pub fn go(&self, band: &Band, wish: u64) -> Result<(), String> {
        let _one = lock(&self.moving);
        if !self.bands.is_last(wish) {
            return Ok(());
        }
        self.set_up(&band.id);
        self.bench.radio.tune(band.center_hz, band.rate).inspect_err(|e| {
            tracing::warn!("cannot move to {}: {e}", band.id);
            self.bands.give_up(wish);
        })
    }

    /// Set the radio the way this band needs it. May block for a moment.
    pub fn set_up(&self, band: &str) {
        let device = self.device();
        if let Some(program) = self.bench.radio.program() {
            program.follow(&device, device.band(band));
        }
        self.bench.radio.set_up(device.setup(device.band(band)));
    }

    /// Use the owner's new settings. The caller does what is left.
    pub fn change(&self, device: Device) -> Follow {
        let shop = &self.bench.shop;
        let mut mine = lock(&self.device);
        if *mine == device {
            return Follow::Nothing;
        }
        // Still holding the lock, so that two changes take effect in the order they came.
        self.bands.replace(device.bands());
        self.live.send(Command::Background(background(&*shop.parts.decoders, &shop.gallery, &device.bands)));
        *mine = device.clone();
        drop(mine);
        // It may have been sent somewhere else already, and its samples not be here yet.
        let wanted = self.bands.wanted();
        let same = self.bands.find(&self.bands.heading());
        let stays = same.as_ref().is_some_and(|b| match &wanted {
            Some(w) => (b.center_hz, b.rate) == (w.center_hz, w.rate),
            None => is_here(b, &self.bands.now().epoch),
        });
        if stays {
            return Follow::SetUp;
        }
        same.or_else(|| device.bands().into_iter().next()).map_or(Follow::Nothing, Follow::Move)
    }

    pub fn history_bytes(&self) -> u64 {
        *lock(&self.history_bytes)
    }

    /// How many seconds back someone can go on the band that is on.
    pub fn reaches_s(&self) -> u64 {
        let (oldest, newest) = self.bench.radio.span();
        newest.sample.saturating_sub(oldest.sample) / u64::from(self.bands.now().epoch.rate.max(1))
    }

    pub fn resize_history(&self, bytes: u64) {
        let mut now = lock(&self.history_bytes);
        if *now != bytes {
            *now = bytes;
            self.bench.radio.resize(bytes);
        }
    }

    /// Nobody can go back to before this moment. Whoever is there now jumps ahead.
    pub fn forget_history(&self) {
        // Held, so that no other size comes in between.
        let bytes = lock(&self.history_bytes);
        self.bench.radio.resize(0);
        self.bench.radio.resize(*bytes);
    }

    /// The oldest moment from which messages are kept, whether or not it can still be played.
    pub fn oldest_message(&self) -> At {
        let newest = self.bench.radio.span().1;
        let kept = self.bench.shop.keeping.message_seconds() * u64::from(self.bands.now().epoch.rate);
        At { sample: newest.sample.saturating_sub(kept), ..newest }
    }

    pub fn forget_old_messages(&self) {
        self.memory.forget_before(self.oldest_message());
    }

    pub fn engine_is_running(&self) -> bool {
        lock(&self.thread).as_ref().is_some_and(|t| !t.is_finished())
    }

    pub fn stop_engine(&self) {
        self.live.send(Command::Stop);
        let thread = lock(&self.thread).take();
        if thread.is_some_and(|t| t.join().is_err()) {
            tracing::error!("the thread that keeps a live engine had crashed");
        }
    }

    /// The owner turned it off. May block for a few seconds.
    pub fn close(&self) {
        self.well.store(false, Relaxed);
        self.stop_engine();
        self.bench.radio.close();
    }
}

/// Where a radio that could not be started would be.
fn nowhere(device: &Device, number: RadioNumber) -> Epoch {
    let (center_hz, rate) = device.bands.first().map_or((1e6, 100_000), |b| (b.center_hz, b.rate));
    // Counted from the other end, so that no real one has it.
    Epoch { id: u32::MAX - number as u32, center_hz, rate, started_ms: crate::hub::now_ms() }
}

/// What to decode all the time. Bands may overlap.
fn background(decoders: &dyn Decoders, gallery: &Gallery, bands: &[Profile]) -> Vec<Standing> {
    let mut all: Vec<(String, f64)> = Vec::new();
    for one in bands.iter().flat_map(|b| &b.background) {
        if !all.contains(one) {
            all.push(one.clone());
        }
    }
    let mut ids: Vec<String> = all.iter().map(|(id, _)| id.clone()).collect();
    ids.sort();
    ids.dedup();
    ids.retain(|id| can_run(decoders, id));
    all.retain(|(id, _)| ids.contains(id));
    let decoders = all.into_iter().map(|(decoder, freq_hz)| Standing { decoder, freq_hz, mode: None });
    let mut standing: Vec<Standing> = decoders.collect();
    for (freq_hz, mode) in bands.iter().flat_map(|b| &b.recorders).filter(|_| gallery.keeps()) {
        let one = Standing { decoder: recorder::ID.into(), freq_hz: *freq_hz, mode: Some(*mode) };
        if !standing.contains(&one) {
            standing.push(one);
        }
    }
    standing
}

/// Whether a decoder named in the settings works here. If not, say so once.
fn can_run(decoders: &dyn Decoders, id: &str) -> bool {
    let trouble = match decoders.info(id) {
        None => Some("there is no such decoder".into()),
        Some(_) => decoders.unavailable(id),
    };
    if let Some(why) = &trouble {
        tracing::warn!("not decoding {id} in the background: {why}");
    }
    trouble.is_none()
}
