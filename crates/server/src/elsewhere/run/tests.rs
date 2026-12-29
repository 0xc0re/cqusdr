use super::*;
use crate::view::View;
use crate::{
    config::Config,
    elsewhere::{BETWEEN, End, Event, LONGEST, Limit, RETRY, Refusal, list::Kind, stand_in::Places},
    hub::Hub,
    outbox::{Item, Outbox},
    parts::{
        Channel, Encoder, PathOutput, SignalPath, Want,
        stand_in::{self, SimRadio},
    },
};
use cq_proto::{
    Epoch, Iq, Mode, Role, ServerMsg, Signal,
    message::{PlaceNow, PlaceState},
};
use std::time::Duration;
use tokio::time::timeout;

const HOST: &str = "hill.example";

struct Station {
    hub: Arc<Hub>,
    _data: tempfile::TempDir,
    places: Arc<Places>,
    registry: Arc<Registry>,
    out: Arc<Outbox>,
}

impl Drop for Station {
    fn drop(&mut self) {
        self.hub.stop_engine();
    }
}

struct Now {
    play: Option<Play>,
    why: Option<String>,
    ends_in_s: Option<u32>,
    places: Vec<PlaceNow>,
}

fn place(id: &str, host: &str) -> Place {
    Place { id: id.into(), name: id.into(), kind: Kind::OpenWebRx, host: host.into(), port: 80, secure: false }
}

impl Station {
    fn start() -> Self {
        let data = tempfile::tempdir().expect("a folder");
        let radio = SimRadio::tones(1e6, 96_000, &[1000.0], Duration::from_secs(20)).on_for(Duration::from_secs(20));
        let config = Config::parse(include_str!("../../default-config.toml")).expect("settings");
        let hub = Hub::start(config, stand_in::parts(radio), data.path()).expect("starts");
        let places = Arc::new(Places::default());
        let registry = Arc::new(Registry::open(data.path(), places.clone()).expect("opens"));
        Self { hub, _data: data, places, registry, out: Arc::new(Outbox::new(Role::Owner)) }
    }

    fn hill(&self) -> Use {
        self.hill_by(self.hub.workshop.parts.dsp.clone())
    }

    fn hill_by(&self, dsp: Arc<dyn Dsp>) -> Use {
        self.listen_to(place("hill", HOST), dsp)
    }

    fn listen_to(&self, place: Place, dsp: Arc<dyn Dsp>) -> Use {
        self.listen_for(Who::Owner, place, dsp)
    }

    fn listen_for(&self, by: Who, place: Place, dsp: Arc<dyn Dsp>) -> Use {
        let tuner = self.hub.tuners()[0].clone();
        let order = Order {
            number: 1,
            who: 1,
            by,
            rx: 1,
            stream: 1,
            spec: RxSpec::new(1e6, Mode::Usb),
            tap: self.out.new_tap(),
            engine: tuner.live.clone(),
            runtime: Handle::current(),
            wish: Wish { only: Some(place.id.clone()), places: vec![place], play: Play::Best },
            slot: self.hub.elsewhere.uses.take(Who::Owner).expect("room"),
        };
        Use::start(tuner.bench.radio.clone(), dsp, self.registry.clone(), order).expect("starts")
    }

    /// Wait for the page to be told something like this.
    async fn told(&self, is: impl Fn(&Now) -> bool) -> Now {
        let wait = async {
            loop {
                let Item::Text(text) = self.out.next().await else { continue };
                if let Ok(ServerMsg::Elsewhere { play, why, ends_in_s, places, .. }) = serde_json::from_str(&text) {
                    let now = Now { play, why, ends_in_s, places };
                    if is(&now) {
                        return now;
                    }
                }
            }
        };
        timeout(Duration::from_secs(8), wait).await.expect("told in time")
    }

    async fn ended(&self) -> String {
        self.told(|now| now.play.is_none()).await.why.expect("a reason")
    }

    async fn nobody_there(&self) {
        let gone = async {
            while self.places.here(HOST) > 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(Duration::from_secs(2), gone).await.expect("still there");
    }

    async fn is(&self, state: PlaceState) -> Now {
        self.told(|now| now.places.get(1).is_some_and(|p| p.state == state)).await
    }

    /// Wait until it is gone and all that came from it was played.
    async fn is_gone(&self, n: usize) -> Now {
        self.told(|now| now.places[n].state == PlaceState::Gone && now.places[n].share == 0.0).await
    }

    async fn is_heard(&self) {
        self.told(|now| now.places.get(1).is_some_and(|p| p.share == 1.0)).await;
    }
}

fn seconds_left(why: &str) -> Option<u64> {
    why.strip_prefix("Reconnect hold-off: ")?.strip_suffix(" s left. Then turn it on again.")?.parse().ok()
}

/// The number before " s" in what it says.
fn seconds(why: &str) -> Option<u64> {
    why.split(' ').zip(why.split(' ').skip(1)).find(|(_, unit)| unit.starts_with("s."))?.0.parse().ok()
}

#[tokio::test]
async fn a_visitor_is_asked_sooner_and_has_an_hour_in_all() {
    let station = Station::start();
    let visitor = Who::Visitor([10, 0, 0, 1].into());
    let begin = || station.listen_for(visitor, place("hill", HOST), station.hub.workshop.parts.dsp.clone());
    let quarter = Duration::from_secs(15 * 60);
    let hill = begin();
    station.is_heard().await;
    hill.ask(Ask::Pass(quarter - Duration::from_secs(290)));
    station.told(|now| now.ends_in_s.is_some_and(|left| left <= 300)).await;
    hill.ask(Ask::Pass(quarter));
    assert!(station.ended().await.contains("within 15 min"));
    drop(hill);

    station.registry.pass(LONGEST);
    let hill = begin();
    for _ in 0..4 {
        hill.ask(Ask::Pass(quarter - Duration::from_secs(1)));
        hill.still_here();
    }
    hill.ask(Ask::Pass(Duration::from_secs(5)));
    assert!(station.ended().await.contains("for 60 min at a time"));
}

#[tokio::test]
async fn it_asks_before_an_hour_is_over_and_then_ends() {
    let station = Station::start();
    let hill = station.hill();
    station.is_heard().await;
    hill.ask(Ask::Pass(LONGEST - Duration::from_secs(290)));
    let asks = station.told(|now| now.ends_in_s.is_some()).await;
    assert!((270..=300).contains(&asks.ends_in_s.expect("a time")));
    hill.still_here();
    station.told(|now| now.play.is_some() && now.ends_in_s.is_none()).await;
    assert_eq!((station.places.here(HOST), hill.is_over()), (1, false));
    hill.ask(Ask::Pass(LONGEST));
    assert!(station.ended().await.contains("Still listening"));
    assert!(hill.is_over() && !hill.end(Some("Again")), "it is told once");
    station.nobody_there().await;
}

#[tokio::test]
async fn a_lost_line_is_tried_once_more_and_not_before_its_time() {
    let station = Station::start();
    let hill = station.hill();
    station.is_heard().await;
    station.places.tell(HOST, Event::Ended(End::Lost));
    let now = station.is(PlaceState::Waiting).await;
    let why = now.places[1].why.as_deref();
    assert_eq!(why, Some("Connection lost. Reconnecting in 2 min, one attempt."));
    // Its time is over for the player, but not for the registry.
    hill.ask(Ask::Pass(RETRY));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(station.places.visits(HOST), 1);
    station.registry.pass(BETWEEN);
    hill.ask(Ask::Pass(BETWEEN));
    station.told(|now| matches!(now.places[1].state, PlaceState::LiningUp | PlaceState::Ready)).await;
    assert_eq!(station.places.visits(HOST), 2);
    station.places.tell(HOST, Event::Ended(End::Lost));
    let now = station.is_gone(1).await;
    let why = now.places[1].why.as_deref();
    assert_eq!(why, Some("Connection lost again after one reconnect. Next attempt possible in 2 min."));
    station.registry.pass(LONGEST);
    hill.ask(Ask::Pass(BETWEEN));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!((station.places.visits(HOST), hill.is_over()), (2, true));
}

#[tokio::test]
async fn whoever_refuses_us_is_not_asked_again() {
    let station = Station::start();
    station.places.answers(HOST, Event::Refused(Refusal::Backoff("Full".into())));
    let hill = station.hill();
    station.is(PlaceState::Busy).await;
    station.registry.pass(LONGEST);
    hill.ask(Ask::Pass(BETWEEN));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!((station.places.visits(HOST), station.places.here(HOST)), (1, 0));
}

#[tokio::test]
async fn one_picked_on_the_map_never_comes_back_by_itself() {
    let picked = place("at:0123456789abcdef", HOST);
    let lost =
        "Connection lost. No automatic reconnect for a receiver picked on the map. Next attempt possible in 2 min.";
    let in_use = "This station is connected there already, for another receiver. One connection per site.";
    let too_soon = "Reconnect hold-off: 2 min left. Then turn it on again.";
    for (says, state, words) in [
        (Event::Ended(End::Lost), PlaceState::Gone, lost),
        (Event::Refused(Refusal::InUse), PlaceState::Refused, in_use),
        (Event::Refused(Refusal::TooSoon(BETWEEN)), PlaceState::Refused, too_soon),
    ] {
        let station = Station::start();
        if matches!(says, Event::Refused(_)) {
            station.places.answers(HOST, says.clone());
        }
        let hill = station.listen_to(picked.clone(), station.hub.workshop.parts.dsp.clone());
        if matches!(says, Event::Ended(_)) {
            station.is_heard().await;
            station.places.tell(HOST, says);
        }
        assert_eq!(station.is(state).await.places[1].why.as_deref(), Some(words));
        station.registry.pass(LONGEST);
        hill.ask(Ask::Pass(BETWEEN));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!((station.places.visits(HOST), station.places.here(HOST)), (1, 0), "{words}");
    }
}

#[tokio::test]
async fn one_that_is_waited_for_is_given_up_once_it_is_never_to_be_used() {
    let station = Station::start();
    let mut hill = station.hill();
    station.is_heard().await;
    station.places.tell(HOST, Event::Ended(End::Lost));
    station.is(PlaceState::Waiting).await;
    let never = &station.registry.never;
    never.set(station.hub.data.as_path(), &[HOST]);
    let list = List { places: vec![place("hill", HOST)] };
    hill.follow(&list, never, |_| false).expect("it stays, to say why");
    let now = station.is(PlaceState::Refused).await;
    let words = "Address is on this station's list “Never use” now, disconnected.";
    assert_eq!(now.places[1].why.as_deref(), Some(words));
}

#[tokio::test]
async fn one_that_was_left_a_moment_ago_is_waited_for() {
    let station = Station::start();
    drop(station.hill());
    // Nobody is asked for somebody who is gone already.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let visits = station.places.visits(HOST);
    let hill = station.hill();
    if visits == 1 {
        let now = station.is(PlaceState::Waiting).await;
        let words = |why: &str| {
            why.starts_with("Reconnect hold-off: ")
                && why.ends_with(". Quick reconnects can get this station banned there.")
        };
        assert!(now.places[1].why.as_deref().is_some_and(words), "{:?}", now.places);
        // It counts down, and is told once for each second at most.
        hill.ask(Ask::Pass(Duration::from_secs(60)));
        let (mut told, began) = (Vec::new(), std::time::Instant::now());
        while began.elapsed() < Duration::from_millis(3500) {
            told.extend(station.is(PlaceState::Waiting).await.places[1].why.as_deref().and_then(seconds));
        }
        told.retain(|s| *s < 61);
        assert!(told.windows(2).all(|w| w[1] < w[0]) && (3..=5).contains(&told.len()), "{told:?}");
        station.registry.pass(BETWEEN);
        hill.ask(Ask::Pass(BETWEEN));
    }
    station.is_heard().await;
    assert_eq!(station.places.visits(HOST), visits + 1);
}

#[tokio::test]
async fn one_that_rests_for_long_says_to_turn_it_on_again() {
    let station = Station::start();
    station.places.answers(HOST, Event::Refused(Refusal::Backoff("Full".into())));
    let hill = station.hill();
    station.is(PlaceState::Busy).await;
    drop(hill);
    let mut hill = station.hill();
    let now = station.is(PlaceState::Refused).await;
    let why = now.places[1].why.as_deref();
    assert_eq!(why, Some("Reconnect hold-off: 3 min left. Then turn it on again."));
    // It counts down while another one is heard.
    let places = vec![place("hill", HOST), place("coast", "coast.example")];
    hill.wish(Wish { places, play: Play::Best, only: Some("coast".into()) });
    station.told(|now| now.places.get(2).is_some_and(|p| p.share == 1.0)).await;
    hill.ask(Ask::Pass(Duration::from_secs(150)));
    let less = station.told(|now| now.places[1].why.as_deref().and_then(seconds_left).is_some_and(|s| s <= 30));
    let less = less.await;
    assert_eq!(less.places[1].state, PlaceState::Refused);
}

#[tokio::test]
async fn with_nobody_left_it_ends_after_a_while_and_asks_nothing() {
    let station = Station::start();
    let mut hill = station.hill();
    station.is_heard().await;
    hill.ask(Ask::Pass(LONGEST - Duration::from_secs(290)));
    station.told(|now| now.ends_in_s.is_some()).await;
    station.places.tell(HOST, Event::Ended(End::Nonsense));
    assert_eq!(station.is_gone(1).await.ends_in_s, None);
    assert!(!hill.is_over(), "the page shows why first");

    // Another place, and it goes on.
    let places = vec![place("hill", HOST), place("coast", "coast.example")];
    hill.wish(Wish { places, play: Play::Best, only: Some("coast".into()) });
    station.told(|now| now.places.get(2).is_some_and(|p| p.share == 1.0)).await;
    hill.ask(Ask::Pass(Duration::from_secs(60)));
    station.told(|now| now.ends_in_s.is_some_and(|s| s <= 240)).await;
    station.places.tell("coast.example", Event::Ended(End::TimeUp(Limit::Site(Duration::from_secs(600)))));
    station.is_gone(2).await;
    hill.ask(Ask::Pass(Duration::from_secs(60)));
    let why = station.ended().await;
    assert!(why.starts_with("hill: Unreadable or too much data, disconnected. Next attempt possible in "), "{why}");
    let coast = " coast: Session limit of the site reached (10 min). Next attempt possible in 2 min.";
    assert!(why.ends_with(coast), "{why}");
    assert!(hill.is_over());
    let slots = async {
        while station.hub.elsewhere.uses.used() > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(2), slots).await.expect("its place is free again");
}

/// Needs longer for a signal than the signal lasts.
struct Slow(Arc<dyn Dsp>);

impl Dsp for Slow {
    fn path(&self, epoch: &Epoch) -> Box<dyn SignalPath> {
        Box::new(SlowPath(self.0.path(epoch)))
    }
    fn cost(&self, spec: &RxSpec) -> u32 {
        self.0.cost(spec)
    }
    fn encoder(&self) -> Box<dyn Encoder> {
        self.0.encoder()
    }
}

struct SlowPath(Box<dyn SignalPath>);

impl SignalPath for SlowPath {
    fn open(&mut self, channel: Channel, want: &Want) {
        self.0.open(channel, want);
    }
    fn change(&mut self, channel: Channel, spec: &RxSpec) {
        self.0.change(channel, spec);
    }
    fn close(&mut self, channel: Channel) {
        self.0.close(channel);
    }
    fn level(&self, channel: Channel) -> Option<(f32, bool)> {
        self.0.level(channel)
    }
    fn view(&mut self, who: ListenerId, view: Option<&View>) {
        self.0.view(who, view);
    }
    fn push(&mut self, first: u64, iq: &[Iq], out: &mut dyn PathOutput) {
        std::thread::sleep(Duration::from_millis(30));
        self.0.push(first, iq, out);
    }
    fn reset(&mut self) {
        self.0.reset();
    }
    fn signals(&mut self) -> Vec<Signal> {
        self.0.signals()
    }
}

#[tokio::test]
async fn a_computer_that_is_too_slow_holds_nobody() {
    let station = Station::start();
    let slow = Arc::new(Slow(station.hub.workshop.parts.dsp.clone()));
    for (passes, says) in [(LONGEST, "within 60 min"), (Duration::from_secs(30), "CPU overloaded")] {
        let hill = station.hill_by(slow.clone());
        station.told(|now| now.play.is_some()).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!hill.is_over());
        hill.ask(Ask::Pass(passes));
        let why = station.ended().await;
        assert!(why.contains(says), "{why}");
        station.nobody_there().await;
    }
}

/// Kept while it is heard, over, and taken off the list again before it is tried anew.
#[tokio::test]
async fn one_that_is_only_picked_again_does_not_come_back_by_itself() {
    let mut picked = place("", HOST);
    picked.id = picked.site_id();
    let lost =
        "Connection lost. No automatic reconnect for a receiver picked on the map. Next attempt possible in 2 min.";
    let in_use = "This station is connected there already, for another receiver. One connection per site.";
    for (says, state, words) in [
        (Event::Ended(End::Lost), PlaceState::Gone, lost),
        (Event::Refused(Refusal::InUse), PlaceState::Refused, in_use),
    ] {
        let station = Station::start();
        let mut hill = station.listen_to(picked.clone(), station.hub.workshop.parts.dsp.clone());
        station.is_heard().await;
        let never = &station.registry.never;
        hill.follow(&List { places: vec![place("hill", HOST)] }, never, |_| false).expect("kept");
        station.told(|now| now.places.get(1).is_some_and(|p| p.id == "hill")).await;
        station.places.tell(HOST, says);
        station.is(PlaceState::Waiting).await;
        hill.follow(&List::default(), never, |_| false).expect("picked again");
        let now = station.told(|now| now.places.get(1).is_some_and(|p| p.id == picked.id)).await;
        assert_eq!((now.places[1].state, now.places[1].why.as_deref()), (state, Some(words)));
        let visits = station.places.visits(HOST);
        station.registry.pass(LONGEST);
        hill.ask(Ask::Pass(BETWEEN));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(station.places.visits(HOST), visits, "nobody pressed anything");
    }
}

/// A KiwiSDR whose frames of one sample leave out 29 s each, alone or with a little sound between.
#[tokio::test(flavor = "multi_thread")]
async fn one_full_of_gaps_does_not_hold_the_player() {
    use crate::elsewhere::kiwi::{KiwiSdr, made_up};
    use tokio_tungstenite::tungstenite::Message;
    for samples in [1, 60] {
        let mut station = Station::start();
        let site = made_up::Site::open(0, made_up::Plan::default()).await.expect("a port");
        station.registry = Arc::new(Registry::open(station.hub.data.as_path(), KiwiSdr::here()).expect("opens"));
        let there = Place { kind: Kind::KiwiSdr, port: site.port, ..place("hill", HOST) };
        let hill = station.listen_to(there, station.hub.workshop.parts.dsp.clone());
        station.told(|now| matches!(now.places[1].state, PlaceState::LiningUp | PlaceState::Ready)).await;
        site.order(made_up::Do::NoSound);
        tokio::time::sleep(Duration::from_millis(300)).await;
        for n in 0..2000_u32 {
            let number = n.wrapping_mul(348_000 / samples);
            let frame = [&b"SND\0"[..], &number.to_le_bytes(), &vec![0; 2 + 2 * samples as usize]].concat();
            site.order(made_up::Do::Send(Message::binary(frame)));
        }
        // Whatever is asked of the player now has to be done at once: here, to hang up.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let began = std::time::Instant::now();
        assert_eq!(site.here(), 1);
        drop(hill);
        while site.here() > 0 || station.hub.elsewhere.uses.used() > 0 {
            assert!(began.elapsed() < Duration::from_secs(2), "{samples}: still there");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
