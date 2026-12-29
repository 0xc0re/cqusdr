//! All of it together: a made-up radio, the real history and signal processing, the real
//! server over a real socket, and the real client at made-up sites on this computer. Only
//! these tests can do that: [`super::dial::Reach::Here`] is in no other build.

mod air;
mod map;
mod run;

use super::{
    BETWEEN, Event, Refusal, Tuning,
    directory::Fetch,
    kinds::Kinds,
    owrx::made_up::{Do, Plan, Site},
    registry::Registry,
};
use crate::{
    config::Config,
    connect,
    hub::Hub,
    parts::{Opener, Parts, Radio, Wanted},
    radios::{Device, Radios},
    serving,
};
use air::{Antenna, CARRIER_HZ, Match, RADIO_RATE, There, compare};
use cq_dsp::{adpcm::decode_both, lineup::RATE};
use cq_proto::{
    ClientMsg, Mode, PROTOCOL_VERSION, RxSpec, ServerMsg,
    frame::Kind as FrameKind,
    message::{PlaceNow, PlaceState, Play},
};
use cq_radio::HistoryWriter;
use futures_util::{SinkExt, StreamExt};
use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::{net::TcpStream, sync::oneshot, task::JoinHandle, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

/// Samples of the radio for each of the sound.
const RATIO: f64 = RADIO_RATE as f64 / RATE as f64;

struct OneRadio(Arc<dyn Radio>);

impl Opener for OneRadio {
    fn wanted(&self, radios: &Radios) -> Vec<Wanted> {
        radios.on().take(1).map(|device| (device.clone(), Ok("made up".into()))).collect()
    }
    fn open(&self, _: &Device, _: &str, _: u64) -> Result<Arc<dyn Radio>, String> {
        Ok(self.0.clone())
    }
}

struct Station {
    hub: Arc<Hub>,
    data: tempfile::TempDir,
    at: SocketAddr,
    sites: Vec<Site>,
    skipped: Arc<AtomicU64>,
    /// Tells it to stop, and is done once it has.
    serving: (oneshot::Sender<()>, JoinHandle<()>),
    /// When what is on the air began.
    air: Instant,
    /// Our radio sends nothing.
    dead: Arc<AtomicBool>,
}

impl Drop for Station {
    fn drop(&mut self) {
        self.hub.stop_engine();
    }
}

impl Station {
    /// Our antenna hears the voice this well, and there are these places, called a, b and c.
    async fn start(our_db: f64, places: &[There]) -> Self {
        Self::start_on(0, Mode::Lsb, our_db, places).await
    }

    async fn start_on(port: u16, mode: Mode, our_db: f64, places: &[There]) -> Self {
        let data = tempfile::tempdir().expect("a folder");
        Self::start_in(data, port, mode, our_db, places, None).await
    }

    /// With what is in this data folder already.
    async fn start_in(
        data: tempfile::TempDir,
        port: u16,
        mode: Mode,
        our_db: f64,
        places: &[There],
        directory: Option<Arc<dyn Fetch>>,
    ) -> Self {
        let mut list = String::new();
        let mut sites = Vec::new();
        for (name, _) in ["a", "b", "c"].iter().zip(places) {
            let site = Site::open(0, Plan::default()).await.expect("a port");
            list += &format!(
                "[[places]]\nid = \"{name}\"\nname = \"{name}\"\nhost = \"{name}.example\"\nport = {}\n",
                site.port
            );
            sites.push(site);
        }
        std::fs::write(data.path().join("elsewhere.toml"), list).expect("written");
        let antenna = Antenna::new(our_db, mode);
        let (air, skipped, dead) = (antenna.began, antenna.skipped.clone(), antenna.dead.clone());
        let modulation = if mode == Mode::Am { "am" } else { "lsb" };
        for (site, there) in sites.iter().zip(places) {
            let voice = there.voice(air, site.began);
            site.change(|plan| {
                plan.speed = 1.000_02;
                plan.voice = Arc::new(move |n, tuned| {
                    let right = tuned.freq_hz == CARRIER_HZ && tuned.modulation == modulation;
                    if right { voice(n) } else { 0.01 * voice(n + 7919) }
                });
            });
        }
        let radio = cq_radio::Radio::spawn(antenna, HistoryWriter::new(RADIO_RATE as usize * 4 * 60)).expect("starts");
        let radio = tokio::task::spawn_blocking(|| connect::running(radio)).await.expect("no panic").expect("samples");
        let parts = Parts { elsewhere: Some(Kinds::here()), directory, ..connect::parts(Arc::new(OneRadio(radio))) };
        let config = Config::parse(include_str!("../default-config.toml")).expect("settings");
        let hub = Hub::start(config, parts, data.path()).expect("starts");
        let socket = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.expect("a socket");
        let at = socket.local_addr().expect("an address");
        let (stop, stopped) = oneshot::channel();
        let stopped = async { drop(stopped.await) };
        let serving = (stop, tokio::spawn(serving::serve(socket, hub.clone(), stopped)));
        Self { hub, data, at, sites, skipped, serving, air, dead }
    }

    fn key(&self) -> String {
        std::fs::read_to_string(self.data.path().join("owner-key")).expect("a key").trim().into()
    }

    async fn listener(&self, mode: Mode) -> Listener {
        let session = self.hub.auth.sign_in(&self.key()).expect("signed in");
        let mut request = format!("ws://{}/ws", self.at).into_client_request().expect("a request");
        let cookie = format!("cqusdr_session={session}");
        for (name, value) in [("origin", format!("http://{}", self.at)), ("cookie", cookie)] {
            request.headers_mut().insert(name, value.parse().expect("a header"));
        }
        let (socket, _) = connect_async(request).await.expect("connects");
        let mut listener = Listener { socket, now: None, told: Vec::new(), frames: Vec::new() };
        listener.send(ClientMsg::Hello { protocol: PROTOCOL_VERSION }).await;
        let spec = RxSpec::new(CARRIER_HZ, mode);
        listener.send(ClientMsg::Open { id: 1, spec, decoder: None }).await;
        listener
    }
}

/// What the page was told.
#[derive(Debug, Clone)]
struct Now {
    late_ms: u32,
    places: Vec<PlaceNow>,
}

impl Now {
    fn place(&self, id: &str) -> &PlaceNow {
        self.places.iter().find(|p| p.id == id).expect("it was asked for")
    }
}

struct Frame {
    came: Instant,
    /// Of its first sample, in those of the radio.
    first: u64,
    left: Vec<f32>,
    /// The same as the left if there is one channel.
    right: Vec<f32>,
    two: bool,
}

struct Listener {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    now: Option<Now>,
    told: Vec<Now>,
    frames: Vec<Frame>,
}

impl Listener {
    async fn send(&mut self, message: ClientMsg) {
        let text = serde_json::to_string(&message).expect("json");
        self.socket.send(Message::text(text)).await.expect("sends");
    }

    async fn ask(&mut self, places: &[&str], play: Play, only: Option<&str>) {
        let places = places.iter().map(|p| p.to_string()).collect();
        let only = only.map(Into::into);
        self.send(ClientMsg::Elsewhere { id: 1, places, play, only, still_here: false }).await;
    }

    /// Take in what comes, until it is so or the time is over. Whether it was so.
    async fn listen(&mut self, seconds: f64, until: impl Fn(&Self) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        while let Ok(came) = timeout(end.saturating_duration_since(Instant::now()), self.socket.next()).await {
            match came.expect("still there").expect("a message") {
                Message::Text(text) => match serde_json::from_str(&text).expect("a message") {
                    ServerMsg::Elsewhere { late_ms, places, play, why, .. } => {
                        assert!(play.is_some(), "it ended: {why:?}");
                        let now = Now { late_ms, places };
                        self.told.push(now.clone());
                        self.now = Some(now);
                    }
                    ServerMsg::Error { message, .. } => panic!("{message}"),
                    _ => {}
                },
                Message::Binary(bytes) => self.frame(&bytes),
                Message::Close(why) => panic!("hung up: {why:?}"),
                _ => {}
            }
            if until(self) {
                return true;
            }
        }
        false
    }

    fn frame(&mut self, bytes: &[u8]) {
        let Some((header, middle, side)) = decode_both(bytes).filter(|(h, ..)| h.kind == FrameKind::Audio) else {
            return;
        };
        let two = !side.is_empty();
        let full = |x: i16| f32::from(x) / 32768.0;
        let side = side.into_iter().map(full).chain(std::iter::repeat(0.0));
        let (left, right) = middle.into_iter().map(full).zip(side).map(|(m, s)| (m + s, m - s)).unzip();
        self.frames.push(Frame { came: Instant::now(), first: header.at.sample, left, right, two });
    }

    async fn all_ready(&mut self) -> bool {
        self.listen(30.0, |me| {
            me.now.as_ref().is_some_and(|n| n.places.iter().all(|p| p.state == PlaceState::Ready) && n.late_ms > 0)
        })
        .await
    }

    /// The last so many seconds of sound.
    fn last(&self, seconds: f64) -> Piece {
        let frames = &self.frames[self.frames.len() - (seconds * 25.0) as usize..];
        let step = u64::from(RADIO_RATE / 25);
        assert!(frames.windows(2).all(|w| (w[1].first - w[0].first).abs_diff(step) <= 1), "a gap in the sound");
        Piece {
            first: frames[0].first as f64 / RATIO,
            left: frames.iter().flat_map(|f| f.left.clone()).collect(),
            right: frames.iter().flat_map(|f| f.right.clone()).collect(),
        }
    }

    /// The longest time without a frame since this one.
    fn longest_wait(&self, from: usize) -> Duration {
        self.frames[from..].windows(2).map(|w| w[1].came - w[0].came).max().expect("frames")
    }
}

struct Piece {
    first: f64,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Piece {
    fn left(&self) -> Match {
        compare(&self.left, self.first)
    }
    fn right(&self) -> Match {
        compare(&self.right, self.first)
    }
}

fn hill(db: f64) -> There {
    There { late_s: 0.83, tuning_hz: 37.0, db, seed: 11 }
}

fn coast(db: f64) -> There {
    There { late_s: 1.41, tuning_hz: -64.0, db, seed: 12 }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn beside_each_other_both_say_the_same_at_the_same_time() {
    let station = Station::start(12.0, &[hill(12.0)]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.listen(6.0, |_| false).await;
    me.ask(&["a"], Play::Beside, None).await;
    assert!(me.listen(8.0, |me| me.frames.last().is_some_and(|f| f.two)).await, "two channels");
    let began = me.frames.last().expect("a frame").came;
    assert!(me.all_ready().await, "{:?}", me.now);
    let took = began.elapsed().as_secs_f64();
    me.listen(9.0, |_| false).await;
    let before = me.last(4.0);
    assert!(me.frames[me.frames.len() - 100..].iter().all(|f| f.two));

    // A quarter of a second of ours is missing, and nothing says so.
    station.skipped.fetch_add(u64::from(RADIO_RATE) / 4, Relaxed);
    let (skipped, told) = (Instant::now(), me.told.len());
    assert!(me.listen(12.0, |me| me.told[told..].iter().any(|n| n.place("a").state == PlaceState::LiningUp)).await);
    let noticed = skipped.elapsed().as_secs_f64();
    assert!(me.all_ready().await);
    let again = skipped.elapsed().as_secs_f64();
    me.listen(9.0, |_| false).await;
    let mut after = me.last(4.0);
    after.first += f64::from(RATE) / 4.0;
    assert!(station.sites[0].moves().is_empty() && station.sites[0].visits() == 1);

    let [left, right, left_after, right_after] = [before.left(), before.right(), after.left(), after.right()];
    println!("beside: ready {took:.1} s after the start; left {left:.2?}, right {right:.2?}; {:?}", me.now);
    println!("jump: noticed after {noticed:.1} s, ready after {again:.1} s; {left_after:.2?}, {right_after:.2?}");
    assert!(left.late_ms.abs() < 2.0 && (left.late_ms - right.late_ms).abs() < 4.0);
    assert!(left.db > 9.0 && right.db > 8.0);
    assert!((left_after.late_ms - right_after.late_ms).abs() < 4.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_best_is_the_clearest_and_ours_plays_until_then() {
    let station = Station::start(3.0, &[hill(14.0), coast(7.0)]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.listen(5.0, |_| false).await;
    let live = me.last(4.0);
    me.ask(&["a", "b"], Play::Best, None).await;
    let from = me.frames.len();
    assert!(me.all_ready().await, "{:?}", me.now);
    // While it connects and lines up nothing is missing, and once it goes back.
    let step = i64::from(RADIO_RATE / 25);
    let is_jump = |w: &&[Frame]| (w[1].first as i64 - w[0].first as i64 - step).abs() > 1;
    let jumps = me.frames[from..].windows(2).filter(is_jump).count();
    me.listen(14.0, |_| false).await;
    let (best, now, longest) = (me.last(5.0), me.now.clone().expect("told"), me.longest_wait(from));

    // Its line breaks: another one is heard, without a hole.
    let from = me.frames.len();
    station.sites[0].order(Do::Break);
    assert!(me.listen(8.0, |me| me.now.as_ref().is_some_and(|n| n.place("a").share == 0.0)).await);
    me.listen(5.0, |_| false).await;
    let (after, longest_after) = (me.last(4.0), me.longest_wait(from));
    assert_eq!(station.sites[0].visits(), 1, "not at once");

    let [live, best, after] = [live.left(), best.left(), after.left()];
    println!("live {live:.2?}, best {best:.2?}; {jumps} jumps, at most {longest:.0?} between frames; {now:?}");
    println!("after a break {after:.2?}, at most {longest_after:.0?} between frames; {:?}", me.now);
    assert_eq!((now.place("a").share, now.place("ours").share), (1.0, 0.0));
    assert!(best.db > live.db + 6.0 && best.late_ms.abs() < 6.0);
    assert!(jumps <= 2 && longest.max(longest_after) < Duration::from_millis(400));
    assert!(after.db > live.db - 1.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blend_is_not_worse_than_the_best() {
    let station = Station::start(6.0, &[hill(6.0), coast(6.0)]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a", "b"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    let mut heard = Vec::new();
    for play in [Play::Best, Play::Blend] {
        me.ask(&["a", "b"], play, None).await;
        me.listen(11.0, |_| false).await;
        heard.push((play, me.last(8.0), me.now.clone().expect("told")));
    }
    assert!(station.sites.iter().all(|s| s.visits() == 1 && s.moves().is_empty()));
    let scores: Vec<(Play, Match)> = heard.iter().map(|(play, piece, _)| (*play, piece.left())).collect();
    scores.iter().zip(&heard).for_each(|((play, found), (.., now))| println!("{play:?}: {found:.2?}; {now:?}"));
    assert!(scores[1].1.db > scores[0].1.db + 1.0);
    let shares = heard[1].2.places.iter().map(|p| p.share).collect::<Vec<_>>();
    assert!(shares.iter().all(|s| *s > 0.1), "{shares:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_lines_up_again_after_tuning_away_and_back() {
    let station = Station::start(6.0, &[hill(12.0)]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    let to = |hz: f64| ClientMsg::Change { id: 1, spec: RxSpec::new(hz, Mode::Lsb) };
    me.send(to(CARRIER_HZ + 2000.0)).await;
    let live = |me: &Listener| me.now.as_ref().is_some_and(|n| n.late_ms == 0);
    assert!(me.listen(2.0, live).await, "live at once");
    // There the voice is out of tune, and at the place it can't be heard at all.
    me.listen(2.0, |_| false).await;
    me.send(to(CARRIER_HZ)).await;
    let back = Instant::now();
    me.listen(1.0, |_| false).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    let took = back.elapsed().as_secs_f64();
    me.listen(8.0, |_| false).await;
    let found = me.last(4.0).left();
    println!("tuned back: ready after {took:.1} s, {found:.2?}; {:?}", me.now);
    assert!(found.late_ms.abs() < 4.0 && found.db > 7.0);
    assert_eq!((me.now.as_ref().expect("told").place("a").share, station.sites[0].visits()), (1.0, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn am_lines_up_as_well() {
    let there = |there: There| There { tuning_hz: 0.0, ..there };
    let station = Station::start_on(0, Mode::Am, 5.0, &[there(hill(5.0))]).await;
    let mut me = station.listener(Mode::Am).await;
    let mut heard = Vec::new();
    me.ask(&["a"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    for play in [Play::Best, Play::Blend] {
        me.ask(&["a"], play, None).await;
        me.listen(9.0, |_| false).await;
        heard.push(me.last(5.0));
    }
    let [best, blend] = [heard[0].left(), heard[1].left()];
    println!("AM: best {best:.2?}, blend {blend:.2?}; {:?}", me.now);
    assert!(best.late_ms.abs() < 4.0 && blend.db > best.db + 1.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_site_that_hangs_up_on_purpose_is_not_asked_again() {
    let station = Station::start(6.0, &[hill(12.0)]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    station.sites[0].order(Do::Close);
    let gone = |me: &Listener| me.now.as_ref().is_some_and(|n| n.place("a").state == PlaceState::Gone);
    assert!(me.listen(5.0, gone).await, "and not waiting: {:?}", me.now);
    assert_eq!(
        me.now.as_ref().expect("told").place("a").why.as_deref(),
        Some("Connection closed by the site. Next attempt possible in 3 min.")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_name_for_the_same_computer_is_no_way_back() {
    let station = Station::start(6.0, &[hill(12.0)]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    me.send(ClientMsg::Close { id: 1 }).await;
    super::lock(&station.hub.elsewhere.kept).list.places[0].host = "www.a.example".into();
    me.now = None;
    let spec = RxSpec::new(CARRIER_HZ, Mode::Lsb);
    me.send(ClientMsg::Open { id: 1, spec, decoder: None }).await;
    me.ask(&["a"], Play::Best, None).await;
    let rests = |me: &Listener| {
        let why = me.now.as_ref().and_then(|n| n.place("a").why.as_ref());
        why.is_some_and(|why| why.starts_with("Reconnect hold-off: "))
    };
    assert!(me.listen(10.0, rests).await, "{:?}", me.now);
    assert_eq!(station.sites[0].visits(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_stops_has_written_down_the_rest() {
    let mut station = Station::start(6.0, &[hill(12.0)]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    let (stop, serving) = std::mem::replace(&mut station.serving, (oneshot::channel().0, tokio::spawn(async {})));
    stop.send(()).expect("still there");
    serving.await.expect("no panic");
    // Whatever its threads are still at, this is what the next one finds.
    let next = Arc::new(Registry::open(station.data.path(), Kinds::here()).expect("opens"));
    let place = station.hub.elsewhere.kept().list.places[0].clone();
    let tuning = Tuning::of(&RxSpec::new(CARRIER_HZ, Mode::Lsb)).expect("a voice");
    let (tell, told) = std::sync::mpsc::channel();
    let events = Box::new(move |event| drop(tell.send(event)));
    let _seat = next.connect(&tokio::runtime::Handle::current(), &place, tuning, crate::limits::Who::Owner, events);
    let told = told.try_recv();
    let rests = |left: Duration| left > BETWEEN - Duration::from_secs(10);
    assert!(matches!(told, Ok(Event::Refused(Refusal::TooSoon(left))) if rests(left)), "{told:?}");
}
