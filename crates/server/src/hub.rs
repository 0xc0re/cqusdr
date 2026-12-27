//! What all listeners share: the radios, the limits, the room and its votes.

mod arrange;

use crate::{
    address::home,
    auth::Auth,
    bands::News,
    blocked::{Block, Blocked},
    bookmarks::{self, Bookmark},
    budget::Budget,
    chat::Chat,
    config::Config,
    door::Door,
    engine::Workshop,
    finding::Finder,
    gallery::{Gallery, Kind as ItemKind},
    heard::{self, Heard},
    keeping::Keeping,
    limits::{RadioNumber, Slots, Stay, Tries},
    links::Links,
    lock,
    map::Map,
    markers::Markers,
    names::Names,
    options::Options,
    outbox::Outbox,
    overview::Overview,
    parts::Parts,
    people::{Change, Person as Known, Rank, Right},
    plan,
    radios::{Device, Radios},
    reports::{
        Reports,
        station::{NewSecrets, Secrets, Station},
    },
    room::{Found, NOTHING_FREE, Person, Place, Room, hidden},
    settings,
    themes::Themes,
    tuned::Tuned,
    tuner::{Follow, Tuner},
    voices::Voices,
    votes::{ANSWER_TIME, Asked, ListenerId, Verdict, Voter},
};
use cq_proto::{Band, Role, ServerMsg, message::ChatLine};
use serde_json::Value;
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Semaphore;

pub struct Hub {
    pub config: Config,
    pub workshop: Arc<Workshop>,
    pub map: Map,
    pub auth: Auth,
    pub tries: Tries,
    pub connections: Arc<Slots>,
    /// Those who are being told why they can't come in.
    pub refused: Arc<Slots>,
    pub receivers: Arc<Slots>,
    pub budget: Arc<Budget>,
    pub playheads: Arc<Slots>,
    /// How many waterfalls may be drawn again at the same time.
    pub backfills: Arc<Slots>,
    last_number: AtomicU64,
    last_radio: AtomicU64,
    room: Mutex<Room>,
    /// Started when somebody first has to wait.
    lobby: Mutex<Option<Arc<Tuner>>>,
    /// Held while radios are started and stopped, which happens one after the other.
    arranging: Mutex<()>,
    stopping: AtomicBool,
    radios: Mutex<Kept>,
    bookmarks: Mutex<Vec<Bookmark>>,
    pub markers: Markers,
    pub blocked: Blocked,
    /// The rules for visitors.
    pub door: Door,
    pub tuned: Tuned,
    pub themes: Themes,
    pub finder: Finder,
    /// Other programs on the owner's network.
    pub links: Links,
    /// One list of repeaters or markers is read at a time.
    pub reading_repeaters: Arc<Semaphore>,
    chat: Mutex<Chat>,
    pub overview: Overview,
    /// What counts now of the settings the page can change.
    options: Mutex<Arc<Options>>,
    /// Held from reading `config.toml` until its changes count.
    pub changing_options: tokio::sync::Mutex<()>,
    /// Held from reading the station until its changes are kept.
    changing_station: Mutex<()>,
    pub data: PathBuf,
    /// When messages were cleared, and by which session, until every page has let go of them.
    cleared: Mutex<Option<(u64, String)>>,
}

/// The radios as they are set up now.
#[derive(Clone)]
pub struct Kept {
    pub radios: Radios,
    /// Goes up with every change, so two open settings pages can't undo each other's work unseen.
    pub revision: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NotSaved {
    /// Someone saved something else meanwhile.
    Outdated,
    /// A mistake, in words for the owner.
    Mistake(String),
    /// It could not be written.
    Failed,
}

/// What the owner sees of someone who is here, and with a shorter address a helper.
#[derive(Debug, serde::Serialize)]
pub struct Guest {
    pub id: ListenerId,
    #[serde(skip)]
    pub ip: IpAddr,
    pub address: String,
    pub since_ms: u64,
    /// Someone who signed in, whom nobody can send away.
    pub owner: bool,
    /// Who that is, for someone the owner added.
    pub name: Option<String>,
    pub rank: Rank,
}

/// People who are told why they can't come in, all together and from one address.
/// Beyond that they get a plain answer, which costs nothing.
const REFUSED: usize = 60;
const REFUSED_PER_ADDRESS: usize = 4;
/// Someone who reloads the page or loses the connection should find their band again.
const BEFORE_RESTING: Duration = Duration::from_secs(5 * 60);
/// They only have to write a file.
const PUT_AWAY: Duration = Duration::from_secs(3);
/// How long someone waits for a radio to get to their band.
const ARRIVAL: Duration = Duration::from_secs(10);
/// Each uses a processor core for a fraction of a second.
const BACKFILLS: usize = 3;
pub const SIGNED_OUT: &str = "You signed out.";
pub const SENT_AWAY: &str = "The owner of this station ended your connection.";
const TURNED_OFF: &str = "That radio was just turned off.";
/// The page loads itself again when it reads this.
pub const OUT_OF_DATE: &str = "This page is out of date. Reload it.";
/// A page that loaded itself again a shorter time ago would only say so.
const RENEWED_AFTER_MS: u64 = 65_000;
const GOODBYE: &str = "The radio is restarting. Try again in a minute.";

impl Hub {
    /// Fails if no recording can be played. Without a radio that works it starts
    /// all the same, because the owner sets radios up on the page.
    pub fn start(config: Config, parts: Parts, data: &Path) -> anyhow::Result<Arc<Self>> {
        let (limits, options) = (&config.limits, Options::of(&config));
        let parts = Arc::new(parts);
        let mut radios = Radios::open(data, &config)?;
        let gallery = Arc::new(Gallery::open(&data.join("gallery"), (config.gallery_gb * 1e9) as u64)?);
        let keeping = Keeping::open(data, &config, parts.history_bytes)?;
        for kind in [ItemKind::Picture, ItemKind::Recording] {
            gallery.keep_for(kind, keeping.days(kind));
        }
        let bookmarks = bookmarks::open(data)?;
        let station = Station::open(data)?;
        let heard = Arc::new(Heard::open(&data.join("heard"), !station.forget_heard)?);
        heard.start()?;
        plan::settle_in(station.region());
        radios.name_all_parts();
        let voices = Voices::new(options.nets.clone());
        voices.keep_amateurs(station.keep_captions);
        let reports = Reports::new(station, Secrets::open(data)?, parts.on_air);
        let wanted = parts.opener.wanted(&radios);
        let workshop = Arc::new(Workshop {
            parts,
            decoder_slots: Slots::new(limits.decoders, limits.decoders_per_address),
            gallery,
            voices: Arc::new(voices),
            reports: reports.clone(),
            names: Arc::new(Names::open(data, bookmarks.clone())?),
            heard,
            keeping,
        });
        let links = Links::open(options.links, data)?;
        let hub = Arc::new(Self {
            auth: Auth::open(data)?,
            map: Map::load(&data.join("map")),
            tries: Tries::default(),
            connections: Slots::new(limits.listeners, limits.listeners_per_address),
            refused: Slots::new(REFUSED, REFUSED_PER_ADDRESS),
            receivers: Slots::new(limits.receivers_total, limits.receivers_per_address),
            budget: Budget::new(limits.receiver_load, limits.receiver_load_per_address),
            playheads: Slots::new(limits.playheads, limits.playheads_per_address),
            backfills: Slots::new(BACKFILLS, 1),
            last_number: AtomicU64::new(0),
            last_radio: AtomicU64::new(0),
            room: Mutex::default(),
            lobby: Mutex::default(),
            arranging: Mutex::default(),
            stopping: AtomicBool::new(false),
            bookmarks: Mutex::new(bookmarks),
            markers: Markers::open(data)?,
            blocked: Blocked::open(data)?,
            door: Door::open(data)?,
            tuned: Tuned::default(),
            themes: Themes::open(data),
            finder: Finder::default(),
            links,
            reading_repeaters: Arc::new(Semaphore::new(1)),
            chat: Mutex::default(),
            overview: Overview::default(),
            options: Mutex::new(Arc::new(options)),
            changing_options: tokio::sync::Mutex::default(),
            changing_station: Mutex::default(),
            cleared: Mutex::default(),
            data: data.into(),
            // Never one that a page still has from before a restart.
            radios: Mutex::new(Kept { radios, revision: now_ms() }),
            config,
            workshop,
        });
        hub.start_radios(wanted)?;
        reports.start()?;
        let watched = Arc::downgrade(&hub);
        thread::Builder::new().name("radio-watch".into()).spawn(move || arrange::watch(&watched))?;
        Ok(hub)
    }

    /// A number nothing else has.
    pub fn number(&self) -> u64 {
        self.last_number.fetch_add(1, Relaxed) + 1
    }

    /// Fails, with the reason for them, if since they were let in the owner's
    /// session ended or the owner blocked them.
    pub fn enter(
        &self,
        address: IpAddr,
        out: Arc<Outbox>,
        session: Option<String>,
        loaded: bool,
    ) -> Result<(ListenerId, Place, Option<Stay>), String> {
        let id = self.number();
        let mut room = lock(&self.room);
        // Signing out ends the session before it looks through the room, so
        // whoever gets past this is found there.
        let rank = session.as_ref().map(|s| self.auth.rank(s));
        if rank == Some(Rank::Visitor) {
            return Err(SIGNED_OUT.into());
        }
        // The same goes for a block and the owner's rules.
        let stay = if rank.is_none() {
            if self.blocked.has(address, now_ms()) {
                return Err(SENT_AWAY.into());
            }
            Some(self.door.enter(address, loaded, Instant::now()).map_err(|no| no.words())?)
        } else {
            None
        };
        if rank == Some(Rank::Owner) {
            self.door.owner_came_from(address, Instant::now());
        }
        if room.closing {
            out.end(GOODBYE);
        }
        let landing = room.landing(out.role());
        let waits = landing.is_none();
        let tuner = landing.or_else(|| self.lobby(&room.news)).ok_or(GOODBYE)?;
        room.people.insert(id, Person::new(address, out, session, now_ms(), tuner));
        room.count();
        let mut place = room.place(id).ok_or(GOODBYE)?;
        place.why = waits.then(|| NOTHING_FREE.into());
        Ok((id, place, stay))
    }

    /// Where visitors wait while all radios are on bands of the owner. It has
    /// the form of a radio, and never sends anything.
    pub(super) fn lobby(&self, news: &News) -> Option<Arc<Tuner>> {
        let mut lobby = lock(&self.lobby);
        if lobby.is_none() {
            let number = self.last_radio.fetch_add(1, Relaxed) + 1;
            let radio = Err("nothing is played here".into());
            let started = Tuner::start(&self.workshop, number, Device::waiting(), radio, 0, news);
            *lobby = started.inspect_err(|e| tracing::error!("cannot let anyone wait: {e}")).ok();
        }
        lobby.clone()
    }

    /// Called now and then for each listener. Someone who waits goes to a radio
    /// as soon as there is one for them. If all are on bands of the owner, one
    /// the owner isn't listening to goes to a band for everyone.
    pub fn end_waiting(self: &Arc<Self>, who: ListenerId) {
        let mut room = lock(&self.room);
        if !room.waits(who) || room.let_in(who) {
            return;
        }
        let Some(tuner) = room.can_open() else { return };
        let device = tuner.device();
        let rests_on = device.rests_on(now_ms(), self.workshop.reports.station().place()).map(|b| b.id.clone());
        let mut open: Vec<Band> = tuner.bands.all().into_iter().filter(|b| !b.owner_only).collect();
        open.sort_by_key(|b| Some(&b.id) != rests_on.as_ref());
        if let Some(band) = open.into_iter().next() {
            tracing::info!("someone is waiting, so going to {}", band.id);
            self.move_to(tuner, band, "the station", None);
        }
    }

    pub fn exit(&self, id: ListenerId) {
        self.tuned.gone(id);
        let mut room = lock(&self.room);
        room.people.remove(&id);
        room.count();
    }

    pub fn listeners(&self) -> u32 {
        lock(&self.room).people.len() as u32
    }

    /// Those of them who haven't signed in.
    pub fn visitors(&self) -> usize {
        lock(&self.room).people.values().filter(|p| p.session.is_none()).count()
    }

    /// The home everyone is in who is here, if there is only one.
    pub fn everyone_from(&self) -> Option<IpAddr> {
        let room = lock(&self.room);
        let mut homes = room.people.values().map(|p| home(p.address));
        homes.next().filter(|first| homes.all(|h| h == *first))
    }

    /// Bytes that are left where this station keeps its things.
    pub fn disk_free(&self) -> Option<u64> {
        self.disk().map(|(free, _)| free)
    }

    /// The same, and how many there are in all.
    pub fn disk(&self) -> Option<(u64, u64)> {
        let s = rustix::fs::statvfs(&self.data).ok()?;
        Some((s.f_bavail.saturating_mul(s.f_frsize), s.f_blocks.saturating_mul(s.f_frsize)))
    }

    /// What visitors see this station called: the name and the sentence. Without a
    /// sentence of the owner's the page has its own.
    pub fn called(&self) -> (String, String) {
        let Station { name, about, .. } = self.workshop.reports.station();
        (if name.is_empty() { self.config.station.clone() } else { name }, about)
    }

    /// Wakes up whoever has to look at the radios again.
    pub fn news(&self) -> tokio::sync::watch::Receiver<u64> {
        lock(&self.room).news.watch()
    }

    /// The radio someone listens to now. Only for themselves: the reason is given once.
    pub fn place(&self, who: ListenerId) -> Option<Place> {
        lock(&self.room).place(who)
    }

    /// The bands someone on this radio can choose from, and what they call the one that is on.
    pub fn shown_to(&self, role: Role, tuner: &Arc<Tuner>, now: &Band) -> (Vec<Band>, String) {
        let room = lock(&self.room);
        (room.shown_to(role, tuner, now), room.shown_id(tuner, &now.id))
    }

    /// The radios that whoever signed in with this listens to.
    pub fn heard_by(&self, session: &str) -> Vec<RadioNumber> {
        lock(&self.room).heard_by(session)
    }

    /// All radios that are on, in the order of the settings.
    pub fn tuners(&self) -> Vec<Arc<Tuner>> {
        lock(&self.room).tuners().cloned().collect()
    }

    /// Called now and then: a radio nobody has listened to for a while goes to
    /// the band the owner wants it to rest on at this hour.
    pub fn rest(self: &Arc<Self>) {
        self.rest_at(now_ms(), BEFORE_RESTING);
    }

    /// The same at any time, for tests.
    pub fn rest_at(self: &Arc<Self>, at_ms: u64, empty_for: Duration) {
        let empty = lock(&self.room).empty_for(empty_for);
        let place = self.workshop.reports.station().place();
        for tuner in empty {
            let wanted = tuner.device().rests_on(at_ms, place).map(|b| b.id.clone());
            if let Some(band) = wanted.filter(|id| *id != tuner.bands.heading()).and_then(|id| tuner.bands.find(&id)) {
                tracing::info!("nobody is listening, so going to {}", band.id);
                self.move_to(tuner.clone(), band, "the schedule", None);
                // Someone may have come just now.
                self.leave_to_owner(&mut lock(&self.room), &tuner);
            }
        }
    }

    /// Someone picked another band. The error is shown to them.
    pub fn ask_band(self: &Arc<Self>, who: ListenerId, rank: Rank, band: &str) -> Result<(), String> {
        let mut room = lock(&self.room);
        match room.ask(who, rank.role(), band)? {
            Found::Joined => Ok(()),
            Found::Free(offers) => first_that_can(offers, |(tuner, band)| {
                let votes = &mut room.seat(&tuner).ok_or(TURNED_OFF)?.votes;
                let (settled, by) = if rank.may(Right::ChangeBand) {
                    (votes.overrule(Instant::now()), name_of(rank))
                } else {
                    // Nobody is there, but someone could still keep it moving without end.
                    (votes.change(Instant::now())?, "a visitor")
                };
                if let Some(verdict) = settled {
                    room.announce(&tuner, verdict);
                }
                self.take_to(&mut room, tuner, band, by, who);
                Ok(())
            }),
            Found::InUse(offers) => {
                first_that_can(offers, |(tuner, band)| self.move_others(&mut room, who, rank, tuner, band))
            }
        }
    }

    /// Others may be listening to this radio, so the owner or a helper, the settings
    /// or those others decide. A helper asks like everyone while the radio is on a
    /// band of the owner's own.
    fn move_others(
        self: &Arc<Self>,
        room: &mut Room,
        who: ListenerId,
        rank: Rank,
        tuner: Arc<Tuner>,
        band: Band,
    ) -> Result<(), No> {
        let voters = room.voters(&tuner);
        let me = room.people.get(&who).ok_or_else(|| No::Anywhere("You are not listening.".into()))?;
        let asker = Voter::new(who, me.address);
        // Being refused here must not mean asking everybody else in turn.
        let bars = room.bars(asker);
        let votes = &mut room.seat(&tuner).ok_or(TURNED_OFF)?.votes;
        if rank == Rank::Owner || rank.may(Right::ChangeBand) && !hidden(&tuner) {
            if let Some(verdict) = votes.overrule(Instant::now()) {
                room.announce(&tuner, verdict);
            }
            self.take_to(room, tuner, band, name_of(rank), who);
            return Ok(());
        }
        if self.open_bands() {
            if let Some(verdict) = votes.change(Instant::now())? {
                room.announce(&tuner, verdict);
            }
            self.take_to(room, tuner, band, "a visitor", who);
            return Ok(());
        }
        if let Some(why) = bars.filter(|_| voters.iter().any(|v| *v != asker)) {
            return Err(No::Anywhere(why));
        }
        match votes.ask(Instant::now(), asker, &band.id, &voters)? {
            Asked::MoveNow => self.take_to(room, tuner, band, "a visitor", who),
            Asked::Wait { ask } => {
                room.waits_for(who, ask);
                let seconds = ANSWER_TIME.as_secs() as u8;
                let band = room.shown_id(&tuner, &band.id);
                let question = ServerMsg::BandAsked { ask, band, by: "a visitor".into(), seconds };
                room.tell_those_at(&tuner, Some(who), &question);
                let hub = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(ANSWER_TIME).await;
                    let mut room = lock(&hub.room);
                    let verdict = room.seat(&tuner).and_then(|s| s.votes.time_up(Instant::now(), ask));
                    if let Some(verdict) = verdict {
                        hub.settle(&mut room, tuner, verdict);
                    }
                });
            }
        }
        Ok(())
    }

    pub fn vote(self: &Arc<Self>, who: ListenerId, ask: u32, yes: bool) {
        let mut room = lock(&self.room);
        if let Some((tuner, verdict)) = room.answer(who, ask, yes) {
            self.settle(&mut room, tuner, verdict);
        }
    }

    fn settle(self: &Arc<Self>, room: &mut Room, tuner: Arc<Tuner>, verdict: Verdict) {
        let (ask, asker) = (verdict.ask, verdict.asker);
        let waits = room.no_longer_waits(asker, ask);
        // The band may have come on somewhere else while everyone was voting.
        // Then nobody has to move but the one who asked.
        if let Some((there, band)) = room.on_elsewhere(&tuner, &verdict.band) {
            if verdict.moved
                && let Some(seat) = room.seat(&tuner)
            {
                seat.votes.stayed();
            }
            let (yes, no) = (verdict.yes, verdict.no);
            room.tell_others_at(&tuner, asker, &ServerMsg::BandAnswer { ask, moved: false, yes, no });
            if waits {
                room.tell_one(asker, ServerMsg::BandAnswer { ask, moved: true, yes, no });
                room.join(asker, &there, &band);
            }
            return;
        }
        // The owner may have removed the band meanwhile.
        let band = tuner.bands.find(&verdict.band).filter(|b| verdict.moved && !b.owner_only);
        room.announce(&tuner, Verdict { moved: band.is_some(), ..verdict });
        match band {
            Some(band) if waits => self.take_to(room, tuner, band, "a visitor", asker),
            Some(band) => self.move_to(tuner, band, "a visitor", None),
            None => {}
        }
    }

    /// Move a radio for someone, who goes along if they are not there already.
    fn take_to(self: &Arc<Self>, room: &mut Room, tuner: Arc<Tuner>, band: Band, by: &'static str, who: ListenerId) {
        room.send_to(who, &tuner, &band);
        self.move_to(tuner.clone(), band, by, Some(who));
        self.leave_to_owner(room, &tuner);
    }

    /// With several radios, visitors are never on a band that is only for the owner. Call
    /// this when a radio is about to go to one, or the band it is on becomes one.
    fn leave_to_owner(&self, room: &mut Room, tuner: &Arc<Tuner>) {
        let news = room.news.clone();
        room.leave_to_owner(tuner, || self.lobby(&news));
    }

    /// Tuning may take a moment, so it happens in the background. Listeners
    /// hear about it when the radio has really moved.
    fn move_to(self: &Arc<Self>, tuner: Arc<Tuner>, band: Band, by: &'static str, who: Option<ListenerId>) {
        tuner.bands.expect(&band, by);
        let hub = self.clone();
        tokio::spawn(async move {
            let (radio, there) = (tuner.clone(), band.clone());
            let tuned = tokio::task::spawn_blocking(move || radio.go(&there)).await;
            if !matches!(tuned, Ok(Ok(()))) {
                let mut room = lock(&hub.room);
                if let Some(seat) = room.seat(&tuner) {
                    seat.votes.not_moved();
                }
                return room.stranded(&tuner, &band.id, who, &format!("The radio could not move to {}.", band.name));
            }
            let mut moves = tuner.bands.watch();
            let arrived = tokio::time::timeout(ARRIVAL, moves.wait_for(|now| now.band.id == band.id)).await.is_ok();
            let mut room = lock(&hub.room);
            if arrived {
                room.arrived(&tuner);
            }
            // Someone else may have sent it elsewhere meanwhile.
            room.stranded(&tuner, &band.id, None, &format!("The radio did not get to {}. Try again.", band.name));
        });
    }

    pub fn radios(&self) -> Kept {
        lock(&self.radios).clone()
    }

    pub fn always_decodes(&self) -> bool {
        lock(&self.radios).radios.on().flat_map(|r| &r.bands).any(|b| !b.background.is_empty())
    }

    /// All bands that someone may know of, those of radios that are off included.
    pub fn bands_shown(&self, role: Role) -> Vec<heard::Shown> {
        let mut all: Vec<Band> = lock(&self.radios).radios.radios.iter().flat_map(Device::bands).collect();
        // One that plays a recording may have a band of its own.
        for band in self.tuners().iter().flat_map(|t| t.bands.all()) {
            if !all.iter().any(|b| b.id == band.id) {
                all.push(band);
            }
        }
        let shown = |b: Band| heard::Shown { id: b.id, name: b.name, low_hz: b.low_hz, high_hz: b.high_hz };
        all.into_iter().filter(|b| role == Role::Owner || !b.owner_only).map(shown).collect()
    }

    /// Whether visitors change the band without asking the others.
    pub fn open_bands(&self) -> bool {
        self.workshop.reports.station().open_bands
    }

    /// What is always decoded on this band, with each frequency. Without one,
    /// on the band the first radio is on. A band only for the owner is nobody
    /// else's business, unless it is all there is to hear.
    pub fn always_on(&self, role: Role, band: Option<&str>) -> Vec<(String, f64)> {
        let decoders = &*self.workshop.parts.decoders;
        let (found, only_one) = {
            let room = lock(&self.room);
            let first = || room.tuners().next().map(|t| (t.clone(), t.bands.now().band));
            (band.map_or_else(first, |id| room.radio_on(id)), room.tuners().count() == 1)
        };
        // Nothing is decoded where no radio is.
        let Some((tuner, band)) = found.filter(|(t, b)| t.bands.now().band.id == b.id) else { return Vec::new() };
        if band.owner_only && role != Role::Owner && !only_one {
            return Vec::new();
        }
        let may_read = |id: &str| decoders.info(id).is_some_and(|i| i.topic.default_visibility().allows(role));
        let mut all: Vec<(String, f64)> = Vec::new();
        for one in tuner.device().bands.iter().flat_map(|b| &b.background) {
            if !all.contains(one) {
                all.push(one.clone());
            }
        }
        all.retain(|(id, hz)| {
            (band.low_hz..=band.high_hz).contains(hz) && may_read(id) && decoders.unavailable(id).is_none()
        });
        all
    }

    /// Keep the owner's new radios and bands and use them at once. A radio
    /// only moves if the band it is on has changed place or is gone.
    pub fn change_radios(self: &Arc<Self>, revision: u64, mut radios: Radios) -> Result<Kept, NotSaved> {
        radios.check().map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
        radios.name_parts();
        let mut kept = lock(&self.radios);
        if kept.revision != revision {
            return Err(NotSaved::Outdated);
        }
        radios.save(&self.data).map_err(|e| {
            tracing::error!("cannot keep the radios: {e:#}");
            NotSaved::Failed
        })?;
        *kept = Kept { radios, revision: revision + 1 };
        // Still holding the lock, so that two changes take effect in the order they are kept.
        let wanted = self.workshop.parts.opener.wanted(&kept.radios);
        for (device, _) in &wanted {
            let Some(tuner) = self.tuners().into_iter().find(|t| t.is(&device.id)) else { continue };
            match tuner.change(device.clone()) {
                Follow::Nothing => {}
                Follow::SetUp => {
                    let tuner = tuner.clone();
                    tokio::task::spawn_blocking(move || tuner.set_up(&tuner.bands.now().band.id));
                }
                Follow::Move(band) => self.move_to(tuner.clone(), band, "the owner", None),
            }
            self.leave_to_owner(&mut lock(&self.room), &tuner);
        }
        let result = kept.clone();
        drop(kept);
        let hub = self.clone();
        tokio::task::spawn_blocking(move || hub.arrange());
        Ok(result)
    }

    pub fn bookmarks(&self) -> Vec<Bookmark> {
        lock(&self.bookmarks).clone()
    }

    /// Change the bookmarks everyone sees. Holds everyone else off until they are written.
    pub fn change_bookmarks<T>(
        &self,
        change: impl FnOnce(&mut Vec<Bookmark>) -> Result<T, String>,
    ) -> Result<T, NotSaved> {
        let mut kept = lock(&self.bookmarks);
        let mut new = kept.clone();
        let result = change(&mut new).map_err(NotSaved::Mistake)?;
        bookmarks::check(&new).map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
        bookmarks::save(&self.data, &new).map_err(|e| {
            tracing::error!("cannot keep the bookmarks: {e:#}");
            NotSaved::Failed
        })?;
        self.workshop.names.set_marks(new.clone());
        *kept = new;
        Ok(result)
    }

    pub fn options(&self) -> Arc<Options> {
        lock(&self.options).clone()
    }

    /// Everything that looks at them from now on sees these.
    pub fn set_options(&self, options: Options) {
        self.connections.set_total(options.limits.listeners);
        *lock(&self.options) = Arc::new(options);
    }

    pub fn clear_chat(&self) {
        lock(&self.chat).clear();
    }

    /// Change some fields of the station, if they still are what they `was`.
    pub fn change_part_of_station(
        &self,
        was: &serde_json::Map<String, Value>,
        now: serde_json::Map<String, Value>,
    ) -> Result<(), NotSaved> {
        let _one = lock(&self.changing_station);
        let nonsense = |_| NotSaved::Mistake("Those settings make no sense.".into());
        let station = settings::with(&self.workshop.reports.station(), was, now)?;
        self.keep_station(serde_json::from_value(station).map_err(nonsense)?)
    }

    /// Keep who runs this station and what it reports, and use it at once.
    pub fn change_station(&self, station: Station) -> Result<(), NotSaved> {
        let _one = lock(&self.changing_station);
        self.keep_station(station)
    }

    fn keep_station(&self, station: Station) -> Result<(), NotSaved> {
        let station = station.tidy().map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
        station.save(&self.data).map_err(|e| {
            tracing::error!("cannot keep the station: {e:#}");
            NotSaved::Failed
        })?;
        self.workshop.voices.keep_amateurs(station.keep_captions);
        self.workshop.heard.keep(!station.forget_heard);
        plan::settle_in(station.region());
        self.workshop.reports.change(station);
        Ok(())
    }

    /// Keep who was heard in the last day, or nothing of it.
    pub fn keep_heard(&self, on: bool) -> Result<(), NotSaved> {
        let _one = lock(&self.changing_station);
        self.keep_station(Station { forget_heard: !on, ..self.workshop.reports.station() })
    }

    /// Messages were cleared, so pages that still show them have to load again. Not
    /// those of this session, which asked for it.
    pub fn pages_are_outdated(&self, but: &str) {
        *lock(&self.cleared) = Some((now_ms(), but.into()));
        self.renew_pages(now_ms());
    }

    /// Called now and then, because a page loads itself again only once a minute.
    pub fn renew_pages(&self, now_ms: u64) {
        let mut cleared = lock(&self.cleared);
        let Some((at_ms, by)) = &*cleared else { return };
        let mut left = false;
        for person in lock(&self.room).people.values().filter(|p| p.since_ms <= *at_ms) {
            if person.session.as_ref() == Some(by) || person.out.has_ended() {
                continue;
            }
            if now_ms.saturating_sub(person.since_ms) >= RENEWED_AFTER_MS {
                person.out.end(OUT_OF_DATE);
            } else {
                left = true;
            }
        }
        if !left {
            *cleared = None;
        }
    }

    /// Keep a password or two for the sites it reports to.
    pub fn change_secrets(&self, new: NewSecrets) -> Result<(), NotSaved> {
        let _one = lock(&self.changing_station);
        let mistake = |e| NotSaved::Mistake(format!("{e:#}"));
        let secrets = self.workshop.reports.secrets().with(new).map_err(mistake)?;
        secrets.save(&self.data).map_err(|e| {
            tracing::error!("cannot keep the station's passwords: {e:#}");
            NotSaved::Failed
        })?;
        self.workshop.reports.change_secrets(secrets);
        Ok(())
    }

    pub fn guests(&self) -> Vec<Guest> {
        let room = lock(&self.room);
        let guest = |(id, p): (&ListenerId, &Person)| Guest {
            id: *id,
            ip: p.address,
            address: p.address.to_string(),
            since_ms: p.since_ms,
            owner: p.session.is_some(),
            name: p.session.as_ref().and_then(|s| self.auth.person(s)).map(|p| p.name),
            rank: p.session.as_ref().map_or(Rank::Visitor, |s| self.auth.rank(s)),
        };
        let mut all: Vec<Guest> = room.people.iter().map(guest).collect();
        all.sort_by_key(|g| g.since_ms);
        all
    }

    /// End a visitor's connection, and with a `block` keep everyone from the
    /// same home out. Never someone who signed in. False when nobody like that is here.
    pub fn send_away(&self, id: ListenerId, block: Option<Block>) -> Result<bool, NotSaved> {
        let address = match lock(&self.room).people.get(&id) {
            Some(p) if p.session.is_none() => p.address,
            _ => return Ok(false),
        };
        let all = block.is_some();
        let kept = block.map_or(Ok(()), |b| self.blocked.block(address, b, now_ms()));
        for (other, p) in lock(&self.room).people.iter().filter(|(_, p)| p.session.is_none()) {
            if *other == id || all && home(p.address) == home(address) {
                p.out.end(SENT_AWAY);
            }
        }
        kept.map(|()| true).map_err(|e| {
            tracing::error!("cannot keep who is blocked: {e:#}");
            NotSaved::Failed
        })
    }

    pub fn import_guide(&self, text: &str) -> Result<usize, String> {
        self.workshop.names.import(&self.data, text)
    }

    pub fn chat_lines(&self) -> Vec<ChatLine> {
        lock(&self.chat).lines()
    }

    /// Tell everyone. The error is shown to whoever wrote it.
    pub fn say(&self, from: IpAddr, role: Role, name: &str, text: &str) -> Result<(), &'static str> {
        let at_ms = now_ms();
        let line = lock(&self.chat).say(from, role == Role::Owner, name, text, Instant::now(), at_ms)?;
        lock(&self.room).tell(&ServerMsg::Said { lines: vec![line] });
        Ok(())
    }

    /// Called once a minute: whatever is only kept for a time goes when that is over,
    /// also while nothing new comes that would push it out.
    pub fn tidy(&self) {
        let (now, at_ms) = (Instant::now(), now_ms());
        self.workshop.gallery.tidy(at_ms);
        self.workshop.reports.tidy(now);
        let unsaid = lock(&self.chat).tidy(now, at_ms);
        for line in unsaid {
            // Or an open page would still show what nobody can take away any more.
            lock(&self.room).tell(&ServerMsg::Unsaid { line });
        }
        self.tries.tidy(now);
        self.door.tidy(now);
        self.blocked.tidy(at_ms);
    }

    pub fn unsay(&self, line: u32) {
        if lock(&self.chat).remove(line) {
            lock(&self.room).tell(&ServerMsg::Unsaid { line });
        }
    }

    /// The ids of the added people who are connected now.
    pub fn people_here(&self) -> Vec<u32> {
        let sessions: Vec<String> = lock(&self.room).people.values().filter_map(|p| p.session.clone()).collect();
        sessions.iter().filter_map(|s| self.auth.person(s)).map(|p: Known| p.id).collect()
    }

    /// Change who may sign in. Whoever may not any more is gone when this returns.
    pub fn change_people(&self, by: &str, change: Change) -> Result<Option<(String, String)>, NotSaved> {
        let made = self.auth.change_people(by, change)?;
        self.end_signed_out();
        Ok(made)
    }

    fn end_signed_out(&self) {
        let ended = |p: &&Person| p.session.as_ref().is_some_and(|s| self.auth.rank(s) == Rank::Visitor);
        for person in lock(&self.room).people.values().filter(ended) {
            person.out.end(SIGNED_OUT);
        }
    }

    /// Called now and then: the command line may have changed who may sign in.
    pub fn look_for_new_keys(&self) {
        self.auth.refresh();
        self.end_signed_out();
    }

    /// The owner's rules have changed, so end the visits they don't allow.
    pub fn close_door(&self) {
        let out = |p: &&Person| p.session.is_none() && self.door.shuts_out(p.address);
        for person in lock(&self.room).people.values().filter(out) {
            person.out.end(&crate::door::No::Country.words());
        }
    }

    /// End the connections that belong to this session.
    /// False if a restart could bring the session back.
    pub fn sign_out(&self, session: &str) -> bool {
        let gone = self.auth.sign_out(session);
        for person in lock(&self.room).people.values().filter(|p| p.session.as_deref() == Some(session)) {
            person.out.end(SIGNED_OUT);
        }
        gone
    }

    pub fn say_goodbye(&self) {
        let mut room = lock(&self.room);
        room.closing = true;
        for person in room.people.values() {
            person.out.end(GOODBYE);
        }
    }

    /// Stop working on what the radios send.
    pub fn stop_engine(&self) {
        self.stopping.store(true, Relaxed);
        let _one = lock(&self.arranging);
        for tuner in self.tuners() {
            tuner.stop_engine();
        }
        if let Some(lobby) = lock(&self.lobby).take() {
            lobby.stop_engine();
        }
        self.workshop.heard.close();
    }

    /// End the programs this server started for its radios. Returns when they
    /// have let go of them.
    pub fn stop_programs(&self) {
        let tuners = self.tuners();
        thread::scope(|all| {
            for program in tuners.iter().filter_map(|t| t.bench.radio.program()) {
                all.spawn(|| program.stop());
            }
        });
    }

    /// Called now and then: a program that runs but sends nothing is started again.
    pub fn mind_programs(&self) {
        for tuner in self.tuners() {
            if let Some(program) = tuner.bench.radio.program() {
                program.hears(tuner.bench.radio.trouble().is_none());
            }
        }
    }

    /// After the engines have stopped, let the decoders put away the picture or
    /// recording they were in the middle of. Each holds the gallery until then.
    pub fn close_gallery(&self) {
        let until = Instant::now() + PUT_AWAY;
        while Arc::strong_count(&self.workshop.gallery) > 1 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn engine_is_running(&self) -> bool {
        self.tuners().iter().any(|t| t.engine_is_running())
    }
}

/// How those a band change is told to hear who did it.
fn name_of(rank: Rank) -> &'static str {
    match rank {
        Rank::Owner => "the owner",
        Rank::Helper => "a helper",
        Rank::Visitor => "a visitor",
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Why a wish for a band can't be fulfilled, in words for whoever has it.
enum No {
    /// This radio can't move now. Another might.
    Here(String),
    /// It is about them, so other radios are not tried.
    Anywhere(String),
}

impl From<String> for No {
    fn from(why: String) -> Self {
        Self::Here(why)
    }
}

impl From<&str> for No {
    fn from(why: &str) -> Self {
        Self::Here(why.into())
    }
}

/// Try these one after the other. The error is that of the first.
fn first_that_can<T>(all: Vec<T>, mut can: impl FnMut(T) -> Result<(), No>) -> Result<(), String> {
    let mut first = None;
    for one in all {
        match can(one) {
            Ok(()) => return Ok(()),
            Err(No::Anywhere(why)) => return Err(why),
            Err(No::Here(why)) => first = first.or(Some(why)),
        }
    }
    Err(first.unwrap_or_else(|| "There is no such band.".into()))
}
