//! Who was heard in the last day, on all bands and across restarts, for the
//! globe and for whoever comes later. It stands apart from [`crate::memory`],
//! whose items can still be played.
//!
//! Only contacts of amateurs get in, and of those only who called, when, where
//! and how strong: never what they wrote. Decoders put news in a short queue
//! here; a thread of its own does the rest. `DATA/heard` has a file for each
//! day, one JSON object on a line. A line replaces an earlier one about the same.

use crate::{dates::Date, files, hub::Hub, hub::now_ms, lock, people::Right, settings};
use anyhow::Context;
use axum::{
    Json,
    body::Bytes,
    extract::{Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use cq_proto::{Decoded, Payload, Role, privacy::Topic};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

const DAY_S: u64 = 86_400;
const HOUR_S: u64 = 3600;
/// A station that is heard for hours has one record for each of these.
const PART_S: u64 = 900;
/// Records of stations; the oldest make way.
const MOST: usize = 20_000;
const MOST_STAYS: usize = 2000;
const MOST_WAITING: usize = 20_000;
/// Nothing we write gets near this.
const LARGEST_FILE: u64 = 16 << 20;
/// Lines added to the files before they are written anew.
const MOST_ADDED: u64 = 4 << 20;
const LOOK_EVERY: Duration = Duration::from_secs(1);
const WRITE_EVERY: Duration = Duration::from_secs(30);
/// A radio that says nothing for longer was not listening.
const GAP_S: u64 = 10;
/// Clocks may differ a little; what claims to be from later is a mistake.
const AHEAD_S: u64 = 120;
const LONGEST_NAME: usize = 64;

const ANSWER_LASTS: Duration = Duration::from_secs(5);
const MOST_ANSWERS: usize = 16;

/// The modes in which stations say who they are. Not digital voice: it is speech.
const DECODERS: [&str; 10] = ["ft8", "ft4", "wspr", "jt65", "jt9", "fst4", "fst4w", "q65", "msk144", "js8"];

pub struct Heard {
    /// Empty for one that never writes.
    dir: PathBuf,
    keeps: AtomicBool,
    waiting: Mutex<Vec<News>>,
    book: Mutex<Book>,
    /// Held while writing, so taken before the book.
    disk: Mutex<Disk>,
    /// Another number after everything was forgotten, so that pages forget it too.
    volume: AtomicU32,
    answers: Mutex<Vec<Answer>>,
}

impl Default for Heard {
    fn default() -> Self {
        Self {
            dir: PathBuf::new(),
            keeps: AtomicBool::new(true),
            waiting: Mutex::default(),
            book: Mutex::default(),
            disk: Mutex::default(),
            volume: AtomicU32::new(getrandom::u32().unwrap_or(1)),
            answers: Mutex::default(),
        }
    }
}

/// What a decoder found, before it is entered.
struct News {
    key: Key,
    at_s: u64,
    hz: u64,
    snr_db: Option<i8>,
    place: Option<[f32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    /// Since 1970, in steps of [`PART_S`].
    part: u64,
    band: String,
    decoder: String,
    call: String,
}

#[derive(Debug, Clone, PartialEq)]
struct Contact {
    first_s: u64,
    last_s: u64,
    count: u32,
    /// Where it was heard last.
    hz: u64,
    /// The best.
    snr_db: Option<i8>,
    /// Latitude, longitude, and the size of the area this stands for in kilometers.
    place: Option<[f32; 3]>,
    written: bool,
}

/// A time one radio spent on one band.
#[derive(Debug, Clone, PartialEq)]
struct Stay {
    radio: String,
    band: String,
    /// The middle of the band.
    hz: u64,
    from_s: u64,
    to_s: u64,
    written: bool,
}

#[derive(Default)]
struct Book {
    /// In the order of time, by quarters of an hour.
    contacts: BTreeMap<Key, Contact>,
    /// In the order in which they began.
    stays: Vec<Stay>,
}

/// The files by day since 1970, with the bytes added since each was written as a whole.
#[derive(Default)]
struct Disk {
    days: BTreeMap<u64, u64>,
    tidied: u64,
    failed: bool,
}

/// A line in a file.
#[derive(Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
enum Line {
    Contact {
        band: String,
        decoder: String,
        call: String,
        first: u64,
        last: u64,
        count: u32,
        hz: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snr: Option<i8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<[f32; 3]>,
    },
    Stay {
        radio: String,
        band: String,
        hz: u64,
        from: u64,
        to: u64,
    },
}

/// A band that whoever asks may know of.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub id: String,
    pub name: String,
    pub low_hz: f64,
    pub high_hz: f64,
}

/// Signals at the very edge of a band may lie a little outside.
const EDGE_HZ: f64 = 5000.0;

impl Shown {
    /// Another band may have had the same id before.
    fn has(&self, hz: u64) -> bool {
        (self.low_hz - EDGE_HZ..=self.high_hz + EDGE_HZ).contains(&(hz as f64))
    }
}

struct Answer {
    /// In quarters of an hour, or none for the whole day.
    since: Option<u64>,
    shown: Vec<Shown>,
    until: Instant,
    /// Compressed, which is how nearly everybody takes it.
    body: Bytes,
}

/// See [`read`] for what the fields mean.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "HeardAnswer"))]
pub(crate) struct Told<'a> {
    volume: u32,
    now: u64,
    since: u64,
    bands: Vec<(&'a str, &'a str)>,
    decoders: Vec<&'a str>,
    #[cfg_attr(
        test,
        ts(
            type = "Array<[after: number, during: number, band: number, decoder: number, hz: Hz, who: string, times: number, best_db: number | null, place: [lat: number, lon: number, radius_km: number] | null]>"
        )
    )]
    heard: Vec<Row<'a>>,
    #[cfg_attr(test, ts(type = "Array<[from: number, to: number, radio: number, band: number]>"))]
    on: Vec<(i64, i64, usize, usize)>,
}

type Row<'a> = (i64, u64, usize, usize, u64, &'a str, u32, Option<i8>, Option<[f32; 3]>);

impl Heard {
    /// Reads what is left of the last day. Trouble with it costs only the past.
    pub fn open(dir: &Path, keeps: bool) -> anyhow::Result<Self> {
        Self::open_at(dir, keeps, now_ms() / 1000)
    }

    fn open_at(dir: &Path, keeps: bool, now_s: u64) -> anyhow::Result<Self> {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .with_context(|| format!("cannot close {} to others", dir.display()))?;
        let heard = Self { dir: dir.into(), keeps: AtomicBool::new(keeps), ..Self::default() };
        if keeps {
            let mut book = lock(&heard.book);
            let today = now_s / DAY_S;
            let damaged: usize = [today.saturating_sub(1), today, today + 1]
                .iter()
                .map(|day| book.read(&dir.join(name_of(*day)), now_s))
                .sum();
            if damaged > 0 {
                tracing::warn!("left out {damaged} damaged lines of who was heard");
            }
        }
        // Whatever is too old goes now, and nothing is ever added to a file we have not made.
        heard.write(now_s, true);
        Ok(heard)
    }

    /// Do the work from now on, for as long as anyone else holds it.
    pub fn start(self: &Arc<Self>) -> std::io::Result<()> {
        let heard = Arc::downgrade(self);
        let work = move || {
            let mut written = Instant::now();
            loop {
                thread::sleep(LOOK_EVERY);
                let Some(heard) = heard.upgrade() else { return };
                heard.enter();
                if written.elapsed() >= WRITE_EVERY {
                    heard.write(now_ms() / 1000, false);
                    written = Instant::now();
                }
            }
        };
        thread::Builder::new().name("heard".into()).spawn(work).map(|_| ())
    }

    /// The server is about to stop.
    pub fn close(&self) {
        self.enter();
        self.write(now_ms() / 1000, false);
    }

    /// A decoder found this. Costs no more than putting it in a queue.
    pub fn note(&self, item: &Decoded, at_ms: u64, band: &str) {
        if !self.keeps.load(Relaxed) {
            return;
        }
        let Some(news) = news(item, at_ms / 1000, band) else { return };
        let mut waiting = lock(&self.waiting);
        if waiting.len() < MOST_WAITING {
            waiting.push(news);
        }
    }

    /// A radio is on this band. Called about twice a second for each.
    pub fn listens(&self, radio: &str, band: &str, center_hz: f64) {
        if self.keeps.load(Relaxed) {
            lock(&self.book).listens(radio, band, center_hz.round() as u64, now_ms() / 1000);
        }
    }

    /// Whether anything is kept from now on. If not, what there is goes too.
    pub fn keep(&self, on: bool) {
        if self.keeps.swap(on, Relaxed) && !on {
            self.forget();
        }
    }

    /// How many records there are, and the bytes they take on the disk.
    pub fn size(&self) -> (u64, u64) {
        self.enter();
        let ours = |e: &fs::DirEntry| e.file_name().to_str().is_some_and(is_ours);
        let files = (!self.dir.as_os_str().is_empty()).then(|| fs::read_dir(&self.dir).ok()).flatten();
        let files = files.into_iter().flatten().flatten().filter(ours);
        let bytes = files.filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
        (lock(&self.book).contacts.len() as u64, bytes)
    }

    pub fn forget(&self) {
        let mut disk = lock(&self.disk);
        {
            let mut book = lock(&self.book);
            lock(&self.waiting).clear();
            *book = Book::default();
        }
        *disk = Disk::default();
        self.sweep(&BTreeSet::new());
        drop(disk);
        self.volume.fetch_add(1, Relaxed);
        lock(&self.answers).clear();
    }

    fn enter(&self) {
        let mut book = lock(&self.book);
        let waiting = std::mem::take(&mut *lock(&self.waiting));
        // It may have been switched off while these waited.
        if self.keeps.load(Relaxed) {
            waiting.into_iter().for_each(|n| book.enter(n));
        }
    }

    /// Add what is new to the files, or now and then write them as a whole,
    /// without what is too old by now.
    fn write(&self, now_s: u64, whole: bool) {
        if self.dir.as_os_str().is_empty() {
            return;
        }
        let mut disk = lock(&self.disk);
        let whole = whole || disk.tidied != now_s / PART_S || disk.days.values().any(|added| *added > MOST_ADDED);
        let pages = {
            let mut book = lock(&self.book);
            if whole {
                book.drop_old(now_s);
            }
            book.pages(|day| whole || !disk.days.contains_key(&day))
        };
        if whole {
            self.sweep(&pages.keys().copied().collect());
            disk.days.clear();
            disk.tidied = now_s / PART_S;
        }
        let mut trouble = None;
        for (day, page) in pages {
            let added = disk.days.get(&day).copied();
            let done = match added {
                None => files::replace(&self.dir, &name_of(day), &page),
                Some(_) => add(&self.dir.join(name_of(day)), &page),
            };
            match done {
                Ok(()) => {
                    disk.days.insert(day, added.map_or(0, |a| a + page.len() as u64));
                }
                Err(e) => {
                    // Half a line may be in it, so next time it is written as a whole.
                    disk.days.remove(&day);
                    trouble = Some(e);
                }
            }
        }
        if let Some(e) = trouble.as_ref().filter(|_| !disk.failed) {
            tracing::error!("cannot keep who was heard: {e:#}");
        }
        disk.failed = trouble.is_some();
    }

    /// Remove our files, but not those of these days.
    fn sweep(&self, but: &BTreeSet<u64>) {
        if self.dir.as_os_str().is_empty() {
            return;
        }
        let keep: BTreeSet<String> = but.iter().map(|day| name_of(*day)).collect();
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name.to_str().is_some_and(|n| is_ours(n) && !keep.contains(n))
                && let Err(e) = fs::remove_file(entry.path())
            {
                tracing::warn!("cannot remove {}: {e}", entry.path().display());
            }
        }
    }

    /// Everything since then on these bands, compressed. The same to everyone for a few seconds.
    fn answer(&self, since_s: Option<u64>, shown: Vec<Shown>, now_s: u64) -> Bytes {
        // Few different answers, so that nobody can keep us busy by asking for all sorts.
        let recent = since_s.filter(|s| *s > now_s.saturating_sub(HOUR_S)).map(|s| s.min(now_s) / PART_S);
        let mut answers = lock(&self.answers);
        answers.retain(|a| a.until > Instant::now());
        if let Some(known) = answers.iter().find(|a| a.since == recent && a.shown == shown) {
            return known.body.clone();
        }
        self.enter();
        let since_s = recent.map_or(now_s.saturating_sub(DAY_S), |part| part * PART_S);
        let told = lock(&self.book).tell(since_s, now_s, &shown, self.volume.load(Relaxed));
        let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
        // Writing to memory doesn't fail.
        let _ = packed.write_all(&told);
        let body = Bytes::from(packed.finish().unwrap_or_default());
        if answers.len() >= MOST_ANSWERS {
            answers.remove(0);
        }
        answers.push(Answer { since: recent, shown, until: Instant::now() + ANSWER_LASTS, body: body.clone() });
        body
    }
}

/// What may be kept of an item, if anything. This decides alone what gets into
/// the files, so nothing else has to be hidden later.
fn news(item: &Decoded, at_s: u64, band: &str) -> Option<News> {
    if item.topic != Topic::HamContact || !DECODERS.contains(&item.decoder.as_str()) {
        return None;
    }
    let Payload::Message { from: Some(call), position, .. } = &item.payload else { return None };
    let place = position.map(|p| [p.lat as f32, p.lon as f32, p.radius_km.round()]);
    let known = is_call(call) && is_name(band) && (0.0..1e12).contains(&item.freq_hz);
    known.then(|| News {
        key: Key { part: at_s / PART_S, band: band.into(), decoder: item.decoder.clone(), call: call.clone() },
        at_s,
        hz: item.freq_hz.round() as u64,
        snr_db: item.snr_db.filter(|s| s.is_finite()).map(|s| s.round().clamp(-99.0, 99.0) as i8),
        place: place.filter(is_place),
    })
}

/// Has the form of a call sign, so no words get in this way.
fn is_call(call: &str) -> bool {
    let b = call.as_bytes();
    (3..=13).contains(&b.len())
        && b.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'/')
        && b.iter().any(u8::is_ascii_digit)
        && b.iter().any(u8::is_ascii_uppercase)
}

fn is_name(id: &str) -> bool {
    (1..=LONGEST_NAME).contains(&id.len())
}

fn is_place(p: &[f32; 3]) -> bool {
    (-90.0..=90.0).contains(&p[0]) && (-180.0..=180.0).contains(&p[1]) && (0.0..=20_000.0).contains(&p[2])
}

impl Contact {
    fn join(&mut self, other: Contact) {
        self.count = self.count.saturating_add(other.count);
        if other.last_s >= self.last_s {
            self.hz = other.hz;
            self.place = other.place.or(self.place);
        } else {
            self.place = self.place.or(other.place);
        }
        self.first_s = self.first_s.min(other.first_s);
        self.last_s = self.last_s.max(other.last_s);
        self.snr_db = self.snr_db.max(other.snr_db);
        self.written = false;
    }
}

impl Book {
    fn enter(&mut self, News { key, at_s, hz, snr_db, place }: News) {
        let new = Contact { first_s: at_s, last_s: at_s, count: 1, hz, snr_db, place, written: false };
        match self.contacts.get_mut(&key) {
            // Two receivers read the same signal.
            Some(known) if known.last_s == at_s => known.join(Contact { count: 0, ..new }),
            Some(known) => known.join(new),
            None => self.put(key, new),
        }
    }

    fn put(&mut self, key: Key, contact: Contact) {
        self.contacts.insert(key, contact);
        if self.contacts.len() > MOST {
            self.contacts.pop_first();
        }
    }

    fn listens(&mut self, radio: &str, band: &str, hz: u64, now_s: u64) {
        let last = self.stays.iter_mut().rev().find(|s| s.radio == radio);
        if let Some(stay) = last.filter(|s| s.band == band && s.hz == hz && now_s <= s.to_s + GAP_S) {
            if now_s > stay.to_s {
                stay.to_s = now_s;
                stay.written = false;
            }
            return;
        }
        if is_name(radio) && is_name(band) {
            let stay = Stay { radio: radio.into(), band: band.into(), hz, from_s: now_s, to_s: now_s, written: false };
            self.stays.push(stay);
        }
        if self.stays.len() > MOST_STAYS {
            self.stays.remove(0);
        }
    }

    fn drop_old(&mut self, now_s: u64) {
        // A clock that was wrong may have made some from the future.
        let (oldest, latest) = (now_s.saturating_sub(DAY_S), now_s + AHEAD_S);
        self.contacts.retain(|_, c| (oldest..=latest).contains(&c.last_s));
        self.stays.retain_mut(|s| {
            s.from_s = s.from_s.max(oldest);
            (s.from_s..=latest).contains(&s.to_s)
        });
    }

    /// The lines to write, by day: all of a day that is `wanted`, and of the others what is new.
    fn pages(&mut self, wanted: impl Fn(u64) -> bool) -> BTreeMap<u64, Vec<u8>> {
        let mut pages: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
        let mut put = |day: u64, line: Line| {
            let page = pages.entry(day).or_default();
            // Numbers and short words always make a line.
            if serde_json::to_writer(&mut *page, &line).is_ok() {
                page.push(b'\n');
            }
        };
        for (key, c) in &mut self.contacts {
            let day = key.part * PART_S / DAY_S;
            if !std::mem::replace(&mut c.written, true) || wanted(day) {
                let (band, decoder, call) = (key.band.clone(), key.decoder.clone(), key.call.clone());
                let (first, last, count, hz, snr, place) = (c.first_s, c.last_s, c.count, c.hz, c.snr_db, c.place);
                put(day, Line::Contact { band, decoder, call, first, last, count, hz, snr, place });
            }
        }
        for s in &mut self.stays {
            let day = s.from_s / DAY_S;
            if !std::mem::replace(&mut s.written, true) || wanted(day) {
                let (radio, band) = (s.radio.clone(), s.band.clone());
                put(day, Line::Stay { radio, band, hz: s.hz, from: s.from_s, to: s.to_s });
            }
        }
        pages
    }

    /// Take in what a file says, as far as it makes sense. Gives the number of lines that don't.
    fn read(&mut self, path: &Path, now_s: u64) -> usize {
        let mut content = Vec::new();
        let read = fs::symlink_metadata(path).ok().filter(|m| m.is_file()).and_then(|_| {
            // Anything can be in it, words in no known writing included.
            fs::File::open(path).ok()?.take(LARGEST_FILE).read_to_end(&mut content).ok()
        });
        if read.is_none() {
            return 0;
        }
        let mut damaged = 0;
        for line in content.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            let known = serde_json::from_slice(line).ok().and_then(|line| self.take(line, now_s));
            damaged += usize::from(known.is_none());
        }
        self.stays.sort_by_key(|s| s.from_s);
        damaged
    }

    fn take(&mut self, line: Line, now_s: u64) -> Option<()> {
        let (oldest, latest) = (now_s.saturating_sub(DAY_S), now_s + AHEAD_S);
        match line {
            Line::Contact { band, decoder, call, first, last, count, hz, snr, place } => {
                let good = is_name(&band)
                    && DECODERS.contains(&decoder.as_str())
                    && is_call(&call)
                    && first <= last
                    && last <= latest
                    && last / PART_S == first / PART_S
                    && count > 0
                    && place.as_ref().is_none_or(is_place);
                if !good {
                    return None;
                }
                if last >= oldest {
                    let key = Key { part: first / PART_S, band, decoder, call };
                    let (first_s, last_s) = (first, last);
                    self.put(key, Contact { first_s, last_s, count, hz, snr_db: snr, place, written: false });
                }
            }
            Line::Stay { radio, band, hz, from, to } => {
                if !is_name(&radio) || !is_name(&band) || from > to || to > latest {
                    return None;
                }
                // A radio may move twice within a second.
                let same = |s: &&mut Stay| s.radio == radio && s.from_s == from && s.band == band && s.hz == hz;
                if let Some(known) = self.stays.iter_mut().rev().find(same) {
                    known.to_s = known.to_s.max(to);
                } else if to >= oldest && self.stays.len() < MOST_STAYS {
                    self.stays.push(Stay { radio, band, hz, from_s: from, to_s: to, written: false });
                }
            }
        }
        Some(())
    }

    /// As JSON, for someone who may know of these bands and nothing else.
    fn tell(&self, since_s: u64, now_s: u64, shown: &[Shown], volume: u32) -> Vec<u8> {
        let band_at: HashMap<&str, usize> = shown.iter().enumerate().map(|(n, b)| (b.id.as_str(), n)).collect();
        let band_of = |id: &str, hz: u64| band_at.get(id).copied().filter(|n| shown[*n].has(hz));
        let after = |s: u64| s as i64 - since_s as i64;
        let first_part =
            Key { part: since_s / PART_S, band: String::new(), decoder: String::new(), call: String::new() };
        let mut decoders: Vec<&str> = Vec::new();
        let mut heard = Vec::new();
        for (key, c) in self.contacts.range(first_part..).filter(|(_, c)| c.last_s >= since_s) {
            let Some(band) = band_of(&key.band, c.hz) else { continue };
            let decoder = decoders.iter().position(|d| *d == key.decoder).unwrap_or_else(|| {
                decoders.push(&key.decoder);
                decoders.len() - 1
            });
            let long = c.last_s - c.first_s;
            heard.push((after(c.first_s), long, band, decoder, c.hz, key.call.as_str(), c.count, c.snr_db, c.place));
        }
        heard.sort_by_key(|h| (h.0, h.5));
        // Numbered as they appear, so that no gap tells of a radio that is somewhere else.
        let mut radios: Vec<&str> = Vec::new();
        let mut on = Vec::new();
        for s in self.stays.iter().filter(|s| s.to_s >= since_s) {
            let Some(band) = band_of(&s.band, s.hz) else { continue };
            let radio = radios.iter().position(|r| *r == s.radio).unwrap_or_else(|| {
                radios.push(&s.radio);
                radios.len() - 1
            });
            on.push((after(s.from_s.max(since_s)), after(s.to_s), radio, band));
        }
        let bands = shown.iter().map(|b| (b.id.as_str(), b.name.as_str())).collect();
        let told = Told { volume, now: now_s, since: since_s, bands, decoders, heard, on };
        serde_json::to_vec(&told).unwrap_or_default()
    }
}

fn add(path: &Path, page: &[u8]) -> anyhow::Result<()> {
    let mut file = OpenOptions::new().append(true).open(path)?;
    Ok(file.write_all(page)?)
}

/// `2026-12-24.txt`
fn name_of(day: u64) -> String {
    let Date { year, month, day, .. } = Date::of(day.saturating_mul(DAY_S * 1000));
    format!("{year:04}-{month:02}-{day:02}.txt")
}

/// Whether a file here is one of ours, finished or not. Anything else is left alone.
fn is_ours(name: &str) -> bool {
    let name = name.strip_suffix(".new").unwrap_or(name);
    let date = name.strip_suffix(".txt").map(str::as_bytes);
    date.is_some_and(|d| {
        d.len() == 10
            && d.iter().enumerate().all(|(n, b)| if n == 4 || n == 7 { *b == b'-' } else { b.is_ascii_digit() })
    })
}

#[derive(Deserialize)]
pub struct Wanted {
    /// In seconds since 1970. The whole day without it.
    since: Option<u64>,
}

/// Who was heard, for everyone, as far as they may know of the band by the
/// settings of this moment. All times are in seconds:
///
/// ```json
/// { "volume": 7,          // another one after everything was forgotten
///   "now": 1798142280,    // since 1970
///   "since": 1798055880,  // the same; may be earlier than was asked for
///   "bands": [["40m", "40 m"]],     // every band there is, id and name
///   "decoders": ["ft8"],
///   // By time: first heard after `since` (below 0 if before), for how long, which
///   // band, which decoder, hertz, who, how often, best dB or null, and null or
///   // latitude, longitude and the size of the area in kilometers. One for each
///   // station, band, decoder and quarter of an hour; a later answer replaces it.
///   "heard": [[60, 120, 0, 0, 7075000, "K1ABC", 3, -7, [42.5, -71.0, 99.0]]],
///   // When a radio was on a band: from and to after `since`, which radio, which
///   // band. At other times nobody was listening there.
///   "on": [[0, 86400, 0, 0]] }
/// ```
pub async fn read(State(hub): State<Arc<Hub>>, Query(Wanted { since }): Query<Wanted>, headers: HeaderMap) -> Response {
    let role = if settings::owner(&hub, &headers).is_ok() { Role::Owner } else { Role::Visitor };
    let accepts = headers.get_all(header::ACCEPT_ENCODING).iter().any(|v| v.to_str().is_ok_and(|v| v.contains("gzip")));
    let work = move || {
        let body = hub.workshop.heard.answer(since, hub.bands_shown(role), now_ms() / 1000);
        if accepts {
            return Some(body);
        }
        let mut plain = Vec::new();
        GzDecoder::new(&*body).read_to_end(&mut plain).ok().map(|_| plain.into())
    };
    let Ok(Some(body)) = tokio::task::spawn_blocking(work).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let mut answer =
        ([(header::CONTENT_TYPE, "application/json"), (header::VARY, "accept-encoding")], body).into_response();
    if accepts {
        answer.headers_mut().insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    answer
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "HeardChange"))]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Change {
    Forget {},
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "HeardForgotten"))]
pub(crate) struct Forgotten {
    forgotten: bool,
}

/// Only for the owner.
pub async fn change(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body_for(&hub, request, 256, Right::Everything).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(Change::Forget {}) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "That makes no sense.").into_response();
    };
    match tokio::task::spawn_blocking(move || hub.workshop.heard.forget()).await {
        Ok(()) => Json(Forgotten { forgotten: true }).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests;
