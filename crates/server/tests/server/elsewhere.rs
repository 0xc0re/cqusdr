//! Hearing a receiver from other places as well, with made-up ones.

use super::*;
use cq_proto::{
    Clarity, Decoder, DecoderInfo, Epoch,
    message::{OURS, PlaceNow, PlaceState, Play},
};
use cq_server::{
    elsewhere::{
        Claim, End, Event, Range, Refusal,
        directory::{Fetch, Sheet, Trouble},
        stand_in::{PITCH_HZ, Places},
    },
    parts::Decoders,
    voices::CAPTIONS,
};
use futures_util::future::BoxFuture;
use std::sync::atomic::AtomicBool;

/// Those picked on the map.
#[path = "picked.rs"]
mod picked;

const LIST: &str = r#"
[[places]]
id = "hill"
name = "Hill"
host = "hill.example"
[[places]]
id = "coast"
name = "Coast"
host = "coast.example"
[[places]]
id = "lake"
name = "Lake"
host = "lake.example"
[[places]]
id = "dune"
name = "Dune"
host = "dune.example"
"#;
/// The tone of our stand-in radio, as it sounds here. That of the others is another.
const OURS_HZ: f64 = 1000.0;

struct Station {
    server: Server,
    places: Arc<Places>,
}

/// What a page was told last.
#[derive(Debug, Clone)]
struct Now {
    play: Option<Play>,
    why: Option<String>,
    late_ms: u32,
    places: Vec<PlaceNow>,
}

impl Now {
    fn of(message: ServerMsg) -> Self {
        let ServerMsg::Elsewhere { play, why, late_ms, places, .. } = message else { panic!("{message:?}") };
        Self { play, why, late_ms, places }
    }

    fn at(&self, id: &str) -> &PlaceNow {
        self.places.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("no {id} in {self:?}"))
    }
}

impl Station {
    async fn start() -> Self {
        Self::start_with(|parts| parts).await
    }

    async fn start_with(change: impl FnOnce(Parts) -> Parts) -> Self {
        let radio = SimRadio::tones(ONE, RATE, &[OURS_HZ], Duration::from_secs(60)).on_for(Duration::from_secs(20));
        let (setups, places) = (radio.setups.clone(), Arc::new(Places::default()));
        let parts = Parts { elsewhere: Some(places.clone()), ..change(stand_in::parts(radio)) };
        let server = Server::start_on_with(SETTINGS, "", parts, setups, &[("elsewhere.toml", LIST)]).await;
        Self { server, places }
    }

    async fn listening(&self) -> Client {
        let mut owner = self.server.owner().await;
        owner.send(ClientMsg::Open { id: 1, spec: RxSpec::new(ONE, Mode::Usb), decoder: None }).await;
        owner.wait(|m| matches!(m, ServerMsg::Opened { id: 1, .. })).await;
        owner
    }

    /// Listening, and hearing the hill alone.
    async fn on_the_hill(&self) -> Client {
        let mut owner = self.listening().await;
        owner.send(ask(1, &["hill"], Play::Best, Some("hill"))).await;
        owner.told(|now| now.late_ms > 0 && now.at("hill").share > 0.9).await;
        owner
    }

    async fn nobody_there(&self, host: &str) {
        for _ in 0..100 {
            if self.places.here(host) == 0 {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
        panic!("still at {host}");
    }
}

impl Client {
    async fn told(&mut self, is: impl Fn(&Now) -> bool) -> Now {
        let (until, mut last) = (Instant::now() + Duration::from_secs(12), None);
        while let Some(got) = self.got(until).await {
            let Got::Message(message @ ServerMsg::Elsewhere { .. }) = got else { continue };
            let now = Now::of(message);
            if is(&now) {
                return now;
            }
            last = Some(now);
        }
        panic!("never told, only {last:?}");
    }

    async fn off(&mut self) -> Now {
        self.told(|now| now.play.is_none()).await
    }

    /// Sound of the stream for this long, with the place of its first sample.
    async fn heard(&mut self, seconds: f64) -> (u64, Vec<f32>) {
        let (mut first, mut all) = (None, Vec::new());
        let until = Instant::now() + Duration::from_secs(10);
        while (all.len() as f64) < seconds * 12_000.0 {
            let Some(Got::Frame(header, body)) = self.got(until).await else {
                assert!(Instant::now() < until, "too little sound");
                continue;
            };
            if header.kind == Kind::Audio {
                first.get_or_insert(header.at.sample);
                let samples = body.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0);
                all.extend(samples.take(header.count.into()));
            }
        }
        (first.expect("a frame"), all)
    }

    /// Whether the tone of this pitch is most of what is heard now.
    async fn hears(&mut self, hz: f64) -> bool {
        let (_, sound) = self.heard(0.3).await;
        let turn = std::f64::consts::TAU * hz / 12_000.0;
        let part = |f: fn(f64) -> f64| -> f64 {
            sound.iter().enumerate().map(|(n, x)| f64::from(*x) * f(turn * n as f64)).sum()
        };
        let power: f64 = sound.iter().map(|x| f64::from(*x).powi(2)).sum();
        2.0 * (part(f64::sin).powi(2) + part(f64::cos).powi(2)) / sound.len() as f64 > 0.7 * power
    }

    async fn comes_to_hear(&mut self, hz: f64) {
        for _ in 0..12 {
            if self.hears(hz).await {
                return;
            }
        }
        panic!("never hears {hz} Hz");
    }
}

fn ask(id: u32, places: &[&str], play: Play, only: Option<&str>) -> ClientMsg {
    let places = places.iter().map(|p| p.to_string()).collect();
    ClientMsg::Elsewhere { id, places, play, only: only.map(Into::into), still_here: false }
}

const OFF: &[&str] = &[];

#[tokio::test]
async fn the_owner_hears_another_place_and_everyone_else_hears_ours() {
    let station = Station::start().await;
    let mut visitor = station.server.visitor(1).await;
    visitor.send(ClientMsg::Open { id: 1, spec: RxSpec::new(ONE, Mode::Usb), decoder: None }).await;
    let mut owner = station.listening().await;
    assert!(owner.hears(OURS_HZ).await);

    owner.send(ask(1, &["hill"], Play::Best, None)).await;
    let first = owner.told(|_| true).await;
    assert_eq!((first.play, first.late_ms, first.places.len()), (Some(Play::Best), 0, 2));
    assert_eq!((first.places[0].id.as_str(), first.places[0].share), (OURS, 1.0));
    // A tone is no speech, so it is never lined up, and the live sound goes on.
    let is_lining_up = |now: &Now| now.at("hill").state == PlaceState::LiningUp;
    let lining_up = if is_lining_up(&first) { first } else { owner.told(is_lining_up).await };
    assert_eq!((lining_up.late_ms, lining_up.at("hill").share), (0, 0.0));
    assert!(owner.hears(OURS_HZ).await);

    owner.send(ask(1, &["hill"], Play::Best, Some("hill"))).await;
    let now = owner.told(|now| now.at("hill").share == 1.0).await;
    assert!((1000..3000).contains(&now.late_ms) && now.at(OURS).share == 0.0, "{now:?}");
    owner.comes_to_hear(PITCH_HZ).await;
    owner.send(ask(1, &["hill"], Play::Best, Some(OURS))).await;
    owner.told(|now| now.at(OURS).share == 1.0).await;
    owner.comes_to_hear(OURS_HZ).await;
    visitor.heard(0.5).await;
    assert!(visitor.hears(OURS_HZ).await, "it is the same receiver, and theirs stays as it is");

    owner.send(ask(1, OFF, Play::Best, None)).await;
    let off = owner.off().await;
    assert_eq!((off.why, off.late_ms, off.places.len()), (None, 0, 0));
    station.nobody_there("hill.example").await;
    owner.comes_to_hear(OURS_HZ).await;
    assert_eq!(station.places.visits("hill.example"), 1);
    // An off is always answered, even if it was off.
    owner.send(ask(1, OFF, Play::Best, None)).await;
    owner.off().await;
}

#[tokio::test]
async fn it_is_for_the_owner_and_for_places_on_the_list() {
    let station = Station::start().await;
    let mut visitor = station.server.visitor(1).await;
    visitor.send(ClientMsg::Open { id: 1, spec: RxSpec::new(ONE, Mode::Usb), decoder: None }).await;
    visitor.send(ask(1, &["hill"], Play::Best, None)).await;
    let refused = |words: &'static str| move |m: &ServerMsg| matches!(m, ServerMsg::Error { message, .. } if message.contains(words));
    visitor.wait(refused("Only the owner")).await;

    let mut owner = station.listening().await;
    for (message, words) in [
        (ask(1, &["nowhere"], Play::Best, None), "not on the list"),
        (ask(1, &["hill.example"], Play::Best, None), "not on the list"),
        (ask(1, &["hill"], Play::Best, Some("coast")), "none of the places"),
        (ask(1, &["hill", "coast", "lake", "dune"], Play::Best, None), "3 other places"),
        (ask(7, &["hill"], Play::Best, None), "not open"),
    ] {
        owner.send(message).await;
        owner.wait(refused(words)).await;
    }
    owner.send(ClientMsg::Change { id: 1, spec: RxSpec::new(ONE, Mode::Cw) }).await;
    owner.send(ask(1, &["hill"], Play::Best, None)).await;
    owner.wait(refused("only on USB, LSB")).await;
    owner.send(ClientMsg::Pause { on: true }).await;
    owner.send(ask(1, &["hill"], Play::Best, None)).await;
    owner.wait(refused("only be heard live")).await;
    for host in ["hill.example", "coast.example", "lake.example", "dune.example"] {
        assert_eq!(station.places.visits(host), 0);
    }
}

#[tokio::test]
async fn a_station_that_cannot_connect_does_not_offer_it() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let (mut owner, welcome) = server.greeted(200, &[("cookie", &cookie)]).await;
    let ServerMsg::Welcome { features, .. } = welcome else { panic!("a welcome") };
    assert!(!features.contains(&"elsewhere".to_string()));
    owner.send(ask(1, &["hill"], Play::Best, None)).await;
    owner.wait(|m| matches!(m, ServerMsg::Error { message, .. } if message.contains("can't listen"))).await;

    let station = Station::start().await;
    let cookie = station.server.sign_in().await;
    let ServerMsg::Welcome { features, .. } = station.server.greeted(200, &[("cookie", &cookie)]).await.1 else {
        panic!("a welcome")
    };
    assert!(features.contains(&"elsewhere".to_string()));
    let ServerMsg::Welcome { features, .. } = station.server.greeted(1, &[]).await.1 else { panic!("a welcome") };
    assert!(!features.contains(&"elsewhere".to_string()));
}

#[tokio::test]
async fn whatever_ends_it_hangs_up_and_says_why() {
    let ends: [(ClientMsg, &str); 6] = [
        (ClientMsg::Again { id: 1, seconds: 2.0 }, "only our own sound"),
        (ClientMsg::Seek { seconds_ago: 5.0 }, "only be heard live"),
        (ClientMsg::Pause { on: true }, "only be heard live"),
        (ClientMsg::Change { id: 1, spec: RxSpec::new(ONE, Mode::Cw) }, "only on USB, LSB"),
        (ClientMsg::AskBand { band: "two".into() }, "another band"),
        (ClientMsg::Close { id: 1 }, ""),
    ];
    let run = async |(end, words): (ClientMsg, &str)| {
        let station = Station::start().await;
        let mut owner = station.on_the_hill().await;
        let closes = matches!(end, ClientMsg::Close { .. });
        owner.send(end).await;
        if closes {
            owner.wait(|m| matches!(m, ServerMsg::Closed { id: 1, .. })).await;
        } else {
            let off = owner.off().await;
            assert!(off.why.as_ref().is_some_and(|why| why.contains(words)), "{words}: {off:?}");
        }
        station.nobody_there("hill.example").await;
    };
    let [a, b, c, d, e, f] = ends.map(run);
    tokio::join!(a, b, c, d, e, f);
}

#[tokio::test]
async fn signing_out_or_going_away_hangs_up() {
    let station = Station::start().await;
    drop(station.on_the_hill().await);
    station.nobody_there("hill.example").await;

    let station = Station::start().await;
    let mut owner = station.on_the_hill().await;
    let new_key = cq_server::auth::new_owner_key(&station.server.data).expect("a new key");
    assert!(!new_key.0.is_empty());
    station.server.hub.look_for_new_keys();
    let until = Instant::now() + Duration::from_secs(5);
    while !matches!(owner.got(until).await.expect("in time"), Got::End) {}
    station.nobody_there("hill.example").await;
}

/// The stand-in decoders and captions, which can be switched off.
struct WithCaptions {
    others: stand_in::TestDecoders,
    on: Arc<AtomicBool>,
}

impl Decoders for WithCaptions {
    fn all(&self) -> Vec<DecoderInfo> {
        let mut all = self.others.all();
        let captions = DecoderInfo { id: CAPTIONS, topic: Topic::PrivateSpeech, ..all[0].clone() };
        all.push(captions);
        all
    }
    fn unavailable(&self, id: &str) -> Option<String> {
        (id == CAPTIONS && !self.on.load(Ordering::Relaxed)).then(|| "they are switched off".into())
    }
    fn create(&self, _: &str, freq_hz: f64, epoch: Epoch) -> Result<Box<dyn Decoder>, String> {
        self.others.create("test", freq_hz, epoch)
    }
}

#[tokio::test]
async fn captions_switched_meanwhile_leave_only_one_sound() {
    let on = Arc::new(AtomicBool::new(true));
    let decoders = Arc::new(WithCaptions { others: stand_in::TestDecoders, on: on.clone() });
    let station = Station::start_with(|parts| Parts { decoders, ..parts }).await;
    let mut owner = station.server.owner().await;
    let spec = RxSpec::new(ONE, Mode::Usb);
    owner.send(ClientMsg::Open { id: 1, spec, decoder: Some(CAPTIONS.into()) }).await;
    owner.wait(|m| matches!(m, ServerMsg::Decoded { id: Some(1), .. })).await;
    owner.send(ask(1, &["hill"], Play::Best, Some("hill"))).await;
    owner.comes_to_hear(PITCH_HZ).await;
    for captions in [false, true] {
        on.store(captions, Ordering::Relaxed);
        // Any change of the receiver looks whether there may be captions, and opens it afresh.
        let clarity = Clarity { tone: if captions { 1 } else { 2 }, ..spec.clarity };
        owner.send(ClientMsg::Change { id: 1, spec: RxSpec { clarity, ..spec } }).await;
        if captions {
            owner.wait(|m| matches!(m, ServerMsg::Decoded { id: Some(1), .. })).await;
        } else {
            owner.wait(|m| matches!(m, ServerMsg::NoCaptions { id: 1, .. })).await;
        }
        owner.heard(0.3).await;
        // The live sound beside it would be twice as much in the same time, and another tone.
        let began = Instant::now();
        owner.heard(2.0).await;
        assert!(began.elapsed() > Duration::from_millis(1600), "2 s of sound within {:?}", began.elapsed());
        assert!(owner.hears(PITCH_HZ).await);
    }
    assert_eq!(station.places.visits("hill.example"), 1);
}

#[tokio::test]
async fn others_are_tuned_once_after_the_receiver_has_been_still() {
    let station = Station::start().await;
    let mut owner = station.on_the_hill().await;
    for n in 1..=20 {
        owner.send(ClientMsg::Change { id: 1, spec: RxSpec::new(ONE + f64::from(n) * 100.0, Mode::Usb) }).await;
        sleep(Duration::from_millis(30)).await;
    }
    // The live sound follows at once, and then the hill is back.
    owner.told(|now| now.late_ms == 0).await;
    owner.told(|now| now.late_ms > 0 && now.at("hill").share > 0.9).await;
    let tuned: Vec<f64> = station.places.tuned("hill.example").iter().map(|t| t.freq_hz).collect();
    assert_eq!(tuned, [ONE, ONE + 2000.0]);
    // Only listening aids: nobody is tuned, and nothing stops.
    let spec = RxSpec { quiet_gaps: true, ..RxSpec::new(ONE + 2000.0, Mode::Usb) };
    owner.send(ClientMsg::Change { id: 1, spec }).await;
    owner.heard(1.0).await;
    assert_eq!((station.places.tuned("hill.example").len(), station.places.visits("hill.example")), (2, 1));
}

#[tokio::test]
async fn one_connection_to_a_place_for_all_receivers() {
    let station = Station::start().await;
    let mut owner = station.on_the_hill().await;
    owner.send(ClientMsg::Open { id: 2, spec: RxSpec::new(ONE + 2000.0, Mode::Usb), decoder: None }).await;
    owner.wait(|m| matches!(m, ServerMsg::Opened { id: 2, .. })).await;
    owner.send(ask(2, &["hill", "coast"], Play::Best, None)).await;
    let second = |m: &ServerMsg| {
        matches!(m, ServerMsg::Elsewhere { id: 2, places, .. }
            if places.iter().any(|p| p.id == "hill" && p.state == PlaceState::Waiting)
            && places.iter().any(|p| p.id == "coast" && p.state == PlaceState::LiningUp))
    };
    let now = Now::of(owner.wait(second).await);
    assert!(
        now.at("hill").why.as_ref().is_some_and(|why| why.starts_with("This station is connected there already")),
        "{now:?}"
    );
    assert_eq!((station.places.visits("hill.example"), station.places.here("hill.example")), (1, 1));
    // Another place more keeps the ones there are.
    owner.send(ask(2, &["coast", "lake"], Play::Best, None)).await;
    let lake = |m: &ServerMsg| matches!(m, ServerMsg::Elsewhere { id: 2, places, .. } if places.iter().any(|p| p.id == "lake" && p.state == PlaceState::LiningUp));
    owner.wait(lake).await;
    assert_eq!((station.places.visits("coast.example"), station.places.visits("lake.example")), (1, 1));
}

#[tokio::test]
async fn refused_or_lost_places_say_so_while_ours_goes_on() {
    let station = Station::start().await;
    station.places.answers("coast.example", Event::Refused(Refusal::Backoff("Too many users".into())));
    let mut owner = station.listening().await;
    owner.send(ask(1, &["coast", "hill"], Play::Best, Some("hill"))).await;
    let now = owner.told(|now| now.at("coast").state == PlaceState::Busy && now.at("hill").share > 0.9).await;
    assert_eq!(
        now.at("coast").why.as_deref(),
        Some("All listener slots taken. Site says: “Too many users”. Next attempt possible in 3 min.")
    );
    // Its band changes: ours is heard, and then live again.
    let elsewhere = Range { low_hz: 3.5e6, high_hz: 4.5e6, name: "80 m".into() };
    station.places.tell("hill.example", Event::Ended(End::OtherBand(elsewhere)));
    let now = owner.told(|now| now.at("hill").state == PlaceState::OtherBand && now.late_ms == 0).await;
    assert!(now.at("hill").why.as_ref().is_some_and(|why| why.starts_with("Now on 3.500 to 4.500 MHz (80 m), so ")));
    assert_eq!((now.at(OURS).share, now.play), (1.0, Some(Play::Best)));
    assert!(owner.hears(OURS_HZ).await);

    station.places.tell("lake.example", Event::Gap(None));
    owner.send(ask(1, &["lake"], Play::Best, Some("lake"))).await;
    owner.told(|now| now.places.len() == 2 && now.at("lake").share > 0.9).await;
    station.places.tell("lake.example", Event::Ended(End::Lost));
    let now = owner.told(|now| now.at("lake").state == PlaceState::Waiting && now.at(OURS).share > 0.9).await;
    assert!(now.at("lake").why.as_ref().is_some_and(|why| why.contains("one attempt")), "{now:?}");
    owner.comes_to_hear(OURS_HZ).await;
}

#[tokio::test]
async fn a_place_taken_off_the_list_is_left() {
    let station = Station::start().await;
    let mut owner = station.on_the_hill().await;
    owner.send(ask(1, &["hill", "coast"], Play::Best, Some("hill"))).await;
    owner.told(|now| now.places.len() == 3 && now.at("coast").state == PlaceState::LiningUp).await;
    let cookie = station.server.sign_in().await;
    let list = async || -> serde_json::Value {
        let (status, body) = station.server.settings("GET /api/elsewhere", "", &cookie).await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(body.trim()).expect("json")
    };
    for (gone, left) in [("hill", 2), ("coast", 0)] {
        let mut now = list().await;
        assert_eq!(now["there"], true);
        let kept = |p: &serde_json::Value| p["id"] != gone;
        let places: Vec<_> =
            now["places"].take().as_array().expect("a list").iter().filter(|p| kept(p)).cloned().collect();
        let change = serde_json::json!({ "revision": now["revision"], "places": places }).to_string();
        assert_eq!(station.server.settings("PUT /api/elsewhere", &change, &cookie).await.0, 200);
        let now = owner.told(|now| now.places.len() == left).await;
        assert_eq!(now.why.is_some(), left == 0, "{now:?}");
        station.nobody_there(&format!("{gone}.example")).await;
    }
}

#[tokio::test]
async fn beside_needs_a_line_for_two_channels() {
    let station = Station::start().await;
    let mut owner = station.listening().await;
    owner.send(ask(1, &["hill"], Play::Beside, None)).await;
    // A new line has to show first that it is good. Until then it is ours alone, live.
    let now = owner.told(|now| now.late_ms > 0 && now.at("hill").share > 0.0).await;
    assert_eq!((now.at(OURS).share, now.at("hill").share), (0.5, 0.5));
}

/// Asks nobody, and never has a list.
struct NoLists;

impl Fetch for NoLists {
    fn fetch(&self, _: Sheet, _: Claim) -> BoxFuture<'static, Result<Vec<u8>, Trouble>> {
        Box::pin(async { Err(Trouble::NoAnswer("HTTP 502".into())) })
    }
}

#[tokio::test]
async fn the_map_and_whom_not_to_use_are_only_for_the_owner() {
    const BAND: &str = r#"{"low_hz":7000000,"high_hz":7300000}"#;
    let station = Station::start_with(|parts| Parts { directory: Some(Arc::new(NoLists)), ..parts }).await;
    let server = &station.server;
    for what in ["POST /api/elsewhere/map", "GET /api/elsewhere/never", "PUT /api/elsewhere/never"] {
        assert_eq!(server.settings(what, BAND, "").await.0, 401, "{what}");
        assert_eq!(server.settings(what, BAND, "cqusdr_session=guess").await.0, 401, "{what}");
    }
    let cookie = server.sign_in().await;
    for (what, body) in [("POST /api/elsewhere/map", BAND), ("PUT /api/elsewhere/never", "{}")] {
        let foreign = format!(
            "{what} HTTP/1.1\r\nHost: {}\r\nOrigin: http://evil.example\r\nCookie: {cookie}\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            server.at,
            body.len()
        );
        assert!(server.request(foreign).await.starts_with("HTTP/1.1 403"), "{what}");
    }

    let json = |text: &str| serde_json::from_str::<serde_json::Value>(text.trim()).expect("json");
    let (status, said) = server.settings("POST /api/elsewhere/map", BAND, &cookie).await;
    let said = json(&said);
    assert_eq!((status, &said["lists"][0]["state"], &said["places"]), (200, &"missing".into(), &serde_json::json!([])));
    for (body, status) in [("", 400), (r#"{"low_hz":2,"high_hz":1}"#, 400), (&" ".repeat(1025), 413)] {
        assert_eq!(server.settings("POST /api/elsewhere/map", body, &cookie).await.0, status);
    }

    let now = json(&server.settings("GET /api/elsewhere/never", "", &cookie).await.1);
    assert_eq!(now["hosts"], serde_json::json!([]));
    let new = serde_json::json!({ "revision": now["revision"], "hosts": ["http://no.receiver.example:8073/"] });
    let (status, kept) = server.settings("PUT /api/elsewhere/never", &new.to_string(), &cookie).await;
    assert_eq!((status, &json(&kept)["hosts"]), (200, &serde_json::json!(["no.receiver.example"])));
    assert_eq!(server.settings("GET /api/elsewhere/never", "", &cookie).await.1, kept);
    assert_eq!(server.settings("PUT /api/elsewhere/never", &new.to_string(), &cookie).await.0, 409);
    let bad = serde_json::json!({ "revision": json(&kept)["revision"], "hosts": ["localhost"] }).to_string();
    assert_eq!(server.settings("PUT /api/elsewhere/never", &bad, &cookie).await.0, 422);

    // Without a real antenna there are no lists.
    let station = Station::start().await;
    let cookie = station.server.sign_in().await;
    assert_eq!(station.server.settings("POST /api/elsewhere/map", BAND, &cookie).await.0, 404);
}
