//! What all listeners share: the radios, the limits, the room and its votes.

mod arrange;
mod moving;
mod saved;

pub use saved::{Kept, NotSaved};

use crate::{
    address::{home, shortened},
    auth::Auth,
    blocked::{Block, Blocked},
    bookmarks::{self, Bookmark},
    budget::Budget,
    chat::Chat,
    check::Desk,
    config::Config,
    deeds::{Deeds, Kind},
    door::Door,
    elsewhere::Elsewhere,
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
    people::{Change, Person as Known, Rank},
    plan,
    radios::{Device, Radios},
    reports::{
        Reports,
        station::{Secrets, Station},
    },
    room::{NOTHING_FREE, Person, Place, Room},
    themes::Themes,
    tuned::Tuned,
    tuner::Tuner,
    voices::Voices,
    votes::ListenerId,
};
use cq_proto::{Band, Role, ServerMsg, message::ChatLine};
use std::{
    collections::HashSet,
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

/// Whoever takes several of the locks in here takes them in this order, or the whole
/// station stands still one day:
///
/// 1. `arranging`, `radios`, `cleared`, `changing_station`, and `changing` in [`Auth`], [`Door`] and [`Blocked`].
///    Some of these are held while something is written to the disk.
/// 2. `room`, which every session needs each second. Never wait for the disk or a radio with it.
/// 3. `lobby`, and what [`Hub::enter`] asks: who is known, who is blocked, the rules of
///    the door and then its list of countries and the networks near the owner.
/// 4. A tuner's own, and those of its [`Outbox`]es.
///
/// The others come last: nothing in here is locked while one of them is held.
pub struct Hub {
    pub config: Config,
    pub workshop: Arc<Workshop>,
    pub map: Map,
    pub auth: Arc<Auth>,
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
    /// What helpers did, for the owner.
    pub deeds: Arc<Deeds>,
    /// The rules for visitors.
    pub door: Door,
    pub tuned: Tuned,
    pub themes: Themes,
    pub finder: Finder,
    /// Other programs on the owner's network.
    pub links: Links,
    /// Receivers of other people, for listening from there as well.
    pub elsewhere: Elsewhere,
    /// One list of repeaters or markers is read at a time.
    pub reading_repeaters: Arc<Semaphore>,
    /// One copy of the settings is made at a time, until it has been sent.
    pub saving_copy: Arc<Semaphore>,
    chat: Mutex<Chat>,
    pub overview: Overview,
    pub check: Desk,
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

/// What the owner sees of someone who is here, and with a shorter address a helper.
#[derive(Debug, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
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
    /// Only for the owner, and only if the list of countries knows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub country: Option<String>,
}

/// People who are told why they can't come in, all together and from one address.
/// Beyond that they get a plain answer, which costs nothing.
const REFUSED: usize = 60;
const REFUSED_PER_ADDRESS: usize = 4;
/// They only have to write a file.
const PUT_AWAY: Duration = Duration::from_secs(3);
/// Each uses a processor core for a fraction of a second.
const BACKFILLS: usize = 3;
pub const SIGNED_OUT: &str = "You signed out.";
/// The page doesn't come back by itself after one of these.
pub fn sent_away(by_helper: bool) -> &'static str {
    if by_helper {
        "A helper of this station ended your connection."
    } else {
        "The owner of this station ended your connection."
    }
}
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
        let elsewhere = Elsewhere::open(data, workshop.parts.elsewhere.clone(), workshop.parts.directory.clone())?;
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
            deeds: Arc::new(Deeds::open(data)?),
            door: Door::open(data)?,
            tuned: Tuned::default(),
            themes: Themes::open(data),
            finder: Finder::default(),
            links,
            elsewhere,
            reading_repeaters: Arc::new(Semaphore::new(1)),
            saving_copy: Arc::new(Semaphore::new(1)),
            chat: Mutex::default(),
            overview: Overview::default(),
            check: Desk::default(),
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
            if let Some(by_helper) = self.blocked.by_helper(address, now_ms()) {
                return Err(sent_away(by_helper).into());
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

    pub fn clear_chat(&self) {
        lock(&self.chat).clear();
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
            country: None,
        };
        let mut all: Vec<Guest> = room.people.iter().map(guest).collect();
        all.sort_by_key(|g| g.since_ms);
        all
    }

    /// End a visitor's connection, and with a `block` keep everyone from the
    /// same home out. Never someone who signed in. False when nobody like that is here.
    /// `helper` is who does it, if it isn't an owner.
    pub fn send_away(&self, id: ListenerId, block: Option<Block>, helper: Option<&str>) -> Result<bool, NotSaved> {
        let address = match lock(&self.room).people.get(&id) {
            Some(p) if p.session.is_none() => p.address,
            _ => return Ok(false),
        };
        let all = block.is_some();
        let until = block.as_ref().map(|b| b.until_ms);
        let kept = block.map_or(Ok(()), |b| self.blocked.block(address, b, now_ms()));
        if let Some(name) = helper {
            let (from, now) = (shortened(address), now_ms());
            // Where there is no room for another block, only the connection ends.
            let (kind, deed) = match until.filter(|_| self.blocked.has(address, now)) {
                None => (Kind::Ended, format!("Ended the connection of {from}")),
                Some(None) => (Kind::Blocked, format!("Blocked {from} for good")),
                Some(Some(until)) => {
                    let hours = until.saturating_sub(now).div_ceil(3_600_000);
                    let hours = format!("{hours} {}", if hours == 1 { "hour" } else { "hours" });
                    (Kind::Blocked, format!("Blocked {from} for {hours}"))
                }
            };
            self.did(name, kind, deed);
        }
        for (other, p) in lock(&self.room).people.iter().filter(|(_, p)| p.session.is_none()) {
            if *other == id || all && home(p.address) == home(address) {
                p.out.end(sent_away(helper.is_some()));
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
        self.tidy_at(Instant::now(), now_ms());
    }

    fn tidy_at(&self, now: Instant, at_ms: u64) {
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
        self.deeds.tidy(at_ms);
        self.elsewhere.tidy(now);
        let here: HashSet<IpAddr> = lock(&self.room).people.values().map(|p| p.address).collect();
        self.overview.tidy(now, &here);
        lock(&self.room).tidy(now);
    }

    /// `helper` is who does it, if it isn't an owner.
    pub fn unsay(&self, line: u32, helper: Option<&str>) {
        if lock(&self.chat).remove(line) {
            lock(&self.room).tell(&ServerMsg::Unsaid { line });
            if let Some(name) = helper {
                self.did(name, Kind::Unsaid, "Removed a chat message".into());
            }
        }
    }

    /// Note what a helper did, for the owner. Never waits for the disk, as some who call it hold
    /// the room.
    pub fn did(&self, name: &str, kind: Kind, what: String) {
        if self.deeds.note(name, kind, &what, now_ms()) {
            let deeds = self.deeds.clone();
            tokio::task::spawn_blocking(move || deeds.write());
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
        self.deeds.write();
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

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        elsewhere::stand_in::Places,
        parts::stand_in::{self, SimRadio},
        votes::{ANSWER_TIME, Asked, Voter},
    };

    #[test]
    fn addresses_go_by_themselves_when_they_no_longer_matter() {
        let data = tempfile::tempdir().expect("a folder");
        let radio = SimRadio::tones(1e6, 96_000, &[1000.0], Duration::from_secs(1));
        let hub = Hub::start(
            Config::parse(include_str!("default-config.toml")).expect("settings"),
            Parts { elsewhere: Some(Arc::new(Places::default())), ..stand_in::parts(radio) },
            data.path(),
        )
        .expect("starts");
        let (now, visitor) = (Instant::now(), IpAddr::from([10, 0, 0, 1]));
        let tuner = hub.tuners().remove(0);
        let paces = &hub.elsewhere.registry().expect("there").paces;

        paces.allow(visitor, now).expect("the first");
        assert!(hub.elsewhere.guests.may_have_map(visitor));
        hub.overview.came_directly(visitor, now);
        {
            let mut room = lock(&hub.room);
            let votes = &mut room.seat(&tuner).expect("a radio").votes;
            let both = [1, 2].map(|n| Voter::new(n.into(), [10, 0, 0, n].into()));
            let Ok(Asked::Wait { ask }) = votes.ask(now, both[0], "40m", &both) else { panic!("should ask") };
            assert!(!votes.time_up(now + ANSWER_TIME, ask).expect("decided").moved);
        }
        let remembered = || {
            let refused = lock(&hub.room).seat(&tuner).expect("a radio").votes.refused();
            let direct = usize::from(hub.overview.remembers_direct());
            [paces.networks(), hub.elsewhere.guests.networks(), refused, direct]
        };
        hub.tidy_at(now, now_ms());
        assert_eq!(remembered(), [1; 4], "they matter now");
        hub.tidy_at(now + Duration::from_secs(24 * 3600), now_ms());
        assert_eq!(remembered(), [0; 4], "elsewhere, map, vote, directly");
        hub.stop_engine();
    }

    #[test]
    fn a_proxy_is_remembered_while_somebody_from_there_is_here() {
        let data = tempfile::tempdir().expect("a folder");
        let radio = SimRadio::tones(1e6, 96_000, &[1000.0], Duration::from_secs(1));
        let config = Config::parse(include_str!("default-config.toml")).expect("settings");
        let hub = Hub::start(config, stand_in::parts(radio), data.path()).expect("starts");
        let (now, proxy) = (Instant::now(), IpAddr::from([172, 18, 0, 1]));
        hub.overview.came_by_proxy(proxy, now);
        let out = Arc::new(Outbox::new(Role::Visitor));
        let (who, ..) = hub.enter(proxy, out, None, true).expect("comes in");
        let later = |hours: u32| now + Duration::from_secs(3600) * hours;
        hub.tidy_at(later(5), now_ms());
        assert_eq!(hub.overview.unlisted_proxy(&hub), Some(proxy), "they are still here");
        hub.exit(who);
        hub.tidy_at(later(6), now_ms());
        assert!(!hub.overview.remembers_proxy(), "nobody is");
        hub.stop_engine();
    }
}
