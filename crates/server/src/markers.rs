//! Places the owner marks on the map for everyone: repeaters, clubs, towers.
//! They are put there by hand or come from a file. Nothing is fetched from anywhere.

use crate::{
    elsewhere::directory::reading::each_element,
    files,
    hub::{Hub, NotSaved, now_ms},
    lock, map,
    people::Right,
    place::Place,
    repeaters::rows,
    settings::{self, answer},
};
use anyhow::{Context, ensure};
use axum::{
    Json,
    body::Bytes,
    extract::{Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use flate2::{Compression, write::GzEncoder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const FILE: &str = "markers.json";
pub const MOST: usize = 2000;
const LONGEST_NAME: usize = 60;
const LONGEST_NOTE: usize = 200;
const LONGEST_LINK: usize = 300;
/// Far more than one marker needs.
const MOST_CHANGE: usize = 64 << 10;
const MOST_IMPORT: usize = 4 << 20;
const MOST_ROWS: usize = 50_000;
/// What other people run comes and goes, so what came from a file leaves
/// after this long unless the file is read again.
const OLDEST_MS: u64 = 365 * 86_400_000;
/// The version is in the address, so what a browser kept is never wrong. Not for
/// proxies: those the owner blocked don't get to see it.
const KEEP: &str = "private, max-age=604800, immutable";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MarkerKind"))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Repeater,
    Club,
    Tower,
    Home,
    Receiver,
    Place,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Marker {
    /// Never used again for another one. The page leaves it out for a new one.
    #[serde(default)]
    pub id: u32,
    pub name: String,
    pub kind: Kind,
    pub lat: f64,
    pub lon: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub note: String,
    /// Its own page. Nothing is loaded from there until somebody opens it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub link: String,
    /// When a file last named it. The owner's own have none and stay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub from_file_ms: Option<u64>,
}

fn is_link(link: &str) -> bool {
    let whole = link.len() <= LONGEST_LINK && (link.starts_with("http://") || link.starts_with("https://"));
    // "https://known.example@other.example" looks like another place than it is.
    let plain = |uri: &Uri| uri.authority().is_some_and(|a| !a.host().is_empty() && !a.as_str().contains('@'));
    whole && link.parse::<Uri>().is_ok_and(|uri| plain(&uri))
}

/// About a meter, which is more than any marker is good for.
fn rounded(degrees: f64) -> f64 {
    (degrees * 1e5).round() / 1e5
}

impl Marker {
    fn check(&self) -> anyhow::Result<()> {
        let fits = |s: &str, most: usize| s.chars().count() <= most && !s.contains(char::is_control);
        ensure!(
            !self.name.trim().is_empty() && fits(&self.name, LONGEST_NAME),
            "A name needs 1 to {LONGEST_NAME} letters."
        );
        ensure!(fits(&self.note, LONGEST_NOTE), "A note has room for {LONGEST_NOTE} letters.");
        ensure!(self.link.is_empty() || is_link(&self.link), "A link starts with https:// or http://.");
        ensure!(Place::new(self.lat, self.lon).is_some(), "There is no such place on Earth.");
        Ok(())
    }

    fn is_old(&self, now_ms: u64) -> bool {
        self.from_file_ms.is_some_and(|at| at.saturating_add(OLDEST_MS) <= now_ms)
    }

    /// The same thing in two files, or in one file a year apart.
    fn key(&self) -> (String, Kind, i64, i64) {
        let near = |degrees: f64| (degrees * 1000.0).round() as i64;
        (self.name.to_lowercase(), self.kind, near(self.lat), near(self.lon))
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    last_id: u32,
    markers: Vec<Marker>,
}

impl Book {
    fn check(&self) -> anyhow::Result<()> {
        ensure!(self.markers.len() <= MOST, "There is room for {MOST} markers. Remove some first.");
        self.markers.iter().try_for_each(Marker::check)
    }

    fn add(&mut self, marker: Marker) {
        self.last_id = self.last_id.saturating_add(1);
        self.markers.push(Marker { id: self.last_id, ..marker });
    }
}

/// All of them the way they are sent, made once for everybody.
struct Sheet {
    version: String,
    plain: Bytes,
    gzip: Bytes,
}

impl Sheet {
    fn of(book: &Book) -> anyhow::Result<Self> {
        let plain = serde_json::to_vec(&book.markers)?;
        let version = Sha256::digest(&plain)[..6].iter().map(|b| format!("{b:02x}")).collect();
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        gzip.write_all(&plain)?;
        Ok(Self { version, plain: plain.into(), gzip: gzip.finish()?.into() })
    }
}

struct Kept {
    book: Book,
    sheet: Arc<Sheet>,
    /// When the first of them gets too old.
    next_old_ms: u64,
}

impl Kept {
    fn of(mut book: Book, now_ms: u64) -> anyhow::Result<Self> {
        book.markers.retain(|m| !m.is_old(now_ms));
        let next = book.markers.iter().filter_map(|m| m.from_file_ms).min();
        let next_old_ms = next.map_or(u64::MAX, |at| at.saturating_add(OLDEST_MS));
        Ok(Self { sheet: Arc::new(Sheet::of(&book)?), book, next_old_ms })
    }
}

pub struct Markers {
    dir: PathBuf,
    kept: Mutex<Kept>,
}

impl Markers {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        let mistake = || format!("mistake in {}", path.display());
        let book: Book = match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).with_context(mistake)?,
            Err(e) if e.kind() == ErrorKind::NotFound => Book::default(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        book.check().with_context(mistake)?;
        Ok(Self { dir: dir.into(), kept: Mutex::new(Kept::of(book, now_ms())?) })
    }

    fn sheet(&self, now_ms: u64) -> Arc<Sheet> {
        let mut kept = lock(&self.kept);
        if kept.next_old_ms <= now_ms {
            // The file follows with the next change; until then they are left out again at each start.
            match Kept::of(kept.book.clone(), now_ms) {
                Ok(new) => *kept = new,
                Err(e) => tracing::error!("cannot put away old markers: {e:#}"),
            }
        }
        kept.sheet.clone()
    }

    /// Changes with the content. Nothing while there are none, so that no page asks for them.
    pub fn version(&self) -> Option<String> {
        let sheet = self.sheet(now_ms());
        (sheet.plain.as_ref() != b"[]").then(|| sheet.version.clone())
    }

    /// Holds everyone else off until it is written.
    fn change<T>(&self, now_ms: u64, change: impl FnOnce(&mut Book) -> Result<T, String>) -> Result<T, NotSaved> {
        let failed = |e: anyhow::Error| {
            tracing::error!("cannot keep the markers: {e:#}");
            NotSaved::Failed
        };
        let mut kept = lock(&self.kept);
        let mut book = kept.book.clone();
        let result = change(&mut book).map_err(NotSaved::Mistake)?;
        book.check().map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
        let new = Kept::of(book, now_ms).map_err(failed)?;
        let text = serde_json::to_vec_pretty(&new.book).map_err(|e| failed(e.into()))?;
        files::replace(&self.dir, FILE, &text).map_err(failed)?;
        *kept = new;
        Ok(result)
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MarkersChange"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    /// Without an id they are new.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable, type = "Array<Omit<Marker, 'id'> & Partial<Pick<Marker, 'id'>>>"))]
    put: Vec<Marker>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    remove: Vec<u32>,
    /// All that came from files.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    remove_from_files: bool,
}

impl Change {
    /// Says only what is different, so two open pages can't undo each other's work.
    fn apply(self, book: &mut Book, now_ms: u64) -> Result<(), String> {
        book.markers.retain(|m| !self.remove.contains(&m.id) && !(self.remove_from_files && m.from_file_ms.is_some()));
        for marker in self.put {
            let marker = Marker {
                name: marker.name.trim().into(),
                note: marker.note.trim().into(),
                link: marker.link.trim().into(),
                lat: rounded(marker.lat),
                lon: rounded(marker.lon),
                // Whatever the owner touched is theirs, and stays. One that is only put back is as it was.
                from_file_ms: marker.from_file_ms.filter(|at| marker.id == 0 && *at <= now_ms),
                ..marker
            };
            if marker.id == 0 {
                book.add(marker);
            } else if let Some(old) = book.markers.iter_mut().find(|m| m.id == marker.id) {
                *old = marker;
            } else {
                return Err("Someone removed that marker meanwhile.".into());
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
pub struct Wanted {
    #[serde(default)]
    v: String,
}

/// For everyone who is let in.
pub async fn list(State(hub): State<Arc<Hub>>, Query(wanted): Query<Wanted>, headers: HeaderMap) -> Response {
    let sheet = hub.markers.sheet(now_ms());
    let keep = if wanted.v == sheet.version { KEEP } else { "no-store" };
    let about = [
        (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
        (header::CACHE_CONTROL, HeaderValue::from_static(keep)),
        (header::VARY, HeaderValue::from_static("Accept-Encoding")),
    ];
    if crate::http::takes_gzip(&headers) {
        (about, [(header::CONTENT_ENCODING, "gzip")], sheet.gzip.clone()).into_response()
    } else {
        (about, sheet.plain.clone()).into_response()
    }
}

pub async fn change(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body_for(&hub, request, MOST_CHANGE, Right::Everything).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(change) = serde_json::from_slice::<Change>(&body) else {
        return (StatusCode::BAD_REQUEST, "That marker makes no sense.").into_response();
    };
    let now = now_ms();
    let done = settings::aside(&hub, move |hub| hub.markers.change(now, |book| change.apply(book, now))).await;
    answer(done).unwrap_or_else(|()| (all_of(&hub.markers)).into_response())
}

fn all_of(markers: &Markers) -> Response {
    let json = HeaderValue::from_static("application/json");
    ([(header::CONTENT_TYPE, json)], markers.sheet(now_ms()).plain.clone()).into_response()
}

pub async fn import(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body_for(&hub, request, MOST_IMPORT, Right::Everything).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    // It works on even when whoever sent the file has gone.
    let Ok(turn) = hub.reading_repeaters.clone().try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "Another file is being read. Try again in a moment.").into_response();
    };
    let station = map::coarse(&hub.workshop.reports.station().grid).and_then(Place::of_grid);
    // A large file takes a moment, which nobody else should wait for.
    let read = {
        let hub = hub.clone();
        move || {
            let (_turn, now) = (turn, now_ms());
            let (found, left_out) = read_file(&String::from_utf8_lossy(&body)).map_err(NotSaved::Mistake)?;
            hub.markers.change(now, |book| Ok(Imported { left_out, ..merge(book, found, station, now) }))
        }
    };
    match tokio::task::spawn_blocking(read).await {
        Ok(done) => answer(done).unwrap_or_else(|imported| Json(imported).into_response()),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "That file could not be read.").into_response(),
    }
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MarkersImported"))]
pub(crate) struct Imported {
    new: usize,
    /// Those there already.
    known: usize,
    /// Those without a name or a place.
    left_out: usize,
    /// More than there is room for.
    too_many: usize,
}

/// Adds what a file has, or the nearest should there not be room for all. `station` is only the
/// middle of the square everyone knows, and the new ones are numbered by name: everyone sees both
/// which ones are here and their order, and sorted by distance they would tell exactly where the station is.
fn merge(book: &mut Book, found: Vec<Marker>, station: Option<Place>, now_ms: u64) -> Imported {
    let mut done = Imported::default();
    let mut new = Vec::new();
    let mut here: HashMap<_, Option<usize>> =
        book.markers.iter().enumerate().map(|(n, m)| (m.key(), Some(n))).collect();
    for marker in found {
        let marker = Marker { from_file_ms: Some(now_ms), ..marker };
        match here.get(&marker.key()) {
            Some(known) => {
                done.known += 1;
                // What the owner wrote stays as it is.
                if let Some(old) = known.map(|n| &mut book.markers[n]).filter(|old| old.from_file_ms.is_some()) {
                    *old = Marker { id: old.id, ..marker };
                }
            }
            None => {
                here.insert(marker.key(), None);
                new.push(marker);
            }
        }
    }
    let room = MOST.saturating_sub(book.markers.len());
    if let Some(station) = station.filter(|_| new.len() > room) {
        new.sort_by_cached_key(|m| Place { lat: m.lat, lon: m.lon }.km_to(station) as u32);
    }
    done.too_many = new.len().saturating_sub(room);
    new.truncate(room);
    new.sort_by_cached_key(Marker::key);
    done.new = new.len();
    new.into_iter().for_each(|m| book.add(m));
    done
}

/// One line of plain words, at most this long.
fn tidy(words: &str, most: usize) -> String {
    let spaced: String = words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let short: String = spaced.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect();
    short.trim_end().into()
}

fn marker(name: &str, kind: Kind, place: Place, note: &str, link: &str) -> Option<Marker> {
    let marker = Marker {
        id: 0,
        name: tidy(name, LONGEST_NAME),
        kind,
        lat: rounded(place.lat),
        lon: rounded(place.lon),
        note: tidy(note, LONGEST_NOTE),
        link: Some(link.trim()).filter(|l| is_link(l)).unwrap_or_default().into(),
        from_file_ms: None,
    };
    marker.check().is_ok().then_some(marker)
}

/// Lists write 0, 0 where they know no place.
fn real((lat, lon): (f64, f64)) -> Option<Place> {
    Place::new(lat, lon).filter(|_| (lat, lon) != (0.0, 0.0))
}

/// What a file has, and how much of it was of no use. The error is for the owner.
fn read_file(text: &str) -> Result<(Vec<Marker>, usize), String> {
    let text = text.trim_start_matches('\u{feff}');
    match receivers(text) {
        Some(all) => {
            let found: Vec<_> = all.iter().take(MOST_ROWS).filter_map(receiver).collect();
            let left_out = all.len() - found.len();
            Ok((found, left_out))
        }
        None => table(text),
    }
}

/// The list on receiverbook.de's map: the page as a browser saves it, or only the list out of it.
fn receivers(text: &str) -> Option<Vec<Value>> {
    if text.trim_start().starts_with('[') {
        return serde_json::from_str(text).ok();
    }
    let mut all = Vec::new();
    each_element(text, "var receivers", |one| all.push(serde_json::from_str(one).unwrap_or_default()))?;
    Some(all)
}

fn receiver(entry: &Value) -> Option<Marker> {
    let at = |i: usize| entry["location"]["coordinates"][i].as_f64();
    let place = real((at(1)?, at(0)?))?;
    let all = entry["receivers"].as_array().map(Vec::as_slice).unwrap_or_default();
    let name = entry["label"].as_str().or_else(|| all.first()?["label"].as_str())?;
    let link = entry["url"].as_str().or_else(|| all.first()?["url"].as_str()).unwrap_or_default();
    let mut kinds: Vec<_> = all.iter().filter_map(|r| r["type"].as_str()).collect();
    kinds.dedup();
    marker(name, Kind::Receiver, place, &kinds.join(", "), link)
}

const NAMES: &[&str] = &["name", "label", "title", "callsign", "call"];
const NOTES: &[&str] = &["note", "notes", "description", "comment", "comments", "text"];
const LINKS: &[&str] = &["link", "url", "website", "web", "homepage"];
const KINDS: &[(&[&str], Kind)] = &[
    (&["repeater", "relay", "relais"], Kind::Repeater),
    (&["club"], Kind::Club),
    (&["tower", "mast", "antenna"], Kind::Tower),
    (&["home", "house", "qth"], Kind::Home),
    (&["receiver", "sdr", "websdr", "kiwisdr", "openwebrx"], Kind::Receiver),
];

/// A table with a heading: a name, and a place as degrees or as a grid square.
fn table(text: &str) -> Result<(Vec<Marker>, usize), String> {
    const NOT_ONE: &str = "That file has no list of places. Its first line has to name the columns, \
                           with at least name, latitude and longitude.";
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
    let by = [',', ';', '\t'].into_iter().max_by_key(|c| first.matches(*c).count()).unwrap_or(',');
    let mut lines = rows(text, by);
    let titles: Vec<String> = lines.next().ok_or(NOT_ONE)?.iter().map(|t| t.trim().to_ascii_lowercase()).collect();
    let find = |names: &[&str]| names.iter().find_map(|n| titles.iter().position(|t| t == n));
    let (lat, lon) = (find(&["latitude", "lat"]), find(&["longitude", "lon", "lng", "long"]));
    let grid = find(&["grid", "locator", "gridsquare", "maidenhead"]);
    let name = find(NAMES).filter(|_| lat.is_some() && lon.is_some() || grid.is_some()).ok_or(NOT_ONE)?;
    let (kind, note, link) = (find(&["kind", "type"]), find(NOTES), find(LINKS));

    let (mut found, mut left_out) = (Vec::new(), 0);
    for (n, row) in lines.enumerate() {
        if n >= MOST_ROWS {
            return Err(format!("That file has more than {MOST_ROWS} lines."));
        }
        let cell = |i: Option<usize>| i.and_then(|i| row.get(i)).map_or("", |c| c.trim());
        let degrees = |i| cell(i).replace(',', ".").parse::<f64>().ok();
        let point = degrees(lat).zip(degrees(lon)).and_then(real);
        let said = cell(kind).to_lowercase();
        let known = KINDS.iter().find(|(names, _)| names.contains(&said.as_str())).map_or(Kind::Place, |k| k.1);
        let place = point.or_else(|| Place::of_grid(cell(grid)));
        match place.and_then(|place| marker(cell(Some(name)), known, place, cell(note), cell(link))) {
            Some(marker) => found.push(marker),
            None => left_out += 1,
        }
    }
    Ok((found, left_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(name: &str) -> Marker {
        marker(name, Kind::Club, Place { lat: 42.5, lon: -71.0 }, "Mondays", "https://club.example/").expect("good")
    }

    fn put(marker: Marker) -> impl FnOnce(&mut Book) -> Result<(), String> {
        |book| Change { put: vec![marker], remove: vec![], remove_from_files: false }.apply(book, 100)
    }

    #[test]
    fn they_survive_a_restart_and_keep_their_numbers() {
        let dir = tempfile::tempdir().expect("a folder");
        let markers = Markers::open(dir.path()).expect("none yet");
        assert_eq!(markers.version(), None);
        markers.change(1, put(one("A"))).expect("kept");
        markers.change(1, put(one("B"))).expect("kept");
        let first = markers.version().expect("there are some");
        markers.change(1, put(Marker { id: 1, name: " C ".into(), ..one("A") })).expect("kept");
        assert_ne!(markers.version(), Some(first));
        let gone = Change { put: vec![], remove: vec![2], remove_from_files: false };
        markers.change(1, |book| gone.apply(book, 1)).expect("kept");
        let missing = markers.change(1, put(Marker { id: 2, ..one("B") }));
        assert!(matches!(missing, Err(NotSaved::Mistake(_))), "it was removed meanwhile");

        let again = Markers::open(dir.path()).expect("read");
        assert_eq!(again.version(), markers.version());
        again.change(1, put(one("D"))).expect("kept");
        let all: Vec<_> = lock(&again.kept).book.markers.iter().map(|m| (m.id, m.name.clone())).collect();
        assert_eq!(all, [(1, "C".into()), (3, "D".into())], "a number is never used twice");
        fs::write(dir.path().join(FILE), r#"{"last_id":1,"markers":[{}]}"#).expect("written");
        assert!(Markers::open(dir.path()).is_err());
    }

    #[test]
    fn mistakes_are_refused() {
        let good = one("A");
        assert!(good.check().is_ok());
        let link = |link: &str| Marker { link: link.into(), ..good.clone() };
        for bad in [
            Marker { name: " ".into(), ..good.clone() },
            Marker { name: "x".repeat(61), ..good.clone() },
            Marker { note: "x".repeat(201), ..good.clone() },
            Marker { note: "a\nb".into(), ..good.clone() },
            Marker { lat: f64::NAN, ..good.clone() },
            Marker { lat: 90.1, ..good.clone() },
            Marker { lon: f64::INFINITY, ..good.clone() },
            link("javascript:alert(1)"),
            link("https://"),
            link("//club.example"),
            link("https://club.example@other.example/"),
            link("https://club.example/ x"),
            link(&format!("https://club.example/{}", "x".repeat(300))),
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        let full = Book { last_id: 1, markers: vec![good; MOST + 1] };
        assert!(full.check().is_err());
    }

    #[test]
    fn what_came_from_a_file_leaves_after_a_year() {
        let dir = tempfile::tempdir().expect("a folder");
        let markers = Markers::open(dir.path()).expect("none yet");
        let now = now_ms();
        markers.change(now, put(one("Mine"))).expect("kept");
        markers.change(now, |book| Ok(merge(book, vec![one("Theirs")], None, now))).expect("kept");
        let count = |at| markers.sheet(at).plain.windows(6).filter(|w| w == b"\"name\"").count();
        assert_eq!(count(now + OLDEST_MS - 1), 2);
        assert_eq!(count(now + OLDEST_MS), 1);
    }

    #[test]
    fn a_file_read_again_adds_nothing_and_leaves_what_the_owner_wrote() {
        let mut book = Book::default();
        book.add(one("Mine"));
        let found = || vec![Marker { note: "new".into(), ..one("mine") }, one("Theirs"), one("Theirs")];
        assert_eq!(merge(&mut book, found(), None, 5), Imported { new: 1, known: 2, ..Imported::default() });
        let mut again = found();
        again[1].note = "changed".into();
        again.pop();
        assert_eq!(merge(&mut book, again, None, 9), Imported { known: 2, ..Imported::default() });
        let kept: Vec<_> = book.markers.iter().map(|m| (m.id, m.note.as_str(), m.from_file_ms)).collect();
        assert_eq!(kept, [(1, "Mondays", None), (2, "changed", Some(9))]);
    }

    #[test]
    fn the_nearest_come_first_when_there_is_no_room() {
        let mut book = Book::default();
        (1..MOST).for_each(|n| book.add(one(&n.to_string())));
        let far = Marker { lat: -40.0, ..one("Far") };
        let done = merge(&mut book, vec![far, one("Near")], Place::new(42.0, -71.0), 5);
        assert_eq!((done.new, done.too_many), (1, 1));
        assert_eq!(book.markers.last().map(|m| m.name.as_str()), Some("Near"));
    }

    #[test]
    fn their_order_does_not_tell_where_the_station_is() {
        // As a directory gives them that was asked for what is near.
        let found = || ["Cedar", "ash", "Birch"].map(one).to_vec();
        let mut book = Book::default();
        merge(&mut book, found(), Place::of_grid("FN42"), 5);
        let all: Vec<_> = book.markers.iter().map(|m| (m.id, m.name.as_str())).collect();
        assert_eq!(all, [(1, "ash"), (2, "Birch"), (3, "Cedar")]);
    }

    #[test]
    fn one_that_is_put_back_is_as_it_was() {
        let mut book = Book::default();
        let theirs = |id, at| Marker { id, from_file_ms: Some(at), ..one("Theirs") };
        put(theirs(0, 5))(&mut book).expect("kept");
        put(theirs(0, 101))(&mut book).expect("kept");
        let since: Vec<_> = book.markers.iter().map(|m| m.from_file_ms).collect();
        assert_eq!(since, [Some(5), None], "nothing was read tomorrow");
        put(theirs(1, 5))(&mut book).expect("kept");
        assert_eq!(book.markers[0].from_file_ms, None, "changed, it is the owner's");
    }

    // Invented, but shaped like the page.
    const PAGE: &str = r#"<script>
        var receivers = [{"label":"A <b>hill</b>","location":{"coordinates":[-20.1234567,10.7654321],"type":"Point"},"receivers":[
            {"label":"One","version":"1.2","url":"http://one.example:8073/","type":"OpenWebRX"},{"label":"Two","url":"http://two.example/","type":"WebSDR"}]},
          {"label":"B","url":"javascript:x","location":{"coordinates":[0.5,52.0],"type":"Point"},"receivers":[]},
          {"label":"Nowhere","location":{"coordinates":[1000,1],"type":"Point"},"receivers":[]}, 5];
        var other = [];
        </script>"#;

    #[test]
    fn reads_the_page_of_receiverbook() {
        let (found, left_out) = read_file(PAGE).expect("a list");
        assert_eq!((found.len(), left_out), (2, 2));
        let first = &found[0];
        assert_eq!((first.name.as_str(), first.lat, first.lon), ("A <b>hill</b>", 10.76543, -20.12346));
        assert_eq!((first.note.as_str(), first.link.as_str()), ("OpenWebRX, WebSDR", "http://one.example:8073/"));
        assert_eq!(found[1].link, "", "only pages are linked");
        let list = &PAGE[PAGE.find('[').expect("a list")..=PAGE.find("5]").expect("its end") + 1];
        assert_eq!(read_file(list).expect("a list").0, found);
    }

    #[test]
    fn reads_a_simple_table() {
        let text = "\r\nName;Kind;Lat;Lon;Grid;Note;Link\r\nHill;Repeater;42,5;-71,25;;\"146.94; tone 100\";https://hill.example/\r\n\
                    Club house;club;;;FN42;;\r\nOdd;circus;1;2;;;\r\nNowhere;club;;;;;\r\n;club;1;2;;;\r\nZero;club;0;0;;;\r\n";
        let (found, left_out) = read_file(text).expect("a table");
        assert_eq!(left_out, 3);
        let seen: Vec<_> = found.iter().map(|m| (m.name.as_str(), m.kind, m.lat, m.lon, m.note.as_str())).collect();
        assert_eq!(
            seen,
            [
                ("Hill", Kind::Repeater, 42.5, -71.25, "146.94; tone 100"),
                ("Club house", Kind::Club, 42.5, -71.0, ""),
                ("Odd", Kind::Place, 1.0, 2.0, ""),
            ]
        );
        for bad in
            ["", "nonsense", "name,color\na,red\n", "[1,", "lat,lon\n1,2\n", "var receivers", "var receivers = [{"]
        {
            assert!(read_file(bad).is_err(), "{bad}");
        }
    }
}
