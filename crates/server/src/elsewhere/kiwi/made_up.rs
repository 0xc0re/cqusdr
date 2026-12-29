//! A made-up KiwiSDR on this computer, for tests and for trying by hand. It knows only how
//! the protocol looks on the line, and sends made-up sound. Nobody has compared it with a
//! real one yet.
//!
//! It uses nothing of this crate, like the made-up OpenWebRX+ site.

use futures_util::{SinkExt, StreamExt, stream::SplitSink};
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

/// Its flags.
pub const COMPRESSED: u8 = 0x10;
pub const AFRESH: u8 = 0x20;
pub const LITTLE: u8 = 0x80;

/// What a listener there is tuned to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tuned {
    pub freq_hz: f64,
    pub modulation: String,
    pub low_hz: f64,
    pub high_hz: f64,
}

/// Makes a sample, full scale 1.0, from the seconds since the site began and what is tuned
/// to. For a site that hears a voice later than another, take something off the seconds.
pub type Voice = Arc<dyn Fn(f64, &Tuned) -> f32 + Send + Sync>;

/// How it receives whoever comes.
#[derive(Debug, Clone, PartialEq)]
pub enum Door {
    Open,
    /// Answers with this status instead of a websocket.
    Status(u16),
    /// Hangs up without a word, before the websocket or after it.
    HangsUp,
    HangsUpAfterGreeting,
    /// Takes the connection and never says anything.
    SaysNothing,
    /// A websocket of something else.
    Stranger,
    /// Says this once somebody is there, and closes.
    Says(String),
    /// Greets, says this, and drops the line, all at once.
    SaysAndDrops(String),
}

/// How the site is.
#[derive(Clone)]
pub struct Plan {
    pub door: Door,
    /// What it says first, once somebody signed in. By default its two rates and a little more.
    pub greeting: Vec<String>,
    /// Samples a second, really.
    pub rate: f64,
    /// Samples in a frame.
    pub frame: usize,
    /// Which byte comes first.
    pub little: bool,
    /// How long somebody may be quiet.
    pub patience: Duration,
    pub voice: Voice,
}

impl Default for Plan {
    fn default() -> Self {
        Self::at(12_000.0, 12_001.3)
    }
}

impl Plan {
    /// With these rates, the one by name and the one measured.
    pub fn at(audio_rate: f64, rate: f64) -> Self {
        let greeting = [
            "MSG version_maj=1 version_min=902".into(),
            "MSG badp=0".into(),
            format!("MSG audio_rate={audio_rate} sample_rate={rate:.6}"),
        ];
        Self {
            door: Door::Open,
            greeting: greeting.into(),
            rate,
            frame: 512,
            little: false,
            patience: Duration::from_secs(60),
            voice: Arc::new(|time, _| 0.3 * (std::f64::consts::TAU * 700.0 * time).sin() as f32),
        }
    }
}

/// What it can be made to do to everyone who listens.
#[derive(Debug, Clone)]
pub enum Do {
    /// Send this as it is.
    Send(Message),
    /// Bytes on the line, below the websocket.
    Raw(Vec<u8>),
    /// Leave out so many frames, which its numbers show.
    Skip(u32),
    /// The next frame has this number.
    Number(u32),
    /// The next frame has these flags, too.
    Flags(u8),
    /// Its rate was measured again.
    Rate(f64),
    /// No sound, but all else.
    NoSound,
    /// Nothing at all, though the line stays.
    Nothing,
    Close,
    /// Drop the line.
    Break,
}

/// Gone when dropped, with everyone who listens.
pub struct Site {
    pub port: u16,
    /// Second 0 of its sound.
    pub began: Instant,
    shared: Arc<Shared>,
    door: JoinHandle<()>,
}

struct Shared {
    plan: Mutex<Plan>,
    began: Instant,
    orders: broadcast::Sender<Do>,
    said: Mutex<Vec<String>>,
    paths: Mutex<Vec<String>>,
    visits: AtomicUsize,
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
            paths: Mutex::default(),
            visits: AtomicUsize::new(0),
            here: AtomicUsize::new(0),
        });
        let site = shared.clone();
        let door = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let site = site.clone();
                // Ends when the listener goes, or with the site, whose orders end then.
                tokio::spawn(async move {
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

    /// Everyone who is there now sees this.
    pub fn order(&self, order: Do) {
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

    /// The paths that were asked for.
    pub fn paths(&self) -> Vec<String> {
        lock(&self.shared.paths).clone()
    }

    /// How often anyone came.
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

/// What stands in the first line of a request, which stays to be read.
async fn path(stream: &TcpStream) -> Gone<String> {
    let mut start = [0; 256];
    loop {
        let count = stream.peek(&mut start).await?;
        let text = String::from_utf8_lossy(&start[..count]);
        if count == 0 || count == start.len() || text.contains("\r\n") {
            return Ok(text.split(' ').nth(1).unwrap_or_default().into());
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

async fn receive(site: &Shared, mut stream: TcpStream, mut orders: broadcast::Receiver<Do>) -> Gone {
    let plan = lock(&site.plan).clone();
    let path = path(&stream).await?;
    lock(&site.paths).push(path);
    match plan.door {
        Door::Status(status) => {
            let _ = stream.read(&mut [0; 2048]).await?;
            let answer = format!("HTTP/1.1 {status} So\r\nLocation: http://127.0.0.1:1/\r\n\r\nNo.");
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
    let mut guest = Guest { rate: plan.rate, plan, ..Guest::default() };
    let mut tick = tokio::time::interval(Duration::from_millis(10));
    let (mut last_word, mut dead) = (Instant::now(), false);
    loop {
        tokio::select! {
            text = heard.next() => {
                let Some(message) = text else { return Ok(()) };
                let Message::Text(text) = message? else { continue };
                last_word = Instant::now();
                lock(&site.said).push(text.to_string());
                if text.starts_with("SET auth ") {
                    if !guest.greet(&mut line).await? {
                        return Ok(());
                    }
                } else {
                    guest.obey(&text);
                }
            }
            order = orders.recv() => match order? {
                Do::Send(message) => line.send(message).await?,
                Do::Raw(bytes) => {
                    // As much as fits; it doesn't wait.
                    let _ = io::Write::write(&mut &below, &bytes)?;
                }
                Do::Skip(frames) => guest.number = guest.number.wrapping_add(frames),
                Do::Number(number) => guest.number = number,
                Do::Flags(flags) => guest.flags = flags,
                Do::Rate(rate) => {
                    // Its sound goes on where it is.
                    let now = site.began.elapsed().as_secs_f64();
                    (guest.rate, guest.next) = (rate, Some((now * rate) as u64));
                    line.send(Message::text(format!("MSG sample_rate={rate:.6}"))).await?;
                }
                Do::NoSound => guest.muted = true,
                Do::Nothing => dead = true,
                Do::Close => {
                    line.close().await?;
                    return Ok(());
                }
                Do::Break => return Ok(()),
            },
            _ = tick.tick() => {
                if last_word.elapsed() > guest.plan.patience {
                    return Ok(());
                }
                if !dead {
                    guest.send_sound(site.began, &mut line).await?;
                }
            }
        }
    }
}

/// One who listens there.
#[derive(Default)]
struct Guest {
    plan: Plan,
    rate: f64,
    tuned: Option<Tuned>,
    /// What else has to be said before there is sound.
    rate_ok: bool,
    gain: bool,
    /// Compressed is what it is unless one asks.
    plain: bool,
    muted: bool,
    /// Which sample comes next, counted since the site began.
    next: Option<u64>,
    number: u32,
    flags: u8,
}

impl Guest {
    /// False if it won't have them.
    async fn greet(&mut self, line: &mut Line) -> Gone<bool> {
        match &self.plan.door {
            Door::HangsUpAfterGreeting => {}
            Door::Says(words) => {
                line.send(Message::text(words)).await?;
                line.close().await?;
            }
            Door::SaysAndDrops(words) => {
                for words in self.plan.greeting.iter().chain([words]) {
                    line.feed(Message::text(words)).await?;
                }
                line.flush().await?;
            }
            Door::Stranger => {
                line.send(Message::text("hello from a teapot")).await?;
                return Ok(true);
            }
            _ => {
                for words in &self.plan.greeting {
                    // As bytes, while what is said later may be text.
                    line.send(Message::binary(words.clone().into_bytes())).await?;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn obey(&mut self, text: &str) {
        self.rate_ok |= text.starts_with("SET AR OK in=");
        self.gain |= text.starts_with("SET agc=");
        self.plain |= text == "SET compression=0";
        if !text.starts_with("SET mod=") {
            return;
        }
        let mut tuned = Tuned::default();
        for (name, value) in text.split(' ').filter_map(|part| part.split_once('=')) {
            let number = || value.parse().unwrap_or_default();
            match name {
                "mod" => tuned.modulation = value.into(),
                "low_cut" => tuned.low_hz = number(),
                "high_cut" => tuned.high_hz = number(),
                "freq" => tuned.freq_hz = 1000.0 * number(),
                _ => {}
            }
        }
        self.tuned = Some(tuned);
    }

    /// All whole frames that are due by now.
    async fn send_sound(&mut self, began: Instant, line: &mut Line) -> Gone {
        let Some(tuned) = self.tuned.clone().filter(|_| self.rate_ok && self.gain && !self.muted) else {
            return Ok(());
        };
        let now = (began.elapsed().as_secs_f64() * self.rate) as u64;
        let mut next = self.next.unwrap_or(now);
        while next + self.plan.frame as u64 <= now {
            let mut flags = std::mem::take(&mut self.flags);
            flags |= if self.plain { 0 } else { COMPRESSED };
            flags |= if self.plan.little { LITTLE } else { 0 };
            let mut frame = [&b"SND"[..], &[flags], &self.number.to_le_bytes(), &[2, 0x80]].concat();
            for n in next..next + self.plan.frame as u64 {
                let sample = ((self.plan.voice)(n as f64 / self.rate, &tuned) * 32767.0) as i16;
                frame.extend(if self.plan.little { sample.to_le_bytes() } else { sample.to_be_bytes() });
            }
            line.feed(Message::binary(frame)).await?;
            self.number = self.number.wrapping_add(1);
            next += self.plan.frame as u64;
        }
        self.next = Some(next);
        line.flush().await?;
        Ok(())
    }
}
