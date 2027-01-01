//! What helpers did with their rights, for the owner to read: when, who and what. No chat texts,
//! and of an address only as much as helpers see themselves.

use crate::{chat, files, hub::Hub, lock, settings};
use anyhow::Context;
use axum::{
    Json,
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const FILE: &str = "deeds.json";
/// Those that matter most and the others have room of their own, so that nobody can bury a block
/// under bookmarks.
const MOST_GRAVE: usize = 600;
const MOST_OTHERS: usize = 400;
const MOST: usize = MOST_GRAVE + MOST_OTHERS;
/// What somebody does again so soon is one entry with how often.
const TOGETHER_MS: u64 = 5 * 60 * 1000;
/// Whoever writes them: names in them come from helpers.
const LONGEST: usize = 300;
const DAYS: u64 = 30;
const KEPT_MS: u64 = DAYS * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "DeedKind"))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Ended,
    Blocked,
    /// A chat message was removed.
    Unsaid,
    LetIn,
    Band,
    Bookmarks,
    /// From a version that knows more of them than this one.
    #[default]
    #[serde(other)]
    Other,
}

impl Kind {
    fn is_grave(self) -> bool {
        !matches!(self, Kind::LetIn | Kind::Band | Kind::Bookmarks)
    }

    /// For several that had to become one and were not about the same.
    fn several(self) -> &'static str {
        match self {
            Kind::Ended => "Ended connections",
            Kind::Blocked => "Blocked addresses",
            Kind::Unsaid => "Removed a chat message",
            Kind::LetIn => "Let addresses in again",
            Kind::Band => "Chose bands without a vote",
            Kind::Bookmarks => "Changed bookmarks for everyone",
            Kind::Other => "Did something else",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Deed {
    /// The last time, if it was more than once.
    pub at_ms: u64,
    pub who: String,
    #[serde(default)]
    pub kind: Kind,
    pub what: String,
    #[serde(default = "once")]
    pub times: u32,
}

fn once() -> u32 {
    1
}

impl Deed {
    /// Whom or what it is about, without for how long.
    fn about(&self) -> &str {
        match self.kind {
            Kind::Blocked => self.what.split(" for ").next().unwrap_or_default(),
            _ => &self.what,
        }
    }
}

pub struct Deeds {
    kept: Mutex<Kept>,
    /// Held until they are written down, so that nobody else waits for the disk.
    writing: Mutex<()>,
    dir: PathBuf,
}

struct Kept {
    /// Oldest first.
    deeds: VecDeque<Deed>,
    /// Whether the file has all of them.
    is_written: bool,
}

impl Deeds {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        let deeds = match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).with_context(|| format!("mistake in {}", path.display()))?,
            Err(e) if e.kind() == ErrorKind::NotFound => VecDeque::new(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let kept = Mutex::new(Kept { deeds, is_written: true });
        Ok(Self { kept, writing: Mutex::default(), dir: dir.into() })
    }

    /// Remember it, without waiting for the disk. True when somebody has to call [`Self::write`],
    /// and false while that is still to come for one before it.
    pub fn note(&self, who: &str, kind: Kind, what: &str, now_ms: u64) -> bool {
        let mut deed = Deed { at_ms: now_ms, who: who.into(), kind, what: chat::tidy(what, LONGEST), times: 1 };
        let mut kept = lock(&self.kept);
        let same = |d: &Deed| {
            now_ms.saturating_sub(d.at_ms) < TOGETHER_MS && (&d.who, d.kind, &d.what) == (&deed.who, kind, &deed.what)
        };
        let before = kept.deeds.iter().rposition(same).and_then(|n| kept.deeds.remove(n));
        deed.times = before.map_or(1, |d| d.times.saturating_add(1));
        kept.deeds.push_back(deed);
        make_room(&mut kept.deeds, true, MOST_GRAVE);
        make_room(&mut kept.deeds, false, MOST_OTHERS);
        std::mem::replace(&mut kept.is_written, false)
    }

    /// Write down what isn't yet. What can't be written now is tried again by [`Self::tidy`].
    pub fn write(&self) {
        let _one = lock(&self.writing);
        let text = {
            let mut kept = lock(&self.kept);
            if kept.is_written {
                return;
            }
            // Before it is: what comes meanwhile isn't in this one.
            kept.is_written = true;
            serde_json::to_vec(&kept.deeds)
        };
        if let Err(e) = text.map_err(Into::into).and_then(|text| files::replace(&self.dir, FILE, &text)) {
            lock(&self.kept).is_written = false;
            tracing::warn!("cannot write what helpers did: {e:#}");
        }
    }

    /// Called now and then: what is too old goes, from the disk as well.
    pub fn tidy(&self, now_ms: u64) {
        {
            let mut kept = lock(&self.kept);
            let before = kept.deeds.len();
            kept.deeds.retain(|d| is_kept(d, now_ms));
            kept.is_written &= kept.deeds.len() == before;
        }
        self.write();
    }

    /// The latest first.
    pub fn list(&self, now_ms: u64) -> Vec<Deed> {
        lock(&self.kept).deeds.iter().rev().filter(|d| is_kept(d, now_ms)).cloned().collect()
    }
}

/// Nothing is lost for want of room: of whoever has the most entries, two become one that says how often.
fn make_room(deeds: &mut VecDeque<Deed>, grave: bool, most: usize) {
    loop {
        let mut each: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut all = 0;
        for (n, deed) in deeds.iter().enumerate().filter(|(_, d)| d.kind.is_grave() == grave) {
            each.entry(&deed.who).or_default().push(n);
            all += 1;
        }
        if all <= most {
            return;
        }
        let Some(theirs) = each.into_values().max_by_key(Vec::len) else { return };
        let same = first_two(&theirs, |n| (deeds[n].kind, deeds[n].about()));
        match same.or_else(|| first_two(&theirs, |n| deeds[n].kind)) {
            Some((older, newer)) => {
                let (one, other) = (&deeds[older], &deeds[newer]);
                let times = one.times.saturating_add(other.times);
                let what = if one.what == other.what {
                    one.what.clone()
                } else if one.about() == other.about() {
                    one.about().into()
                } else {
                    one.kind.several().into()
                };
                (deeds[newer].what, deeds[newer].times) = (what, times);
                deeds.remove(older);
            }
            // So many people that nobody has two of a kind.
            None => {
                deeds.remove(theirs[0]);
            }
        }
    }
}

/// The earliest two that are alike.
fn first_two<K: std::hash::Hash + Eq>(all: &[usize], key: impl Fn(usize) -> K) -> Option<(usize, usize)> {
    let mut seen = HashMap::new();
    all.iter().find_map(|&n| Some((seen.insert(key(n), n)?, n)))
}

fn is_kept(deed: &Deed, now_ms: u64) -> bool {
    now_ms.saturating_sub(deed.at_ms) < KEPT_MS
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "DeedsAnswer"))]
pub(crate) struct Answer {
    /// The newest first.
    deeds: Vec<Deed>,
    /// How long they are kept.
    days: u64,
    /// And how many at most.
    most: usize,
}

/// For the owner only.
pub async fn show(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match settings::owner(&hub, &headers) {
        Ok(()) => {
            let deeds = hub.deeds.list(crate::hub::now_ms());
            Json(Answer { deeds, days: DAYS, most: MOST }).into_response()
        }
        Err(no) => no.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::others_go_on;

    fn whats(deeds: &Deeds, now_ms: u64) -> Vec<String> {
        deeds.list(now_ms).into_iter().map(|d| d.what).collect()
    }

    #[test]
    fn the_latest_thousand_of_thirty_days_outlive_a_restart() {
        let dir = tempfile::tempdir().expect("a folder");
        let deeds = Deeds::open(dir.path()).expect("opens");
        assert!(
            deeds.note("Ann", Kind::Band, "one", 1000) && !deeds.note("Ann", Kind::Band, "two", 2000),
            "written once"
        );
        deeds.write();
        let again = Deeds::open(dir.path()).expect("opens");
        assert_eq!(whats(&again, 2000), ["two", "one"]);
        assert_eq!(whats(&again, KEPT_MS + 1000), ["two"], "also before anybody tidied up");
        again.tidy(KEPT_MS + 1000);
        assert!(!fs::read_to_string(dir.path().join(FILE)).expect("there").contains("one"), "gone from the disk");
    }

    fn times(deeds: &Deeds, who: &str) -> u32 {
        deeds.list(0).iter().filter(|d| d.who == who).map(|d| d.times).sum()
    }

    #[test]
    fn repeats_become_one_entry_with_how_often() {
        let dir = tempfile::tempdir().expect("a folder");
        let deeds = Deeds::open(dir.path()).expect("opens");
        for (who, what, at) in [
            ("Ann", "80 m", 0),
            ("Ann", "40 m", 1),
            ("Bob", "80 m", 2),
            ("Ann", "80 m", 3),
            ("Ann", "80 m", TOGETHER_MS + 3),
        ] {
            deeds.note(who, Kind::Band, what, at);
        }
        let all: Vec<_> = deeds.list(0).into_iter().map(|d| (d.who, d.what, d.times, d.at_ms)).collect();
        let entry = |who: &str, what: &str, times, at| (who.to_string(), what.to_string(), times, at);
        let wanted = [
            entry("Ann", "80 m", 1, TOGETHER_MS + 3),
            entry("Ann", "80 m", 2, 3),
            entry("Bob", "80 m", 1, 2),
            entry("Ann", "40 m", 1, 1),
        ];
        assert_eq!(all, wanted);
    }

    #[test]
    fn nobody_pushes_out_what_matters() {
        let dir = tempfile::tempdir().expect("a folder");
        let deeds = Deeds::open(dir.path()).expect("opens");
        deeds.note("Bob", Kind::Ended, "Ended the connection of 203.0.x.x", 0);
        deeds.note("Bob", Kind::Bookmarks, "Net changed", 0);
        deeds.note("Ann", Kind::Blocked, "Blocked 203.0.x.x for good", 0);
        for n in 0..3000 {
            deeds.note("Ann", Kind::Bookmarks, &format!("{n} added"), 0);
        }
        // Their own address, over and over, for another time each time.
        for n in 0..2000 {
            deeds.note("Ann", Kind::Blocked, &format!("Blocked 198.51.x.x for {n} hours"), 0);
        }
        let all = whats(&deeds, 0);
        assert_eq!(all.len(), MOST);
        for kept in [
            "Ended the connection of 203.0.x.x",
            "Net changed",
            "Blocked 203.0.x.x for good",
            "2999 added",
            "Changed bookmarks for everyone",
            "Blocked 198.51.x.x for 1999 hours",
            "Blocked 198.51.x.x",
        ] {
            assert!(all.iter().any(|what| what == kept), "{kept}");
        }
        assert_eq!((times(&deeds, "Ann"), times(&deeds, "Bob")), (5001, 2), "none is forgotten");
        // Others still have room, and what they do doesn't cost anybody else.
        for n in 0..100 {
            deeds.note("Eve", Kind::Ended, &format!("Ended {n}"), 0);
        }
        let all = whats(&deeds, 0);
        assert!((0..100).all(|n| all.contains(&format!("Ended {n}"))) && all.len() == MOST);
    }

    #[test]
    fn whatever_is_noted_is_one_short_line() {
        let dir = tempfile::tempdir().expect("a folder");
        let deeds = Deeds::open(dir.path()).expect("opens");
        deeds.note("Ann", Kind::Bookmarks, &format!("a\n\u{202e}b\u{7}{}", "é".repeat(5000)), 0);
        let what = &whats(&deeds, 0)[0];
        assert!(what.starts_with("a bé") || what.starts_with("a b é"), "{what}");
        assert!(what.chars().count() <= LONGEST && !what.contains(char::is_control));
    }

    #[test]
    fn a_kind_from_a_later_version_is_read() {
        let dir = tempfile::tempdir().expect("a folder");
        let text = r#"[{"at_ms":1,"who":"Ann","kind":"flown","what":"x"},{"at_ms":1,"who":"Ann","what":"y"}]"#;
        fs::write(dir.path().join(FILE), text).expect("written");
        let all = Deeds::open(dir.path()).expect("opens").list(1);
        assert!(all.iter().all(|d| d.kind == Kind::Other && d.times == 1), "{all:?}");
    }

    #[test]
    fn nobody_waits_for_the_disk_and_what_failed_is_tried_again() {
        let dir = tempfile::tempdir().expect("a folder");
        let deeds = Arc::new(Deeds::open(dir.path()).expect("opens"));
        deeds.note("Ann", Kind::Band, "one", 0);
        let other = deeds.clone();
        others_go_on(move || assert!(other.note("Bob", Kind::Band, "meanwhile", 0)), || deeds.write());
        let on_disk = || whats(&Deeds::open(dir.path()).expect("opens"), 0);
        assert_eq!(on_disk(), ["one"]);
        let way = dir.path().join("deeds.json.new");
        fs::create_dir(&way).expect("something in the way");
        deeds.tidy(0);
        assert_eq!(on_disk(), ["one"]);
        fs::remove_dir(&way).expect("out of the way");
        deeds.tidy(0);
        assert_eq!(on_disk(), ["meanwhile", "one"]);
    }

    #[test]
    fn a_damaged_file_is_named() {
        let dir = tempfile::tempdir().expect("a folder");
        fs::write(dir.path().join(FILE), "[{").expect("written");
        let why = format!("{:#}", Deeds::open(dir.path()).err().expect("refused"));
        assert!(why.contains(FILE), "{why}");
    }
}
