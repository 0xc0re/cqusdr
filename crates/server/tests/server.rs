//! The whole server over real sockets, with stand-in radio and processing.

use cq_proto::{
    ClientMsg, Mode, PROTOCOL_VERSION, Payload, Role, RxSpec, ServerMsg,
    frame::{HEADER, Header, Kind},
    privacy::Topic,
    source::Setup,
};
use cq_server::{
    config::Config,
    gallery::{Item, Kind as ItemKind},
    hub::Hub,
    parts::{
        Parts,
        stand_in::{self, SimRadio},
    },
    radios::Radios,
    serving,
};
use futures_util::{SinkExt, StreamExt};
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{Instant, sleep, timeout_at},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Error, Message, client::IntoClientRequest},
};

/// Saving all settings in one file.
#[path = "server/backup.rs"]
mod backup;
/// Hearing a receiver from other places as well.
#[path = "server/elsewhere.rs"]
mod elsewhere;
/// What is kept, for how long, and forgetting it.
#[path = "server/kept.rs"]
mod kept;
/// The settings of `config.toml` that the page changes.
#[path = "server/options.rs"]
mod options;
/// How the station is, and what it is called.
#[path = "server/overview.rs"]
mod overview;
/// Who may do what, and who may come in.
#[path = "server/people.rs"]
mod people;
mod seen;
/// Several radios at once.
#[path = "server/several.rs"]
mod several;
/// Fine traces for Conversations.
#[path = "server/traces.rs"]
mod traces;

const RATE: u32 = 96_000;
const ONE: f64 = 1_000_000.0;
const TWO: f64 = 2_000_000.0;
const SETTINGS: &str = r#"
station = "Test"
trusted_proxies = ["127.0.0.1"]
origins = []
[limits]
listeners = 20
listeners_per_address = 5
receivers = 4
owner_receivers = 6
receivers_total = 50
receivers_per_address = 9
messages_per_second = 40
playheads = 2
playheads_per_address = 2
decoders = 4
[[bands]]
id = "one"
name = "Band one"
low_hz = 950000.0
high_hz = 1050000.0
center_hz = 1000000.0
rate = 96000
segments = []
[[bands]]
id = "two"
name = "Band two"
low_hz = 1950000.0
high_hz = 2050000.0
center_hz = 2000000.0
rate = 96000
segments = []
"#;

struct Server {
    at: SocketAddr,
    hub: Arc<Hub>,
    data: PathBuf,
    setups: Arc<std::sync::Mutex<Vec<Setup>>>,
}

impl Server {
    async fn start() -> Self {
        Self::start_with(SETTINGS, 60).await
    }

    async fn start_with(settings: &str, history_s: u64) -> Self {
        let radio = SimRadio::tones(ONE, RATE, &[1000.0, 5000.0], Duration::from_secs(history_s));
        let setups = radio.setups.clone();
        Self::start_on(settings, "", stand_in::parts(radio), setups).await
    }

    /// With this `radios.toml`, if there is something in it.
    async fn start_on(settings: &str, radios: &str, parts: Parts, setups: Arc<std::sync::Mutex<Vec<Setup>>>) -> Self {
        Self::start_on_with(settings, radios, parts, setups, &[]).await
    }

    /// And with these files in its folder.
    async fn start_on_with(
        settings: &str,
        radios: &str,
        parts: Parts,
        setups: Arc<std::sync::Mutex<Vec<Setup>>>,
        files: &[(&str, &str)],
    ) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let data = std::env::temp_dir().join(format!("cqusdr-test-{}-{number}", std::process::id()));
        std::fs::create_dir_all(data.join("map")).expect("data dir");
        std::fs::write(data.join("map/7-38-47.bin"), "a piece of map").expect("a map");
        if !radios.is_empty() {
            std::fs::write(data.join("radios.toml"), radios).expect("radios");
        }
        for (name, text) in files {
            std::fs::write(data.join(name), text).expect("a file");
        }
        let config = Config::parse(settings).expect("settings");
        let hub = Hub::start(config, parts, &data).expect("hub");
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("socket");
        let at = socket.local_addr().expect("address");
        tokio::spawn(serving::serve(socket, hub.clone(), std::future::pending()));
        Self { at, hub, data, setups }
    }

    /// Connect as if from the address 10.0.0.`n`.
    async fn connect(&self, n: u8, headers: &[(&'static str, &str)]) -> Result<Client, Error> {
        let mut request = format!("ws://{}/ws", self.at).into_client_request()?;
        let own = [("origin", format!("http://{}", self.at)), ("x-forwarded-for", format!("10.0.0.{n}"))];
        for (name, value) in own.iter().map(|(n, v)| (*n, v.as_str())).chain(headers.iter().copied()) {
            request.headers_mut().insert(name, value.parse().expect("header"));
        }
        let (socket, _) = tokio_tungstenite::connect_async(request).await?;
        Ok(Client { socket })
    }

    async fn visitor(&self, n: u8) -> Client {
        self.greeted(n, &[]).await.0
    }

    /// The owner's cookie.
    async fn sign_in(&self) -> String {
        let key = std::fs::read_to_string(self.data.join("owner-key")).expect("key");
        let reply = self.post("/api/sign-in", &format!(r#"{{"key":"{}"}}"#, key.trim()), "").await;
        assert!(reply.contains("HttpOnly; SameSite=Strict"), "{reply}");
        reply.split("set-cookie: ").nth(1).and_then(|c| c.split(';').next()).expect("cookie").into()
    }

    async fn owner(&self) -> Client {
        let (client, welcome) = self.greeted(200, &[("cookie", &self.sign_in().await)]).await;
        assert!(matches!(welcome, ServerMsg::Welcome { role: Role::Owner, max_receivers: 6, .. }));
        client
    }

    /// Status and answer of a request about the settings.
    async fn settings(&self, what: &str, body: &str, cookie: &str) -> (u16, String) {
        let (at, length) = (self.at, body.len());
        let reply = self
            .request(format!(
                "{what} HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nCookie: {cookie}\r\n\
                 Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            ))
            .await;
        let (head, body) = reply.split_once("\r\n\r\n").expect("an answer");
        (head[9..12].parse().expect("status"), body.into())
    }

    async fn greeted(&self, n: u8, headers: &[(&'static str, &str)]) -> (Client, ServerMsg) {
        let mut client = self.connect(n, headers).await.expect("connects");
        client.send(ClientMsg::Hello { protocol: PROTOCOL_VERSION }).await;
        let welcome = client.wait(|m| matches!(m, ServerMsg::Welcome { .. })).await;
        (client, welcome)
    }

    async fn request(&self, text: String) -> String {
        let mut socket = TcpStream::connect(self.at).await.expect("connects");
        socket.write_all(text.as_bytes()).await.expect("sends");
        let mut reply = String::new();
        socket.read_to_string(&mut reply).await.expect("replies");
        if let (Some((head, body)), Some((status, answer))) =
            (text.split_once("\r\n\r\n"), reply.split_once("\r\n\r\n"))
        {
            let what = head.split(" HTTP/").next().unwrap_or_default();
            seen::request(what, body, status[9..12].parse().unwrap_or_default(), answer);
        }
        reply
    }

    async fn get(&self, path: &str) -> String {
        self.request(format!("GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n", self.at)).await
    }

    async fn post(&self, path: &str, body: &str, extra: &str) -> String {
        let (at, length) = (self.at, body.len());
        self.request(format!(
            "POST {path} HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nContent-Type: application/json\r\n\
             Content-Length: {length}\r\nConnection: close\r\n{extra}\r\n{body}"
        ))
        .await
    }

    async fn health(&self) -> serde_json::Value {
        let reply = self.get("/healthz").await;
        serde_json::from_str(reply.split("\r\n\r\n").nth(1).expect("body")).expect("json")
    }

    /// Wait for a number in /healthz to become `want`.
    async fn settles(&self, name: &str, want: u64) {
        for _ in 0..50 {
            if self.health().await[name] == want {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("{name} is {} and not {want}", self.health().await[name]);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.hub.stop_engine();
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

struct Client {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

enum Got {
    Message(ServerMsg),
    Frame(Header, Vec<u8>),
    End,
}

impl Client {
    async fn send(&mut self, message: ClientMsg) {
        let text = serde_json::to_string(&message).expect("json");
        seen::message("ClientMsg", &text);
        self.raw(&text).await;
    }

    async fn raw(&mut self, text: &str) {
        self.socket.send(Message::text(text)).await.expect("sends");
    }

    async fn got(&mut self, until: Instant) -> Option<Got> {
        loop {
            return Some(match timeout_at(until, self.socket.next()).await.ok()? {
                Some(Ok(Message::Text(text))) => {
                    seen::message("ServerMsg", &text);
                    Got::Message(serde_json::from_str(&text).expect("valid message"))
                }
                Some(Ok(Message::Binary(b))) => Got::Frame(Header::read(&b).expect("header"), b[HEADER..].to_vec()),
                Some(Ok(Message::Close(_)) | Err(_)) | None => Got::End,
                Some(Ok(_)) => continue,
            });
        }
    }

    async fn wait(&mut self, wanted: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        let until = Instant::now() + Duration::from_secs(5);
        let mut others = Vec::new();
        while let Some(got) = self.got(until).await {
            match got {
                Got::Message(m) if wanted(&m) => return m,
                Got::Message(m) => others.push(m),
                Got::Frame(..) => {}
                Got::End => break,
            }
        }
        panic!("the message never came, only {others:?}");
    }

    async fn error(&mut self) -> String {
        match self.wait(|m| matches!(m, ServerMsg::Error { .. })).await {
            ServerMsg::Error { message, .. } => message,
            _ => unreachable!(),
        }
    }

    async fn ends(&mut self) -> bool {
        let until = Instant::now() + Duration::from_secs(15);
        while let Some(got) = self.got(until).await {
            if matches!(got, Got::End) {
                return true;
            }
        }
        false
    }

    /// Why the server ends this connection.
    async fn last_words(&mut self) -> String {
        let until = Instant::now() + Duration::from_secs(5);
        while let Ok(Some(Ok(message))) = tokio::time::timeout_at(until, self.socket.next()).await {
            if let Message::Close(why) = message {
                return why.expect("a reason").reason.to_string();
            }
        }
        panic!("it goes on");
    }

    async fn open(&mut self, id: u32, spec: RxSpec) -> u32 {
        self.open_with(id, spec, None).await
    }

    async fn open_with(&mut self, id: u32, spec: RxSpec, decoder: Option<&str>) -> u32 {
        self.send(ClientMsg::Open { id, spec, decoder: decoder.map(String::from) }).await;
        match self.wait(|m| matches!(m, ServerMsg::Opened { .. } | ServerMsg::Closed { .. })).await {
            ServerMsg::Opened { id: opened, audio, .. } if opened == id => audio,
            other => panic!("expected {id} to open, got {other:?}"),
        }
    }

    async fn refused(&mut self, id: u32, spec: RxSpec, decoder: Option<&str>) -> String {
        self.send(ClientMsg::Open { id, spec, decoder: decoder.map(String::from) }).await;
        match self.wait(|m| matches!(m, ServerMsg::Opened { .. } | ServerMsg::Closed { .. })).await {
            ServerMsg::Closed { id: refused, why } if refused == id => why,
            other => panic!("expected {id} to be refused, got {other:?}"),
        }
    }

    /// Everything that arrives in this many seconds, or until the connection ends.
    async fn collect(&mut self, seconds: f32) -> Vec<Got> {
        let until = Instant::now() + Duration::from_secs_f32(seconds);
        let mut all = Vec::new();
        while let Some(got) = self.got(until).await {
            // A closed socket answers at once, forever, so the time never runs out.
            let ended = matches!(got, Got::End);
            all.push(got);
            if ended {
                break;
            }
        }
        all
    }

    /// Start positions of the audio frames of one stream over some seconds.
    async fn audio(&mut self, stream: u32, seconds: f32) -> Vec<u64> {
        let is_ours = |h: &Header| h.kind == Kind::Audio && h.stream == stream;
        let all = self.collect(seconds).await;
        all.iter()
            .filter_map(|g| if let Got::Frame(h, _) = g { is_ours(h).then_some(h.at.sample) } else { None })
            .collect()
    }
}

fn usb(freq_hz: f64) -> RxSpec {
    RxSpec::new(freq_hz, Mode::Usb)
}

/// Radio samples in one audio frame of 40 ms.
const FRAME: u64 = RATE as u64 / 25;

fn unbroken(starts: &[u64]) -> bool {
    starts.windows(2).all(|w| w[1] - w[0] == FRAME)
}

#[tokio::test]
async fn sound_waterfall_and_signals_arrive() {
    let server = Server::start().await;
    let mut me = server.visitor(1).await;
    sleep(Duration::from_secs(2)).await;
    me.send(ClientMsg::View { low_hz: ONE - 1000.0, high_hz: ONE + 1000.0, columns: 300 }).await;
    let stream = me.open(7, usb(ONE)).await;
    let all = me.collect(2.0).await;
    let (mut sound, mut rows, mut earlier, mut signals) = (Vec::new(), 0, Vec::new(), 0);
    for got in all {
        match got {
            Got::Frame(h, body) if h.kind == Kind::Spectrum => {
                assert_eq!((h.count, body.len()), (300, 316));
                assert_eq!(body[300..308], (ONE - 1000.0).to_le_bytes());
                if h.stream == 0 { rows += 1 } else { earlier.push(h.at.sample) }
            }
            Got::Frame(h, body) => {
                assert_eq!((h.stream, h.codec, h.count, body.len()), (stream, 0, 480, 960));
                sound.push(h.at.sample);
            }
            Got::Message(ServerMsg::Signals { .. }) => signals += 1,
            _ => {}
        }
    }
    assert!((40..=52).contains(&sound.len()), "{} sound frames", sound.len());
    assert!(unbroken(&sound));
    assert!(rows >= 20, "{rows} rows");
    assert!((1..=3).contains(&signals), "{signals} signal lists");
    // The two seconds before the view was asked for are drawn too.
    assert!(earlier.len() >= 20 && earlier.is_sorted(), "{} earlier rows", earlier.len());
}

#[tokio::test]
async fn equal_receivers_cost_one() {
    let server = Server::start().await;
    let (mut a, mut b) = (server.visitor(1).await, server.visitor(2).await);
    let sa = a.open(1, usb(ONE)).await;
    server.settles("live_channels", 1).await;
    let sb = b.open(9, usb(ONE)).await;
    b.open(10, usb(ONE)).await;
    server.settles("receivers_open", 3).await;
    server.settles("live_channels", 1).await;
    // Someone else retuning must not move mine.
    b.send(ClientMsg::Change { id: 9, spec: usb(ONE + 500.0) }).await;
    server.settles("live_channels", 2).await;
    assert!(unbroken(&a.audio(sa, 1.0).await));
    assert!(!b.audio(sb, 0.5).await.is_empty());
    b.send(ClientMsg::Change { id: 9, spec: usb(ONE) }).await;
    server.settles("live_channels", 1).await;
    drop(b);
    server.settles("receivers_open", 1).await;
    a.send(ClientMsg::Close { id: 1 }).await;
    server.settles("live_channels", 0).await;
}

#[tokio::test]
async fn going_back_affects_only_me() {
    let server = Server::start().await;
    let (mut me, mut other) = (server.visitor(1).await, server.visitor(2).await);
    let mine = me.open(1, usb(ONE)).await;
    let theirs = other.open(1, usb(ONE)).await;
    sleep(Duration::from_secs(3)).await;
    me.collect(0.1).await;
    me.send(ClientMsg::Seek { seconds_ago: 2.0 }).await;
    let ServerMsg::Playhead { at, live: false, paused: false } =
        me.wait(|m| matches!(m, ServerMsg::Playhead { .. })).await
    else {
        panic!("should be in the past")
    };
    server.settles("extra_playheads", 1).await;
    let past = me.audio(mine, 1.0).await;
    assert!((15..=30).contains(&past.len()), "{} frames", past.len());
    assert!(unbroken(&past) && past[0].abs_diff(at.sample) < FRAME, "asked for {} and got {}", at.sample, past[0]);
    // Whoever takes nothing for seconds goes on with the sound of now.
    other.collect(0.3).await;
    assert!(unbroken(&other.audio(theirs, 0.5).await));

    me.send(ClientMsg::Seek { seconds_ago: 0.0 }).await;
    me.wait(|m| matches!(m, ServerMsg::Playhead { live: true, .. })).await;
    // Anything from the past that was already on its way arrived before this.
    let live = me.audio(mine, 0.5).await;
    server.settles("extra_playheads", 0).await;
    assert!(live.len() > 8 && live.iter().all(|s| *s > at.sample + 2 * u64::from(RATE)));
}

#[tokio::test]
async fn pausing_costs_nothing_and_resumes_in_place() {
    let server = Server::start().await;
    let mut me = server.visitor(1).await;
    let stream = me.open(1, usb(ONE)).await;
    sleep(Duration::from_millis(500)).await;
    me.send(ClientMsg::Pause { on: true }).await;
    let ServerMsg::Playhead { at, paused: true, .. } = me.wait(|m| matches!(m, ServerMsg::Playhead { .. })).await
    else {
        panic!("should pause")
    };
    server.settles("live_channels", 0).await;
    me.collect(0.1).await;
    assert!(me.audio(stream, 1.0).await.is_empty());
    me.send(ClientMsg::Pause { on: false }).await;
    let resumed = me.audio(stream, 0.5).await;
    assert!(resumed[0].abs_diff(at.sample) < 2 * FRAME, "paused at {} and resumed at {}", at.sample, resumed[0]);
}

/// What the page does when it was paused and lost its connection.
#[tokio::test]
async fn a_newcomer_can_go_back_to_a_moment_and_be_paused_there() {
    let server = Server::start().await;
    sleep(Duration::from_secs(3)).await;
    let mut me = server.visitor(1).await;
    me.send(ClientMsg::Pause { on: true }).await;
    let ServerMsg::Playhead { at: now, paused: true, .. } = me.wait(|m| matches!(m, ServerMsg::Playhead { .. })).await
    else {
        panic!("should pause")
    };
    me.send(ClientMsg::Seek { seconds_ago: 2.0 }).await;
    let ServerMsg::Playhead { at, live: false, paused: true } =
        me.wait(|m| matches!(m, ServerMsg::Playhead { .. })).await
    else {
        panic!("should still be paused")
    };
    let stream = me.open(1, usb(ONE)).await;
    assert!(me.audio(stream, 1.0).await.is_empty());
    assert!(at.sample < now.sample, "went from {} to {}", now.sample, at.sample);
    me.send(ClientMsg::Pause { on: false }).await;
    let resumed = me.audio(stream, 0.5).await;
    assert!(resumed[0].abs_diff(at.sample) < 3 * FRAME, "paused at {} and resumed at {}", at.sample, resumed[0]);
}

#[tokio::test]
async fn again_catches_up_and_hands_over() {
    let server = Server::start().await;
    let mut me = server.visitor(1).await;
    let stream = me.open(1, usb(ONE)).await;
    let other = me.open(2, usb(ONE + 2000.0)).await;
    sleep(Duration::from_millis(1500)).await;
    // The replay may begin before another live frame arrives, so the jump is seen from these.
    let before = me.collect(0.1).await;
    me.send(ClientMsg::Again { id: 1, seconds: 1.0 }).await;
    let mut starts = Vec::new();
    let mut others = Vec::new();
    for got in before.into_iter().chain(me.collect(6.0).await) {
        if let Got::Frame(h, _) = got {
            if h.stream == stream {
                starts.push(h.at.sample)
            } else if h.stream == other {
                others.push(h.at.sample)
            }
        }
    }
    let back = starts.windows(2).position(|w| w[1] < w[0]).expect("a jump back");
    let jump = (starts[back] - starts[back + 1]) as f64 / f64::from(RATE);
    assert!((0.7..1.2).contains(&jump), "went back {jump} s");
    let after = &starts[back + 1..];
    assert!(after.windows(2).all(|w| w[1] + FRAME > w[0]), "time runs forward");
    let longest = after.windows(2).map(|w| w[1] - w[0]).max().expect("frames");
    assert!(longest <= FRAME * 7 / 4, "a hole of {:.1} frames where it joins", longest as f64 / FRAME as f64 - 1.0);
    let fast = after.windows(2).filter(|w| w[1] - w[0] > FRAME + FRAME / 10).count();
    // One second at 1.25 times speed takes four seconds, or 100 frames.
    assert!((80..=115).contains(&fast), "{fast} fast frames");
    assert!(unbroken(&after[after.len() - 20..]), "live again at the end");
    assert!(unbroken(&others), "the other receiver is not disturbed");
    server.settles("extra_playheads", 0).await;
}

#[tokio::test]
async fn visitors_never_receive_private_text() {
    let server = Server::start().await;
    let mut visitor = server.visitor(1).await;
    let mut owner = server.owner().await;
    visitor.open_with(1, usb(ONE), Some("test")).await;
    owner.open_with(1, usb(ONE), Some("test")).await;
    let texts = |all: Vec<Got>| -> Vec<(Topic, String)> {
        let text = |g| match g {
            Got::Message(ServerMsg::Decoded { id: Some(1), item }) => match item.payload {
                Payload::Stream { text } => Some((item.topic, text)),
                _ => None,
            },
            _ => None,
        };
        all.into_iter().filter_map(text).collect()
    };
    let (seen, all) = tokio::join!(visitor.collect(2.0), owner.collect(2.0));
    for (query, found) in [("private", false), ("public", true)] {
        visitor.send(ClientMsg::Search { query: query.into() }).await;
        let answer = visitor.wait(|m| matches!(m, ServerMsg::Results { .. })).await;
        let ServerMsg::Results { hits, .. } = answer else { unreachable!() };
        assert_eq!(!hits.is_empty(), found, "{query}");
    }
    let (seen, all) = (texts(seen), texts(all));
    assert!(seen.len() >= 3 && seen.iter().all(|(t, s)| *t == Topic::HamContact && s == "public"), "{seen:?}");
    assert!(all.iter().any(|(t, _)| *t == Topic::PrivateSpeech));
    server.settles("decoders", 1).await;
    assert!(visitor.refused(2, usb(ONE), Some("test-owner")).await.contains("owner"));
    owner.open_with(2, usb(ONE), Some("test-owner")).await;
}

#[tokio::test]
async fn owner_moves_the_band_and_receivers_return() {
    let server = Server::start().await;
    let (mut owner, mut visitor) = (server.owner().await, server.visitor(1).await);
    let stream = visitor.open(1, usb(ONE)).await;
    server.settles("live_channels", 1).await;
    owner.send(ClientMsg::AskBand { band: "two".into() }).await;
    let ServerMsg::BandChanged { band, epoch, by } = visitor.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await
    else {
        unreachable!()
    };
    assert_eq!((band.as_str(), epoch.center_hz, by.as_str()), ("two", TWO, "the owner"));
    server.settles("live_channels", 0).await;
    visitor.collect(0.1).await;
    assert!(visitor.audio(stream, 0.5).await.is_empty());
    // Receivers waiting for their band do not use up this one's.
    for id in 2..=5 {
        visitor.open(id, usb(TWO + f64::from(id) * 100.0)).await;
    }
    assert!(visitor.refused(6, usb(TWO), None).await.contains("4 receivers"));
    owner.send(ClientMsg::AskBand { band: "one".into() }).await;
    visitor.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    assert!(visitor.audio(stream, 1.0).await.len() > 10);
    server.settles("live_channels", 1).await;
}

#[tokio::test]
async fn visitors_ask_and_the_others_decide() {
    let server = Server::start().await;
    let (mut a, mut b, mut c) = (server.visitor(1).await, server.visitor(2).await, server.visitor(3).await);
    a.send(ClientMsg::AskBand { band: "nowhere".into() }).await;
    assert!(a.error().await.contains("no such band"));
    a.send(ClientMsg::AskBand { band: "two".into() }).await;
    let ServerMsg::BandAsked { ask, seconds: 10, .. } = b.wait(|m| matches!(m, ServerMsg::BandAsked { .. })).await
    else {
        panic!("should be asked")
    };
    // The asker's own answer and a second one from the same listener don't count.
    a.send(ClientMsg::Vote { ask, yes: true }).await;
    b.send(ClientMsg::Vote { ask, yes: true }).await;
    b.send(ClientMsg::Vote { ask, yes: true }).await;
    c.send(ClientMsg::Vote { ask, yes: true }).await;
    let answer = a.wait(|m| matches!(m, ServerMsg::BandAnswer { .. })).await;
    assert_eq!(answer, ServerMsg::BandAnswer { ask, moved: true, yes: 2, no: 0 });
    a.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    b.send(ClientMsg::AskBand { band: "one".into() }).await;
    assert!(b.error().await.contains("ask again"));
    // The owner need not wait.
    let mut owner = server.owner().await;
    owner.send(ClientMsg::AskBand { band: "one".into() }).await;
    b.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
}

#[tokio::test]
async fn visitors_change_the_band_themselves_where_the_owner_allows_it() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let (status, text) =
        server.settings("PUT /api/station", r#"{"call": "", "grid": "", "open_bands": true}"#, &cookie).await;
    assert_eq!(status, 200, "{text}");
    let ((mut a, welcome), mut b) = (server.greeted(1, &[]).await, server.visitor(2).await);
    let ServerMsg::Welcome { features, .. } = welcome else { panic!("a welcome") };
    assert!(features.contains(&"open_bands".into()));
    a.send(ClientMsg::AskBand { band: "two".into() }).await;
    let first = |m: &ServerMsg| matches!(m, ServerMsg::BandChanged { .. } | ServerMsg::BandAsked { .. });
    assert!(matches!(b.wait(first).await, ServerMsg::BandChanged { .. }), "nobody is asked");
    b.send(ClientMsg::AskBand { band: "one".into() }).await;
    assert!(b.error().await.contains("a moment ago"));
    let mut owner = server.owner().await;
    owner.send(ClientMsg::AskBand { band: "one".into() }).await;
    b.wait(first).await;
}

#[tokio::test]
async fn listeners_see_where_the_others_are() {
    let server = Server::start().await;
    let (mut a, mut b) = (server.visitor(1).await, server.visitor(2).await);
    a.open(1, usb(ONE)).await;
    let place = |m: ServerMsg| match m {
        ServerMsg::Tuned { spots } => spots.iter().map(|s| (s.freq_hz, s.mode, s.count)).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    let is_tuned = |m: &ServerMsg| matches!(m, ServerMsg::Tuned { .. });
    let told = b.wait(is_tuned).await;
    let text = serde_json::to_string(&told).expect("json");
    assert!(!text.contains("10.0.0"), "nothing about who it is: {text}");
    assert_eq!(place(told), [(ONE, Mode::Usb, 1)]);
    for got in a.collect(1.5).await {
        assert!(!matches!(got, Got::Message(m) if is_tuned(&m)), "one's own is no news");
    }
    // On another band nobody is here, and whoever leaves is gone.
    let mut owner = server.owner().await;
    assert_eq!(place(owner.wait(is_tuned).await), [(ONE, Mode::Usb, 1)]);
    drop(a);
    assert_eq!(place(b.wait(is_tuned).await), []);
}

#[tokio::test]
async fn silence_is_not_a_yes_and_being_alone_is() {
    let server = Server::start().await;
    let (mut a, b) = (server.visitor(1).await, server.visitor(2).await);
    a.send(ClientMsg::AskBand { band: "two".into() }).await;
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(9) {
        for got in a.collect(0.5).await {
            assert!(!matches!(got, Got::Message(ServerMsg::BandAnswer { .. })), "too early");
        }
    }
    let answer = a.wait(|m| matches!(m, ServerMsg::BandAnswer { .. })).await;
    assert!(matches!(answer, ServerMsg::BandAnswer { moved: false, yes: 0, no: 0, .. }));
    drop((a, b));
    server.settles("listeners", 0).await;
    let mut c = server.visitor(3).await;
    c.send(ClientMsg::AskBand { band: "two".into() }).await;
    c.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
}

#[tokio::test]
async fn limits_hold_per_connection_and_address() {
    let server = Server::start().await;
    let (mut a, mut b, mut c) = (server.visitor(1).await, server.visitor(1).await, server.visitor(1).await);
    for id in 0..4 {
        a.open(id, usb(ONE)).await;
        b.open(id, usb(ONE)).await;
    }
    assert!(a.refused(4, usb(ONE), None).await.contains("4 receivers"));
    c.open(0, usb(ONE)).await;
    assert!(c.refused(1, usb(ONE), None).await.contains("your address"));
    c.send(ClientMsg::Open { id: 0, spec: usb(ONE), decoder: None }).await;
    assert!(c.error().await.contains("already open"));

    let (_d, _e) = (server.visitor(1).await, server.visitor(1).await);
    // A browser shows the reason only of a connection that was open.
    let mut told = Vec::new();
    for _ in 0..4 {
        let mut sixth = server.connect(1, &[]).await.expect("is told why");
        assert!(sixth.last_words().await.starts_with("Too many windows are open from your address"));
        told.push(sixth);
    }
    let Err(Error::Http(reply)) = server.connect(1, &[]).await else { panic!("so many are not told") };
    assert_eq!(reply.status(), 429);
    server.visitor(2).await;

    sleep(Duration::from_secs(1)).await;
    a.send(ClientMsg::Seek { seconds_ago: 1.0 }).await;
    b.send(ClientMsg::Seek { seconds_ago: 1.0 }).await;
    server.settles("extra_playheads", 2).await;
    c.send(ClientMsg::Seek { seconds_ago: 1.0 }).await;
    assert!(c.error().await.contains("listening back"));
    c.wait(|m| matches!(m, ServerMsg::Playhead { live: true, .. })).await;
}

#[tokio::test]
async fn hostile_messages_are_survived() {
    let server = Server::start().await;
    let mut me = server.visitor(1).await;
    let bad_specs = [
        RxSpec { low_hz: -1e9, ..usb(ONE) },
        RxSpec { low_hz: 100.0, high_hz: 50.0, ..usb(ONE) },
        usb(ONE + 46_000.0), // in the band, but past what the radio hears
        usb(-5.0),
        usb(1e300),
    ];
    for spec in bad_specs {
        me.refused(1, spec, None).await;
    }
    me.refused(1, usb(ONE), Some("../../bin/sh")).await;
    let odd = [
        r#"{"type":"view","low_hz":1e308,"high_hz":-1e308,"columns":65535}"#,
        r#"{"type":"seek","seconds_ago":-1e30}"#,
        r#"{"type":"seek","seconds_ago":1e60}"#,
        r#"{"type":"again","id":4000000000,"seconds":1e30}"#,
        r#"{"type":"change","id":9,"spec":{}}"#,
        r#"{"type":"hello","protocol":3}"#,
        r#"{"type":"open","id":-1}"#,
        "[[[[[[",
    ];
    for text in odd {
        me.raw(text).await;
        me.error().await;
    }
    // Far more than the history holds is just the oldest part.
    me.send(ClientMsg::Seek { seconds_ago: 3e38 }).await;
    me.wait(|m| matches!(m, ServerMsg::Playhead { .. })).await;
    me.send(ClientMsg::Vote { ask: 77, yes: true }).await;
    for _ in 0..10 {
        me.raw("nonsense").await;
    }
    assert!(me.ends().await);

    let mut big = server.visitor(1).await;
    let _ = big.socket.send(Message::text("x".repeat(100_000))).await;
    assert!(big.ends().await);
    let mut rude = server.connect(1, &[]).await.expect("connects");
    rude.send(ClientMsg::Pause { on: true }).await;
    assert!(rude.ends().await);
    let mut old = server.connect(1, &[]).await.expect("connects");
    old.send(ClientMsg::Hello { protocol: 999 }).await;
    assert!(old.ends().await);

    server.settles("listeners", 0).await;
    let mut fine = server.visitor(1).await;
    let stream = fine.open(1, usb(ONE)).await;
    assert!(unbroken(&fine.audio(stream, 0.5).await));
}

#[tokio::test]
async fn floods_are_slowed_and_the_last_message_counts() {
    let server = Server::start().await;
    let mut me = server.visitor(1).await;
    me.open(1, usb(ONE)).await;
    let start = Instant::now();
    for i in 0..120 {
        me.send(ClientMsg::Change { id: 1, spec: usb(ONE + f64::from(i)) }).await;
    }
    me.send(ClientMsg::Close { id: 1 }).await;
    me.wait(|m| matches!(m, ServerMsg::Closed { .. })).await;
    assert!(start.elapsed() > Duration::from_millis(1800), "took {:?}", start.elapsed());
}

#[tokio::test]
async fn strangers_pages_cannot_connect() {
    let server = Server::start().await;
    let Err(Error::Http(reply)) = server.connect(1, &[("origin", "http://evil.test")]).await else {
        panic!("another site's page got in")
    };
    assert_eq!(reply.status(), 403);
    let (_, welcome) = server.greeted(1, &[("cookie", "cqusdr_session=made-up")]).await;
    assert!(matches!(welcome, ServerMsg::Welcome { role: Role::Visitor, max_receivers: 4, .. }));
}

#[tokio::test]
async fn signing_in_is_limited_and_signing_out_ends_it() {
    let server = Server::start().await;
    let mut owner = server.owner().await;
    let from = "X-Forwarded-For: 10.9.9.9\r\n";
    for _ in 0..5 {
        assert!(server.post("/api/sign-in", r#"{"key":"guess"}"#, from).await.starts_with("HTTP/1.1 401"));
    }
    let key = std::fs::read_to_string(server.data.join("owner-key")).expect("key");
    let right = format!(r#"{{"key":"{}"}}"#, key.trim());
    assert!(server.post("/api/sign-in", &right, from).await.starts_with("HTTP/1.1 429"));
    assert!(server.post("/api/sign-in", &"x".repeat(5000), "").await.starts_with("HTTP/1.1 413"));

    let secure = server.post("/api/sign-in", &right, "X-Forwarded-Proto: https\r\n").await;
    let cookie = secure.split("set-cookie: ").nth(1).expect("cookie").lines().next().expect("line");
    assert!(cookie.ends_with("; Secure"), "{cookie}");
    let session = cookie.split(';').next().expect("session");
    let (mut second, _) = server.greeted(201, &[("cookie", session)]).await;
    server.post("/api/sign-out", "", &format!("Cookie: {session}\r\n")).await;
    assert!(second.ends().await);
    let (_, welcome) = server.greeted(201, &[("cookie", session)]).await;
    assert!(matches!(welcome, ServerMsg::Welcome { role: Role::Visitor, .. }));
    owner.open(1, usb(ONE)).await;
}

#[tokio::test]
async fn every_page_has_the_safety_headers() {
    let server = Server::start().await;
    for path in ["/", "/healthz", "/../../etc/passwd", "/nothing"] {
        let reply = server.get(path).await;
        assert!(reply.contains("content-security-policy: default-src 'none'"), "{path}: {reply}");
        assert!(reply.contains("x-content-type-options: nosniff"), "{path}");
    }
    assert!(server.get("/").await.starts_with("HTTP/1.1 200"));
    assert!(server.get("/nothing").await.starts_with("HTTP/1.1 404"));
    sleep(Duration::from_millis(200)).await;
    let health = server.health().await;
    assert_eq!((health["ok"].as_bool(), health["radio"]["band"].as_str()), (Some(true), Some("one")));
}

#[tokio::test]
async fn shutdown_says_goodbye() {
    let server = Server::start().await;
    let mut me = server.visitor(1).await;
    server.hub.say_goodbye();
    assert!(me.ends().await);
    server.hub.stop_engine();
    assert!(!server.hub.engine_is_running());
}

#[tokio::test]
async fn work_is_limited_as_well_as_numbers() {
    // Room for five different receivers of the stand-in's 40 microseconds.
    let server = Server::start_with(&SETTINGS.replace("[limits]", "[limits]\nreceiver_load = 1"), 60).await;
    let (mut a, mut b) = (server.visitor(1).await, server.visitor(2).await);
    for id in 0..4 {
        a.open(id, usb(ONE + f64::from(id))).await;
    }
    b.open(1, usb(ONE + 10.0)).await;
    assert!(b.refused(2, usb(ONE + 20.0), None).await.contains("in use"));
    // The same receiver as someone else's adds no work, and moving one is always possible.
    b.open(2, usb(ONE)).await;
    b.send(ClientMsg::Change { id: 1, spec: usb(ONE + 30.0) }).await;
    server.settles("live_channels", 5).await;
    b.send(ClientMsg::Change { id: 2, spec: usb(ONE + 40.0) }).await;
    assert!(b.error().await.contains("in use"));
    a.send(ClientMsg::Close { id: 3 }).await;
    a.wait(|m| matches!(m, ServerMsg::Closed { .. })).await;
    b.send(ClientMsg::Change { id: 2, spec: usb(ONE + 40.0) }).await;
    server.settles("live_channels", 5).await;
}

#[tokio::test]
async fn the_last_decoder_survives_tuning_and_goes_to_whoever_waits() {
    let server = Server::start_with(&SETTINGS.replace("decoders = 4", "decoders = 1"), 60).await;
    let (mut a, mut b) = (server.visitor(1).await, server.visitor(2).await);
    let text = |m: &ServerMsg| matches!(m, ServerMsg::Decoded { .. });
    a.open_with(1, usb(ONE), Some("test")).await;
    a.wait(text).await;
    a.send(ClientMsg::Change { id: 1, spec: usb(ONE + 1000.0) }).await;
    let moved = |m: &ServerMsg| matches!(m, ServerMsg::Decoded { item, .. } if item.freq_hz == ONE + 1000.0);
    a.wait(moved).await;
    server.settles("decoders", 1).await;

    b.open_with(1, usb(ONE), Some("test")).await;
    assert!(b.error().await.contains("busy"));
    a.send(ClientMsg::Close { id: 1 }).await;
    b.wait(text).await;
    server.settles("decoders", 1).await;
}

#[tokio::test]
async fn one_address_cannot_take_every_decoder() {
    let settings = SETTINGS.replace("decoders = 4", "decoders = 4\ndecoders_per_address = 2");
    let server = Server::start_with(&settings, 60).await;
    let (mut a, mut b, mut owner) = (server.visitor(1).await, server.visitor(2).await, server.owner().await);
    for id in 0..3 {
        a.open_with(id, usb(ONE + f64::from(id)), Some("test")).await;
    }
    assert!(a.error().await.contains("your address"));
    for id in 3..5 {
        b.open_with(id, usb(ONE + f64::from(id)), Some("test")).await;
    }
    server.settles("decoders", 4).await;
    owner.open_with(1, usb(ONE + 9.0), Some("test")).await;
    server.settles("decoders", 5).await;
}

#[tokio::test]
async fn resuming_after_the_history_moved_on_says_where_it_really_is() {
    let server = Server::start_with(SETTINGS, 3).await;
    let mut me = server.visitor(1).await;
    let stream = me.open(1, usb(ONE)).await;
    sleep(Duration::from_secs(1)).await;
    me.send(ClientMsg::Pause { on: true }).await;
    me.wait(|m| matches!(m, ServerMsg::Playhead { paused: true, .. })).await;
    sleep(Duration::from_secs(5)).await;
    me.collect(0.1).await;
    me.send(ClientMsg::Pause { on: false }).await;
    let ServerMsg::Playhead { at, live: false, .. } = me.wait(|m| matches!(m, ServerMsg::Playhead { .. })).await else {
        panic!("should be in the past")
    };
    assert!(me.error().await.contains("no longer kept"));
    let sound = me.audio(stream, 1.0).await;
    assert!(sound[0].abs_diff(at.sample) < 3 * FRAME, "said {} and played {}", at.sample, sound[0]);
    assert!(unbroken(&sound));
}

#[tokio::test]
async fn signing_out_reaches_connections_that_have_not_said_hello() {
    let server = Server::start().await;
    let key = std::fs::read_to_string(server.data.join("owner-key")).expect("key");
    let token = server.hub.auth.sign_in(&key).expect("signs in");
    let cookie = format!("cqusdr_session={token}");
    let mut waiting = server.connect(1, &[("cookie", &cookie)]).await.expect("connects");
    server.post("/api/sign-out", "", &format!("Cookie: {cookie}\r\n")).await;
    waiting.send(ClientMsg::Hello { protocol: PROTOCOL_VERSION }).await;
    let all = waiting.collect(1.0).await;
    assert!(matches!(all[..], [Got::End, ..]), "it was let in");
    server.settles("listeners", 0).await;

    // A session that ends by itself takes its connections along.
    let token = server.hub.auth.sign_in(&key).expect("signs in");
    let (mut old, welcome) = server.greeted(1, &[("cookie", &format!("cqusdr_session={token}"))]).await;
    assert!(matches!(welcome, ServerMsg::Welcome { role: Role::Owner, .. }));
    for _ in 0..32 {
        server.hub.auth.sign_in(&key).expect("signs in");
    }
    assert!(!server.hub.auth.is_owner(&token));
    assert!(old.ends().await);
}

#[tokio::test]
async fn silent_connections_are_few_and_short() {
    let settings = SETTINGS.replace(r#"trusted_proxies = ["127.0.0.1"]"#, "trusted_proxies = []");
    let server = Server::start_with(&settings, 60).await;
    let mut silent = Vec::new();
    for n in 0..300 {
        let mut socket = TcpStream::connect(server.at).await.expect("connects");
        // Some say nothing, some never finish, and some send no body.
        let text = match n % 3 {
            0 => "",
            1 => "GET / HTTP/1.1\r\nHost: x\r\n",
            _ => {
                "POST /api/sign-in HTTP/1.1\r\nHost: x\r\nOrigin: http://x\r\nContent-Type: application/json\r\nContent-Length: 99\r\n\r\n"
            }
        };
        let _ = socket.write_all(text.as_bytes()).await;
        silent.push(socket);
    }
    sleep(Duration::from_millis(500)).await;
    let mut byte = [0];
    let open =
        silent.iter().filter(|s| matches!(s.try_read(&mut byte), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    // As many as a browser asks for through a proxy on this computer that isn't listed yet.
    assert_eq!(open.count(), 250);
    let until = Instant::now() + Duration::from_secs(13);
    for socket in &mut silent {
        let mut rest = Vec::new();
        timeout_at(until, socket.read_to_end(&mut rest)).await.expect("the server hangs up").ok();
    }
    assert!(server.get("/").await.starts_with("HTTP/1.1 200"));
}

#[tokio::test]
async fn background_decoders_tell_everyone_and_newcomers() {
    let settings = SETTINGS.replacen("segments = []", "segments = []\nbackground = [[\"test\", 1000000.0]]", 1);
    let server = Server::start_with(&settings, 60).await;
    let mut me = server.visitor(1).await;
    let item = me.wait(|m| matches!(m, ServerMsg::Decoded { .. })).await;
    let ServerMsg::Decoded { id: None, item } = item else { panic!("it belongs to no receiver: {item:?}") };
    assert_eq!(item.payload, Payload::Stream { text: "public".into() });
    let always = server.settings("GET /api/always", "", "").await;
    assert_eq!(always, (200, r#"[{"decoder":"test","freq_hz":1000000.0}]"#.into()));
    // The other band has none.
    let (mut owner, _) = server.greeted(200, &[("cookie", &server.sign_in().await)]).await;
    owner.send(ClientMsg::AskBand { band: "two".into() }).await;
    owner.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    assert_eq!(server.settings("GET /api/always", "", "").await, (200, "[]".into()));
}

fn bands_of(m: ServerMsg) -> Vec<String> {
    match m {
        ServerMsg::Bands { bands } | ServerMsg::Welcome { bands, .. } => bands.into_iter().map(|b| b.name).collect(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_owner_changes_bands_without_a_restart() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let mut visitor = server.visitor(1).await;
    let stream = visitor.open(1, usb(ONE)).await;
    let (status, text) = server.settings("GET /api/radios", "", &cookie).await;
    assert_eq!(status, 200);
    let mut settings: serde_json::Value = serde_json::from_str(&text).expect("json");
    let revision = settings["revision"].clone();
    assert!(revision.as_u64() > Some(1_600_000_000_000), "no page has it from before a restart: {revision}");
    let save = |radios: &serde_json::Value, revision: &serde_json::Value| {
        serde_json::json!({ "revision": revision, "radios": radios }).to_string()
    };

    // A new name, a band for the owner alone, and a decoder that starts at once.
    let radios = &mut settings["radios"];
    let bands = radios["radios"][0]["bands"].as_array_mut().expect("bands");
    bands[0]["name"] = "First".into();
    bands[0]["background"] = serde_json::json!([["test", ONE]]);
    bands[1]["owner_only"] = true.into();
    bands[1]["gain"] = 50.into();
    let (status, text) = server.settings("PUT /api/radios", &save(radios, &revision), &cookie).await;
    assert_eq!(status, 200, "{text}");
    assert_eq!(bands_of(visitor.wait(|m| matches!(m, ServerMsg::Bands { .. })).await), ["First"]);
    visitor.wait(|m| matches!(m, ServerMsg::Decoded { id: None, .. })).await;
    assert!(visitor.audio(stream, 0.5).await.len() > 5, "the sound goes on");
    visitor.send(ClientMsg::AskBand { band: "two".into() }).await;
    assert!(visitor.error().await.contains("Only the owner"));

    // Two pages can't undo each other's work.
    let (status, _) = server.settings("PUT /api/radios", &save(radios, &revision), &cookie).await;
    assert_eq!(status, 409);
    let kept = Radios::parse(&std::fs::read_to_string(server.data.join("radios.toml")).expect("kept")).expect("valid");
    assert_eq!(kept.running().bands[0].name, "First");

    // The owner may go there, with the gain it asks for. Visitors come along and see its name.
    let (mut owner, _) = server.greeted(200, &[("cookie", &cookie)]).await;
    owner.send(ClientMsg::AskBand { band: "two".into() }).await;
    assert_eq!(bands_of(visitor.wait(|m| matches!(m, ServerMsg::Bands { .. })).await), ["First", "Band two"]);
    visitor.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    assert_eq!(server.setups.lock().expect("setups").last().expect("set up").gain, "RFGR=3,IFGR=40");

    // Without the band it is on, the radio goes to the first one left.
    let revision = serde_json::json!(revision.as_u64().expect("number") + 1);
    radios["radios"][0]["bands"].as_array_mut().expect("bands").remove(1);
    let (status, text) = server.settings("PUT /api/radios", &save(radios, &revision), &cookie).await;
    assert_eq!(status, 200, "{text}");
    let moved = visitor.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    assert!(matches!(moved, ServerMsg::BandChanged { band, .. } if band == "one"));
}

#[tokio::test]
async fn a_band_that_is_changed_back_before_the_radio_got_there_stays() {
    let server = Server::start().await;
    let before = server.hub.radios();
    let mut moved = before.radios.clone();
    moved.radios[0].bands[0].center_hz += 10_000.0;
    // No samples arrive in between.
    let kept = server.hub.change_radios(before.revision, moved).expect("saved");
    server.hub.change_radios(kept.revision, before.radios).expect("saved");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let health = server.health().await;
    assert_eq!(health["radio"]["center_hz"].as_f64(), Some(ONE), "{health}");
}

#[tokio::test]
async fn a_change_adds_nothing_so_undo_gives_back_what_was() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let ask = |revision: serde_json::Value, radios: serde_json::Value| {
        let (server, cookie) = (&server, &cookie);
        async move {
            let body = serde_json::json!({ "revision": revision, "radios": radios }).to_string();
            let (status, text) = server.settings("PUT /api/radios", &body, cookie).await;
            assert_eq!(status, 200, "{text}");
            serde_json::from_str::<serde_json::Value>(&text).expect("json")
        }
    };
    let (_, text) = server.settings("GET /api/radios", "", &cookie).await;
    let first: serde_json::Value = serde_json::from_str(&text).expect("json");

    // Moved to 80 m without saying its parts, it gets those of the band plan.
    let mut radios = first["radios"].clone();
    let band = &mut radios["radios"][0]["bands"][1];
    for (key, hz) in [("low_hz", 3.5e6), ("high_hz", 4e6), ("center_hz", 3.75e6)] {
        band[key] = hz.into();
    }
    band["segments"] = serde_json::json!([]);
    let none = ask(first["revision"].clone(), radios.clone()).await;
    assert_eq!(none["radios"], radios, "an empty list stays empty");
    let mut other = radios.clone();
    other["radios"][0]["bands"][1]["name"] = "Eighty".into();
    let renamed = ask(none["revision"].clone(), other.clone()).await;
    assert_eq!(renamed["radios"], other, "another name changes nothing else");
    let back = ask(renamed["revision"].clone(), radios.clone()).await;
    assert_eq!(back["radios"], radios);
    radios["radios"][0]["bands"][1].as_object_mut().expect("a band").remove("segments");
    let named = ask(back["revision"].clone(), radios).await;
    assert_eq!(named["radios"]["radios"][0]["bands"][1]["segments"][0][1], "Morse");
}

#[tokio::test]
async fn settings_are_for_the_owner_and_mistakes_change_nothing() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    for what in ["GET /api/radios", "PUT /api/radios", "POST /api/radios/import"] {
        assert_eq!(server.settings(what, "{}", "").await.0, 401, "{what}");
        assert_eq!(server.settings(what, "{}", "cqusdr_session=guess").await.0, 401, "{what}");
    }
    let elsewhere = server
        .request(format!(
            "PUT /api/radios HTTP/1.1\r\nHost: {}\r\nOrigin: http://evil.example\r\nCookie: {cookie}\r\n\
             Content-Length: 2\r\nConnection: close\r\n\r\n{{}}",
            server.at
        ))
        .await;
    assert!(elsewhere.starts_with("HTTP/1.1 403"), "{elsewhere}");

    let before = std::fs::read_to_string(server.data.join("radios.toml")).expect("kept");
    let (_, text) = server.settings("GET /api/radios", "", &cookie).await;
    let good: serde_json::Value = serde_json::from_str(&text).expect("json");
    let mut bad = serde_json::json!({ "revision": good["revision"], "radios": good["radios"] });
    bad["radios"]["radios"][0]["bands"][0]["rate"] = 7.into();
    let (status, why) = server.settings("PUT /api/radios", &bad.to_string(), &cookie).await;
    assert!(status == 422 && why.starts_with("Band one: the sample rate"), "{status} {why}");
    bad["radios"]["radios"][0]["surprise"] = 1.into();
    assert_eq!(server.settings("PUT /api/radios", &bad.to_string(), &cookie).await.0, 400);
    assert_eq!(server.settings("POST /api/radios/import", "nonsense", &cookie).await.0, 422);

    let file = r#"{"sdrs": {"a": {"name": "Play", "type": "sdrplay", "profiles": {
        "1": {"name": "15m", "center_freq": 21225000, "samp_rate": 500000}}}}}"#;
    let (status, text) = server.settings("POST /api/radios/import", file, &cookie).await;
    assert!(status == 200 && text.contains("15 m"), "{status} {text}");
    assert_eq!(std::fs::read_to_string(server.data.join("radios.toml")).expect("kept"), before);
}

#[tokio::test]
async fn files_may_be_kept_only_under_the_name_of_their_version() {
    let server = Server::start().await;
    assert!(server.get("/").await.contains("cache-control: no-store"));
    let current = server.get(&format!("/{}main.js", cq_web::folder())).await;
    assert!(current.starts_with("HTTP/1.1 200") && current.contains("immutable"), "{current}");
    // The page names the station, which may be called something else tomorrow.
    let page = format!("/{}index.html", cq_web::folder());
    for path in ["/v-0123/main.js", "/v-0123/index.html", &page] {
        let old = server.get(path).await;
        assert!(old.starts_with("HTTP/1.1 200") && old.contains("cache-control: no-store"), "{path}: {old}");
    }
}

#[tokio::test]
async fn the_files_of_the_page_are_sent_small_to_those_who_can_read_that() {
    let server = Server::start().await;
    let ask = async |path: &str, encoding: &str| {
        let request = format!("GET {path} HTTP/1.1\r\nHost: {}\r\n{encoding}Connection: close\r\n\r\n", server.at);
        let mut socket = tokio::net::TcpStream::connect(server.at).await.expect("connects");
        tokio::io::AsyncWriteExt::write_all(&mut socket, request.as_bytes()).await.expect("sends");
        let mut all = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut socket, &mut all).await.expect("answers");
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("a head");
        (String::from_utf8_lossy(&all[..end]).to_lowercase(), all[end + 4..].to_vec())
    };
    let (path, gzip) = (format!("/{}main.js", cq_web::folder()), "Accept-Encoding: br, gzip\r\n");
    let (head, plain) = ask(&path, "").await;
    assert!(head.contains("vary: accept-encoding") && !head.contains("content-encoding"), "{head}");
    let (head, small) = ask(&path, gzip).await;
    assert!(head.contains("content-encoding: gzip") && head.contains("vary: accept-encoding"), "{head}");
    assert!(head.contains("immutable") && head.contains("content-type: text/javascript"), "{head}");
    assert!(head.contains(&format!("content-length: {}", small.len())) && small.len() < plain.len(), "{head}");
    let mut back = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&small[..]), &mut back).expect("gzip");
    assert_eq!(back, plain);
    assert!(!ask(&path, "Accept-Encoding: gzip;q=0\r\n").await.0.contains("content-encoding"));
    // Whatever depends on who asks stays as it is.
    for path in ["/api/bookmarks", "/api/themes", "/api/radios", "/healthz", "/nothing"] {
        assert!(!ask(path, gzip).await.0.contains("content-encoding"), "{path}");
    }
}

#[tokio::test]
async fn bookmarks_are_read_by_all_and_changed_by_the_owner() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let add = r#"{"add": [{"name": "A net", "freq_hz": 1000500.0, "mode": "LSB"}]}"#;
    assert_eq!(server.settings("POST /api/bookmarks", add, "").await.0, 401);
    assert_eq!(server.settings("POST /api/bookmarks/import", "[]", "").await.0, 401);
    assert_eq!(server.settings("GET /api/bookmarks", "", "").await, (200, "[]".into()));

    assert_eq!(server.settings("POST /api/bookmarks", add, &cookie).await.0, 200);
    assert_eq!(server.settings("POST /api/bookmarks", add, &cookie).await.0, 200, "twice is once");
    let (_, all) = server.settings("GET /api/bookmarks", "", "").await;
    assert_eq!(all, r#"[{"name":"A net","freq_hz":1000500.0,"mode":"LSB"}]"#);
    let bad = add.replace("LSB", "shout");
    assert_eq!(server.settings("POST /api/bookmarks", &bad, &cookie).await.0, 422);

    let file = r#"[{"name": "Tower", "frequency": 118000000, "modulation": "am"}, {"name": "x", "modulation": "fax"}]"#;
    let (status, text) = server.settings("POST /api/bookmarks/import", file, &cookie).await;
    assert!(status == 200 && text.contains(r#""new":1"#) && text.contains(r#""left_out":1"#), "{status} {text}");
    let one = r#"{"name": "A net", "freq_hz": 1000500.0, "mode": "LSB"}"#;
    let edit = format!(
        r#"{{"edit": [{{"was": {one}, "now": {}}}]}}"#,
        one.replace("}", r#", "folder": "Nets", "note": "Sundays"}"#)
    );
    let (status, all) = server.settings("POST /api/bookmarks", &edit, &cookie).await;
    assert!(status == 200 && all.contains(r#""folder":"Nets","note":"Sundays""#), "{status} {all}");
    let (status, why) = server.settings("POST /api/bookmarks", &edit, &cookie).await;
    assert_eq!((status, why.as_str()), (409, "Somebody else changed or removed A net meanwhile."));
    let long = edit
        .replace(r#""was": {"#, r#""was": {"folder": "Nets", "note": "Sundays", "#)
        .replace(r#""Sundays"}}"#, &format!("\"{}\"}}}}", "x".repeat(201)));
    assert_eq!(server.settings("POST /api/bookmarks", &long, &cookie).await.0, 422);

    let remove = add.replace("add", "remove");
    let (_, all) = server.settings("POST /api/bookmarks", &remove, &cookie).await;
    assert!(all.contains("Tower") && !all.contains("A net"), "{all}");
}

#[tokio::test]
async fn markers_are_seen_by_all_and_changed_by_the_owner() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let add = r#"{"put": [{"name": "Hill", "kind": "repeater", "lat": 42.1234567, "lon": -71.5, "note": "146.94"}]}"#;
    let about = async || server.settings("GET /api/map", "", "").await.1;
    assert!(about().await.contains(r#""markers":null"#));
    assert_eq!(server.settings("POST /api/markers", add, "").await.0, 401);
    assert_eq!(server.settings("POST /api/markers/import", "[]", "").await.0, 401);

    assert_eq!(server.settings("POST /api/markers", add, &cookie).await.0, 200);
    let (_, all) = server.settings("GET /api/markers", "", "").await;
    assert_eq!(all, r#"[{"id":1,"name":"Hill","kind":"repeater","lat":42.12346,"lon":-71.5,"note":"146.94"}]"#);
    let said: serde_json::Value = serde_json::from_str(&about().await).expect("json");
    let version = said["markers"].as_str().expect("a version").to_owned();
    let ask = async |version: &str, more: &str| {
        let host = server.at;
        let head = format!("GET /api/markers?v={version} HTTP/1.1\r\nHost: {host}\r\n{more}Connection: close\r\n\r\n");
        server.request(head).await
    };
    assert!(ask(&version, "").await.contains("cache-control: private, max-age="));
    assert!(ask("old", "").await.contains("cache-control: no-store"));

    for (bad, status) in [
        (r#"{"put": [{"name": "Hill", "kind": "circus", "lat": 1, "lon": 1}]}"#, 400),
        (r#"{"put": [{"name": "Hill", "kind": "club", "lat": 91, "lon": 1}]}"#, 422),
        (r#"{"put": [{"name": "Hill", "kind": "club", "lat": 1, "lon": 1, "link": "javascript:x"}]}"#, 422),
        (r#"{"put": [{"id": 7, "name": "Hill", "kind": "club", "lat": 1, "lon": 1}]}"#, 422),
    ] {
        assert_eq!(server.settings("POST /api/markers", bad, &cookie).await.0, status, "{bad}");
    }
    let table = "name,lat,lon\nTheirs,1,2\nNowhere,,\n";
    let (status, text) = server.settings("POST /api/markers/import", table, &cookie).await;
    assert_eq!((status, text.as_str()), (200, r#"{"new":1,"known":0,"left_out":1,"too_many":0}"#));
    assert_eq!(server.settings("POST /api/markers/import", "nonsense", &cookie).await.0, 422);
    let (_, all) = server.settings("POST /api/markers", r#"{"remove_from_files": true}"#, &cookie).await;
    assert!(all.contains("Hill") && !all.contains("Theirs"), "{all}");
    let (_, all) = server.settings("POST /api/markers", r#"{"remove": [1]}"#, &cookie).await;
    assert_eq!(all, "[]");
}

#[tokio::test]
async fn a_list_of_markers_does_not_tell_where_in_its_square_the_station_is() {
    let table: String = (0..2100).map(|n| format!("M{},{},{}\n", n * 7 % 2100, n % 70, n % 90)).collect();
    let table = format!("name,lat,lon\n{table}");
    let mut seen = Vec::new();
    for grid in ["fn42aa", "fn42xx"] {
        let server = Server::start().await;
        let cookie = server.sign_in().await;
        let station = format!(r#"{{"call": "k1abc", "grid": "{grid}"}}"#);
        assert_eq!(server.settings("PUT /api/station", &station, &cookie).await.0, 200);
        let (_, said) = server.settings("POST /api/markers/import", &table, &cookie).await;
        assert_eq!(said, r#"{"new":2000,"known":0,"left_out":4,"too_many":96}"#);
        let (_, all) = server.settings("GET /api/markers", "", "").await;
        let mut all: Vec<serde_json::Value> = serde_json::from_str(&all).expect("json");
        all.iter_mut().for_each(|m| m["from_file_ms"] = 0.into());
        seen.push(all);
    }
    assert!(seen[0] == seen[1], "which ones, their order and their numbers are the same");
}

#[tokio::test]
async fn one_list_of_repeaters_is_read_at_a_time() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let read = || server.settings("POST /api/bookmarks/repeaters", "Name,Frequency\nA,146.94\n", &cookie);
    let busy = server.hub.reading_repeaters.clone().try_acquire_owned().expect("nobody reads");
    assert_eq!(read().await.0, 429);
    drop(busy);
    let (status, text) = read().await;
    assert!(status == 200 && text.contains("146940000"), "{status} {text}");
}

#[tokio::test]
async fn listeners_write_to_each_other_and_the_owner_can_take_it_away() {
    let server = Server::start().await;
    let mut one = server.visitor(1).await;
    let mut two = server.visitor(2).await;
    let mut owner = server.owner().await;
    let say = |name: &str, text: &str| ClientMsg::Say { name: name.into(), text: text.into() };
    let lines = |m: ServerMsg| if let ServerMsg::Said { lines } = m { lines } else { panic!("{m:?}") };
    let new = |m: &ServerMsg| matches!(m, ServerMsg::Said { lines } if !lines.is_empty());
    one.send(say("Owner", "hello\nall")).await;
    let line = lines(two.wait(new).await).remove(0);
    assert_eq!((line.name.as_str(), line.text.as_str(), line.owner), ("Owner", "hello all", false));
    owner.send(say("", "welcome")).await;
    assert!(lines(two.wait(|m| matches!(m, ServerMsg::Said { lines } if lines[0].owner)).await)[0].owner);
    let mut late = server.visitor(3).await;
    assert_eq!(lines(late.wait(new).await).len(), 2);

    two.send(ClientMsg::Unsay { line: line.id }).await;
    assert!(two.error().await.contains("Only the owner"));
    owner.send(ClientMsg::Unsay { line: line.id }).await;
    two.wait(|m| matches!(m, ServerMsg::Unsaid { line: gone } if *gone == line.id)).await;
    for _ in 0..5 {
        one.send(say("", "again")).await;
    }
    assert!(one.error().await.contains("a lot at once"));

    let quiet = Server::start_with(&format!("chat = false\n{SETTINGS}"), 60).await;
    let mut visitor = quiet.visitor(1).await;
    visitor.send(say("", "anyone?")).await;
    assert!(visitor.error().await.contains("no chat"));
}

#[tokio::test]
async fn the_owner_says_who_runs_the_station() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    for what in ["GET /api/station", "PUT /api/station"] {
        assert_eq!(server.settings(what, "{}", "").await.0, 401, "{what}");
    }
    let (status, why) = server.settings("PUT /api/station", r#"{"pskreporter": true}"#, &cookie).await;
    assert!(status == 422 && why.contains("call sign"), "{status} {why}");
    assert_eq!(server.settings("PUT /api/station", r#"{"extra": 1}"#, &cookie).await.0, 400);
    let mine = r#"{"call": "k1abc", "grid": "fn42", "pskreporter": true}"#;
    let (status, text) = server.settings("PUT /api/station", mine, &cookie).await;
    assert!(status == 200 && text.contains(r#""call":"K1ABC""#) && text.contains(r#""on_air":false"#), "{text}");
    let kept = std::fs::read_to_string(server.data.join("station.toml")).expect("kept");
    assert!(kept.contains("grid = \"FN42\""), "{kept}");
}

#[tokio::test]
async fn the_map_is_for_all_and_says_only_roughly_where_the_station_is() {
    let server = Server::start().await;
    let (_, before) = server.settings("GET /api/map", "", "").await;
    assert!(
        before.starts_with(r#"{"grid":null,"detail":{"7-38-47":""#) && before.ends_with(r#""markers":null}"#),
        "{before}"
    );
    let cookie = server.sign_in().await;
    assert_eq!(server.settings("PUT /api/station", r#"{"call": "k1abc", "grid": "fn42ll"}"#, &cookie).await.0, 200);
    let (status, text) = server.settings("GET /api/map", "", "").await;
    assert!(status == 200 && text.starts_with(r#"{"grid":"FN42","detail":"#) && !text.contains("K1ABC"), "{text}");

    let version = text.split('"').nth(9).expect("a version");
    let piece = server.get(&format!("/map/7-38-47.bin?v={version}")).await;
    assert!(piece.contains("immutable") && piece.contains("nosniff") && piece.ends_with("a piece of map"), "{piece}");
    assert!(server.get("/map/7-38-47.bin?v=old").await.contains("cache-control: no-store"));
    for other in ["7-1-1.bin", "7-38-47", "..%2Fowner-key", "%2e%2e/owner-key", "station.toml", "%ff.bin"] {
        let answer = server.get(&format!("/map/{other}")).await;
        assert!(answer.starts_with("HTTP/1.1 4") && !answer.contains("a piece"), "{other}: {answer}");
    }
}

#[tokio::test]
async fn passwords_go_in_and_never_come_out() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    assert_eq!(server.settings("PUT /api/station/secrets", "{}", "").await.0, 401);
    assert_eq!(server.settings("PUT /api/station/secrets", r#"{"extra": 1}"#, &cookie).await.0, 400);
    assert_eq!(server.settings("PUT /api/station/secrets", r#"{"aprs_passcode": "x"}"#, &cookie).await.0, 422);
    let mine = r#"{"mqtt_password": "hush-hush", "aprs_passcode": "12321"}"#;
    let (status, text) = server.settings("PUT /api/station/secrets", mine, &cookie).await;
    assert!(status == 200 && text.contains(r#""mqtt_password":true"#), "{text}");
    let station = r#"{"mqtt": true, "mqtt_host": "127.0.0.1", "mqtt_topics": ["ham_contact", "private_speech"]}"#;
    let (status, changed) = server.settings("PUT /api/station", station, &cookie).await;
    assert!(status == 200 && !changed.contains("private_speech"), "{changed}");
    let (_, shown) = server.settings("GET /api/station", "", &cookie).await;
    for text in [text, changed, shown] {
        assert!(!text.contains("hush") && !text.contains("12321"), "{text}");
    }
    assert!(!std::fs::read_to_string(server.data.join("station.toml")).expect("kept").contains("hush"));
}

/// The whole way from an always-running decoder to the owner's broker.
#[tokio::test]
async fn a_broker_hears_what_is_decoded_but_not_what_is_said() {
    let broker = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("socket");
    let port = broker.local_addr().expect("address").port();
    let data = tempfile::tempdir().expect("a folder");
    let station = format!(
        "mqtt = true\nmqtt_host = \"127.0.0.1\"\nmqtt_port = {port}\nmqtt_prefix = \"cq\"\n\
         mqtt_topics = [\"ham_contact\", \"private_speech\"]\n"
    );
    std::fs::write(data.path().join("station.toml"), station).expect("written");
    let settings = SETTINGS.replacen("segments = []", "segments = []\nbackground = [[\"test\", 1000000.0]]", 1);
    let radio = SimRadio::tones(ONE, RATE, &[1000.0], Duration::from_secs(60));
    let parts = cq_server::parts::Parts { on_air: true, ..stand_in::parts(radio) };
    let hub = Hub::start(Config::parse(&settings).expect("settings"), parts, data.path()).expect("hub");
    let (mut stream, _) = broker.accept().await.expect("connects");
    let mut some = vec![0; 4096];
    assert!(stream.read(&mut some).await.expect("a greeting") > 10);
    stream.write_all(&[0x20, 2, 0, 0]).await.expect("welcomed");
    let mut got = String::new();
    while got.matches("public").count() < 3 {
        let n = stream.read(&mut some).await.expect("messages");
        assert!(n > 0, "it ended: {got}");
        got += &String::from_utf8_lossy(&some[..n]);
    }
    assert!(got.contains("cq/ham_contact/test") && !got.contains("private"), "{got}");
    hub.stop_engine();
}

#[tokio::test]
async fn numbers_are_for_whoever_has_the_token() {
    let get = |at: SocketAddr, path: &str, token: &str| {
        format!("GET {path} HTTP/1.1\r\nHost: {at}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n")
    };
    let token = "0123456789abcdef";
    let off = Server::start().await;
    for path in ["/metrics", "/metrics.json"] {
        assert!(off.request(get(off.at, path, token)).await.starts_with("HTTP/1.1 404"));
    }
    let server = Server::start_with(&format!("metrics_token = \"{token}\"\n{SETTINGS}"), 60).await;
    let _listener = server.visitor(1).await;
    for path in ["/metrics", "/metrics.json"] {
        for wrong in ["", "0123456789abcdeX", "0123456789abcdef0"] {
            assert!(server.request(get(server.at, path, wrong)).await.starts_with("HTTP/1.1 401"), "{path} {wrong}");
        }
    }
    let text = server.request(get(server.at, "/metrics", token)).await;
    assert!(text.contains("text/plain; version=0.0.4") && text.contains("\ncqusdr_listeners 1\n"), "{text}");
    let json = server.request(get(server.at, "/metrics.json", token)).await;
    assert!(json.contains(r#""cqusdr_listeners":1.0"#) && json.contains("cqusdr_skipped_samples_total"), "{json}");
}

#[tokio::test]
async fn the_owner_can_send_someone_away_and_keep_them_out() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    for what in ["GET /api/listeners", "POST /api/listeners", "POST /api/guide"] {
        assert_eq!(server.settings(what, "{}", "").await.0, 401, "{what}");
    }
    let mut one = server.visitor(1).await;
    let mut two = server.visitor(2).await;
    // Connected, but has not said hello yet when the block comes.
    let mut early = server.connect(1, &[]).await.expect("connects");
    let _owner = server.greeted(200, &[("cookie", &cookie)]).await;
    let (_, text) = server.settings("GET /api/listeners", "", &cookie).await;
    let guests: serde_json::Value = serde_json::from_str(&text).expect("json");
    let id_of = |address: &str| {
        let mut here = guests["here"].as_array().expect("a list").iter();
        here.find(|p| p["address"] == address).expect("is here")["id"].clone()
    };
    let owner =
        guests["here"].as_array().expect("a list").iter().find(|p| p["owner"] == true).expect("the owner")["id"]
            .clone();
    let away = |id: &serde_json::Value, hours: u32| {
        serde_json::json!({ "do": "send_away", "id": id, "hours": hours }).to_string()
    };
    let (status, text) = server.settings("POST /api/listeners", &away(&id_of("10.0.0.1"), 1), &cookie).await;
    assert!(status == 200 && text.contains(r#""blocked":[["10.0.0.1""#), "{status} {text}");
    // Neither do they see what is offered beside the radio.
    assert!(server.hub.workshop.gallery.add(kept(ItemKind::Picture, Topic::HamContact, 1), b"a picture"));
    for path in [
        "/api/gallery",
        "/api/map",
        "/api/markers",
        "/api/heard",
        "/api/always",
        "/api/bookmarks",
        "/api/guide?low=1&high=2",
    ] {
        let seen = async |from: &str, cookie: &str| {
            let head = format!("GET {path} HTTP/1.1\r\nHost: {}\r\nX-Forwarded-For: {from}\r\n", server.at);
            server.request(format!("{head}Cookie: {cookie}\r\nConnection: close\r\n\r\n")).await[9..12].to_owned()
        };
        assert_eq!(seen("10.0.0.1", "").await, "403", "{path}");
        assert_eq!(seen("10.0.0.1", "cqusdr_session=guess").await, "403", "{path}");
        assert_eq!(seen("10.0.0.2", "").await, "200", "{path}");
        assert_eq!(seen("10.0.0.1", &cookie).await, "200", "the owner, {path}");
    }
    assert!(one.ends().await);
    let mut again = server.connect(1, &[]).await.expect("is told why");
    // With these words the page stops trying.
    assert_eq!(again.last_words().await, "The owner of this station ended your connection.");
    early.send(ClientMsg::Hello { protocol: PROTOCOL_VERSION }).await;
    assert!(early.ends().await, "nor does an open door help");
    server.settings("POST /api/listeners", &away(&owner, 0), &cookie).await;
    assert_eq!(
        server.settings("GET /api/listeners", "", &cookie).await.1.matches("until_ms").count(),
        1,
        "never the owner"
    );
    two.send(ClientMsg::Say { name: String::new(), text: "still here".into() }).await;
    two.wait(|m| matches!(m, ServerMsg::Said { lines } if !lines.is_empty())).await;
    let allow = r#"{"do": "allow", "network": "10.0.0.1"}"#;
    assert_eq!(server.settings("POST /api/listeners", allow, &cookie).await.0, 200);
    server.visitor(1).await;
}

#[tokio::test]
async fn one_address_behind_the_proxy_leaves_room_for_the_others() {
    let server = Server::start().await;
    let from = |n: u8| format!("X-Forwarded-For: 203.0.113.{n}\r\n");
    let mut held = Vec::new();
    for _ in 0..400 {
        let mut socket = TcpStream::connect(server.at).await.expect("connects");
        let head = format!(
            "POST /api/sign-in HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nContent-Type: application/json\r\n{1}\
             Content-Length: 900\r\n\r\n{{",
            server.at,
            from(1)
        );
        socket.write_all(head.as_bytes()).await.expect("sends");
        held.push(socket);
    }
    sleep(Duration::from_millis(500)).await;
    let mut refused = 0;
    for socket in &mut held {
        let mut reply = [0; 64];
        if let Ok(Ok(n)) = tokio::time::timeout(Duration::from_millis(5), socket.read(&mut reply)).await {
            assert!(reply[..n].starts_with(b"HTTP/1.1 429"), "{}", String::from_utf8_lossy(&reply[..n]));
            refused += 1;
        }
    }
    assert_eq!(refused, 280, "all but 120 are sent away at once");
    let load = async |n: u8, cookie: &str| {
        let head = format!("GET / HTTP/1.1\r\nHost: {}\r\n{}Cookie: {cookie}\r\n", server.at, from(n));
        server.request(format!("{head}Connection: close\r\n\r\n")).await[9..12].to_owned()
    };
    assert_eq!(load(1, "").await, "429");
    assert_eq!(load(2, "").await, "200");
    assert_eq!(load(1, &server.sign_in().await).await, "200", "the owner at the same address");
    // What was held is given back.
    drop(held);
    sleep(Duration::from_millis(300)).await;
    for _ in 0..150 {
        assert_eq!(load(1, "").await, "200");
    }
}

/// Something for the gallery that was received at this second.
fn kept(kind: ItemKind, topic: Topic, second: u64) -> Item {
    Item {
        id: 0,
        kind,
        decoder: "sstv".into(),
        freq_hz: ONE,
        mode: None,
        at_ms: second * 1000,
        seconds: 1.0,
        width: 4,
        height: 4,
        bytes: 0,
        topic,
        asked: false,
        hidden: false,
    }
}

#[tokio::test]
async fn pictures_from_the_owners_bands_are_for_the_owner() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let hidden = Item { hidden: true, ..kept(ItemKind::Picture, Topic::HamContact, 1) };
    assert!(server.hub.workshop.gallery.add(hidden, b"a picture"));
    let seen = async |cookie: &str| server.settings("GET /api/gallery", "", cookie).await.1;
    assert!(seen(&cookie).await.contains(r#""kind":"picture""#));
    assert!(seen("").await.contains(r#""items":[]"#));
}

#[tokio::test]
async fn the_gallery_shows_visitors_pictures_and_never_recordings() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let gallery = &server.hub.workshop.gallery;
    assert!(gallery.add(kept(ItemKind::Picture, Topic::HamContact, 1), b"a picture"));
    // Whatever somebody claims it is.
    assert!(gallery.add(kept(ItemKind::Recording, Topic::PublicSpeech, 2), b"what was said"));
    assert!(gallery.add(kept(ItemKind::Recording, Topic::PrivateSpeech, 9), b"and answered"));
    assert!(gallery.add(kept(ItemKind::Picture, Topic::Aircraft, 3), b"for the owner"));

    let mut all: Vec<u64> = gallery.list(Role::Owner, u64::MAX, 9, |_| true).iter().map(|i| i.id).collect();
    all.reverse();
    let [picture, said, answered, owners] = all[..] else { panic!("{all:?}") };

    let list = async |query: &str, cookie: &str| -> serde_json::Value {
        let (status, text) = server.settings(&format!("GET /api/gallery{query}"), "", cookie).await;
        assert_eq!(status, 200, "{text}");
        serde_json::from_str(&text).expect("json")
    };
    let ids = |list: serde_json::Value| -> Vec<u64> {
        list["items"].as_array().expect("a list").iter().map(|i| i["id"].as_u64().expect("a number")).collect()
    };
    let seen = list("", "").await;
    assert!(seen["room"].is_null() && !seen.to_string().contains("asked"), "{seen}");
    assert_eq!(ids(seen), [picture]);
    assert_eq!(ids(list("?kind=recording", "").await), [0; 0]);
    assert_eq!(ids(list("", &cookie).await), [owners, answered, said, picture]);
    assert_eq!(ids(list(&format!("?kind=recording&before={answered}"), &cookie).await), [said]);
    assert_eq!(ids(list("?low=2000000&high=3000000", &cookie).await), [0; 0]);
    assert_eq!(list("", &cookie).await["room"]["used"], 47);

    assert_eq!(server.settings(&format!("GET /api/gallery/{picture}"), "", "").await, (200, "a picture".into()));
    for hidden in [said, answered, owners, owners + 1, u64::MAX] {
        let (status, text) = server.settings(&format!("GET /api/gallery/{hidden}"), "", "").await;
        assert_eq!((status, text.as_str()), (404, "There is nothing here."), "{hidden}");
    }
    assert_eq!(server.settings(&format!("GET /api/gallery/{said}"), "", &cookie).await, (200, "what was said".into()));
    for odd in ["-1", "1.png", "..%2F..%2Fowner-key", "%2e%2e/owner-key", "99999999999999999999"] {
        let (status, text) = server.settings(&format!("GET /api/gallery/{odd}"), "", &cookie).await;
        assert!((400..500).contains(&status), "{odd}: {status} {text}");
    }

    // Part of a file, for jumping ahead in a recording.
    let part = |range: &str| {
        let head = format!("GET /api/gallery/{said} HTTP/1.1\r\nHost: {}\r\nCookie: {cookie}\r\n", server.at);
        server.request(format!("{head}Range: {range}\r\nConnection: close\r\n\r\n"))
    };
    let got = part("bytes=5-7").await;
    assert!(got.starts_with("HTTP/1.1 206") && got.contains("content-range: bytes 5-7/13"), "{got}");
    assert!(got.ends_with("\r\n\r\nwas") && got.contains("cache-control: no-store"), "{got}");
    assert!(part("bytes=13-").await.starts_with("HTTP/1.1 416"));

    // Only the owner takes something away, and only from the station's own page.
    let away = &format!(r#"{{"remove": [{picture}, {said}]}}"#);
    assert_eq!(server.settings("POST /api/gallery", away, "").await.0, 401);
    let elsewhere = server.request(format!(
        "POST /api/gallery HTTP/1.1\r\nHost: {}\r\nOrigin: http://evil.example\r\nCookie: {cookie}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{away}",
        server.at,
        away.len()
    ));
    assert!(elsewhere.await.starts_with("HTTP/1.1 403"));
    assert_eq!(server.settings("POST /api/gallery", r#"{"remove": "all"}"#, &cookie).await.0, 400);
    assert_eq!(server.settings("POST /api/gallery", away, &cookie).await.0, 204);
    assert_eq!(ids(list("", &cookie).await), [owners, answered]);
    assert_eq!(server.settings(&format!("GET /api/gallery/{picture}"), "", "").await.0, 404);
}

#[tokio::test]
async fn a_picture_somebody_asked_for_is_news_to_them_alone() {
    let server = Server::start().await;
    let (mut me, mut other) = (server.visitor(1).await, server.visitor(2).await);
    me.send(ClientMsg::Open { id: 1, spec: usb(ONE), decoder: Some("test-picture".into()) }).await;
    let is_news = |m: &ServerMsg| matches!(m, ServerMsg::Decoded { id: None, .. });
    me.wait(is_news).await;
    for got in other.collect(0.5).await {
        assert!(!matches!(got, Got::Message(m) if is_news(&m)), "not for others");
    }
}

#[tokio::test]
async fn pictures_decoded_all_the_time_reach_the_gallery_and_are_announced_once() {
    let settings = SETTINGS.replacen("segments = []", "segments = []\nbackground = [[\"test-picture\", 1000000.0]]", 1);
    let server = Server::start_with(&settings, 60).await;
    let mut me = server.visitor(1).await;
    let is_item = |m: &ServerMsg| matches!(m, ServerMsg::Decoded { .. });
    let ServerMsg::Decoded { id: None, item } = me.wait(is_item).await else { panic!("belongs to nobody") };
    assert_eq!(item.decoder, "gallery", "the lines are only for those who opened it");
    let (_, text) = server.settings("GET /api/gallery", "", "").await;
    assert!(text.contains(r#""decoder":"test-picture""#) && text.contains(r#""height":70"#), "{text}");
}

#[tokio::test]
async fn nobody_can_open_the_recorder() {
    let server = Server::start().await;
    let mut visitor = server.visitor(1).await;
    let mut owner = server.owner().await;
    assert!(visitor.refused(1, usb(ONE), Some("recorder")).await.contains("no such decoder"));
    assert!(owner.refused(1, usb(ONE), Some("recorder")).await.contains("no such decoder"));
}
