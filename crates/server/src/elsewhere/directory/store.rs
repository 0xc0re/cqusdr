//! The copies of the lists, and when each site was asked, in `DIR/elsewhere-map.json`. That is
//! written down before a site is asked, so that starting again changes nothing. While the server
//! runs it also counts by a clock that nobody sets, since that of the computer may be put right
//! in between, or be wrong for a moment.

use super::{Entry, FILE, Now, Sheet, Source, receiverbook};
use crate::{files, lock};
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Between two requests to one site, whatever came of the first.
pub const BETWEEN: Duration = Duration::from_secs(15 * 60);
/// How long a site that said no is left alone at least, and at most.
pub const AFTER_NO: Duration = Duration::from_secs(24 * 3600);
pub const LONGEST: Duration = Duration::from_secs(30 * 24 * 3600);
/// How old a copy may get.
pub const OLDEST: Duration = Duration::from_secs(30 * 24 * 3600);
/// Of the file, in bytes.
const LARGEST: usize = 8_000_000;

impl Source {
    /// How long a copy is as good as a new one.
    pub fn good_for(self) -> Duration {
        match self {
            Self::Receiverbook => Duration::from_secs(24 * 3600),
            Self::Linkfanel => Duration::from_secs(3600),
        }
    }

    fn most_copies(self) -> usize {
        match self {
            Self::Receiverbook => 12,
            Self::Linkfanel => 1,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Copy {
    sheet: Sheet,
    /// When it came.
    pub at_ms: u64,
    pub entries: Arc<Vec<Entry>>,
}

impl Copy {
    pub fn is_good(&self, now: u64) -> bool {
        now < self.at_ms + ms(self.sheet.source.good_for())
    }
}

/// All times are in milliseconds since 1970.
#[derive(Clone, Default)]
struct Book {
    asked: HashMap<Source, u64>,
    not_before: HashMap<Source, u64>,
    copies: Vec<Copy>,
    /// Until when each site is left alone, whatever the clock of the computer says. Not written
    /// down: it is worked out anew at the start.
    rests: HashMap<Source, Instant>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written<L> {
    asked_ms: HashMap<Source, u64>,
    not_before_ms: HashMap<Source, u64>,
    lists: Vec<L>,
}

#[derive(Serialize)]
struct List<'a> {
    source: Source,
    band: Option<&'a str>,
    at_ms: u64,
    entries: &'a [Entry],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnedList {
    source: Source,
    band: Option<String>,
    at_ms: u64,
    entries: Vec<Entry>,
}

impl Book {
    fn read(data: &Path) -> anyhow::Result<Self> {
        let file = match File::open(data.join(FILE)) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut text = Vec::new();
        file.take(2 * LARGEST as u64).read_to_end(&mut text)?;
        ensure!(text.len() < 2 * LARGEST, "it is far too large");
        let Written { asked_ms, not_before_ms, lists } = serde_json::from_slice::<Written<OwnedList>>(&text)?;
        let copies = lists.into_iter().filter_map(|OwnedList { source, band, at_ms, mut entries }| {
            let band = band.map(|band| receiverbook::known(&band).ok_or(())).transpose().ok()?;
            // What may be reached can be stricter now than when it was written.
            entries.retain(|e| e.place.address().is_ok() && e.place.id == e.place.site_id());
            Some(Copy { sheet: Sheet { source, band }, at_ms, entries: Arc::new(entries) })
        });
        Ok(Self { asked: asked_ms, not_before: not_before_ms, copies: copies.collect(), rests: HashMap::new() })
    }

    fn json(&self) -> serde_json::Result<Vec<u8>> {
        let lists = self.copies.iter().map(|copy| List {
            source: copy.sheet.source,
            band: copy.sheet.band,
            at_ms: copy.at_ms,
            entries: &copy.entries,
        });
        serde_json::to_vec(&Written {
            asked_ms: self.asked.clone(),
            not_before_ms: self.not_before.clone(),
            lists: lists.collect(),
        })
    }

    /// How long each site is left alone from the start on. The clock may have been wrong: what
    /// was asked later than now, was asked now.
    fn begin(&mut self, now: Now) {
        for (source, at) in &self.asked {
            self.rests.insert(
                *source,
                now.at + Duration::from_millis(ms(BETWEEN).saturating_sub(now.ms.saturating_sub(*at))),
            );
        }
        for (source, at) in &self.not_before {
            let rest = Duration::from_millis(at.saturating_sub(now.ms)).min(LONGEST);
            rest_until(&mut self.rests, *source, now.at + rest);
        }
    }

    /// For how long a site is left alone from now on, by both clocks. A time that can't be right
    /// says nothing here, and `rests` has it.
    fn left(&self, source: Source, now: Now) -> Duration {
        let asked = self.asked.get(&source).filter(|at| **at <= now.ms);
        let asked = asked.map_or(0, |at| (at + ms(BETWEEN)).saturating_sub(now.ms));
        let refused = self.not_before.get(&source).map_or(0, |at| at.saturating_sub(now.ms));
        let refused = if refused <= ms(LONGEST) { refused } else { 0 };
        let rest = self.rests.get(&source).map_or(Duration::ZERO, |until| until.saturating_duration_since(now.at));
        rest.max(Duration::from_millis(asked.max(refused)))
    }

    /// Forget what is too old. Here, too, what comes later than now, is now.
    fn tidy(&mut self, now: u64) {
        self.copies.iter_mut().for_each(|copy| copy.at_ms = now.min(copy.at_ms));
        self.copies.retain(|copy| now < copy.at_ms + ms(OLDEST));
    }

    fn add(&mut self, new: Copy) {
        let source = new.sheet.source;
        self.copies.retain(|copy| copy.sheet != new.sheet);
        self.copies.push(new);
        while self.copies.iter().filter(|copy| copy.sheet.source == source).count() > source.most_copies() {
            self.drop_oldest(|copy| copy.sheet.source == source);
        }
    }

    fn drop_oldest(&mut self, of: impl Fn(&Copy) -> bool) {
        let all = self.copies.iter().enumerate().filter(|(_, copy)| of(copy));
        if let Some((n, _)) = all.min_by_key(|(_, copy)| copy.at_ms) {
            self.copies.remove(n);
        }
    }
}

pub struct Store {
    data: PathBuf,
    book: Mutex<Book>,
    /// Held while the file is written, and `book` never is.
    writing: Mutex<()>,
}

impl Store {
    /// A damaged file is as if every site had just been asked.
    pub fn open(data: &Path, now: Now) -> Self {
        let mut book = Book::read(data).unwrap_or_else(|e| {
            tracing::warn!(
                "cannot read {}, so the lists of receivers are fetched anew: {e:#}",
                data.join(FILE).display()
            );
            let asked = HashMap::from([(Source::Receiverbook, now.ms), (Source::Linkfanel, now.ms)]);
            Book { asked, ..Book::default() }
        });
        book.begin(now);
        book.tidy(now.ms);
        Self { data: data.into(), book: Mutex::new(book), writing: Mutex::default() }
    }

    pub fn copy(&self, sheet: Sheet, now: Now) -> Option<Copy> {
        let mut book = lock(&self.book);
        book.tidy(now.ms);
        book.copies.iter().find(|copy| copy.sheet == sheet).cloned()
    }

    /// For how long a site may not be asked yet.
    pub fn left(&self, source: Source, now: Now) -> Duration {
        lock(&self.book).left(source, now)
    }

    /// Write down that a site is asked now. If this fails it must not be. Waits for the disk.
    pub fn will_ask(&self, source: Source, now: Now) -> anyhow::Result<()> {
        let _writing = lock(&self.writing);
        let mut book = lock(&self.book).clone();
        book.tidy(now.ms);
        book.asked.insert(source, now.ms);
        rest_until(&mut book.rests, source, now.at + BETWEEN);
        self.write(&mut book)?;
        *lock(&self.book) = book;
        Ok(())
    }

    /// Keep what came. Waits for the disk.
    pub fn came(&self, sheet: Sheet, entries: Vec<Entry>, now: Now) {
        self.change(now, |book| book.add(Copy { sheet, at_ms: now.ms, entries: Arc::new(entries) }));
    }

    /// The site said no, and for how long if it said that. Waits for the disk.
    pub fn refused(&self, source: Source, rest: Option<Duration>, now: Now) {
        let rest = rest.unwrap_or_default().clamp(AFTER_NO, LONGEST);
        self.change(now, |book| {
            book.not_before.insert(source, now.ms + ms(rest));
            rest_until(&mut book.rests, source, now.at + rest);
        });
    }

    /// Counts even if it can't be written.
    fn change(&self, now: Now, change: impl FnOnce(&mut Book)) {
        let _writing = lock(&self.writing);
        let mut book = lock(&self.book).clone();
        book.tidy(now.ms);
        change(&mut book);
        if let Err(e) = self.write(&mut book) {
            tracing::error!("cannot keep the lists of receivers: {e:#}");
        }
        *lock(&self.book) = book;
    }

    fn write(&self, book: &mut Book) -> anyhow::Result<()> {
        let mut json = book.json()?;
        while json.len() > LARGEST && !book.copies.is_empty() {
            book.drop_oldest(|_| true);
            json = book.json()?;
        }
        files::replace(&self.data, FILE, &json).context("the lists of receivers")
    }

    pub fn find(&self, id: &str, now: Now) -> Option<Entry> {
        let mut book = lock(&self.book);
        book.tidy(now.ms);
        book.copies.iter().flat_map(|copy| copy.entries.iter()).find(|entry| entry.place.id == id).cloned()
    }
}

fn rest_until(rests: &mut HashMap<Source, Instant>, source: Source, until: Instant) {
    let rest = rests.entry(source).or_insert(until);
    *rest = until.max(*rest);
}

fn ms(time: Duration) -> u64 {
    time.as_millis() as u64
}
