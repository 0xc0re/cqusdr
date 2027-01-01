//! Other programs on the owner's network, over real sockets: control, raw signal and
//! live sound, with some that mean no good.

mod seen;

use cq_proto::{Mode, RxSpec};
use cq_server::{
    config::Config,
    hub::Hub,
    links,
    parts::{
        Parts,
        stand_in::{self, SimRadio},
    },
    serving,
};
use futures_util::StreamExt;
use std::{
    f64::consts::TAU,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::{sleep, timeout},
};
use tokio_tungstenite::tungstenite::Message;

const DEFAULTS: &str = include_str!("../src/default-config.toml");
const RATE: u32 = 250_000;
const HERE: f64 = 7_100_000.0;
const THERE: f64 = 3_650_000.0;
const SPEC: &str = r#"{"freq_hz":7110000.0,"mode":"usb","low_hz":100.0,"high_hz":2800.0,"quiet_gaps":false,"clarity":{"noise":0,"tone":0,"level":0,"whistle":false},"stereo":false}"#;
const ALL_ON: &str = "[links]\ncontrol = \"127.0.0.1:0\"\nraw = \"127.0.0.1:0\"\nsound = true\n";

struct Station {
    at: SocketAddr,
    hub: Arc<Hub>,
    data: tempfile::TempDir,
    cookie: String,
}

impl Station {
    /// Carriers 11 kHz above the center, and 100 kHz below it.
    async fn start(settings: &str) -> Self {
        let radio = SimRadio::tones(HERE, RATE, &[11_000.0, -100_000.0], Duration::from_secs(60));
        Self::start_on(settings, "", stand_in::parts(radio)).await
    }

    /// The second one hears 3.65 MHz, with a carrier 20 kHz above that.
    async fn with_two_radios() -> Self {
        let sim = |hz, tones: &[f64], first| {
            Arc::new(SimRadio::tones(hz, RATE, tones, Duration::from_secs(60)).numbered(first))
        };
        let radio = |id: &str, hz: f64| {
            format!(
                "[[radios]]\nid = \"{id}\"\nname = \"{id}\"\nkind = \"other\"\non = true\n[[radios.bands]]\nid = \"{id}-band\"\n\
                 name = \"{id}\"\nlow_hz = {:.1}\nhigh_hz = {:.1}\ncenter_hz = {hz:.1}\nrate = {RATE}\n",
                hz - 100_000.0,
                hz + 100_000.0
            )
        };
        let radios = vec![("a", sim(HERE, &[11_000.0], 1)), ("b", sim(THERE, &[20_000.0], 1000))];
        Self::start_on(ALL_ON, &(radio("a", HERE) + &radio("b", THERE)), stand_in::several(radios)).await
    }

    async fn start_on(settings: &str, radios: &str, parts: Parts) -> Self {
        let data = tempfile::tempdir().expect("a folder");
        if !radios.is_empty() {
            std::fs::write(data.path().join("radios.toml"), radios).expect("written");
        }
        let defaults = DEFAULTS.replace("[links]\n", settings);
        let config = Config::parse(&defaults).expect("settings");
        let hub = Hub::start(config, parts, data.path()).expect("hub");
        links::listen(&hub).await;
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("socket");
        let at = socket.local_addr().expect("address");
        tokio::spawn(serving::serve(socket, hub.clone(), std::future::pending()));
        let mut me = Self { at, hub, data, cookie: String::new() };
        let key = std::fs::read_to_string(me.data.path().join("owner-key")).expect("key");
        let reply = me.ask("POST /api/sign-in", &format!(r#"{{"key":"{}"}}"#, key.trim())).await;
        me.cookie = reply.split("set-cookie: ").nth(1).and_then(|c| c.split(';').next()).expect("cookie").into();
        me
    }

    async fn ask(&self, what: &str, body: &str) -> String {
        let mut socket = self.begin(what, body, &self.cookie, "Connection: close\r\n").await;
        let mut reply = String::new();
        timeout(Duration::from_secs(5), socket.read_to_string(&mut reply)).await.expect("in time").expect("replies");
        if let Some((status, answer)) = reply.split_once("\r\n\r\n") {
            seen::request(what, body, status[9..12].parse().unwrap_or_default(), answer);
        }
        reply
    }

    async fn begin(&self, what: &str, body: &str, cookie: &str, more: &str) -> TcpStream {
        let mut socket = TcpStream::connect(self.at).await.expect("connects");
        let (at, length) = (self.at, body.len());
        let text = format!(
            "{what} HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nCookie: {cookie}\r\n\
             Content-Type: application/json\r\nContent-Length: {length}\r\n{more}\r\n{body}"
        );
        socket.write_all(text.as_bytes()).await.expect("sends");
        socket
    }

    async fn choose(&self, seen: u64) -> String {
        self.ask("POST /api/links", &format!(r#"{{"do":"choose","id":"receiver-1","seen":{seen},"spec":{SPEC}}}"#))
            .await
    }

    fn spec(&self) -> RxSpec {
        self.hub.links.state().chosen.expect("chosen").spec
    }

    async fn program(&self) -> Program {
        let at = self.hub.links.control_at().expect("switched on");
        Program(BufReader::new(TcpStream::connect(at).await.expect("connects")))
    }

    async fn stick(&self) -> TcpStream {
        let at = self.hub.links.raw_at().expect("switched on");
        let mut stick = TcpStream::connect(at).await.expect("connects");
        let mut hello = [0; 12];
        stick.read_exact(&mut hello).await.expect("greets");
        assert_eq!(&hello[..4], b"RTL0");
        stick
    }

    fn token(&self) -> String {
        std::fs::read_to_string(self.data.path().join("sound-token")).expect("token").trim().into()
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        self.hub.stop_engine();
    }
}

struct Program(BufReader<TcpStream>);

impl Program {
    async fn write(&mut self, bytes: &[u8]) {
        self.0.get_mut().write_all(bytes).await.expect("sends");
    }

    async fn line(&mut self) -> String {
        let mut line = String::new();
        timeout(Duration::from_secs(5), self.0.read_line(&mut line)).await.expect("in time").expect("a line");
        line.trim_end().into()
    }

    async fn ask(&mut self, line: &str) -> String {
        self.write(format!("{line}\n").as_bytes()).await;
        self.line().await
    }

    /// Whether the station hung up, without an answer to what was sent last.
    async fn is_cut_off(&mut self) -> bool {
        let mut rest = Vec::new();
        // A reset counts as well.
        let end = timeout(Duration::from_secs(5), self.0.read_to_end(&mut rest)).await.expect("in time");
        end.is_err() || rest.is_empty()
    }
}

async fn command(stick: &mut TcpStream, what: u8, number: u32) {
    let [a, b, c, d] = number.to_be_bytes();
    stick.write_all(&[what, a, b, c, d]).await.expect("sends");
}

/// How much of a signal of 8-bit I/Q is at this frequency.
fn part(iq: &[u8], rate: f64, hz: f64) -> f64 {
    let value = |b: u8| (f64::from(b) - 127.5) / 127.5;
    let samples: Vec<(f64, f64)> = iq.as_chunks().0.iter().map(|[i, q]| (value(*i), value(*q))).collect();
    let total = samples.iter().map(|(i, q)| i * i + q * q).sum::<f64>() / samples.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (n, (i, q)) in samples.iter().enumerate() {
        let (s, c) = (-TAU * (hz * n as f64 / rate).fract()).sin_cos();
        re += i * c - q * s;
        im += i * s + q * c;
    }
    (re * re + im * im) / (samples.len() as f64).powi(2) / total
}

#[tokio::test]
async fn everything_is_off_by_default() {
    let station = Station::start("[links]\n").await;
    assert_eq!((station.hub.links.control_at(), station.hub.links.raw_at()), (None, None));
    assert!(station.ask("GET /api/sound.wav?token=", "").await.starts_with("HTTP/1.1 404"));
    assert!(station.choose(0).await.starts_with("HTTP/1.1 422"));
    assert!(station.ask("GET /api/links", "").await.contains(r#""control":null"#));
    assert!(!station.data.path().join("sound-token").exists());
}

#[tokio::test]
async fn the_owner_switches_them_on_moves_them_and_cuts_them_off() {
    let station = Station::start("[links]\n").await;
    let file = station.data.path().join("config.toml");
    std::fs::write(&file, DEFAULTS).expect("written");
    let set = async |one: &str, was: &str, now: &str| {
        station.ask("PUT /api/options", &format!(r#"{{"set":"{one}","was":{was},"now":{now}}}"#)).await
    };
    // Any free port, found by opening one and letting go of it.
    let free = || {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        format!("\"{}\"", socket.local_addr().expect("address"))
    };
    let (first, second) = (free(), free());
    assert!(set("control", "null", &first).await.starts_with("HTTP/1.1 200"));
    let mut program = station.program().await;
    assert_eq!(program.ask("f").await, "RPRT -11", "it is there, and nothing is chosen yet");
    assert!(station.choose(0).await.starts_with("HTTP/1.1 200"));
    assert_eq!(program.ask("f").await, "7110000");
    // Moved: the old port is closed, together with whoever was there.
    assert!(set("control", &first, &second).await.starts_with("HTTP/1.1 200"));
    assert!(program.is_cut_off().await);
    assert!(TcpStream::connect(first.trim_matches('"')).await.is_err());
    assert_eq!(station.program().await.ask("f").await, "7110000", "what was chosen stays");
    // And at once back to where it was.
    assert!(set("control", &second, &first).await.starts_with("HTTP/1.1 200"));
    assert_eq!(station.program().await.ask("f").await, "7110000");
    // A port that is taken is told, and nothing else suffers.
    let holds = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let taken = format!("\"{}\"", holds.local_addr().expect("address"));
    assert!(set("raw", "null", &taken).await.starts_with("HTTP/1.1 200"));
    assert!(station.ask("GET /api/links", "").await.contains("trouble"));
    assert!(set("raw", &taken, &second).await.starts_with("HTTP/1.1 200"));
    let mut stick = station.stick().await;

    assert!(set("sound", "false", "true").await.starts_with("HTTP/1.1 200"));
    let token = station.token();
    let listen = format!("GET /api/sound.wav?token={token}");
    let mut sound = station.begin(&listen, "", "", "Connection: close\r\n").await;
    let mut start = [0; 12];
    sound.read_exact(&mut start).await.expect("an answer");
    assert_eq!(&start, b"HTTP/1.1 200");

    for (one, was, now) in [("sound", "true", "false"), ("control", &first, "null"), ("raw", &second, "null")] {
        assert!(set(one, was, now).await.starts_with("HTTP/1.1 200"), "{one}");
    }
    let mut rest = Vec::new();
    let over = timeout(Duration::from_secs(5), stick.read_to_end(&mut rest)).await;
    assert!(over.is_ok(), "the raw signal ends");
    assert!(timeout(Duration::from_secs(5), sound.read_to_end(&mut rest)).await.is_ok(), "the sound ends");
    assert!(station.ask(&listen, "").await.starts_with("HTTP/1.1 404"));
    assert!(TcpStream::connect(first.trim_matches('"')).await.is_err());
    assert_eq!(station.hub.links.state().chosen, None);
    // The file is as it was, with other examples.
    let now = std::fs::read_to_string(&file).expect("read");
    let on = |l: &&str| ["control", "raw", "sound"].iter().any(|k| l.starts_with(k));
    assert_eq!((now.lines().filter(on).count(), now.lines().count()), (0, DEFAULTS.lines().count()), "{now}");
}

#[tokio::test]
async fn a_program_and_the_page_steer_one_receiver() {
    let station = Station::start(ALL_ON).await;
    let mut program = station.program().await;
    assert_eq!(program.ask("f").await, "RPRT -11", "nothing is chosen yet");
    assert!(station.choose(0).await.starts_with("HTTP/1.1 200"));
    assert_eq!(program.ask("f").await, "7110000");

    // What a program does shows at the page at once.
    let mut page = BufReader::new(station.begin("GET /api/links/follow", "", &station.cookie, "").await);
    let mut news = async |wanted: &str| {
        let look = async {
            let mut line = String::new();
            while !line.contains(wanted) {
                line.clear();
                assert!(page.read_line(&mut line).await.expect("a line") > 0, "ended before {wanted}");
            }
        };
        timeout(Duration::from_secs(5), look).await.expect("the page hears of it");
    };
    news("7110000").await;
    let asked = Instant::now();
    assert_eq!(program.ask("F 7111500").await, "RPRT 0");
    news("7111500").await;
    assert!(asked.elapsed() < Duration::from_millis(500), "{:?}", asked.elapsed());
    assert_eq!(program.ask("M PKTLSB 2400").await, "RPRT 0");
    news("lsb").await;
    assert_eq!((station.spec().mode, station.spec().low_hz, station.spec().high_hz), (Mode::Lsb, -2500.0, -100.0));

    // The page didn't know yet, so its wish is refused with the news. Then it counts.
    let late = station.choose(0).await;
    assert!(late.starts_with("HTTP/1.1 409") && late.contains("7111500"), "{late}");
    assert!(station.choose(2).await.starts_with("HTTP/1.1 200"));
    assert_eq!(program.ask("f").await, "7110000");

    // Neither leaves the band, whatever is asked, and the radio never moves.
    let epoch = station.hub.tuners()[0].bands.now().epoch;
    for line in ["F 14074000", "F 7999999999999", "F 7224000"] {
        assert_eq!(program.ask(line).await, "RPRT -9", "{line}");
    }
    assert_eq!(station.hub.tuners()[0].bands.now().epoch, epoch);
    assert_eq!(station.spec().freq_hz, 7_110_000.0);

    assert!(station.ask("POST /api/links", r#"{"do":"release","id":"receiver-1"}"#).await.contains(r#""chosen":null"#));
    assert_eq!(program.ask("F 7111500").await, "RPRT -11");
}

#[tokio::test]
async fn only_the_owner_chooses() {
    let mut station = Station::start(ALL_ON).await;
    // Even with the owner's cookie, no other page may.
    let body = r#"{"do":"new_token"}"#;
    let mut foreign = TcpStream::connect(station.at).await.expect("connects");
    let head = format!("Host: x\r\nOrigin: http://evil.test\r\nCookie: {}\r\nConnection: close", station.cookie);
    let text = format!("POST /api/links HTTP/1.1\r\n{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    foreign.write_all(text.as_bytes()).await.expect("sends");
    let mut reply = String::new();
    foreign.read_to_string(&mut reply).await.expect("replies");
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    station.cookie = "cqusdr_session=wrong".into();
    for what in ["GET /api/links", "GET /api/links/follow"] {
        let reply = station.ask(what, "").await;
        assert!(reply.starts_with("HTTP/1.1 401") && !reply.contains(&station.token()), "{reply}");
    }
    assert!(station.choose(0).await.starts_with("HTTP/1.1 401"));
    assert_eq!(station.hub.links.state().chosen, None);
}

#[tokio::test]
async fn nonsense_makes_the_page_no_trouble() {
    let station = Station::start(ALL_ON).await;
    for body in [
        "",
        "{}",
        r#"{"do":"choose"}"#,
        r#"{"do":"format"}"#,
        &format!(r#"{{"do":"choose","id":"<b>","seen":0,"spec":{SPEC}}}"#),
        &format!(r#"{{"do":"choose","id":"receiver-1","seen":0,"spec":{}}}"#, SPEC.replace("7110000.0", "1e300")),
        &format!(r#"{{"do":"choose","id":"receiver-1","seen":0,"spec":{}}}"#, SPEC.replace("2800.0", "-2800.0")),
        &"x".repeat(5000),
    ] {
        let reply = station.ask("POST /api/links", body).await;
        assert!(reply.starts_with("HTTP/1.1 4"), "{body}: {reply}");
    }
    assert_eq!(station.hub.links.state().chosen, None);
}

#[tokio::test]
async fn hostile_programs_are_cut_off_and_disturb_nobody() {
    let station = Station::start(ALL_ON).await;
    station.choose(0).await;
    // What a browser sends when a page elsewhere tricks it into talking to this port.
    let mut web = station.program().await;
    web.write(b"POST / HTTP/1.1\r\nContent-Type: text/plain\r\n\r\nF 7115000\nF 7115000\n").await;
    assert!(web.is_cut_off().await);
    let mut binary = station.program().await;
    binary.write(b"\x16\x03\x01\x02\x00\x01\nF 7115000\n").await;
    assert!(binary.is_cut_off().await);
    let mut endless = station.program().await;
    endless.write(&[b'F'; 5000]).await;
    assert!(endless.is_cut_off().await);
    assert_eq!(station.spec().freq_hz, 7_110_000.0);

    // A flood is slowed down, and someone else gets answers meanwhile.
    let mut flood = station.program().await;
    let started = Instant::now();
    flood.write(&b"f\n".repeat(150)).await;
    let mut other = station.program().await;
    assert_eq!(other.ask("f").await, "7110000");
    assert!(started.elapsed() < Duration::from_secs(1));
    for _ in 0..150 {
        assert_eq!(flood.line().await, "7110000");
    }
    assert!(started.elapsed() > Duration::from_millis(1500), "{:?}", started.elapsed());

    // One address gets half of the places, and gets them back.
    drop((web, binary, endless));
    sleep(Duration::from_millis(100)).await;
    let (_three, _four) = (station.program().await, station.program().await);
    let mut five = station.program().await;
    assert!(five.is_cut_off().await);
    drop(flood);
    sleep(Duration::from_millis(100)).await;
    assert_eq!(station.program().await.ask("f").await, "7110000");
    assert_eq!(other.ask("q").await, "RPRT 0");
    assert!(other.is_cut_off().await);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_raw_signal_is_where_the_program_tuned_and_at_its_rate() {
    let station = Station::start(ALL_ON).await;
    let epoch = station.hub.tuners()[0].bands.now().epoch;
    let mut stick = station.stick().await;
    // Slower and faster than the radio's own 250000.
    for rate in [240_000u32, 1_024_000] {
        command(&mut stick, 0x02, rate).await;
        command(&mut stick, 0x01, 7_106_000).await;
        command(&mut stick, 0x04, 400).await; // gain, which nobody listens to
        let mut iq = vec![0; rate as usize]; // half a second
        let started = Instant::now();
        stick.read_exact(&mut iq).await.expect("signal"); // the changes take effect in here
        stick.read_exact(&mut iq).await.expect("signal");
        assert!(started.elapsed() < Duration::from_secs(3));
        // Timed before the sums below, which are slow enough for the signal to pile up.
        let started = Instant::now();
        stick.read_exact(&mut iq).await.expect("signal");
        let took = started.elapsed().as_secs_f64();
        assert!((0.3..0.7).contains(&took), "half a second of {rate} took {took}");
        // 11 kHz above the center is 5 kHz above here; the other one is 106 kHz below.
        let parts = [5000.0, -106_000.0, -5000.0, 106_000.0, 0.0].map(|hz| part(&iq, f64::from(rate), hz));
        assert!(parts[0] > 0.45 && parts[1] > 0.45 && parts[2..].iter().all(|p| *p < 0.001), "{rate}: {parts:?}");
        assert!(iq.iter().any(|b| *b > 145) && iq.iter().filter(|b| **b == 255).count() < iq.len() / 100);
    }
    // Outside of what the radio hears there is silence, and the radio stays.
    command(&mut stick, 0x01, 433_920_000).await;
    let mut iq = vec![0; 1_024_000];
    stick.read_exact(&mut iq).await.expect("signal");
    stick.read_exact(&mut iq).await.expect("signal");
    assert!(iq.iter().all(|b| (127..=128).contains(b)));
    assert_eq!(station.hub.tuners()[0].bands.now().epoch, epoch);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_or_mad_raw_client_holds_up_nobody() {
    let station = Station::start(ALL_ON).await;
    let _asleep = station.stick().await; // never reads again
    let mut mad = station.stick().await;
    let mut good = station.stick().await;
    command(&mut good, 0x02, 250_000).await;
    let mut out = Vec::new();
    for n in 0..4000u32 {
        out.extend([n as u8 % 3]);
        out.extend(n.wrapping_mul(2_654_435_761).to_be_bytes());
        out.extend([2]);
        out.extend(if n % 2 == 0 { 960_000u32 } else { 240_000 }.to_be_bytes());
    }
    mad.write_all(&out).await.expect("sends");
    let mut second = vec![0; 500_000];
    good.read_exact(&mut second).await.expect("signal");
    let started = Instant::now();
    for _ in 0..3 {
        timeout(Duration::from_secs(5), good.read_exact(&mut second)).await.expect("in time").expect("signal");
    }
    let took = started.elapsed().as_secs_f64();
    assert!((2.0..4.5).contains(&took), "three seconds took {took}");
    assert_eq!(station.hub.tuners()[0].live.skipped(), 0);
    let _four = station.stick().await;
    let mut five = TcpStream::connect(station.hub.links.raw_at().expect("on")).await.expect("connects");
    assert_eq!(five.read(&mut [0; 12]).await.unwrap_or(0), 0, "there are only four places");
}

/// Samples of 16 bits as a tone's frequency, by counting how often they cross zero.
fn pitch(sound: &[u8]) -> f64 {
    let samples: Vec<i16> = sound.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
    let up = samples.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
    up as f64 * 48_000.0 / samples.len() as f64
}

#[tokio::test(flavor = "multi_thread")]
async fn live_sound_needs_the_token_and_follows_the_receiver() {
    let station = Station::start(ALL_ON).await;
    station.choose(0).await;
    for path in ["", "?token=", "?token=wrong", "?tok=1"] {
        let reply = station.ask(&format!("GET /api/sound.wav{path}"), "").await;
        assert!(reply.starts_with("HTTP/1.1 403") && !reply.contains("RIFF"), "{path}: {reply}");
    }
    let path = format!("GET /api/sound.wav?token={}", station.token());
    // Nobody's cookie is needed, as a player has none. HTTP 1.0 so that no lengths are mixed in.
    let mut player = TcpStream::connect(station.at).await.expect("connects");
    player.write_all(format!("{path} HTTP/1.0\r\n\r\n").as_bytes()).await.expect("sends");
    let mut player = BufReader::new(player);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        assert!(player.read_line(&mut head).await.expect("a line") > 0, "{head}");
    }
    assert!(head.starts_with("HTTP/1.0 200") && head.contains("audio/wav"), "{head}");
    let mut wav = [0; 44];
    player.read_exact(&mut wav).await.expect("a header");
    assert!(&wav[..4] == b"RIFF" && &wav[36..40] == b"data");
    assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), 48_000);
    let mut second = vec![0; 96_000];
    player.read_exact(&mut second).await.expect("sound");
    // The carrier is 1 kHz above the receiver.
    assert!((pitch(&second[48_000..]) - 1000.0).abs() < 5.0, "{}", pitch(&second[48_000..]));
    assert_eq!(station.program().await.ask("F 7109500").await, "RPRT 0");
    player.read_exact(&mut second).await.expect("sound");
    player.read_exact(&mut second).await.expect("sound");
    assert!((pitch(&second[48_000..]) - 1500.0).abs() < 5.0, "{}", pitch(&second[48_000..]));

    // The same over a websocket.
    let url = format!("ws://{}/api/sound.wav?token={}", station.at, station.token());
    let (mut socket, _) = tokio_tungstenite::connect_async(url.clone()).await.expect("connects");
    let Some(Ok(Message::Binary(first))) = socket.next().await else { panic!("a header") };
    assert_eq!(&first[..4], b"RIFF");
    let Some(Ok(Message::Binary(piece))) = socket.next().await else { panic!("sound") };
    assert_eq!(piece.len(), 1920);

    // A new token ends both, and the old one opens nothing.
    assert!(station.ask("POST /api/links", r#"{"do":"new_token"}"#).await.contains(&station.token()));
    let end = async { while player.read(&mut second).await.unwrap_or(0) > 0 {} };
    timeout(Duration::from_secs(5), end).await.expect("ends");
    let end = async { while matches!(socket.next().await, Some(Ok(_))) {} };
    timeout(Duration::from_secs(5), end).await.expect("ends");
    assert!(tokio_tungstenite::connect_async(url).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_so_many_listen_and_silence_is_sent_when_nothing_is_chosen() {
    let station = Station::start(ALL_ON).await;
    let url = format!("ws://{}/api/sound.wav?token={}", station.at, station.token());
    let mut all = Vec::new();
    for _ in 0..4 {
        all.push(tokio_tungstenite::connect_async(url.clone()).await.expect("connects").0);
    }
    assert!(tokio_tungstenite::connect_async(url.clone()).await.is_err());
    all[0].next().await.expect("a header").expect("a header");
    let Some(Ok(Message::Binary(piece))) = all[0].next().await else { panic!("silence") };
    assert!(piece.iter().all(|b| *b == 0));
    all.clear();
    sleep(Duration::from_millis(200)).await;
    assert!(tokio_tungstenite::connect_async(url).await.is_ok());
}

#[tokio::test]
async fn a_port_that_is_taken_is_reported_and_the_station_runs() {
    let taken = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("socket");
    let at = taken.local_addr().expect("address");
    let station = Station::start(&format!("[links]\ncontrol = \"{at}\"\n")).await;
    let reply = station.ask("GET /api/links", "").await;
    assert!(reply.starts_with("HTTP/1.1 200") && reply.contains(r#""control":{"trouble":"#), "{reply}");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_program_hears_the_radio_that_has_its_frequency() {
    let station = Station::with_two_radios().await;
    let (mut one, mut two) = (station.stick().await, station.stick().await);
    let mut iq = vec![0; 100_000];
    for (stick, hz) in [(&mut one, 7_106_000), (&mut two, 3_665_000)] {
        command(stick, 0x02, 250_000).await;
        command(stick, 0x01, hz).await;
    }
    // Both carriers are 5 kHz above where the programs tuned to, each on its own radio.
    let mut hears = async |stick: &mut TcpStream, seconds: u32| {
        for _ in 0..5 * seconds {
            stick.read_exact(&mut iq).await.expect("signal");
        }
        part(&iq, 250_000.0, 5000.0)
    };
    assert!(hears(&mut one, 2).await > 0.8);
    assert!(hears(&mut two, 2).await > 0.8);
    command(&mut one, 0x01, 3_665_000).await;
    assert!(hears(&mut one, 2).await > 0.8, "it went to the other radio");
    command(&mut one, 0x01, 5_000_000).await;
    assert!(hears(&mut one, 2).await < 0.1, "nobody hears that");

    // A receiver on the second radio is steered there, and can't leave it.
    let spec = SPEC.replace("7110000.0", "3669000.0");
    let choose = format!(r#"{{"do":"choose","id":"receiver-2","seen":0,"spec":{spec}}}"#);
    assert!(station.ask("POST /api/links", &choose).await.starts_with("HTTP/1.1 200"));
    let mut program = station.program().await;
    assert_eq!(program.ask("f").await, "3669000");
    assert_eq!(program.ask("F 3668000").await, "RPRT 0");
    assert_ne!(program.ask("F 7110000").await, "RPRT 0");
    assert_eq!(program.ask("f").await, "3668000");

    // Its sound comes from that radio: the carrier is 2 kHz up.
    let url = format!("ws://{}/api/sound.wav?token={}", station.at, station.token());
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await.expect("connects");
    let mut sound = Vec::new();
    while sound.len() < 200_000 {
        let Some(Ok(Message::Binary(piece))) = socket.next().await else { panic!("sound") };
        sound.extend_from_slice(&piece);
    }
    assert!((pitch(&sound[100_044..]) - 2000.0).abs() < 5.0, "{}", pitch(&sound[100_044..]));
}
