//! What visitors may do with it, in `DIR/elsewhere-visitors.toml`: nothing, until the owner opens
//! it to them. Then they may pick receivers on the map, and use those places on the owner's list
//! that the owner shares. Of the others they learn nothing, not even on the map.
//!
//! The owner's page has it at `/api/elsewhere/visitors`: `GET` and `PUT` both give
//! `{"revision", "open", "shared"}` and `PUT` takes the same. `shared` has the ids of places on
//! the list. The file has their [`Place::site_id`], so that another receiver that gets the same id
//! later, or the same one at a new address, isn't shared unasked.
//!
//! How much visitors may use is here as well. [`super::registry`] sees to it.

use super::list::{List, Place};
use crate::{
    files,
    hub::{Hub, NotSaved, now_ms},
    limits::{Full, Slot, Slots, Tries, Who},
    lock, settings,
};
use anyhow::Context;
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    net::IpAddr,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const FILE: &str = "elsewhere-visitors.toml";
const NOTE: &str = "# Written by the settings page. Stop the server before changing it by hand.\n\n";
const LARGEST: usize = 16 * 1024;

/// Connections of all visitors together. The rest of [`super::MOST_CONNECTIONS`] is the owner's.
pub const MOST_CONNECTIONS: usize = super::MOST_CONNECTIONS - 1;
/// Other places for one receiver of a visitor, and receivers of one visitor that have any.
pub const MOST_AT_ONCE: usize = 1;
/// It ends after this long unless they say that they are still there, and after this long anyway.
pub const LONGEST: Duration = Duration::from_secs(15 * 60);
pub const LONGEST_IN_ALL: Duration = Duration::from_secs(60 * 60);
/// New connections in an hour, of one visitor and of all together: nobody walks through all
/// receivers of the world at this station's address.
pub const TRIES: u32 = 20;
pub const ALL_TRIES: u32 = 60;
pub const HOUR: Duration = Duration::from_secs(3600);
/// Questions for the map in ten minutes. The answer is large.
const MAPS: u32 = 30;

pub const CLOSED: &str = "The owner closed listening from elsewhere to visitors. Other places disconnected.";

pub struct Guests {
    kept: Mutex<Kept>,
    /// Held while a change is written to the disk, and `kept` never is.
    changing: Mutex<()>,
    uses: Arc<Slots>,
    maps: Tries,
}

#[derive(Clone)]
struct Kept {
    revision: u64,
    written: Written,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Written {
    open: bool,
    /// By [`Place::site_id`].
    shared: BTreeSet<String>,
}

/// As the page has it.
#[derive(Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ElsewhereGuests"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Page {
    revision: u64,
    open: bool,
    shared: Vec<String>,
}

impl Guests {
    /// Closed without a file. Fails if there is a mistake in it, since that may hide what is not
    /// to be shared.
    pub fn open(data: &Path) -> anyhow::Result<Self> {
        let path = data.join(FILE);
        let written = match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).with_context(|| format!("mistake in {}", path.display()))?,
            Err(e) if e.kind() == ErrorKind::NotFound => Written::default(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        Ok(Self {
            kept: Mutex::new(Kept { revision: now_ms(), written }),
            changing: Mutex::default(),
            uses: Slots::new(MOST_CONNECTIONS, MOST_AT_ONCE),
            maps: Tries::new(MAPS, Duration::from_secs(600)),
        })
    }

    pub fn is_open(&self) -> bool {
        lock(&self.kept).written.open
    }

    /// Goes up with every change.
    pub fn revision(&self) -> u64 {
        lock(&self.kept).revision
    }

    /// What of the owner's list a visitor may know of.
    pub fn list(&self, all: &List) -> List {
        let kept = lock(&self.kept);
        List { places: all.places.iter().filter(|p| kept.written.shares(p)).cloned().collect() }
    }

    /// Whether this is a place that the owner keeps to themselves, whatever it is called or
    /// listed as: all at one host are the same there.
    pub fn hides(&self, all: &List, place: &Place) -> bool {
        let kept = lock(&self.kept);
        !kept.written.shares(place) && all.places.iter().any(|p| p.host == place.host && !kept.written.shares(p))
    }

    /// One receiver of this visitor that is heard from elsewhere. The error is for them.
    pub fn take(&self, who: Who) -> Result<Slot, String> {
        self.uses.take(who).map_err(|full| match full {
            Full::Address => "One receiver from elsewhere for each visitor. Turn the other one off first.".into(),
            Full::Everyone => all_in_use(),
        })
    }

    /// Whether this visitor may ask for the map once more now.
    pub fn may_have_map(&self, ip: IpAddr) -> bool {
        self.maps.allow(ip, Instant::now())
    }

    /// Called now and then: forget who asked for the map longer ago than it matters.
    pub fn tidy(&self, now: Instant) {
        self.maps.tidy(now);
    }

    /// How many networks are remembered for the map.
    #[cfg(test)]
    pub fn networks(&self) -> usize {
        self.maps.networks()
    }

    fn page(&self, all: &List) -> Page {
        let Kept { revision, written } = lock(&self.kept).clone();
        let shared = all.places.iter().filter(|p| written.shares(p)).map(|p| p.id.clone()).collect();
        Page { revision, open: written.open, shared }
    }

    fn change(&self, data: &Path, all: &List, new: &Page) -> Result<(), NotSaved> {
        let mut shared = BTreeSet::new();
        for id in &new.shared {
            // One that somebody took off the list meanwhile is nothing to share.
            shared.extend(all.by_id(id).map(Place::site_id));
        }
        let _changing = lock(&self.changing);
        if self.revision() != new.revision {
            return Err(NotSaved::Outdated);
        }
        let written = Written { open: new.open, shared };
        let text = toml::to_string(&written).map_err(anyhow::Error::from);
        text.and_then(|text| files::replace(data, FILE, format!("{NOTE}{text}").as_bytes())).map_err(|e| {
            tracing::error!("cannot keep what visitors may hear from elsewhere: {e:#}");
            NotSaved::Failed
        })?;
        *lock(&self.kept) = Kept { revision: new.revision + 1, written };
        Ok(())
    }

    /// As if the owner had just chosen this.
    #[cfg(test)]
    pub fn set(&self, data: &Path, all: &List, open: bool, shared: &[&str]) {
        let shared = shared.iter().map(|id| id.to_string()).collect();
        self.change(data, all, &Page { revision: self.revision(), open, shared }).map_err(drop).expect("kept");
    }
}

impl Written {
    fn shares(&self, place: &Place) -> bool {
        self.shared.contains(&place.site_id())
    }
}

pub fn all_in_use() -> String {
    format!("All {MOST_CONNECTIONS} connections for visitors of this station are in use. Try again later.")
}

/// New connections that visitors made lately.
pub struct Paces {
    each: Tries,
    all: Mutex<Vec<Instant>>,
}

impl Default for Paces {
    fn default() -> Self {
        Self { each: Tries::new(TRIES, HOUR), all: Mutex::default() }
    }
}

impl Paces {
    /// Count one more, or say in words for the visitor why not.
    pub fn allow(&self, ip: IpAddr, now: Instant) -> Result<(), String> {
        let mut all = lock(&self.all);
        all.retain(|at| now.saturating_duration_since(*at) < HOUR);
        if all.len() >= ALL_TRIES as usize {
            return Err(format!("Limit reached: {ALL_TRIES} new connections an hour for all visitors together."));
        }
        if !self.each.allow(ip, now) {
            return Err(format!("Limit reached: {TRIES} new connections an hour for each visitor."));
        }
        all.push(now);
        Ok(())
    }

    /// Called now and then: forget who connected longer ago than it matters.
    pub fn tidy(&self, now: Instant) {
        self.each.tidy(now);
    }

    /// How many networks are remembered.
    #[cfg(test)]
    pub fn networks(&self) -> usize {
        self.each.networks()
    }
}

pub async fn show(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match settings::owner(&hub, &headers) {
        Ok(()) => Json(hub.elsewhere.guests.page(&hub.elsewhere.kept().list)).into_response(),
        Err(no) => no.into_response(),
    }
}

pub async fn change(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body(&hub, request, LARGEST).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(new) = serde_json::from_slice::<Page>(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    let done = settings::aside(&hub, move |hub| {
        let all = hub.elsewhere.kept().list;
        hub.elsewhere.guests.change(&hub.data, &all, &new)?;
        Ok(hub.elsewhere.guests.page(&all))
    });
    let done = done.await;
    settings::answer(done).unwrap_or_else(|page| Json(page).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elsewhere::list::Kind;

    fn place(id: &str, host: &str, port: u16) -> Place {
        Place { id: id.into(), name: id.into(), kind: Kind::OpenWebRx, host: host.into(), port, secure: false }
    }

    #[test]
    fn nothing_is_shared_unless_the_owner_says_so() {
        let dir = tempfile::tempdir().expect("a folder");
        let (hill, pond) = (place("hill", "hill.receiver.example", 8073), place("pond", "pond.receiver.example", 8073));
        let all = List { places: vec![hill.clone(), pond.clone()] };
        let guests = Guests::open(dir.path()).expect("no file");
        assert!(!guests.is_open() && guests.list(&all).places.is_empty() && guests.hides(&all, &hill));
        guests.set(dir.path(), &all, true, &["hill", "nobody"]);

        let guests = Guests::open(dir.path()).expect("reads");
        assert!(guests.is_open());
        assert_eq!(guests.list(&all).places, std::slice::from_ref(&hill));
        assert!(!guests.hides(&all, &hill) && guests.hides(&all, &pond));
        // The same computer by another door, as a list for the map may have it.
        let kiwi = Place { kind: Kind::KiwiSdr, ..place("at:1", "pond.receiver.example", 8074) };
        assert!(guests.hides(&all, &kiwi) && !guests.hides(&all, &place("at:2", "lake.receiver.example", 8073)));
        // Its id now stands for somebody else.
        let moved = List { places: vec![place("hill", "home.receiver.example", 8073)] };
        assert!(guests.list(&moved).places.is_empty() && guests.page(&moved).shared.is_empty());
        let old = Page { revision: guests.revision() - 1, open: false, shared: vec![] };
        assert!(matches!(guests.change(dir.path(), &all, &old), Err(NotSaved::Outdated)));

        fs::write(dir.path().join(FILE), "open = 5").expect("written");
        assert!(Guests::open(dir.path()).is_err());
    }

    #[test]
    fn nobody_walks_through_all_receivers_of_the_world() {
        let (paces, now) = (Paces::default(), Instant::now());
        let visitor = |n: u8| IpAddr::from([10, 0, 0, n]);
        for _ in 0..TRIES {
            paces.allow(visitor(1), now).expect("one more");
        }
        assert!(paces.allow(visitor(1), now).expect_err("enough").contains("20 new connections an hour for each"));
        for n in 0..ALL_TRIES - TRIES {
            paces.allow(visitor(2 + n as u8), now).expect("another one");
        }
        assert!(paces.allow(visitor(200), now).expect_err("enough").contains("60 new connections an hour for all"));
        assert!(paces.allow(visitor(1), now + HOUR).is_ok());
    }

    #[test]
    fn who_connected_is_forgotten_after_an_hour_and_not_before() {
        let (paces, now, visitor) = (Paces::default(), Instant::now(), IpAddr::from([10, 0, 0, 1]));
        for _ in 0..TRIES {
            paces.allow(visitor, now).expect("one more");
        }
        let just_before = now + HOUR - Duration::from_secs(1);
        paces.tidy(just_before);
        assert_eq!(paces.networks(), 1);
        assert!(paces.allow(visitor, just_before).is_err(), "the limit still holds");
        paces.tidy(now + HOUR);
        assert_eq!(paces.networks(), 0);
    }

    #[test]
    fn who_asked_for_the_map_is_forgotten_after_ten_minutes_and_not_before() {
        let dir = tempfile::tempdir().expect("a folder");
        let guests = Guests::open(dir.path()).expect("no file");
        let (now, visitor) = (Instant::now(), IpAddr::from([10, 0, 0, 1]));
        for _ in 0..MAPS {
            assert!(guests.maps.allow(visitor, now));
        }
        let just_before = now + Duration::from_secs(599);
        guests.tidy(just_before);
        assert_eq!(guests.networks(), 1);
        assert!(!guests.maps.allow(visitor, just_before), "the limit still holds");
        guests.tidy(now + Duration::from_secs(600));
        assert_eq!(guests.networks(), 0);
    }
}
