//! A made-up OpenWebRX+ site on this computer, for tests and for trying by hand. It
//! knows only how the protocol looks on the line, and sends made-up sound.
//!
//! It uses nothing of this crate, because `examples/made_up_receiver.rs` contains it, too.

use cq_dsp::adpcm::Encoder;
use cq_proto::{At, frame::HEADER};
use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use serde_json::{Value, json};
use std::{
    io,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::broadcast,
    task::JoinHandle,
};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

const RATE: f64 = 12_000.0;
/// Samples in one block of compressed sound.
const BLOCK: usize = 2002;
/// All that a listener may set. Anything else makes a site forget the rest of a message.
const KNOWN: [&str; 5] = ["low_cut", "high_cut", "offset_freq", "mod", "squelch_level"];
/// What would move the radio for everyone.
const MOVES: [&str; 3] = ["selectprofile", "setfrequency", "setsdr"];

/// What a listener there is tuned to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tuned {
    /// The carrier, by the center at that moment.
    pub freq_hz: f64,
    pub modulation: String,
    pub low_hz: f64,
    pub high_hz: f64,
}

/// Makes a sample, full scale 1.0, from its number since the site began and what is
/// tuned to. For a site that hears a voice later than another, count from an earlier one.
pub type Voice = Arc<dyn Fn(u64, &Tuned) -> f32 + Send + Sync>;

/// How it receives whoever comes.
#[derive(Debug, Clone, PartialEq)]
pub enum Door {
    Open,
    /// Answers with this status instead of a websocket, as HTTP/1.0.
    Status(u16),
    /// Hangs up without a word, before the websocket or after the greeting.
    HangsUp,
    HangsUpAfterGreeting,
    /// Takes the connection and never says anything.
    SaysNothing,
    /// A websocket of something else.
    Stranger,
    /// Greets, says that it is full, and hangs up. Before or after it told its band.
    Full(String),
    FullAfterBand(String),
}

/// In which way it sends sound of two channels. Both are the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channels {
    One,
    /// A sample or a block of each by turns.
    ByTurns,
    /// Compressed, with the heads of both before the codes of both.
    TwoHeads,
}

/// How the site is.
#[derive(Clone)]
pub struct Plan {
    pub door: Door,
    pub center_hz: f64,
    pub rate_hz: f64,
    /// `adpcm` or `none`.
    pub compression: &'static str,
    pub channels: Channels,
    /// Tell center and rate in messages of their own.
    pub in_parts: bool,
    /// Bytes of sound in one message.
    pub cut: usize,
    /// Its sample clock against ours: 1.0001 is 100 millionths fast.
    pub speed: f64,
    pub voice: Voice,
    /// Bytes in a row of the waterfall, and rows a second.
    pub row: usize,
    pub rows: f64,
    pub has_sam: bool,
    pub session_timeout: Option<f64>,
    /// The whole answer to whoever asks for its `status.json`. None tells of its band and of
    /// 80 m.
    pub status: Option<String>,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            door: Door::Open,
            center_hz: 7_200_000.0,
            rate_hz: 1_000_000.0,
            compression: "adpcm",
            channels: Channels::One,
            in_parts: false,
            cut: 256,
            speed: 1.0,
            voice: Arc::new(|n, _| 0.3 * (std::f64::consts::TAU * 700.0 * n as f64 / RATE).sin() as f32),
            row: 2048,
            rows: 9.0,
            has_sam: true,
            session_timeout: None,
            status: None,
        }
    }
}

/// What it can be made to do to everyone who listens.
#[derive(Debug, Clone)]
pub enum Do {
    /// Its radio goes to another band.
    Band {
        center_hz: f64,
        rate_hz: f64,
    },
    Compression(&'static str),
    Backoff(String),
    /// Send this as it is.
    Send(Message),
    /// Bytes on the line, below the websocket.
    Raw(Vec<u8>),
    /// No sound, but all else.
    NoSound,
    /// Nothing at all, though the line stays.
    Nothing,
    /// Leave out this much of its sound.
    Skip(Duration),
    Close,
    /// Drop the line.
    Break,
}

/// Gone when dropped, with everyone who listens.
pub struct Site {
    pub port: u16,
    /// When sample 0 was.
    pub began: Instant,
    shared: Arc<Shared>,
    door: JoinHandle<()>,
}

struct Shared {
    plan: Mutex<Plan>,
    began: Instant,
    orders: broadcast::Sender<Do>,
    said: Mutex<Vec<String>>,
    visits: AtomicUsize,
    asked: AtomicUsize,
    here: AtomicUsize,
}

impl Site {
    /// Opens a port on 127.0.0.1. Port 0 takes a free one.
    pub async fn open(port: u16, plan: Plan) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port)).await?;
        let port = listener.local_addr()?.port();
        let began = Instant::now();
        let shared = Arc::new(Shared {
            plan: Mutex::new(plan),
            began,
            orders: broadcast::channel(1 << 14).0,
            said: Mutex::default(),
            visits: AtomicUsize::new(0),
            asked: AtomicUsize::new(0),
            here: AtomicUsize::new(0),
        });
        let site = shared.clone();
        let door = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let site = site.clone();
                // Ends when the listener goes, or with the site, whose orders end then.
                tokio::spawn(async move {
                    if wants_status(&stream).await {
                        site.asked.fetch_add(1, Ordering::SeqCst);
                        let _ = tell_status(&site, stream).await;
                        return;
                    }
                    site.visits.fetch_add(1, Ordering::SeqCst);
                    site.here.fetch_add(1, Ordering::SeqCst);
                    let orders = site.orders.subscribe();
                    let _ = receive(&site, stream, orders).await;
                    site.here.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Ok(Self { port, began, shared, door })
    }

    /// Everyone who is there now sees this. A new band or compression also stays for those
    /// who come later.
    pub fn order(&self, order: Do) {
        let mut plan = lock(&self.shared.plan);
        match order {
            Do::Band { center_hz, rate_hz } => (plan.center_hz, plan.rate_hz) = (center_hz, rate_hz),
            Do::Compression(compression) => plan.compression = compression,
            _ => {}
        }
        // Nobody may be there.
        let _ = self.shared.orders.send(order);
    }

    /// For whoever comes next.
    pub fn change(&self, change: impl FnOnce(&mut Plan)) {
        change(&mut lock(&self.shared.plan));
    }

    /// Every text that anyone sent, in order.
    pub fn said(&self) -> Vec<String> {
        lock(&self.shared.said).clone()
    }

    /// Those that would have moved its radio. There must never be any.
    pub fn moves(&self) -> Vec<String> {
        self.said().into_iter().filter(|text| MOVES.iter().any(|m| text.contains(m))).collect()
    }

    /// How often anyone asked for its `status.json`, which is no visit.
    pub fn asked(&self) -> usize {
        self.shared.asked.load(Ordering::SeqCst)
    }

    /// Count those anew.
    pub fn forget(&self) {
        self.shared.asked.store(0, Ordering::SeqCst);
    }

    /// How often anyone came to listen.
    pub fn visits(&self) -> usize {
        self.shared.visits.load(Ordering::SeqCst)
    }

    /// How many are connected now.
    pub fn here(&self) -> usize {
        self.shared.here.load(Ordering::SeqCst)
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.door.abort();
        let _ = self.shared.orders.send(Do::Break);
    }
}

fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

type Gone<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Line = SplitSink<WebSocketStream<TcpStream>, Message>;

async fn wants_status(stream: &TcpStream) -> bool {
    const ASKS: &[u8] = b"GET /status.json ";
    let mut start = [0; ASKS.len()];
    loop {
        match stream.peek(&mut start).await {
            Ok(count) if count > 0 && ASKS.starts_with(&start[..count]) => {
                if count == ASKS.len() {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            _ => return false,
        }
    }
}

async fn tell_status(site: &Shared, mut stream: TcpStream) -> Gone {
    let plan = lock(&site.plan).clone();
    let _ = stream.read(&mut [0; 2048]).await?;
    let answer = match plan.door {
        Door::Status(status) => format!("HTTP/1.0 {status} So\r\n\r\nNo."),
        Door::SaysNothing => {
            while stream.read(&mut [0; 2048]).await? > 0 {}
            return Ok(());
        }
        _ => plan.status.unwrap_or_else(|| {
            let band = |center: f64, rate: f64| json!({ "name": "Band", "center_freq": center, "sample_rate": rate });
            let profiles = [band(plan.center_hz, plan.rate_hz), band(3_750_000.0, 500_000.0)];
            let sdrs = json!([{ "name": "One", "type": "Made up", "profiles": profiles }]);
            let all =
                json!({ "receiver": { "name": "Made up" }, "max_clients": 20, "version": "v1.2.108", "sdrs": sdrs });
            format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{all}")
        }),
    };
    stream.write_all(answer.as_bytes()).await?;
    Ok(())
}

async fn receive(site: &Shared, mut stream: TcpStream, mut orders: broadcast::Receiver<Do>) -> Gone {
    let plan = lock(&site.plan).clone();
    match plan.door {
        Door::Status(status) => {
            let _ = stream.read(&mut [0; 2048]).await?;
            let answer = format!("HTTP/1.0 {status} So\r\nLocation: http://127.0.0.1:1/\r\n\r\nNo.");
            stream.write_all(answer.as_bytes()).await?;
            return Ok(());
        }
        Door::HangsUp => {
            let _ = stream.read(&mut [0; 2048]).await?;
            return Ok(());
        }
        Door::SaysNothing => {
            while stream.read(&mut [0; 2048]).await? > 0 {}
            return Ok(());
        }
        _ => {}
    }
    // The same line a second time, for what goes below the websocket.
    let below = std::net::TcpStream::from(rustix::io::dup(&stream)?);
    let (mut line, mut heard) = accept_async(stream).await?.split();
    let mut guest = Guest { packed: plan.compression == "adpcm", plan, ..Guest::default() };
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    let (mut rows, mut dead) = (0_u64, false);
    let mut greeted: Option<Instant> = None;
    loop {
        tokio::select! {
            text = heard.next() => {
                let Some(message) = text else { return Ok(()) };
                let Message::Text(text) = message? else { continue };
                lock(&site.said).push(text.to_string());
                if greeted.is_none() && text.starts_with("SERVER DE CLIENT") {
                    if !guest.greet(&mut line).await? {
                        line.close().await?;
                        return Ok(());
                    }
                    greeted = Some(Instant::now());
                } else {
                    guest.obey(&text);
                }
            }
            order = orders.recv() => match order? {
                Do::Band { center_hz, rate_hz } => {
                    (guest.plan.center_hz, guest.plan.rate_hz) = (center_hz, rate_hz);
                    guest.begin_afresh();
                    guest.tell_band(&mut line).await?;
                }
                Do::Compression(compression) => {
                    guest.plan.compression = compression;
                    guest.packed = compression == "adpcm";
                    guest.begin_afresh();
                    line.send(config(json!({ "audio_compression": compression }))).await?;
                }
                Do::Backoff(why) => {
                    line.send(backoff(&why)).await?;
                    line.close().await?;
                    return Ok(());
                }
                Do::Send(message) => line.send(message).await?,
                Do::Raw(bytes) => {
                    // As much as fits; it doesn't wait.
                    let _ = io::Write::write(&mut &below, &bytes)?;
                }
                Do::NoSound => guest.started = false,
                Do::Nothing => dead = true,
                Do::Skip(time) => guest.skip(time),
                Do::Close => {
                    line.close().await?;
                    return Ok(());
                }
                Do::Break => return Ok(()),
            },
            _ = tick.tick() => {
                let Some(since) = greeted.filter(|_| !dead) else { continue };
                let due = (since.elapsed().as_secs_f64() * guest.plan.rows) as u64;
                for row in rows..due {
                    line.feed(Message::binary([&[1][..], &vec![row as u8; guest.plan.row]].concat())).await?;
                    line.feed(text(json!({ "type": "smeter", "value": 1.5e-9 }))).await?;
                }
                rows = due;
                guest.send_sound(site.began, &mut line).await?;
                line.flush().await?;
            }
        }
    }
}

fn text(value: Value) -> Message {
    Message::text(value.to_string())
}

fn config(value: Value) -> Message {
    text(json!({ "type": "config", "value": value }))
}

fn backoff(why: &str) -> Message {
    text(json!({ "type": "backoff", "reason": why }))
}

/// One who listens there.
#[derive(Default)]
struct Guest {
    plan: Plan,
    packed: bool,
    offset_hz: f64,
    tuned: Option<Tuned>,
    started: bool,
    /// The number of the next sample.
    next: Option<u64>,
    encoder: Option<Encoder>,
    samples: Vec<f32>,
    /// Bytes that don't fill a message yet.
    bytes: Vec<u8>,
}

impl Guest {
    /// False if it won't have them.
    async fn greet(&mut self, line: &mut Line) -> Gone<bool> {
        let server = if self.plan.door == Door::Stranger { "teapot" } else { "openwebrx" };
        line.send(Message::text(format!("CLIENT DE SERVER server={server} version=v1.2.108"))).await?;
        match self.plan.door.clone() {
            Door::HangsUpAfterGreeting => return Ok(false),
            Door::Full(why) => {
                line.send(backoff(&why)).await?;
                return Ok(false);
            }
            _ => {}
        }
        let details = json!({ "receiver_name": "Made up", "session_timeout": self.plan.session_timeout });
        line.send(text(json!({ "type": "receiver_details", "value": details }))).await?;
        let more = json!({ "audio_compression": self.plan.compression, "waterfall_colors": [0, 1], "max_clients": 20 });
        line.send(config(more)).await?;
        self.tell_band(line).await?;
        let mut modes = vec!["usb", "lsb", "am", "nfm"];
        modes.extend(self.plan.has_sam.then_some("sam"));
        let modes: Vec<_> = modes.iter().map(|m| json!({ "modulation": m, "name": m, "type": "analog" })).collect();
        line.send(text(json!({ "type": "modes", "value": modes }))).await?;
        if let Door::FullAfterBand(why) = &self.plan.door {
            line.send(backoff(why)).await?;
            return Ok(false);
        }
        Ok(true)
    }

    async fn tell_band(&self, line: &mut Line) -> Gone {
        let Plan { center_hz, rate_hz, in_parts, .. } = self.plan;
        let profile = format!("{:.0}", center_hz / 1e3);
        let named = json!([{ "id": format!("one|{profile}"), "name": format!("Radio at {profile} kHz") }]);
        line.send(text(json!({ "type": "profiles", "value": named }))).await?;
        let ids = json!({ "sdr_id": "one", "profile_id": profile });
        if in_parts {
            for part in [ids, json!({ "samp_rate": rate_hz }), json!({ "center_freq": center_hz })] {
                line.send(config(part)).await?;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        } else {
            let mut whole = ids;
            whole["center_freq"] = json!(center_hz);
            whole["samp_rate"] = json!(rate_hz);
            line.send(config(whole)).await?;
        }
        Ok(())
    }

    fn obey(&mut self, text: &str) {
        let Ok(message) = serde_json::from_str::<Value>(text) else { return };
        if message["type"] != "dspcontrol" {
            return;
        }
        if message["action"] == "start" {
            self.started = true;
        }
        let Some(params) = message["params"].as_object() else { return };
        let mut tuned = self.tuned.take().unwrap_or_default();
        for (name, value) in params.iter().take_while(|(name, _)| KNOWN.contains(&name.as_str())) {
            let number = value.as_f64().unwrap_or_default();
            match name.as_str() {
                "low_cut" => tuned.low_hz = number,
                "high_cut" => tuned.high_hz = number,
                "mod" => tuned.modulation = value.as_str().unwrap_or_default().into(),
                "offset_freq" => self.offset_hz = number,
                _ => {}
            }
        }
        self.tuned = Some(tuned);
    }

    /// As when its radio restarts: a new `SYNC`, wherever the old block was.
    fn begin_afresh(&mut self) {
        (self.next, self.encoder) = (None, None);
        self.samples.clear();
        self.bytes.clear();
    }

    fn skip(&mut self, time: Duration) {
        let count = (time.as_secs_f64() * RATE) as u64;
        self.next = self.next.map(|n| n + count);
        self.encoder = None;
        self.samples.clear();
        self.bytes.clear();
    }

    /// All that is due by now.
    async fn send_sound(&mut self, began: Instant, line: &mut Line) -> Gone {
        let Some(mut tuned) = self.tuned.clone().filter(|_| self.started) else { return Ok(()) };
        tuned.freq_hz = self.plan.center_hz + self.offset_hz;
        let now = (began.elapsed().as_secs_f64() * RATE * self.plan.speed) as u64;
        let from = self.next.unwrap_or(now);
        self.samples.extend((from..now).map(|n| (self.plan.voice)(n, &tuned)));
        self.next = Some(now.max(from));
        if self.packed {
            let whole = self.samples.len() / BLOCK * BLOCK;
            for block in self.samples[..whole].chunks(BLOCK) {
                let mut frame = Vec::new();
                let encoder = self.encoder.get_or_insert_with(|| Encoder::new(0));
                encoder.frame(At { epoch: 0, sample: 0 }, block, &mut frame);
                let [low, high, index, _] = frame[HEADER..HEADER + 4] else { unreachable!("four bytes") };
                let (head, codes) = ([index, 0, low, high], &frame[HEADER + 4..]);
                let parts: &[&[u8]] = match self.plan.channels {
                    Channels::One => &[b"SYNC", &head, codes],
                    Channels::ByTurns => &[b"SYNC", &head, codes, b"SYNC", &head, codes],
                    Channels::TwoHeads => &[b"SYNC", &head, &head, codes, codes],
                };
                self.bytes.extend(parts.concat());
            }
            self.samples.drain(..whole);
        } else {
            let times = if self.plan.channels == Channels::One { 1 } else { 2 };
            let bytes = |s: f32| ((s * 32767.0) as i16).to_le_bytes().repeat(times);
            self.bytes.extend(self.samples.drain(..).flat_map(bytes));
        }
        let whole = self.bytes.len() / self.plan.cut * self.plan.cut;
        for piece in self.bytes[..whole].chunks(self.plan.cut) {
            line.feed(Message::binary([&[2], piece].concat())).await?;
        }
        self.bytes.drain(..whole);
        Ok(())
    }
}
