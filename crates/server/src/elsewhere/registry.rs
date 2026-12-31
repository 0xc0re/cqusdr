//! All connections to other receivers, for the whole station. A site gets one at a time,
//! and none sooner after the last ended than [`super::BETWEEN`], or [`Refusal::rest`] if it
//! refused us. That is remembered in `DIR/elsewhere-rest.json`, also which sites are in
//! use, so that neither a restart nor a crash of the server makes us a nuisance.
//!
//! Sites are told apart by their host and not by their place on the list, or taking
//! one off and putting it back would forget all this. Two ports of one host count as one
//! site, since it is the host that shuts us out. So do two names that lead to one address:
//! a visit takes the name first, and once that is looked up all its addresses. Only a long
//! rest of an https site goes by its name alone, since many sites can stand behind one front.
//! Several listeners on one frequency could share a connection here one day.
//!
//! All [`super::MOST_CONNECTIONS`] are counted here, and whoever is on the list of [`Never`]
//! is refused here, by name before it is looked up and then by every address it leads to.

use super::{
    BETWEEN, Claim, End, Event, Events, Found, MOST_CONNECTIONS, Refusal, Remote, Remotes, Tuning,
    bands::{self, Bands, Span},
    guests::{self, Paces},
    list::Place,
    never::Never,
};
use crate::{files, hub::now_ms, limits::Who, lock};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::ErrorKind,
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::runtime::Handle;

/// No setting, so no backup has it: it is about this computer's address.
pub const FILE: &str = "elsewhere-rest.json";
/// Nobody is left alone for longer, whatever the file says or the computer's clock did.
pub const LONGEST_REST: Duration = Duration::from_secs(24 * 3600);
/// In the file, instead of a time: we were connected when it was written.
const IN_USE: u64 = 0;
/// In the file, instead of a host: all of them. No host is called that.
const EVERYONE: &str = "*";

pub struct Registry {
    remotes: Arc<dyn Remotes>,
    data: PathBuf,
    sites: Mutex<Sites>,
    /// Held while the file is written, so that the newest is the last. Never taken with
    /// `sites` locked.
    saving: Mutex<()>,
    /// Which bands the places can hear. May be locked while `sites` is, never the other way round.
    pub bands: Arc<Bands>,
    /// Whom not to use. May be locked while `sites` is, never the other way round.
    pub never: Arc<Never>,
    /// May be locked while `sites` is, never the other way round.
    pub paces: Paces,
}

#[derive(Default)]
struct Sites {
    /// Until when each host is left alone. Hosts here are names and addresses alike.
    rests: HashMap<String, Instant>,
    /// And all of them, when what was written down is lost.
    everyone: Option<Instant>,
    /// And by which visit.
    in_use: HashMap<String, u64>,
    /// All that go on, from taking the name to giving it back.
    visits: HashMap<u64, Visit>,
    newest_visit: u64,
    /// Where names led that came to nothing because of that, and until when to believe it.
    /// Whoever waits for such a place asks every other second, and shouldn't look it up each time.
    led_to: HashMap<String, (Vec<String>, Instant)>,
}

struct Visit {
    /// It is for a visitor and not for the owner.
    is_guest: bool,
    name: String,
    /// Once the name is looked up.
    addresses: Vec<IpAddr>,
    line: Arc<Line>,
}

/// One connection and whoever listens to it, so that the registry can end it as well.
struct Line {
    /// None if it wasn't asked yet, or is over.
    remote: Mutex<Option<Box<dyn Remote>>>,
    /// None once it is over. Held while it is told something, so nothing is told after the last.
    events: Mutex<Option<Events>>,
}

impl Line {
    fn new(events: Events) -> Arc<Self> {
        Arc::new(Self { remote: Mutex::default(), events: Mutex::new(Some(events)) })
    }

    fn tell(&self, event: Event) {
        let mut there = lock(&self.events);
        let is_last = matches!(event, Event::Refused(_) | Event::Ended(_));
        if let Some(events) = &mut *there {
            events(event);
        }
        if is_last {
            *there = None;
        }
    }

    /// Hang up, and this is the last event. Does nothing if it is over already.
    fn end(&self, last: Event) {
        let events = lock(&self.events).take();
        drop(lock(&self.remote).take());
        if let Some(mut events) = events {
            events(last);
        }
    }

    fn has(&self, remote: Box<dyn Remote>) {
        let mut there = lock(&self.remote);
        // It may have been ended meanwhile, and then this hangs up.
        if lock(&self.events).is_some() {
            *there = Some(remote);
        }
    }
}

impl Sites {
    fn left(&self, host: &str, now: Instant) -> Duration {
        let until = self.rests.get(host).copied().max(self.everyone);
        until.map_or(Duration::ZERO, |until| until.saturating_duration_since(now))
    }

    fn rest(&mut self, host: &str, until: Instant) {
        let rest = self.rests.entry(host.into()).or_insert(until);
        *rest = until.max(*rest);
    }

    /// Whether this visit may have all of these. Those that it has already don't count.
    fn may_have(&self, visit: u64, hosts: &[String], now: Instant) -> Result<(), Refusal> {
        let others = || hosts.iter().filter(|host| self.in_use.get(*host) != Some(&visit));
        if others().any(|host| self.in_use.contains_key(host)) {
            return Err(Refusal::InUse);
        }
        let left = others().map(|host| self.left(host, now)).max().unwrap_or_default();
        if left.is_zero() { Ok(()) } else { Err(Refusal::TooSoon(left)) }
    }

    fn of(&self, visit: u64) -> Vec<String> {
        self.in_use.iter().filter(|(_, by)| **by == visit).map(|(host, _)| host.clone()).collect()
    }

    fn let_go(&mut self, visit: u64) {
        self.visits.remove(&visit);
        self.in_use.retain(|_, by| *by != visit);
    }
}

impl Registry {
    /// A damaged file is as good as one that says that every site was just asked. Whatever was
    /// in use has just been left: the server didn't get to say so.
    ///
    /// The list of whom not to use is read as well, and a mistake in that one is an error.
    pub fn open(data: &Path, remotes: Arc<dyn Remotes>) -> anyhow::Result<Self> {
        let (now, today) = (Instant::now(), now_ms());
        let mut sites = Sites::default();
        let mut were_in_use = false;
        let written = match fs::read(data.join(FILE)) {
            Ok(text) => serde_json::from_slice::<BTreeMap<String, u64>>(&text).map_err(|e| e.to_string()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(e.to_string()),
        };
        match written {
            Ok(mut rests) => {
                were_in_use = rests.values().any(|until_ms| *until_ms == IN_USE);
                let left = |until_ms: u64| match until_ms {
                    IN_USE => BETWEEN,
                    _ => Duration::from_millis(until_ms.saturating_sub(today)).min(LONGEST_REST),
                };
                sites.everyone = rests.remove(EVERYONE).map(|until_ms| now + left(until_ms));
                sites.rests = rests.into_iter().map(|(host, until_ms)| (host, now + left(until_ms))).collect();
            }
            Err(e) => {
                tracing::warn!("cannot read {FILE}, so all receivers elsewhere are left alone for two minutes: {e}");
                sites.everyone = Some(now + BETWEEN);
            }
        }
        let this = Self {
            remotes,
            data: data.into(),
            sites: Mutex::new(sites),
            saving: Mutex::default(),
            bands: Arc::default(),
            never: Arc::new(Never::open(data)?),
            paces: Paces::default(),
        };
        if were_in_use {
            this.save();
        }
        Ok(this)
    }

    /// Connect to a place, if it may be asked now. That it was is written down first.
    /// Otherwise `events` hears [`Refusal::TooSoon`] or [`Refusal::InUse`] at once, so
    /// there is one way to learn of a refusal. "At once" is before this returns and on the
    /// caller's thread, see [`Events`], so no lock of the registry may be held meanwhile
    /// either. May write to the disk; not for the runtime.
    pub fn connect(
        self: &Arc<Self>,
        runtime: &Handle,
        place: &Place,
        tuning: Tuning,
        who: Who,
        mut events: Events,
    ) -> Seat {
        let host = match place.address() {
            Ok(address) => address.host().to_string(),
            Err(why) => {
                events(Event::Refused(Refusal::Address(why)));
                return Seat { line: None, taken: None };
            }
        };
        let line = Line::new(events);
        let visit = match self.take(&host, who, &line) {
            Ok(visit) => visit,
            Err(no) => {
                line.tell(Event::Refused(no));
                return Seat { line: None, taken: None };
            }
        };
        // From here on it is given back whatever happens.
        let taken = Taken { registry: self.clone(), visit, key: bands::key(place) };
        self.save();
        let (registry, name) = (Arc::downgrade(self), host.clone());
        let claim: Claim = Box::new(move |found| match registry.upgrade() {
            Some(registry) => registry.claim(visit, &name, found),
            None => Err(Refusal::InUse),
        });
        let (registry, saves, key) = (Arc::downgrade(self), runtime.clone(), bands::key(place));
        let (listener, secure) = (line.clone(), place.secure);
        let listening: Events = Box::new(move |event| {
            let rest = match &event {
                Event::Refused(refusal) => refusal.rest(),
                Event::Ended(end) => end.rest(),
                Event::Range(_) | Event::Sound(_) | Event::Gap(_) => Duration::ZERO,
            };
            if let Some(registry) = registry.upgrade() {
                registry.notice(visit, &key, &event);
            }
            // A refusal without a rest is one of our own, and nobody was asked.
            let unasked = matches!(event, Event::Refused(_)) && rest.is_zero();
            if (unasked || !rest.is_zero())
                && let Some(registry) = registry.upgrade()
            {
                let mut sites = lock(&registry.sites);
                if unasked {
                    sites.let_go(visit);
                } else {
                    for of in sites.of(visit) {
                        // At https the others behind the same front are not to blame.
                        let rest = if secure && of != host { rest.min(BETWEEN) } else { rest };
                        sites.rest(&of, Instant::now() + rest);
                    }
                }
                drop(sites);
                saves.spawn_blocking(move || registry.save());
            }
            listener.tell(event);
        });
        line.has(self.remotes.connect_claiming(runtime, place, tuning, claim, listening));
        Seat { line: Some(line), taken: Some(taken) }
    }

    /// End every visit to somebody who is on the list of [`Never`] by now. Call this after each
    /// change of it. The site is given back with the [`Seat`].
    pub fn leave_those_never_used(&self) {
        let lines: Vec<Arc<Line>> = {
            let sites = lock(&self.sites);
            let gone = sites.visits.values().filter(|v| self.never.has_any(&v.name, &v.addresses));
            gone.map(|visit| visit.line.clone()).collect()
        };
        lines.iter().for_each(|line| line.end(Event::Ended(End::Never)));
    }

    /// Remember which band the site was on, unless the visit is over already.
    fn notice(&self, visit: u64, key: &bands::Key, event: &Event) {
        let (range, is_there) = match event {
            Event::Range(range) => (Some(range), true),
            Event::Ended(End::OtherBand(range)) => (Some(range), false),
            Event::Refused(_) | Event::Ended(_) => (None, false),
            Event::Sound(_) | Event::Gap(_) => return,
        };
        let sites = lock(&self.sites);
        if !sites.in_use.values().any(|by| *by == visit) {
            return;
        }
        match range {
            Some(range) => self.bands.saw(key, range, is_there),
            None => self.bands.left(key),
        }
    }

    /// Whether this name, which leads to these addresses if that is known yet, is neither in
    /// use nor left alone now, nor on the list of [`Never`]. Takes nothing.
    pub fn may_look(&self, name: &str, found: &[Found]) -> Result<(), Refusal> {
        if self.never.has_any(name, &ips(found)) {
            return Err(Refusal::Never);
        }
        let (sites, now) = (lock(&self.sites), Instant::now());
        let hosts = || found.iter().map(|found| &*found.site).chain([name]);
        if hosts().any(|host| sites.in_use.contains_key(host)) {
            return Err(Refusal::InUse);
        }
        let left = hosts().map(|host| sites.left(host, now)).max().unwrap_or_default();
        if left.is_zero() { Ok(()) } else { Err(Refusal::TooSoon(left)) }
    }

    /// Whether it is in use, left alone now or never to be used, as far as that is known without
    /// looking it up.
    pub fn is_taken(&self, host: &str) -> bool {
        if self.never.has(host) {
            return true;
        }
        let (sites, now) = (lock(&self.sites), Instant::now());
        let found = sites.led_to.get(host).filter(|(_, until)| *until > now);
        let mut hosts = found.into_iter().flat_map(|(found, _)| found).map(String::as_str).chain([host]);
        hosts.any(|host| sites.in_use.contains_key(host) || !sites.left(host, now).is_zero())
    }

    /// See [`Remotes::bands`].
    pub async fn ask_bands(&self, place: &Place, claim: Claim) -> Result<Vec<Span>, Refusal> {
        self.remotes.bands(place, claim).await
    }

    /// The number of the visit that has this name now.
    fn take(&self, name: &str, who: Who, line: &Arc<Line>) -> Result<u64, Refusal> {
        let (mut sites, now) = (lock(&self.sites), Instant::now());
        // With `sites` locked, or one could slip past `leave_those_never_used`.
        if self.never.has(name) {
            return Err(Refusal::Never);
        }
        sites.newest_visit += 1;
        let visit = sites.newest_visit;
        let mut hosts = vec![name.to_string()];
        sites.led_to.retain(|_, (_, until)| *until > now);
        hosts.extend(sites.led_to.get(name).into_iter().flat_map(|(found, _)| found.clone()));
        sites.may_have(visit, &hosts, now)?;
        if sites.visits.len() >= MOST_CONNECTIONS {
            return Err(Refusal::StationFull);
        }
        let is_guest = who != Who::Owner;
        if is_guest && sites.visits.values().filter(|visit| visit.is_guest).count() >= guests::MOST_CONNECTIONS {
            return Err(Refusal::Guests(guests::all_in_use()));
        }
        if let Who::Visitor(ip) = who {
            self.paces.allow(ip, now).map_err(Refusal::Guests)?;
        }
        sites.in_use.insert(name.into(), visit);
        sites.visits.insert(visit, Visit { is_guest, name: name.into(), addresses: Vec::new(), line: line.clone() });
        Ok(visit)
    }

    /// The name leads to these addresses: take all of them as well, or give up the name.
    fn claim(&self, visit: u64, name: &str, found: Vec<Found>) -> Result<(), Refusal> {
        let addresses = ips(&found);
        let found: Vec<String> = found.into_iter().map(|found| found.site).collect();
        let done = {
            let (mut sites, now) = (lock(&self.sites), Instant::now());
            // Given back meanwhile, and nobody would give back what is taken now.
            if sites.in_use.get(name) != Some(&visit) {
                return Err(Refusal::InUse);
            }
            if self.never.has_any(name, &addresses) {
                sites.let_go(visit);
                return Err(Refusal::Never);
            }
            let done = sites.may_have(visit, &found, now);
            if done.is_ok() {
                sites.in_use.extend(found.into_iter().map(|host| (host, visit)));
                if let Some(visit) = sites.visits.get_mut(&visit) {
                    visit.addresses = addresses;
                }
            } else {
                sites.let_go(visit);
                sites.led_to.insert(name.into(), (found, now + BETWEEN));
            }
            done
        };
        self.save();
        done
    }

    /// As if so much time had passed.
    #[cfg(test)]
    pub fn pass(&self, time: Duration) {
        let mut sites = lock(&self.sites);
        sites.rests.values_mut().for_each(|until| *until -= time);
        sites.led_to.values_mut().for_each(|(_, until)| *until -= time);
    }

    /// If the disk is full it still holds until the server ends.
    fn save(&self) {
        let _saving = lock(&self.saving);
        let (now, today) = (Instant::now(), now_ms());
        let rests: BTreeMap<String, u64> = {
            let mut sites = lock(&self.sites);
            sites.rests.retain(|_, until| *until > now);
            let until_ms = |until: &Instant| today + (*until - now).as_millis() as u64;
            let mut all: BTreeMap<_, _> =
                sites.rests.iter().map(|(host, until)| (host.clone(), until_ms(until))).collect();
            if let Some(until) = sites.everyone.filter(|until| *until > now) {
                all.insert(EVERYONE.into(), until_ms(&until));
            }
            for host in sites.in_use.keys().filter(|host| sites.left(host, now) <= BETWEEN) {
                all.insert(host.clone(), IN_USE);
            }
            all
        };
        let text = serde_json::to_vec_pretty(&rests).unwrap_or_default();
        if let Err(e) = files::replace(&self.data, FILE, &text) {
            tracing::error!("cannot write down which receivers elsewhere to leave alone: {e:#}");
        }
    }
}

fn ips(found: &[Found]) -> Vec<IpAddr> {
    found.iter().map(|found| found.ip).collect()
}

/// Our place at a site. Dropping it hangs up at once and gives the site back. May write to
/// the disk; not for the runtime.
pub struct Seat {
    /// None if it wasn't asked.
    line: Option<Arc<Line>>,
    taken: Option<Taken>,
}

impl Seat {
    /// See [`super::Remote::tune`].
    pub fn tune(&self, number: u32, tuning: Tuning) {
        if let Some(line) = &self.line
            && let Some(remote) = &*lock(&line.remote)
        {
            remote.tune(number, tuning);
        }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        // Before anybody else can have the site.
        if let Some(line) = self.line.take() {
            drop(lock(&line.remote).take());
        }
        drop(self.taken.take());
    }
}

struct Taken {
    registry: Arc<Registry>,
    visit: u64,
    key: bands::Key,
}

impl Drop for Taken {
    fn drop(&mut self) {
        {
            let mut sites = lock(&self.registry.sites);
            // Hanging up and coming back at once is what sites shut people out for.
            sites.of(self.visit).iter().for_each(|host| sites.rest(host, Instant::now() + BETWEEN));
            sites.let_go(self.visit);
            self.registry.bands.left(&self.key);
        }
        self.registry.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elsewhere::{
        Limit, Range,
        dial::Reach,
        list::Kind,
        owrx::{
            OpenWebRx,
            made_up::{Plan, Site},
        },
        stand_in::Places,
    };
    use cq_proto::Mode;
    use futures_util::future::{BoxFuture, ready};
    use std::sync::mpsc;

    const TUNING: Tuning = Tuning { freq_hz: 7_200_000.0, mode: Mode::Lsb, low_hz: -2800.0, high_hz: -100.0 };

    fn place(host: &str, port: u16) -> Place {
        Place { id: "one".into(), name: "One".into(), kind: Kind::OpenWebRx, host: host.into(), port, secure: false }
    }

    struct Station {
        dir: tempfile::TempDir,
        places: Arc<Places>,
        registry: Arc<Registry>,
        who: Who,
    }

    impl Station {
        fn new() -> Self {
            let (dir, places) = (tempfile::tempdir().expect("a folder"), Arc::new(Places::default()));
            let registry = Arc::new(Registry::open(dir.path(), places.clone()).expect("opens"));
            Self { dir, places, registry, who: Who::Owner }
        }

        /// As after a restart of the server.
        fn again(&mut self) {
            self.registry = Arc::new(Registry::open(self.dir.path(), self.places.clone()).expect("opens"));
        }

        fn connect(&self, place: &Place) -> (Seat, mpsc::Receiver<Event>) {
            let (tell, told) = mpsc::channel();
            let events = Box::new(move |event| drop(tell.send(event)));
            (self.registry.connect(&Handle::current(), place, TUNING, self.who, events), told)
        }

        /// How long it has to wait, or None if it was let in.
        fn wait(&self, place: &Place) -> Option<Duration> {
            let (_seat, told) = self.connect(place);
            match told.try_recv() {
                Ok(Event::Refused(Refusal::TooSoon(left))) => Some(left),
                Ok(Event::Refused(Refusal::InUse)) => Some(Duration::ZERO),
                _ => None,
            }
        }
    }

    fn about(time: Option<Duration>, seconds: u64) -> bool {
        time.is_some_and(|t| t.as_secs_f64() <= seconds as f64 && t.as_secs_f64() > seconds as f64 - 3.0)
    }

    #[tokio::test]
    async fn one_connection_is_left_for_the_owner() {
        let mut station = Station::new();
        let full = Ok(Event::Refused(Refusal::Guests(guests::all_in_use())));
        let mut seats = Vec::new();
        for n in 1..=3 {
            station.who = Who::Visitor([10, 0, 0, n].into());
            let (seat, told) = station.connect(&place(&format!("{n}.receiver.example"), 80));
            assert!(told.try_recv() != full);
            seats.push(seat);
        }
        station.who = Who::Visitor([10, 0, 0, 4].into());
        let four = place("four.receiver.example", 80);
        assert_eq!(station.connect(&four).1.try_recv(), full);
        assert_eq!(station.places.visits("four.receiver.example"), 0);
        station.who = Who::Owner;
        let (_mine, _told) = station.connect(&four);
        assert_eq!(station.places.visits("four.receiver.example"), 1);
        assert_eq!(
            station.connect(&place("five.receiver.example", 80)).1.try_recv(),
            Ok(Event::Refused(Refusal::StationFull))
        );
        drop(seats);
        // What the owner has doesn't count among those of visitors.
        station.who = Who::Visitor([10, 0, 0, 4].into());
        assert!(station.connect(&place("five.receiver.example", 80)).1.try_recv() != full);
    }

    #[tokio::test]
    async fn a_site_is_asked_by_one_receiver_and_not_again_at_once() {
        let mut station = Station::new();
        let one = place("one.example", 8073);
        let (seat, _told) = station.connect(&one);
        assert_eq!(station.places.visits("one.example"), 1);
        // The same host by another way of writing it, another port and another id.
        let same = Place { id: "two".into(), ..place("ONE.example.", 80) };
        assert_eq!(station.wait(&same), Some(Duration::ZERO));
        assert_eq!(station.wait(&place("two.example", 8073)), None);
        drop(seat);
        assert!(about(station.wait(&same), 120));
        station.again();
        assert!(about(station.wait(&one), 120), "also after a restart");
        station.registry.pass(BETWEEN);
        assert_eq!(station.wait(&one), None);
        assert_eq!(station.places.visits("one.example"), 2);
    }

    #[tokio::test]
    async fn after_a_long_visit_it_has_a_rest_as_well() {
        let station = Station::new();
        let one = place("one.example", 8073);
        let (seat, _told) = station.connect(&one);
        station.registry.pass(BETWEEN);
        drop(seat);
        assert!(about(station.wait(&one), 120));
    }

    #[tokio::test]
    async fn whoever_refused_us_is_left_alone_for_longer() {
        for (event, seconds) in [
            (Event::Refused(Refusal::Shut(403)), 12 * 3600),
            (Event::Refused(Refusal::DayUsed), 24 * 3600),
            (Event::Ended(End::DayUsed), 24 * 3600),
            (Event::Refused(Refusal::Backoff("Full".into())), 180),
            (Event::Ended(End::TimeUp(Limit::Site(BETWEEN))), 180),
            (Event::Ended(End::HungUp), 180),
            (Event::Ended(End::Lost), 120),
        ] {
            let mut station = Station::new();
            let one = place("one.example", 8073);
            station.places.answers("one.example", event.clone());
            let (seat, told) = station.connect(&one);
            let last = tokio::task::spawn_blocking(move || told.recv_timeout(Duration::from_secs(5))).await;
            assert_eq!(last.expect("no panic"), Ok(event));
            drop(seat);
            assert!(about(station.wait(&one), seconds), "{seconds}");
            station.again();
            assert!(about(station.wait(&one), seconds), "{seconds}, after a restart");
        }
    }

    #[tokio::test]
    async fn nonsense_in_the_file_holds_everybody_back_and_no_rest_is_endless() {
        let mut station = Station::new();
        fs::write(station.dir.path().join(FILE), "{ damaged").expect("written");
        station.again();
        assert!(about(station.wait(&place("one.example", 8073)), 120));
        fs::write(station.dir.path().join(FILE), format!("{{\"one.example\": {}}}", u64::MAX)).expect("written");
        station.again();
        assert!(about(station.wait(&place("one.example", 8073)), LONGEST_REST.as_secs()));
        let nowhere = station.connect(&place("10.0.0.1", 8073)).1.try_recv();
        assert!(matches!(nowhere, Ok(Event::Refused(Refusal::Address(_)))));
        assert_eq!(station.places.visits("10.0.0.1"), 0);
    }

    #[tokio::test]
    async fn a_site_in_use_has_its_rest_after_a_crash() {
        let mut station = Station::new();
        let one = place("one.example", 8073);
        let (seat, _told) = station.connect(&one);
        station.registry.pass(BETWEEN);
        // Another site is asked meanwhile, which writes the file again.
        drop(station.connect(&place("two.example", 8073)));
        // Killed: nothing is dropped, and the line breaks.
        std::mem::forget(seat);
        station.again();
        assert!(about(station.wait(&one), 120));
        assert_eq!(station.places.visits("one.example"), 1);
        // That is over one day, however often the server starts again.
        let written = fs::read_to_string(station.dir.path().join(FILE)).expect("there");
        let written: BTreeMap<String, u64> = serde_json::from_str(&written).expect("json");
        assert!(written.len() == 2 && written.values().all(|until_ms| *until_ms > now_ms()), "{written:?}");
    }

    #[tokio::test]
    async fn the_band_it_was_on_is_remembered() {
        let station = Station::new();
        let one = place("one.example", 8073);
        let seen = || station.registry.bands.known(&bands::key(&one)).seen;
        let (seat, told) = station.connect(&one);
        assert!(matches!(first(told).await, Event::Range(_)));
        assert!(station.registry.is_taken("one.example") && !station.registry.is_taken("two.example"));
        let around = (TUNING.freq_hz - 5e5, TUNING.freq_hz + 5e5);
        assert_eq!(seen(), Some((around, Duration::ZERO)));
        drop(seat);
        assert!(station.registry.is_taken("one.example"), "it has its rest");
        station.registry.bands.pass(Duration::from_secs(60));
        assert!(seen().is_some_and(|(span, ago)| span == around && about(Some(ago), 62)), "{:?}", seen());

        station.registry.pass(BETWEEN);
        assert!(!station.registry.is_taken("one.example"));
        let other = Range { low_hz: 3.5e6, high_hz: 4e6, name: "80 m".into() };
        station.places.answers("one.example", Event::Ended(End::OtherBand(other)));
        let (_seat, told) = station.connect(&one);
        first(told).await;
        assert!(seen().is_some_and(|(span, ago)| span == (3.5e6, 4e6) && ago < Duration::from_secs(5)));
    }

    #[tokio::test]
    async fn a_long_rest_outlasts_a_crash() {
        let mut station = Station::new();
        let one = place("one.example", 8073);
        station.places.answers("one.example", Event::Refused(Refusal::Shut(403)));
        let (seat, told) = station.connect(&one);
        let last = tokio::task::spawn_blocking(move || told.recv_timeout(Duration::from_secs(5))).await;
        assert_eq!(last.expect("no panic"), Ok(Event::Refused(Refusal::Shut(403))));
        station.registry.save();
        std::mem::forget(seat);
        station.again();
        assert!(about(station.wait(&one), 12 * 3600));
    }

    /// The first event, which may take a moment.
    async fn first(told: mpsc::Receiver<Event>) -> Event {
        let first = tokio::task::spawn_blocking(move || told.recv_timeout(Duration::from_secs(5))).await;
        first.expect("no panic").expect("an event")
    }

    #[tokio::test]
    async fn two_names_of_one_computer_are_one_site() {
        let site = Site::open(0, Plan::default()).await.expect("a port");
        let mut station = Station::new();
        station.registry = Arc::new(Registry::open(station.dir.path(), OpenWebRx::here()).expect("opens"));
        let [one, www, other] = ["one.example", "www.one.example", "other.example"].map(|name| place(name, site.port));
        let (seat, told) = station.connect(&one);
        assert!(matches!(first(told).await, Event::Range(_)));

        let (refused, told) = station.connect(&www);
        assert_eq!(first(told).await, Event::Refused(Refusal::InUse));
        drop(refused);
        // From now on it is known without looking it up, or this would come later.
        assert_eq!(station.wait(&www), Some(Duration::ZERO));
        assert_eq!(site.visits(), 1);

        drop(seat);
        assert!(about(station.wait(&www), 120));
        // One that has to be looked up first, and after a restart.
        for _ in 0..2 {
            let (_refused, told) = station.connect(&other);
            let told = first(told).await;
            assert!(matches!(told, Event::Refused(Refusal::TooSoon(left)) if about(Some(left), 120)), "{told:?}");
            station.registry = Arc::new(Registry::open(station.dir.path(), OpenWebRx::here()).expect("opens"));
        }
        assert_eq!(site.visits(), 1);

        // Names that came to nothing have no rest of their own.
        station.registry.pass(BETWEEN);
        let (_seat, told) = station.connect(&www);
        assert!(matches!(first(told).await, Event::Range(_)));
        assert_eq!(site.visits(), 2);
    }

    #[tokio::test]
    async fn a_name_that_came_to_nothing_can_go_elsewhere_at_once() {
        let [site, another] = [Site::open(0, Plan::default()).await, Site::open(0, Plan::default()).await];
        let [site, another] = [site.expect("a port"), another.expect("a port")];
        let mut station = Station::new();
        station.registry = Arc::new(Registry::open(station.dir.path(), OpenWebRx::here()).expect("opens"));
        let (_seat, told) = station.connect(&place("one.example", site.port));
        assert!(matches!(first(told).await, Event::Range(_)));
        let (refused, told) = station.connect(&place("two.example", site.port));
        assert_eq!(first(told).await, Event::Refused(Refusal::InUse));
        drop(refused);
        // Once it is looked up anew.
        lock(&station.registry.sites).led_to.clear();
        let (_seat, told) = station.connect(&place("two.example", another.port));
        assert!(matches!(first(told).await, Event::Range(_)));
    }

    /// Names that lead to made-up addresses. Nobody is connected to.
    struct Names {
        leads: Vec<(&'static str, &'static str)>,
        says: Event,
        looked_up: Mutex<usize>,
        reached: Mutex<Vec<String>>,
    }

    impl Names {
        fn ask(&self, place: &Place, claim: Claim) -> Result<(), Refusal> {
            *lock(&self.looked_up) += 1;
            let at = |ip: &str| std::net::SocketAddr::new(ip.parse().expect("an address"), place.port);
            let found = self.leads.iter().filter(|(name, _)| *name == place.host).map(|(_, ip)| at(ip));
            claim(found.map(|at| Found { ip: at.ip(), site: Reach::Public.site(at) }).collect())?;
            lock(&self.reached).push(place.host.clone());
            Ok(())
        }

        fn reached(&self) -> Vec<String> {
            std::mem::take(&mut lock(&self.reached))
        }
    }

    struct Nobody;
    impl Remote for Nobody {
        fn tune(&self, _: u32, _: Tuning) {}
    }

    impl Remotes for Names {
        fn connect(&self, _: &Handle, _: &Place, _: Tuning, _: Events) -> Box<dyn Remote> {
            unreachable!("nobody asked whether it may")
        }
        fn connect_claiming(
            &self,
            _: &Handle,
            place: &Place,
            _: Tuning,
            claim: Claim,
            mut events: Events,
        ) -> Box<dyn Remote> {
            events(self.ask(place, claim).map_or_else(Event::Refused, |()| self.says.clone()));
            Box::new(Nobody)
        }
        fn bands(&self, place: &Place, claim: Claim) -> BoxFuture<'static, Result<Vec<Span>, Refusal>> {
            Box::pin(ready(self.ask(place, claim).map(|()| vec![(1e4, 3e7)])))
        }
    }

    fn names(leads: &[(&'static str, &'static str)], says: Event) -> (Station, Arc<Names>) {
        let names =
            Arc::new(Names { leads: leads.into(), says, looked_up: Mutex::default(), reached: Mutex::default() });
        let mut station = Station::new();
        station.registry = Arc::new(Registry::open(station.dir.path(), names.clone()).expect("opens"));
        (station, names)
    }

    fn there() -> Event {
        Event::Range(Range { low_hz: 7e6, high_hz: 7.3e6, name: String::new() })
    }

    #[tokio::test]
    async fn whoever_is_never_to_be_used_is_neither_visited_nor_asked() {
        const HILL: &str = "hill.receiver.example";
        for (never, ip, is_in) in [
            (HILL, "223.255.255.1", true),
            ("receiver.example", "223.255.255.1", true),
            ("lake.receiver.example", "223.255.255.1", false),
            ("223.255.255.1", "223.255.255.1", true),
            ("223.255.255.2", "223.255.255.1", false),
            ("[2003:0::00a1]", "2003::a1", true),
            // On the same line, but it is not the one.
            ("2003::a2", "2003::a1", false),
        ] {
            let (station, names) = names(&[(HILL, "223.255.254.1"), (HILL, ip)], there());
            let hill = place(HILL, 8073);
            station.registry.never.set(station.dir.path(), &[never]);
            station.registry.look(std::slice::from_ref(&hill));
            while station.registry.bands.is_asking(&bands::key(&hill)) {
                tokio::task::yield_now().await;
            }
            assert_eq!(names.reached().is_empty(), is_in, "asked: {never}");
            let (_seat, told) = station.connect(&hill);
            let want = if is_in { Event::Refused(Refusal::Never) } else { there() };
            assert_eq!(told.try_recv(), Ok(want), "{never}");
            assert_eq!(names.reached().is_empty(), is_in, "visited: {never}");
            let by_name = is_in && never.ends_with("example");
            assert_eq!(*lock(&names.looked_up), if by_name { 0 } else { 2 }, "{never}");
            if is_in {
                // Nobody was there, so once it is taken off again there is nothing to wait for.
                station.registry.never.set(station.dir.path(), &[]);
                assert_eq!(station.connect(&hill).1.try_recv(), Ok(there()), "{never}");
            }
        }
    }

    #[tokio::test]
    async fn adding_an_address_ends_the_visits_there_and_no_others() {
        const HILL: &str = "hill.receiver.example";
        for never in ["receiver.example", "223.255.255.1", "2003::a1"] {
            let leads = [(HILL, "223.255.255.1"), (HILL, "2003::a1"), ("lake.example", "2003:0:0:1::a1")];
            let (station, _) = names(&leads, there());
            let [hill, lake] = [HILL, "lake.example"].map(|host| station.connect(&place(host, 8073)));
            assert_eq!([hill.1.try_recv(), lake.1.try_recv()], [Ok(there()), Ok(there())]);
            station.registry.never.set(station.dir.path(), &[never]);
            station.registry.leave_those_never_used();
            station.registry.leave_those_never_used();
            assert_eq!(hill.1.try_iter().collect::<Vec<_>>(), [Event::Ended(End::Never)], "{never}: once");
            assert!(lake.1.try_recv().is_err(), "{never}");
        }
        // It hangs up at once, whenever whoever listened gives back the seat.
        let station = Station::new();
        let (_seat, told) = station.connect(&place("one.example", 8073));
        assert_eq!(station.places.here("one.example"), 1);
        station.registry.never.set(station.dir.path(), &["one.example"]);
        station.registry.leave_those_never_used();
        assert_eq!(station.places.here("one.example"), 0);
        assert_eq!(told.try_iter().last(), Some(Event::Ended(End::Never)));
    }

    #[tokio::test]
    async fn the_station_has_four_connections_and_no_more() {
        let station = Station::new();
        let hosts = ["a.example", "b.example", "c.example", "d.example", "e.example"];
        let mut seats: Vec<_> = hosts[..MOST_CONNECTIONS].iter().map(|h| station.connect(&place(h, 80))).collect();
        // One that is refused by us takes none.
        assert_eq!(station.connect(&place("a.example", 80)).1.try_recv(), Ok(Event::Refused(Refusal::InUse)));
        for _ in 0..2 {
            let (_seat, told) = station.connect(&place("e.example", 80));
            assert_eq!(told.try_recv(), Ok(Event::Refused(Refusal::StationFull)));
        }
        assert_eq!(station.places.visits("e.example"), 0);
        seats.pop();
        let _last = station.connect(&place("e.example", 80));
        assert_eq!(station.places.visits("e.example"), 1, "it had no rest to wait for");
    }

    #[tokio::test]
    async fn a_long_rest_goes_by_the_name_alone_behind_https() {
        let leads = [("one.example", "223.255.255.1"), ("two.example", "223.255.255.1")];
        for (secure, says, theirs, its_neighbors) in [
            (true, Refusal::Shut(403), 12 * 3600, 120),
            (true, Refusal::HungUp, 180, 120),
            (false, Refusal::Shut(403), 12 * 3600, 12 * 3600),
        ] {
            let (mut station, names) = names(&leads, Event::Refused(says));
            let [one, two] = ["one.example", "two.example"].map(|host| Place { secure, ..place(host, 8073) });
            let (seat, _told) = station.connect(&one);
            assert_eq!(station.wait(&two), Some(Duration::ZERO), "in use goes by the address, too");
            drop(seat);
            for _ in 0..2 {
                assert!(about(station.wait(&one), theirs) && about(station.wait(&two), its_neighbors), "{secure}");
                station.registry = Arc::new(Registry::open(station.dir.path(), names.clone()).expect("opens"));
            }
            assert_eq!(names.reached(), ["one.example"]);
        }
    }

    #[test]
    fn a_visit_that_is_over_claims_nothing() {
        let station = Station::new();
        let visit = station.registry.take("one.example", Who::Owner, &Line::new(Box::new(|_| {}))).expect("free");
        drop(Taken { registry: station.registry.clone(), visit, key: ("one.example".into(), 8073) });
        let found = Found { ip: [192, 0, 2, 1].into(), site: "192.0.2.1".into() };
        assert_eq!(station.registry.claim(visit, "one.example", vec![found]), Err(Refusal::InUse));
        assert!(lock(&station.registry.sites).in_use.is_empty());
    }

    #[tokio::test]
    async fn a_damaged_file_holds_everybody_back_also_over_two_restarts() {
        let mut station = Station::new();
        fs::write(station.dir.path().join(FILE), "{ damaged").expect("written");
        station.again();
        assert!(about(station.wait(&place("one.example", 8073)), 120));
        // Whatever writes the file: here a name that is refused before anybody is asked.
        station.registry.save();
        station.again();
        assert!(about(station.wait(&place("one.example", 8073)), 120), "the second start is a moment later");
    }
}
