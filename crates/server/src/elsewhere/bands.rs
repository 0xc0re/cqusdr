//! Which bands the places can hear, so that the owner can choose one that hears the
//! frequency. Two things are known, both only in memory:
//!
//! - What a site says its radios can be set to. It is asked for that when the owner is about
//!   to choose, see [`Registry::look`], and not again for [`GOOD_FOR`]. It doesn't say which
//!   of them is on.
//! - What it received when we were last there. Only a hint, since sites change their band.

use super::{BETWEEN, Claim, Range, Refusal, list::Place, registry::Registry};
use crate::lock;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

/// How long to believe what a site said, and to remember where it was.
pub const GOOD_FOR: Duration = Duration::from_secs(24 * 3600);
/// How long to leave it at that when it gave no useful answer.
pub const AFTER_FAILURE: Duration = Duration::from_secs(3600);
/// Sites that are asked at the same time.
const AT_ONCE: usize = 4;
/// Sites that are remembered, also those no longer on the list. Else taking one off and
/// putting it back would ask it again. When it is full, no more are asked.
const MOST: usize = 100;

/// From and to, in Hz.
pub type Span = (f64, f64);
/// Host and port.
pub type Key = (String, u16);

pub fn key(place: &Place) -> Key {
    (place.host.clone(), place.port)
}

pub struct Bands {
    sites: Mutex<HashMap<Key, Site>>,
    turns: Semaphore,
}

#[derive(Default)]
struct Site {
    hears: Option<Vec<Span>>,
    /// Until when that counts, or when it may be asked again. None if it may be now.
    until: Option<Instant>,
    asking: bool,
    seen: Option<Seen>,
}

struct Seen {
    span: Span,
    /// None while we are there.
    at: Option<Instant>,
}

/// What is known of one place.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    /// Everything it can be set to. None if it isn't known.
    pub hears: Option<Vec<Span>>,
    /// What it received when we were last there, and how long ago that was.
    pub seen: Option<(Span, Duration)>,
}

impl Site {
    fn is_stale(&self, now: Instant) -> bool {
        self.until.is_none_or(|until| until <= now)
    }

    fn seen(&self, now: Instant) -> Option<(Span, Duration)> {
        let seen = self.seen.as_ref()?;
        let ago = seen.at.map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
        (ago < GOOD_FOR).then_some((seen.span, ago))
    }
}

impl Default for Bands {
    fn default() -> Self {
        Self { sites: Mutex::default(), turns: Semaphore::new(AT_ONCE) }
    }
}

impl Bands {
    pub fn known(&self, key: &Key) -> Known {
        let (sites, now) = (lock(&self.sites), Instant::now());
        let Some(site) = sites.get(key) else { return Known::default() };
        let hears = site.hears.clone().filter(|_| !site.is_stale(now));
        Known { hears, seen: site.seen(now) }
    }

    /// Whether an answer of this one may come soon.
    pub fn is_asking(&self, key: &Key) -> bool {
        lock(&self.sites).get(key).is_some_and(|site| site.asking)
    }

    /// We are there, or were turned away because of that, and it receives this.
    pub fn saw(&self, key: &Key, range: &Range, is_there: bool) {
        let now = Instant::now();
        let seen = Seen { span: (range.low_hz, range.high_hz), at: (!is_there).then_some(now) };
        self.with(key, now, |site| site.seen = Some(seen));
    }

    /// We are no longer there.
    pub fn left(&self, key: &Key) {
        if let Some(seen) = lock(&self.sites).get_mut(key).and_then(|site| site.seen.as_mut()) {
            seen.at.get_or_insert_with(Instant::now);
        }
    }

    /// None if it was asked already, or if there is no room for another one.
    fn ask(self: &Arc<Self>, key: Key) -> Option<Question> {
        let now = Instant::now();
        let begins = |site: &mut Site| site.is_stale(now) && !std::mem::replace(&mut site.asking, true);
        self.with(&key, now, begins)?.then(|| Question { bands: self.clone(), key, answer: Err(AFTER_FAILURE) })
    }

    fn with<T>(&self, key: &Key, now: Instant, change: impl FnOnce(&mut Site) -> T) -> Option<T> {
        let mut sites = lock(&self.sites);
        if !sites.contains_key(key) {
            sites.retain(|_, site| site.asking || !site.is_stale(now) || site.seen(now).is_some());
            if sites.len() >= MOST {
                return None;
            }
        }
        Some(change(sites.entry(key.clone()).or_default()))
    }

    /// As if so much time had passed.
    #[cfg(test)]
    pub fn pass(&self, time: Duration) {
        for site in lock(&self.sites).values_mut() {
            site.until = site.until.map(|until| until - time);
            if let Some(at) = site.seen.as_mut().and_then(|seen| seen.at.as_mut()) {
                *at -= time;
            }
        }
    }
}

/// One site that is being asked. Dropping it writes down what came of it, whatever happened.
struct Question {
    bands: Arc<Bands>,
    key: Key,
    /// Or how long to wait before it is asked again.
    answer: Result<Vec<Span>, Duration>,
}

impl Question {
    fn answered(mut self, answer: Result<Vec<Span>, Duration>) {
        self.answer = answer;
    }
}

impl Drop for Question {
    fn drop(&mut self) {
        let answer = std::mem::replace(&mut self.answer, Err(AFTER_FAILURE));
        let wait = answer.as_ref().map_or_else(|wait| *wait, |_| GOOD_FOR);
        if let Some(site) = lock(&self.bands.sites).get_mut(&self.key) {
            (site.asking, site.until, site.hears) = (false, Some(Instant::now() + wait), answer.ok());
        }
    }
}

impl Registry {
    /// Ask those places what they can hear of which that isn't known. Returns at once; the
    /// answers are in [`Registry::bands`] later. This is no visit: it takes no place there and
    /// changes no rest. But whoever is left alone now, for whatever reason, isn't asked, nor is
    /// a site where we are, which would be a second connection, nor anybody on the "never use" list.
    /// Needs the runtime.
    pub fn look(self: &Arc<Self>, places: &[Place]) {
        for place in places {
            if self.may_look(&place.host, &[]).is_err() {
                continue;
            }
            let Some(question) = self.bands.ask(key(place)) else { continue };
            let (registry, place) = (self.clone(), place.clone());
            tokio::spawn(async move {
                let Ok(_turn) = registry.bands.turns.acquire().await else { return };
                // It may have refused us while this waited, or under another name.
                let (rests, host) = (registry.clone(), place.host.clone());
                let may: Claim = Box::new(move |found| rests.may_look(&host, &found));
                let answer = registry.ask_bands(&place, may).await;
                question.answered(answer.map_err(|why| match why {
                    Refusal::TooSoon(left) => left,
                    // Once we have left, it is let alone for so long anyway.
                    Refusal::InUse => BETWEEN,
                    _ => AFTER_FAILURE,
                }));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elsewhere::{
        list::Kind,
        owrx::{
            OpenWebRx,
            made_up::{Door, Plan, Site},
        },
        registry::FILE,
    };

    const HAM_40: Span = (6_700_000.0, 7_700_000.0);

    struct Station {
        dir: tempfile::TempDir,
        registry: Arc<Registry>,
    }

    impl Station {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("a folder");
            let registry = Arc::new(Registry::open(dir.path(), OpenWebRx::here()).expect("opens"));
            Self { dir, registry }
        }

        /// Ask, and wait for what comes of it.
        async fn look(&self, places: &[Place]) -> Vec<Known> {
            self.registry.look(places);
            for _ in 0..500 {
                if !places.iter().any(|p| self.registry.bands.is_asking(&key(p))) {
                    return places.iter().map(|p| self.registry.bands.known(&key(p))).collect();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("no end");
        }
    }

    fn place(host: &str, port: u16) -> Place {
        Place { id: "one".into(), name: "One".into(), kind: Kind::OpenWebRx, host: host.into(), port, secure: false }
    }

    async fn site(plan: Plan) -> Site {
        Site::open(0, plan).await.expect("a port")
    }

    #[tokio::test]
    async fn a_site_is_asked_once_a_day_and_that_is_no_visit() {
        let (station, site) = (Station::new(), site(Plan::default()).await);
        let one = [place("one.example", site.port)];
        assert_eq!(station.registry.bands.known(&key(&one[0])), Known::default());
        for _ in 0..3 {
            let hears = station.look(&one).await.remove(0).hears.expect("known");
            assert!(hears.contains(&HAM_40) && hears.len() == 2, "{hears:?}");
        }
        assert_eq!((site.asked(), site.visits()), (1, 0));
        assert!(!station.dir.path().join(FILE).exists(), "no rest");
        station.registry.bands.pass(GOOD_FOR);
        assert_eq!(station.registry.bands.known(&key(&one[0])), Known::default(), "too old");
        station.look(&one).await;
        assert_eq!(site.asked(), 2);
    }

    #[tokio::test]
    async fn one_that_gives_no_useful_answer_is_asked_again_after_an_hour() {
        let (station, site) = (Station::new(), site(Plan { door: Door::Status(404), ..Plan::default() }).await);
        let one = [place("one.example", site.port)];
        for _ in 0..2 {
            assert_eq!(station.look(&one).await, [Known::default()]);
        }
        assert_eq!(site.asked(), 1);
        assert!(!station.dir.path().join(FILE).exists(), "it has no rest for that");
        site.change(|plan| plan.door = Door::Open);
        station.registry.bands.pass(AFTER_FAILURE);
        assert!(station.look(&one).await[0].hears.is_some());
    }

    #[tokio::test]
    async fn whoever_is_left_alone_is_not_asked() {
        let site = site(Plan::default()).await;
        let one = [place("one.example", site.port)];
        // By its name, and by the address that this leads to.
        for host in ["one.example".to_string(), format!("127.0.0.1:{}", site.port)] {
            let mut station = Station::new();
            let until_ms = crate::hub::now_ms() + 3_600_000;
            let text = serde_json::json!({ host: until_ms }).to_string();
            std::fs::write(station.dir.path().join(FILE), &text).expect("written");
            station.registry = Arc::new(Registry::open(station.dir.path(), OpenWebRx::here()).expect("opens"));
            assert_eq!(station.look(&one).await, [Known::default()]);
            assert_eq!(site.asked(), 0);
            assert_eq!(std::fs::read_to_string(station.dir.path().join(FILE)).expect("there"), text);
            // Once that is over it is asked, and not only after an hour more.
            station.registry.pass(Duration::from_secs(3601));
            station.registry.bands.pass(Duration::from_secs(3601));
            assert!(station.look(&one).await[0].hears.is_some());
            assert_eq!(site.asked(), 1);
            site.forget();
        }
    }

    #[tokio::test]
    async fn only_a_few_are_asked_at_a_time() {
        let (station, site) = (Station::new(), site(Plan { door: Door::SaysNothing, ..Plan::default() }).await);
        let many: Vec<_> = (0..12).map(|n| place(&format!("r{n}.example"), site.port)).collect();
        station.registry.look(&many);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(site.asked(), AT_ONCE);
        assert!(many.iter().all(|p| station.registry.bands.is_asking(&key(p))));
    }

    #[test]
    fn where_it_was_is_remembered_from_when_we_left() {
        let bands = Bands::default();
        let one = ("one.example".to_string(), 8073);
        let range = Range { low_hz: HAM_40.0, high_hz: HAM_40.1, name: String::new() };
        bands.left(&one);
        bands.saw(&one, &range, true);
        bands.pass(Duration::from_secs(600));
        assert_eq!(bands.known(&one).seen, Some((HAM_40, Duration::ZERO)), "still there");
        bands.left(&one);
        bands.pass(Duration::from_secs(300));
        bands.left(&one);
        let (span, ago) = bands.known(&one).seen.expect("known");
        assert!(span == HAM_40 && (300..303).contains(&ago.as_secs()), "{ago:?}");
        bands.pass(GOOD_FOR);
        assert_eq!(bands.known(&one).seen, None);
    }

    #[test]
    fn it_never_remembers_more_than_so_many() {
        let bands = Arc::new(Bands::default());
        let range = Range { low_hz: 1.0, high_hz: 2.0, name: String::new() };
        for n in 0..3 * MOST {
            bands.saw(&(format!("r{n}.example"), 80), &range, false);
        }
        assert_eq!(lock(&bands.sites).len(), MOST);
        assert!(bands.ask(("another.example".into(), 80)).is_none());
        bands.pass(GOOD_FOR);
        let question = bands.ask(("another.example".into(), 80));
        assert!(question.is_some() && lock(&bands.sites).len() == 1);
    }

    #[tokio::test]
    async fn a_site_where_we_are_is_not_asked_over_a_second_connection() {
        let (station, site) = (Station::new(), site(Plan::default()).await);
        let one = place("one.example", site.port);
        let tuning =
            crate::elsewhere::Tuning { freq_hz: 7.2e6, mode: cq_proto::Mode::Lsb, low_hz: -2800.0, high_hz: -100.0 };
        let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
        let events = Box::new(move |event| drop(tell.send(event)));
        let seat = station.registry.connect(
            &tokio::runtime::Handle::current(),
            &one,
            tuning,
            crate::limits::Who::Owner,
            events,
        );
        assert!(matches!(told.recv().await, Some(crate::elsewhere::Event::Range(_))));
        assert_eq!((site.here(), site.asked()), (1, 0));
        station.look(&[one]).await;
        assert_eq!((site.here(), site.asked()), (1, 0), "here, and asked beside that");
        // Nor under another name, which is only known once it is looked up. Afterwards it is.
        let other = place("two.example", site.port);
        station.look(std::slice::from_ref(&other)).await;
        assert_eq!((site.here(), site.asked()), (1, 0));
        drop(seat);
        station.registry.pass(BETWEEN);
        station.registry.bands.pass(BETWEEN);
        assert_eq!(station.look(&[other]).await[0].hears.as_ref().map(Vec::len), Some(2));
    }
}
