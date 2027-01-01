//! The lists of receivers for the map, which two sites publish. They are asked only when somebody
//! opens that layer, the owner or, if the owner lets them, a visitor, and the receivers on
//! them not at all.
//!
//! [`net`] asks the sites, [`receiverbook`] and [`linkfanel`] read what they say, and [`store`]
//! keeps it and knows when a site may be asked again. [`web`] is what the page gets.

mod linkfanel;
pub mod net;
pub(crate) mod reading;
mod receiverbook;
mod store;
pub mod web;

use super::{Claim, bands::Span, list::Place, never::Never};
use crate::hub::now_ms;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use store::{Copy, Store};
use tokio::{sync::Mutex, task::spawn_blocking};

/// What the lists said last, and when each was asked. In no backup.
pub const FILE: &str = "elsewhere-map.json";
/// Above this there are no KiwiSDRs.
const KIWIS_END_HZ: f64 = 30e6;

/// Who publishes a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MapSource"))]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// OpenWebRX, a list for each band.
    Receiverbook,
    /// KiwiSDRs, all in one.
    Linkfanel,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::Receiverbook => "Receiverbook",
            Self::Linkfanel => "linkfanel.net",
        }
    }

    /// Whom to ask, and nobody else.
    fn host(self) -> &'static str {
        match self {
            Self::Receiverbook => "www.receiverbook.de",
            Self::Linkfanel => "rx.linkfanel.net",
        }
    }

    /// Its own page, for people.
    pub fn link(self) -> &'static str {
        match self {
            Self::Receiverbook => "https://www.receiverbook.de/map",
            Self::Linkfanel => "http://rx.linkfanel.net/",
        }
    }
}

/// One thing to ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sheet {
    pub source: Source,
    /// As [`Source::Receiverbook`] calls it, from a table of ours. None for the other.
    pub band: Option<&'static str>,
}

/// Why no list came.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// Nothing that is a list, and why, in words for the owner and without a full stop.
    NoAnswer(String),
    /// HTTP 403 or 429, and for how long it says.
    NotNow(u16, Option<Duration>),
    Unreadable,
    /// The claim says that it is on the list of [`Never`]. Nothing was sent.
    Never,
}

impl Trouble {
    fn why(&self) -> String {
        match self {
            Self::NoAnswer(why) => why.clone(),
            Self::NotNow(status, _) => format!("HTTP {status}"),
            Self::Unreadable => "The answer is no list that can be read".into(),
            Self::Never => "Its address was on this station's list “Never use”".into(),
        }
    }
}

/// One request for a list. [`net::Net`] is the real one, and tests make them up. `claim` is asked
/// with the addresses found, before anything is sent there.
pub trait Fetch: Send + Sync {
    fn fetch(&self, sheet: Sheet, claim: Claim) -> BoxFuture<'static, Result<Vec<u8>, Trouble>>;
}

/// One receiver on a list, checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Its id is [`Place::site_id`].
    pub place: Place,
    pub lat: f64,
    pub lon: f64,
    /// About its antenna. May be empty.
    pub note: String,
    /// Places for listeners, if the list says.
    pub free: Option<u16>,
    pub most: Option<u16>,
    /// What it can hear, if the list says.
    pub hears: Option<Span>,
}

/// How it is with one list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MapListState"))]
#[cfg_attr(test, derive(Deserialize))]
#[serde(rename_all = "lowercase")]
pub enum State {
    Good,
    /// A copy past its time: the last request failed, or it is too soon for another.
    Old,
    /// No copy, and the request failed.
    Missing,
    /// No copy, and too soon to ask.
    Later,
    /// Not asked, since the owner has it on the list of [`Never`]. There may be a copy past its
    /// time from before.
    Never,
}

/// What there is to show for a band.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// Those that matter for this band.
    pub lists: Vec<Told>,
    /// From all of them, each site once.
    pub entries: Vec<Entry>,
}

/// How it stands with one of the lists. Times are in milliseconds since 1970.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    pub source: Source,
    pub state: State,
    /// When the copy was fetched, if there is one.
    pub at_ms: Option<u64>,
    /// What came of the last request, if that failed since the server started.
    pub why: Option<String>,
    /// When the site may be asked again, if that is why it isn't now.
    pub again_ms: Option<u64>,
}

/// By both clocks.
#[derive(Debug, Clone, Copy)]
struct Now {
    /// In milliseconds since 1970, if the clock of the computer is right.
    ms: u64,
    /// Goes on evenly, whatever happens to that one.
    at: Instant,
}

type Clock = Box<dyn Fn() -> Now + Send + Sync>;

/// None without a real antenna.
pub struct Directory(Option<Arc<Desk>>);

/// Where the lists are asked for, one at a time from each site.
struct Desk {
    fetch: Arc<dyn Fetch>,
    never: Arc<Never>,
    store: Store,
    clock: Clock,
    receiverbook: Turn,
    linkfanel: Turn,
}

#[derive(Default)]
struct Turn {
    /// Requests that have ended.
    ended: AtomicU64,
    /// Held while the site is asked: the last request, if it failed.
    failed: Mutex<Option<Failed>>,
}

#[derive(Clone)]
struct Failed {
    /// Which it was, counted from 1.
    number: u64,
    sheet: Sheet,
    state: State,
    why: String,
}

/// What a page gets of one list.
struct Answer {
    state: State,
    copy: Option<Copy>,
    why: Option<String>,
}

impl Directory {
    /// Never fails: a damaged file is an empty one that was just asked for.
    pub fn open(data: &Path, fetch: Option<Arc<dyn Fetch>>, never: Arc<Never>) -> Self {
        Self::open_with(data, fetch, never, Box::new(|| Now { ms: now_ms(), at: Instant::now() }))
    }

    fn open_with(data: &Path, fetch: Option<Arc<dyn Fetch>>, never: Arc<Never>, clock: Clock) -> Self {
        Self(fetch.map(|fetch| {
            let store = Store::open(data, clock());
            Arc::new(Desk { fetch, never, store, clock, receiverbook: Turn::default(), linkfanel: Turn::default() })
        }))
    }

    /// Whether this station may ask at all.
    pub fn is_there(&self) -> bool {
        self.0.is_some()
    }

    /// May ask for the lists, and then takes a while.
    pub async fn lists(&self, low_hz: f64, high_hz: f64) -> Shown {
        let middle = (low_hz + high_hz) / 2.0;
        let book = Sheet { source: Source::Receiverbook, band: receiverbook::band(middle) };
        let kiwis = (low_hz < KIWIS_END_HZ).then_some(Sheet { source: Source::Linkfanel, band: None });
        // Both at once, and to the end even if the page has gone: each may be asked only so often.
        let ask = |sheet: Sheet| (sheet.source, self.0.clone().map(|desk| tokio::spawn(desk.get(sheet))));
        let asked: Vec<_> = [book].into_iter().chain(kiwis).map(ask).collect();
        let (mut lists, mut entries) = (Vec::new(), Vec::new());
        for (source, answer) in asked {
            let answer = match answer {
                Some(answer) => answer.await.ok(),
                None => None,
            };
            let Answer { state, copy, why } = answer.unwrap_or(Answer { state: State::Missing, copy: None, why: None });
            let is_late = matches!(state, State::Old | State::Missing | State::Later);
            let again_ms = self.0.as_ref().filter(|_| is_late).and_then(|desk| {
                let now = (desk.clock)();
                let left = desk.store.left(source, now);
                (!left.is_zero()).then(|| now.ms + left.as_millis() as u64)
            });
            lists.push(Told { source, state, at_ms: copy.as_ref().map(|copy| copy.at_ms), why, again_ms });
            let hears = |entry: &&Entry| entry.hears.is_none_or(|(low, high)| low <= middle && middle <= high);
            entries.extend(copy.iter().flat_map(|copy| copy.entries.iter()).filter(hears).cloned());
        }
        Shown { lists, entries }
    }

    /// The place with this [`Place::site_id`], from the copies. Asks nobody.
    pub fn place(&self, id: &str) -> Option<Place> {
        let desk = self.0.as_ref()?;
        desk.store.find(id, (desk.clock)()).map(|entry| entry.place)
    }
}

impl Desk {
    async fn get(self: Arc<Self>, sheet: Sheet) -> Answer {
        let copy = || self.store.copy(sheet, (self.clock)());
        let good = || copy().filter(|copy| copy.is_good((self.clock)().ms));
        let is_good = |copy| Answer { state: State::Good, copy: Some(copy), why: None };
        let or_old = |state, why| match copy() {
            Some(copy) => Answer { state: State::Old, copy: Some(copy), why },
            None => Answer { state, copy: None, why },
        };
        let left_alone = || Answer { state: State::Never, copy: copy(), why: None };
        if let Some(copy) = good() {
            return is_good(copy);
        }
        if self.never.has(sheet.source.host()) {
            return left_alone();
        }
        let turn = match sheet.source {
            Source::Receiverbook => &self.receiverbook,
            Source::Linkfanel => &self.linkfanel,
        };
        let ended = turn.ended.load(Ordering::Relaxed);
        let mut failed = turn.failed.lock().await;
        if let Some(copy) = good() {
            return is_good(copy);
        }
        if let Some(Failed { state, why, .. }) = failed.clone().filter(|f| f.number > ended && f.sheet == sheet) {
            // That was while we waited, so it is our answer, too.
            return if state == State::Never { left_alone() } else { or_old(state, Some(why)) };
        }
        if !self.store.left(sheet.source, (self.clock)()).is_zero() {
            return or_old(State::Later, failed.as_ref().map(|failed| failed.why.clone()));
        }
        let asked = self.clone().ask(sheet).await;
        let number = turn.ended.fetch_add(1, Ordering::Relaxed) + 1;
        let Err((state, why)) = asked else {
            *failed = None;
            return copy().map_or_else(|| or_old(State::Missing, None), is_good);
        };
        *failed = Some(Failed { number, sheet, state, why: why.clone() });
        if state == State::Never { left_alone() } else { or_old(state, Some(why)) }
    }

    /// Whether there is a new copy now. If not, Missing or Never, and why.
    async fn ask(self: Arc<Self>, sheet: Sheet) -> Result<(), (State, String)> {
        let name = sheet.source.name();
        let desk = self.clone();
        let noted = spawn_blocking(move || desk.store.will_ask(sheet.source, (desk.clock)())).await;
        if !matches!(noted, Ok(Ok(()))) {
            tracing::error!("{name} is not asked for its list, since the time can't be written down: {noted:?}");
            return Err((State::Missing, "Not asked, since this station can't write to its disk".into()));
        }
        let answer = self.fetch.fetch(sheet, self.never.claim(sheet.source.host())).await;
        let kept = spawn_blocking(move || {
            let now = (self.clock)();
            let entries = answer.and_then(|body| read(sheet.source, &body).ok_or(Trouble::Unreadable));
            let trouble = match entries {
                Ok(entries) => {
                    self.store.came(sheet, entries, now);
                    return Ok(());
                }
                Err(trouble) => trouble,
            };
            match trouble {
                Trouble::NotNow(_, rest) => self.store.refused(sheet.source, rest, now),
                Trouble::Unreadable => tracing::warn!("the list of receivers from {name} can't be read"),
                Trouble::Never | Trouble::NoAnswer(_) => {}
            }
            Err((if trouble == Trouble::Never { State::Never } else { State::Missing }, trouble.why()))
        });
        kept.await
            .unwrap_or_else(|_| Err((State::Missing, "The list could not be read, see this station's log".into())))
    }
}

fn read(source: Source, body: &[u8]) -> Option<Vec<Entry>> {
    let text = String::from_utf8_lossy(body);
    match source {
        Source::Receiverbook => receiverbook::read(&text),
        Source::Linkfanel => linkfanel::read(&text),
    }
}

#[cfg(test)]
mod tests;
