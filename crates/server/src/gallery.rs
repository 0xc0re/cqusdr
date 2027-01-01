//! Received pictures and recordings, kept in `DIR/gallery` until there is no
//! more room, or they are older than the days they are kept. Each has a file
//! with its content and a small one that describes it. The second is written
//! last, so after a crash whatever lacks it is swept up. What has one that can't
//! be read stays, but is not shown. File names are numbers made here; nothing
//! from outside ends up in one.

pub mod pictures;
pub mod serve;

use crate::{files, hub::now_ms, lock};
use anyhow::{Context, ensure};
use cq_decoders::recorder::Take;
use cq_proto::{Epoch, Mode, Role, privacy::Topic};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
    },
};

const MOST: usize = 5000;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// What listeners' own decoders draw may take only this part of the room, or
/// a visitor could push out everything else.
const ASKED_PART: u64 = 10;
/// A description is far smaller.
const LONGEST_NOTE: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "GalleryKind"))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Picture,
    Recording,
}

impl Kind {
    fn ending(self) -> &'static str {
        match self {
            Kind::Picture => "png",
            Kind::Recording => "wav",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    #[serde(default)]
    pub id: u64,
    pub kind: Kind,
    pub decoder: String,
    pub freq_hz: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    pub at_ms: u64,
    pub seconds: f32,
    /// Of a picture.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub bytes: u64,
    pub topic: Topic,
    /// Drawn because a listener had the decoder open, not because it always runs.
    #[serde(default)]
    pub asked: bool,
    /// Received on a band that is only for the owner, and so only for them as well.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

impl Item {
    /// Recordings are for the owner whatever their topic says.
    pub fn allows(&self, role: Role) -> bool {
        role == Role::Owner
            || self.topic.default_visibility().allows(role) && self.kind != Kind::Recording && !self.hidden
    }

    /// Which of two twins stays. What the station received itself never makes
    /// way for what a listener asked for, or a visitor could take it away.
    fn beats(&self, twin: &Item) -> bool {
        if self.asked == twin.asked { self.height > twin.height } else { twin.asked }
    }

    /// The same picture, received a second time.
    fn is_twin(&self, other: &Item) -> bool {
        let end = |i: &Item| i.at_ms + (i.seconds.max(0.0) * 1000.0) as u64;
        self.kind == Kind::Picture
            && other.kind == Kind::Picture
            && self.decoder == other.decoder
            && (self.freq_hz - other.freq_hz).abs() < 1500.0
            && self.at_ms < end(other)
            && other.at_ms < end(self)
    }
}

#[derive(Default)]
pub struct Gallery {
    dir: PathBuf,
    /// In bytes.
    limit: u64,
    /// How long pictures and recordings are kept, or 0 for good.
    days: [AtomicU32; 2],
    /// Of the newest item.
    last: AtomicU64,
    clock: Option<fn() -> u64>,
    /// The oldest first.
    items: Mutex<Vec<Item>>,
}

impl Gallery {
    pub fn open(dir: &Path, limit: u64) -> anyhow::Result<Self> {
        Self::open_with(dir, limit, now_ms)
    }

    /// Everything goes after so many days, and none of it if that is 0.
    pub fn for_days(self, days: u32) -> Self {
        Self { days: [days, days].map(AtomicU32::new), ..self }
    }

    /// The same for one kind from now on. What is older goes with the next tidying.
    pub fn keep_for(&self, kind: Kind, days: u32) {
        self.days[kind as usize].store(days, Relaxed);
    }

    fn open_with(dir: &Path, limit: u64, clock: fn() -> u64) -> anyhow::Result<Self> {
        // Recordings hold what people said, so nobody else on this computer may look in.
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .with_context(|| format!("cannot close {} to others", dir.display()))?;
        let (mut items, mut contents, mut unread) = (Vec::new(), Vec::new(), Vec::new());
        for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
            let entry = entry?;
            let name = entry.file_name();
            // Anything else here is not ours.
            let Some((number, ending)) = name.to_str().and_then(|n| n.split_once('.')) else { continue };
            let Some(id) = number.parse::<u64>().ok().filter(|id| id.to_string() == number) else { continue };
            match ending {
                "json" => match read(dir, id) {
                    Note::Good(item) => items.push(item),
                    Note::Alone => contents.push((id, "json")),
                    Note::Unread(why) => unread.push((id, why)),
                },
                "png" => contents.push((id, "png")),
                "wav" => contents.push((id, "wav")),
                "json.new" | "png.new" | "wav.new" => sweep(&entry.path()),
                _ => {}
            }
        }
        for (id, why) in &unread {
            let place = dir.join(format!("{id}.json"));
            tracing::warn!("{} can't be read, so that item is not shown. Its files stay: {why}", place.display());
        }
        let others = contents.iter().map(|(id, _)| *id).chain(unread.iter().map(|(id, _)| *id));
        let last = items.iter().map(|i: &Item| i.id).chain(others).max().unwrap_or(0);
        items.sort_by_key(|i| i.id);
        for (id, ending) in contents {
            let known = items.binary_search_by_key(&id, |i| i.id).is_ok_and(|n| items[n].kind.ending() == ending);
            if !known && !unread.iter().any(|(other, _)| *other == id) {
                sweep(&dir.join(format!("{id}.{ending}")));
            }
        }
        Ok(Self {
            dir: dir.into(),
            limit,
            days: Default::default(),
            last: AtomicU64::new(last),
            clock: Some(clock),
            items: Mutex::new(items),
        })
    }

    /// Whether anything new is kept.
    pub fn keeps(&self) -> bool {
        self.limit > 0
    }

    pub fn limit(&self) -> u64 {
        self.limit
    }

    /// 0 for as long as there is room.
    pub fn days(&self, kind: Kind) -> u32 {
        self.days[kind as usize].load(Relaxed)
    }

    /// How many there are of a kind, and the bytes they take.
    pub fn size(&self, kind: Kind) -> (u64, u64) {
        let items = lock(&self.items);
        items.iter().filter(|i| i.kind == kind).fold((0, 0), |(count, bytes), i| (count + 1, bytes + i.bytes))
    }

    pub fn used(&self) -> u64 {
        lock(&self.items).iter().map(|i| i.bytes).sum()
    }

    /// The newest first, of those before `before` that this role may see and that are `wanted`.
    pub fn list(&self, role: Role, before: u64, most: usize, wanted: impl Fn(&Item) -> bool) -> Vec<Item> {
        let items = lock(&self.items);
        let mine = items.iter().rev().filter(|i| i.id < before && i.allows(role) && wanted(i));
        mine.take(most).cloned().collect()
    }

    /// The item and where its content is, if this role may have it.
    pub fn find(&self, role: Role, id: u64) -> Option<(Item, PathBuf)> {
        let item = lock(&self.items).iter().find(|i| i.id == id && i.allows(role)).cloned()?;
        let path = self.content(&item);
        Some((item, path))
    }

    pub fn add_recording(&self, take: &Take, freq_hz: f64, mode: Mode, epoch: &Epoch) {
        self.add(
            Item {
                id: 0,
                kind: Kind::Recording,
                decoder: cq_decoders::recorder::ID.into(),
                freq_hz,
                mode: Some(mode),
                at_ms: epoch.time_ms(take.at.sample),
                seconds: take.seconds,
                width: 0,
                height: 0,
                bytes: 0,
                topic: Topic::PrivateSpeech,
                asked: false,
                hidden: false,
            },
            &take.wav,
        );
    }

    /// Whether it was kept. Trouble with the disk is reported and costs only this item.
    pub fn add(&self, mut item: Item, content: &[u8]) -> bool {
        item.bytes = content.len() as u64;
        if item.bytes > self.room(&item) {
            return false;
        }
        let has_better = |items: &[Item], item: &Item| items.iter().any(|i| i.is_twin(item) && !item.beats(i));
        if has_better(&lock(&self.items), &item) {
            return false;
        }
        item.id = self.next_id();
        if let Err(e) = self.write(&item, content) {
            tracing::error!("cannot keep something in the gallery: {e:#}");
            self.sweep_item(&item);
            return false;
        }
        let gone = {
            let mut items = lock(&self.items);
            // Another may have come while this one was written.
            if has_better(&items, &item) {
                drop(items);
                self.sweep_item(&item);
                return false;
            }
            // Two may be written at the same time and arrive in either order.
            let at = items.partition_point(|i| i.id < item.id);
            items.insert(at, item.clone());
            let mut gone: Vec<Item> = items.extract_if(.., |i| i.id != item.id && i.is_twin(&item)).collect();
            gone.extend(make_room(&mut items, self.limit / ASKED_PART, |i| i.asked));
            gone.extend(make_room(&mut items, self.limit, |_| true));
            gone
        };
        gone.iter().for_each(|i| self.sweep_item(i));
        true
    }

    /// The time in milliseconds, or one more than the last. Counting would tell
    /// visitors how many recordings lie between two pictures.
    fn next_id(&self) -> u64 {
        let now = self.clock.map_or(0, |clock| clock());
        self.last.fetch_max(now.saturating_sub(1), Relaxed);
        self.last.fetch_add(1, Relaxed) + 1
    }

    /// Take away what is too old, and what has no room since the owner gave it less.
    /// Called now and then, because nothing new may come for a long time.
    pub fn tidy(&self, now_ms: u64) {
        let oldest = |kind| match self.days(kind) {
            0 => 0,
            days => now_ms.saturating_sub(u64::from(days) * DAY_MS),
        };
        let oldest = [Kind::Picture, Kind::Recording].map(oldest);
        let gone = {
            let mut items = lock(&self.items);
            let mut gone: Vec<Item> = items.extract_if(.., |i| i.at_ms < oldest[i.kind as usize]).collect();
            if self.keeps() {
                gone.extend(make_room(&mut items, self.limit, |_| true));
            }
            gone
        };
        gone.iter().for_each(|i| self.sweep_item(i));
    }

    /// Take everything of this kind away for good.
    pub fn clear(&self, kind: Kind) {
        let gone: Vec<Item> = lock(&self.items).extract_if(.., |i| i.kind == kind).collect();
        gone.iter().for_each(|i| self.sweep_item(i));
    }

    /// Take these away for good.
    pub fn remove(&self, ids: &[u64]) {
        let gone: Vec<Item> = lock(&self.items).extract_if(.., |i| ids.contains(&i.id)).collect();
        gone.iter().for_each(|i| self.sweep_item(i));
    }

    fn room(&self, item: &Item) -> u64 {
        if item.asked { self.limit / ASKED_PART } else { self.limit }
    }

    fn content(&self, item: &Item) -> PathBuf {
        self.dir.join(format!("{}.{}", item.id, item.kind.ending()))
    }

    fn write(&self, item: &Item, content: &[u8]) -> anyhow::Result<()> {
        files::replace(&self.dir, &format!("{}.{}", item.id, item.kind.ending()), content)?;
        files::replace(&self.dir, &format!("{}.json", item.id), &serde_json::to_vec(item)?)
    }

    fn sweep_item(&self, item: &Item) {
        let ending = item.kind.ending();
        // The description first: without it the rest is swept up at the next start.
        for name in ["json", ending, "json.new", &format!("{ending}.new")] {
            sweep(&self.dir.join(format!("{}.{name}", item.id)));
        }
    }
}

/// Take out the oldest of `some` until they fit.
fn make_room(items: &mut Vec<Item>, limit: u64, some: impl Fn(&Item) -> bool) -> Vec<Item> {
    let mut used: u64 = items.iter().filter(|i| some(i)).map(|i| i.bytes).sum();
    let mut count = items.len();
    let too_much = |i: &mut Item| {
        let goes = some(i) && (used > limit || count > MOST);
        if goes {
            used -= i.bytes;
            count -= 1;
        }
        goes
    };
    items.extract_if(.., too_much).collect()
}

/// What a description turns out to be.
enum Note {
    Good(Item),
    /// What it describes is gone.
    Alone,
    /// Damaged, from a newer version, or the disk has trouble.
    Unread(anyhow::Error),
}

/// Read a description and check it against its content.
fn read(dir: &Path, id: u64) -> Note {
    let is_there = |ending: &str| fs::exists(dir.join(format!("{id}.{ending}"))).unwrap_or(true);
    if ![Kind::Picture, Kind::Recording].iter().any(|kind| is_there(kind.ending())) {
        return Note::Alone;
    }
    match read_whole(dir, id) {
        Ok(item) => Note::Good(item),
        Err(why) => Note::Unread(why),
    }
}

fn read_whole(dir: &Path, id: u64) -> anyhow::Result<Item> {
    let path = dir.join(format!("{id}.json"));
    ensure!(fs::metadata(&path)?.len() <= LONGEST_NOTE, "it is too long");
    let mut item: Item = serde_json::from_slice(&fs::read(&path)?)?;
    item.id = id;
    item.bytes = fs::metadata(dir.join(format!("{id}.{}", item.kind.ending())))?.len();
    if item.kind == Kind::Recording {
        item.topic = Topic::PrivateSpeech;
    }
    Ok(item)
}

fn sweep(path: &Path) {
    if let Err(e) = fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("cannot remove {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(at_s: u64, height: u32) -> Item {
        Item {
            id: 0,
            kind: Kind::Picture,
            decoder: "sstv".into(),
            freq_hz: 14_230_000.0,
            mode: None,
            at_ms: at_s * 1000,
            seconds: 10.0,
            width: 320,
            height,
            bytes: 0,
            topic: Topic::HamContact,
            asked: false,
            hidden: false,
        }
    }
    fn recording(at_s: u64) -> Item {
        Item { kind: Kind::Recording, decoder: "recorder".into(), topic: Topic::PrivateSpeech, ..picture(at_s, 0) }
    }
    /// Numbered from one, which is easier to read.
    fn open(dir: &Path, limit: u64) -> anyhow::Result<Gallery> {
        Gallery::open_with(dir, limit, || 0)
    }
    #[test]
    fn numbers_tell_when_and_not_how_many() {
        let dir = tempfile::tempdir().expect("a folder");
        let g = Gallery::open_with(dir.path(), 1000, || 5000).expect("opens");
        assert!(g.add(picture(0, 240), b"one") && g.add(recording(100), b"sound"));
        assert_eq!(all(&g, Role::Owner), [5001, 5000], "never twice");
        let g = Gallery::open_with(dir.path(), 1000, || 9000).expect("opens");
        assert!(g.add(picture(200, 240), b"new"));
        assert_eq!(all(&g, Role::Visitor), [9000, 5000]);
    }
    fn all(g: &Gallery, role: Role) -> Vec<u64> {
        g.list(role, u64::MAX, 100, |_| true).iter().map(|i| i.id).collect()
    }
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .expect("there")
            .map(|e| e.expect("fine").file_name().into_string().expect("plain"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn it_survives_a_restart_and_a_crash() {
        let dir = tempfile::tempdir().expect("a folder");
        let g = open(dir.path(), 1000).expect("opens");
        assert!(g.add(picture(0, 240), b"one") && g.add(recording(100), b"sound"));
        drop(g);
        // A crash between the two files, one while writing, a damaged description, one without
        // its content, and a stranger's file.
        fs::write(dir.path().join("7.png"), b"half").expect("writes");
        fs::write(dir.path().join("8.json.new"), b"{").expect("writes");
        fs::write(dir.path().join("9.json"), b"{\"kind\":").expect("writes");
        fs::write(dir.path().join("9.wav"), b"sound").expect("writes");
        fs::write(dir.path().join("6.json"), b"{\"kind\":").expect("writes");
        fs::write(dir.path().join("notes.txt"), b"mine").expect("writes");
        let g = open(dir.path(), 1000).expect("opens");
        assert_eq!(all(&g, Role::Owner), [2, 1]);
        assert_eq!(names(dir.path()), ["1.json", "1.png", "2.json", "2.wav", "9.json", "9.wav", "notes.txt"]);
        assert_eq!(g.used(), 8);
        assert!(g.add(picture(200, 240), b"new"));
        assert_eq!(all(&g, Role::Owner)[0], 10, "numbers are never used twice");
        // Its content is gone.
        fs::remove_file(dir.path().join("1.png")).expect("there");
        assert_eq!(all(&open(dir.path(), 1000).expect("opens"), Role::Owner), [10, 2]);
    }

    #[test]
    fn what_a_newer_version_wrote_is_still_there_for_it() {
        let dir = tempfile::tempdir().expect("a folder");
        assert!(open(dir.path(), 1000).expect("opens").add(recording(0), b"sound"));
        let note = dir.path().join("1.json");
        let ours = fs::read_to_string(&note).expect("kept");
        fs::write(&note, ours.replacen('{', r#"{"from_later":1,"#, 1)).expect("written");
        let g = open(dir.path(), 1000).expect("opens");
        assert!(all(&g, Role::Owner).is_empty() && g.used() == 0);
        assert!(g.add(recording(100), b"new"));
        assert_eq!(all(&g, Role::Owner), [2], "its number is taken");
        assert_eq!(fs::read(dir.path().join("1.wav")).expect("kept"), b"sound");
        fs::write(&note, ours).expect("written");
        assert_eq!(all(&open(dir.path(), 1000).expect("opens"), Role::Owner), [2, 1]);
    }

    #[test]
    fn there_are_never_more_than_so_many() {
        let dir = tempfile::tempdir().expect("a folder");
        let g = open(dir.path(), u64::MAX).expect("opens");
        // Writing that many files would take long, and only their number counts.
        let old = |n: usize| Item { id: n as u64 + 1, asked: n == 7, ..picture(n as u64 * 100, 240) };
        *lock(&g.items) = (0..MOST).map(old).collect();
        g.last.store(MOST as u64, Relaxed);
        let ids = || lock(&g.items).iter().map(|i| i.id).collect::<Vec<_>>();
        assert!(g.add(picture(MOST as u64 * 100, 240), b"new"));
        assert!(ids().len() == MOST && !ids().contains(&8), "what a listener asked for goes first");
        assert!(g.add(picture(MOST as u64 * 200, 240), b"newer"));
        assert!(ids().len() == MOST && ids()[0] == 2, "then the oldest");
    }

    #[test]
    fn recordings_are_for_the_owner_whatever_is_written_beside_them() {
        let dir = tempfile::tempdir().expect("a folder");
        let g = open(dir.path(), 1000).expect("opens");
        g.add(Item { topic: Topic::PublicSpeech, ..recording(0) }, b"sound");
        g.add(picture(0, 240), b"picture");
        for g in [&g, &open(dir.path(), 1000).expect("opens")] {
            assert_eq!((all(g, Role::Visitor), all(g, Role::Owner)), (vec![2], vec![2, 1]));
            assert!(g.find(Role::Visitor, 1).is_none() && g.find(Role::Owner, 1).is_some());
        }
        let again = open(dir.path(), 1000).expect("opens");
        assert_eq!(again.find(Role::Owner, 1).expect("kept").0.topic, Topic::PrivateSpeech);
    }

    #[test]
    fn the_oldest_go_first_and_visitors_push_out_only_their_own() {
        let dir = tempfile::tempdir().expect("a folder");
        let g = open(dir.path(), 100).expect("opens");
        for n in 0..5 {
            assert!(g.add(picture(n * 100, 240), &[0; 30]));
        }
        assert_eq!((all(&g, Role::Owner), g.used()), (vec![5, 4, 3], 90));
        for n in 10..15 {
            assert!(g.add(Item { asked: true, ..picture(n * 100, 240) }, &[0; 6]));
        }
        assert_eq!(all(&g, Role::Owner), [10, 5, 4, 3]);
        assert!(!g.add(Item { asked: true, ..picture(9000, 240) }, &[0; 11]), "too large for a visitor");
        assert!(!g.add(picture(9000, 240), &[0; 101]));
        g.remove(&[4, 77]);
        assert_eq!(all(&g, Role::Owner), [10, 5, 3]);
        assert_eq!(names(dir.path()).len(), 6);
    }

    #[test]
    fn a_picture_received_twice_is_kept_once() {
        let dir = tempfile::tempdir().expect("a folder");
        let g = open(dir.path(), 1000).expect("opens");
        assert!(g.add(picture(3, 100), b"late"));
        assert!(!g.add(Item { freq_hz: 14_230_400.0, ..picture(5, 90) }, b"later"));
        assert!(g.add(picture(0, 240), b"whole"), "the better one replaces it");
        assert!(g.add(Item { freq_hz: 14_233_000.0, ..picture(0, 90) }, b"a neighbor"));
        assert_eq!(all(&g, Role::Owner), [3, 2]);
        // Someone who talks longer than one recording goes on in the next.
        assert!(g.add(recording(50), b"first") && g.add(recording(60), b"second"));
    }

    #[test]
    fn what_a_visitor_asked_for_never_replaces_what_the_station_received() {
        let dir = tempfile::tempdir().expect("a folder");
        let g = open(dir.path(), 1000).expect("opens");
        let asked = |at_s, height| Item { asked: true, ..picture(at_s, height) };
        assert!(g.add(picture(0, 100), b"ours"));
        assert!(!g.add(asked(1, 240), b"taller"));
        assert_eq!(all(&g, Role::Owner), [1]);
        // Nor does it stand in the way.
        assert!(g.add(asked(100, 240), b"theirs") && g.add(picture(101, 90), b"ours"));
        assert_eq!(all(&g, Role::Owner), [3, 1]);
        assert!(g.add(asked(200, 90), b"part") && g.add(asked(201, 240), b"whole"));
        assert_eq!(all(&g, Role::Owner), [5, 3, 1]);
    }

    #[test]
    fn others_on_the_computer_cannot_look_in() {
        let dir = tempfile::tempdir().expect("a folder");
        let inside = dir.path().join("gallery");
        fs::create_dir(&inside).expect("made");
        fs::set_permissions(&inside, fs::Permissions::from_mode(0o755)).expect("open to all");
        assert!(open(&inside, 1000).expect("opens").add(recording(0), b"sound"));
        let mode = |p: &Path| fs::metadata(p).expect("there").permissions().mode() & 0o777;
        assert_eq!((mode(&inside), mode(&inside.join("1.wav")), mode(&inside.join("1.json"))), (0o700, 0o600, 0o600));
    }

    #[test]
    fn everything_goes_after_its_days_also_when_nothing_new_comes() {
        let dir = tempfile::tempdir().expect("a folder");
        let g = open(dir.path(), 1000).expect("opens").for_days(30);
        let day = DAY_MS / 1000;
        assert!(
            g.add(picture(0, 240), b"old") && g.add(recording(day), b"said") && g.add(picture(9 * day, 240), b"new")
        );
        g.tidy(30 * DAY_MS);
        assert_eq!(all(&g, Role::Owner), [3, 2, 1], "on the last day they are still there");
        g.tidy(32 * DAY_MS);
        assert_eq!((all(&g, Role::Owner), names(dir.path())), (vec![3], vec!["3.json".into(), "3.png".into()]));
        // For as long as there is room, if the owner wants that. With less of it the oldest go at once.
        let g = open(dir.path(), 1000).expect("opens").for_days(0);
        g.tidy(u64::MAX);
        assert_eq!(all(&g, Role::Owner), [3]);
        assert!(g.add(picture(10 * day, 240), b"newer"));
        let g = open(dir.path(), 5).expect("opens");
        g.tidy(0);
        assert_eq!((all(&g, Role::Owner), names(dir.path()).len()), (vec![4], 2));
    }

    #[test]
    fn nothing_is_kept_without_room() {
        let dir = tempfile::tempdir().expect("a folder");
        open(dir.path(), 100).expect("opens").add(picture(0, 240), b"old");
        let g = open(dir.path(), 0).expect("opens");
        assert!(!g.keeps() && !g.add(picture(100, 240), b"new"));
        assert_eq!(all(&g, Role::Visitor), [1], "what is there stays");
    }
}
