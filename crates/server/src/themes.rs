//! Window themes from `DATA/themes`, one folder each with its description and
//! its pictures. They are kept in memory, so no visitor's request reaches the disk.

use crate::{
    files,
    http::KEEP,
    hub::{Hub, NotSaved},
    lock, settings,
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use cq_etheme::{Imported, Theme, import};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::ErrorKind,
    path::{self, PathBuf},
    sync::{Arc, Mutex},
};

const DESCRIPTION: &str = "theme.json";
/// What older versions called it. It holds the same data.
const OLD_DESCRIPTION: &str = "theme.js";
/// A theme on its way in. No name of a theme has a dot.
const NEW: &str = ".new";
/// Added to the name of the one it takes the place of, for a moment.
const ASIDE: &str = ".old";
const MOST_THEMES: usize = 60;
const MOST_UPLOAD: usize = 20 << 20;
const MOST_FILE: u64 = 4 << 20;
/// All files of all themes.
const MOST_BYTES: usize = 64 << 20;

/// In the menu, "plain" is having no theme.
const PLAIN: &str = "plain";

pub struct Themes {
    folder: PathBuf,
    all: Mutex<BTreeMap<String, Arc<Kept>>>,
    /// Reading a theme takes memory, so one at a time.
    reading: Arc<tokio::sync::Mutex<()>>,
}

struct Kept {
    name: String,
    /// Other for other content, so browsers can keep what they have.
    version: String,
    /// Shared with whoever is loading one, so slow readers cost no memory.
    files: HashMap<String, Bytes>,
}

/// A line of the menu.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ThemeOffer"))]
pub struct Offer {
    slug: String,
    name: String,
    version: String,
}

impl Kept {
    fn new(theme: &Theme, pictures: impl IntoIterator<Item = (String, Vec<u8>)>) -> anyhow::Result<Self> {
        let mut files: HashMap<_, Bytes> = pictures.into_iter().map(|(name, p)| (name, p.into())).collect();
        files.insert(DESCRIPTION.into(), serde_json::to_vec(theme)?.into());
        // `open` takes nothing larger, so it would be gone after a restart.
        anyhow::ensure!(files.values().all(|f| f.len() as u64 <= MOST_FILE), "a file is too large");
        let mut names: Vec<_> = files.keys().collect();
        names.sort();
        let hash = names.iter().fold(Sha256::new(), |h, n| h.chain_update(Sha256::digest(&files[*n])));
        let version = hash.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect();
        Ok(Self { name: theme.name.clone(), version, files })
    }

    fn size(&self) -> usize {
        self.files.values().map(Bytes::len).sum()
    }

    fn open(folder: &path::Path) -> anyhow::Result<Self> {
        let read = |name: &str| -> anyhow::Result<Vec<u8>> {
            let path = folder.join(name);
            let about = path.metadata()?;
            anyhow::ensure!(about.is_file() && about.len() <= MOST_FILE, "{name} is too big");
            Ok(fs::read(path)?)
        };
        let theme = Theme::read(&read(DESCRIPTION).or_else(|_| read(OLD_DESCRIPTION))?)?;
        let mut pictures = HashMap::new();
        for picture in theme.pictures() {
            // Its place stays empty without one.
            match read(&picture.0) {
                Ok(bytes) if bytes.starts_with(b"\x89PNG") => drop(pictures.insert(picture.0.clone(), bytes)),
                _ => tracing::warn!("cannot use {} in {}", picture.0, folder.display()),
            }
        }
        Self::new(&theme, pictures)
    }
}

impl Themes {
    /// A missing folder is fine: the page then has its plain look only.
    pub fn open(data: &path::Path) -> Self {
        let folder = data.join("themes");
        tidy_up(&folder);
        let (mut all, mut size) = (BTreeMap::new(), 0);
        let mut found: Vec<_> = fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
        found.sort();
        for path in found {
            let Some(slug) = path.file_name().and_then(|n| n.to_str()).filter(|n| is_slug(n)) else { continue };
            match Kept::open(&path) {
                Ok(kept) if all.len() < MOST_THEMES && size + kept.size() <= MOST_BYTES => {
                    size += kept.size();
                    all.insert(slug.to_owned(), Arc::new(kept));
                }
                Ok(_) => tracing::warn!("left out {}: there are too many themes", path.display()),
                Err(e) => tracing::warn!("cannot use the theme in {}: {e}", path.display()),
            }
        }
        Self { folder, all: Mutex::new(all), reading: Arc::default() }
    }

    fn list(&self) -> Vec<Offer> {
        let all = lock(&self.all);
        let offer = |(slug, k): (&String, &Arc<Kept>)| Offer {
            slug: slug.clone(),
            name: k.name.clone(),
            version: k.version.clone(),
        };
        let mut list: Vec<_> = all.iter().map(offer).collect();
        list.sort_by_key(|o| o.name.to_lowercase());
        list
    }

    /// Keeps a theme, in place of one with the same name. Also gives what the owner should know.
    fn add(&self, Imported { theme, mut pictures, mut notes }: Imported) -> Result<(String, Vec<String>), NotSaved> {
        let before = pictures.len();
        pictures.retain(|_, p| p.len() as u64 <= MOST_FILE);
        match before - pictures.len() {
            0 => {}
            1 => notes.push("1 picture is too large. Its place stays empty.".into()),
            n => notes.push(format!("{n} pictures are too large. Their places stay empty.")),
        }
        let kept =
            Kept::new(&theme, pictures).map_err(|e| NotSaved::Mistake(format!("That theme can't be used: {e}.")))?;
        let mut all = lock(&self.all);
        let slug = free_slug(&all, &theme.name);
        if all.contains_key(&slug) {
            notes.push("It took the place of the one with the same name.".into());
        }
        let others = || all.iter().filter(|(s, _)| **s != slug);
        if others().count() >= MOST_THEMES || others().map(|(_, k)| k.size()).sum::<usize>() + kept.size() > MOST_BYTES
        {
            return Err(NotSaved::Mistake("There is no room for another theme. Remove one first.".into()));
        }
        self.write(&slug, &kept).map_err(|e| {
            tracing::error!("cannot write the theme {slug}: {e}");
            NotSaved::Failed
        })?;
        all.insert(slug.clone(), Arc::new(kept));
        Ok((slug, notes))
    }

    fn write(&self, slug: &str, kept: &Kept) -> anyhow::Result<()> {
        let new = self.folder.join(NEW);
        clear(&new)?;
        fs::create_dir_all(&new)?;
        for (name, bytes) in &kept.files {
            files::replace(&new, name, bytes)?;
        }
        fs::File::open(&new)?.sync_all()?;
        // At every moment one of the two is complete; `tidy_up` finds it after a power cut.
        let (place, aside) = (self.folder.join(slug), self.folder.join(format!("{slug}{ASIDE}")));
        clear(&aside)?;
        if place.exists() {
            fs::rename(&place, &aside)?;
        }
        if let Err(e) = fs::rename(&new, &place) {
            let _ = fs::rename(&aside, &place);
            return Err(e.into());
        }
        fs::File::open(&self.folder)?.sync_all()?;
        Ok(clear(&aside)?)
    }

    fn remove(&self, slug: &str) -> Result<(), NotSaved> {
        let mut all = lock(&self.all);
        // Only a name from the list gets as far as the disk.
        if all.contains_key(slug) {
            clear(&self.folder.join(slug)).map_err(|e| {
                tracing::error!("cannot remove the theme {slug}: {e}");
                NotSaved::Failed
            })?;
            all.remove(slug);
        }
        Ok(())
    }
}

/// Undo what a power cut left half done.
fn tidy_up(folder: &path::Path) {
    let _ = clear(&folder.join(NEW));
    for path in fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()) {
        let name = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(ASIDE));
        let Some(slug) = name.filter(|n| is_slug(n)) else { continue };
        let place = folder.join(slug);
        let done = if place.exists() { clear(&path) } else { fs::rename(&path, &place) };
        if let Err(e) = done {
            tracing::warn!("cannot tidy up {}: {e}", path.display());
        }
    }
}

/// Where a theme goes: over the one with the same name, or to a place of its own.
fn free_slug(all: &BTreeMap<String, Arc<Kept>>, name: &str) -> String {
    let slug = slug(name);
    let free = |s: &String| all.get(s).is_none_or(|k| k.name == name);
    let numbered = (2..).map(|n| format!("{slug}-{n}"));
    // There are never more themes than numbers.
    std::iter::once(slug.clone()).chain(numbered).find(free).unwrap_or(slug)
}

fn clear(folder: &path::Path) -> std::io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn is_slug(name: &str) -> bool {
    (1..=60).contains(&name.len())
        && name != PLAIN
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The name of a theme's folder, also its part of an address.
fn slug(name: &str) -> String {
    let words: Vec<_> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    match words.join("-").to_lowercase() {
        slug if slug.is_empty() || slug == PLAIN => format!("theme-{slug}").trim_end_matches('-').into(),
        slug => slug,
    }
}

/// What to call a theme, from the name of its file. The file itself doesn't say.
fn title(file: &str) -> String {
    let name = cq_etheme::tidy_name(file);
    let endings = [".etheme", ".tar.gz", ".tgz"];
    let ending = endings.iter().find(|e| name.to_ascii_lowercase().ends_with(*e));
    name[..name.len() - ending.map_or(0, |e| e.len())].trim().into()
}

/// For everyone, so without asking who it is.
pub async fn list(State(hub): State<Arc<Hub>>) -> Response {
    Json(hub.themes.list()).into_response()
}

#[derive(Deserialize)]
pub struct Upload {
    /// The name of the file.
    #[serde(default)]
    name: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ThemeUploaded"))]
pub(crate) struct Uploaded {
    slug: String,
    /// What could not be taken over.
    notes: Vec<String>,
    themes: Vec<Offer>,
}

pub async fn upload(State(hub): State<Arc<Hub>>, Query(Upload { name }): Query<Upload>, request: Request) -> Response {
    let body = match settings::body(&hub, request, MOST_UPLOAD).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let one = hub.themes.reading.clone().lock_owned().await;
    let kept = hub.clone();
    let done = tokio::task::spawn_blocking(move || {
        // Held until it is really done, even when nobody waits for it any more.
        let _one = one;
        let imported = import(&body, &title(&name)).map_err(|e| NotSaved::Mistake(e.to_string()))?;
        kept.themes.add(imported)
    });
    settings::answer(done.await.unwrap_or(Err(NotSaved::Failed)))
        .unwrap_or_else(|(slug, notes)| Json(Uploaded { slug, notes, themes: hub.themes.list() }).into_response())
}

pub async fn remove(State(hub): State<Arc<Hub>>, Path(slug): Path<String>, request: Request) -> Response {
    if let Err(no) = settings::body(&hub, request, 0).await {
        return no.into_response();
    }
    let done = settings::aside(&hub, move |hub| hub.themes.remove(&slug)).await;
    settings::answer(done).unwrap_or_else(|()| Json(hub.themes.list()).into_response())
}

#[derive(Deserialize)]
pub struct Asked {
    #[serde(default)]
    v: String,
}

/// `v` is the version from the list; what is asked for by it may be kept for good.
pub async fn file(
    State(hub): State<Arc<Hub>>,
    Path((slug, file)): Path<(String, String)>,
    Query(Asked { v }): Query<Asked>,
) -> Response {
    let theme = lock(&hub.themes.all).get(&slug).cloned();
    let Some((theme, bytes)) = theme.as_ref().and_then(|t| Some((t, t.files.get(&file)?))) else {
        return (StatusCode::NOT_FOUND, "There is nothing here.").into_response();
    };
    let kind = if file == DESCRIPTION { "application/json" } else { "image/png" };
    let keep = if v == theme.version { KEEP } else { "no-store" };
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, keep)], bytes.clone()).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = r##"(window.CQ_THEMES ??= {})["old"] = {"name": "Old <one>", "borders": {"left": 4, "right": 4, "top": 20, "bottom": 4},
        "widgets": {"dialog": {"normal": {"img": ["w.png", 1, 1, 1, 1], "size": [9, 9], "bg": "#101010", "ink": "#ffe1c8", "contrast": 14}},
        "knob": {"normal": {"bg": "#f2d857", "ink": "#0c1012", "contrast": 13.4}}}, "title": {"color": "#ffffff", "effect": "none"}, "parts": []};"##;

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().expect("a folder")
    }

    #[test]
    fn folders_of_older_versions_still_work() {
        let data = folder();
        let old = data.path().join("themes/old");
        fs::create_dir_all(&old).expect("a folder");
        fs::create_dir_all(data.path().join("themes/broken")).expect("a folder");
        for (name, content) in [("theme.js", OLD.as_bytes()), ("w.png", b"\x89PNG"), ("notes.txt", b"secret")] {
            fs::write(old.join(name), content).expect("a file");
        }
        let themes = Themes::open(data.path());
        let list = themes.list();
        assert_eq!((list.len(), list[0].slug.as_str(), list[0].name.as_str()), (1, "old", "Old <one>"));
        let all = lock(&themes.all);
        let mut files: Vec<_> = all["old"].files.keys().map(String::as_str).collect();
        files.sort_unstable();
        assert_eq!(files, ["theme.json", "w.png"], "data and pictures only");
        assert!(Themes::open(path::Path::new("/nowhere")).list().is_empty());
    }

    fn theme(name: &str, picture: usize) -> Imported {
        let theme = Theme { name: name.into(), ..Theme::read(OLD.as_bytes()).expect("a theme") };
        let bytes = [&b"\x89PNG"[..], &vec![7; picture]].concat();
        Imported { theme, pictures: [("w.png".to_owned(), bytes)].into(), notes: Vec::new() }
    }

    #[test]
    fn what_is_kept_is_there_after_a_restart() {
        let data = folder();
        let themes = Themes::open(data.path());
        let (slug, notes) = themes.add(theme("Big", MOST_FILE as usize)).expect("kept");
        assert!(slug == "big" && notes == ["1 picture is too large. Its place stays empty."]);
        assert_eq!(themes.add(theme("青", 10)).expect("kept"), ("theme".into(), vec![]));
        assert_eq!(themes.add(theme("赤", 10)).expect("kept").0, "theme-2", "another name is another theme");
        let (slug, notes) = themes.add(theme("青", 20)).expect("kept");
        assert!(slug == "theme" && notes.len() == 1, "{notes:?}");
        let again = Themes::open(data.path());
        assert_eq!(again.list(), themes.list());
        let (all, now) = (lock(&again.all), lock(&themes.all));
        assert!(all.iter().all(|(slug, k)| k.files == now[slug].files) && all["theme"].files["w.png"].len() == 24);
    }

    #[test]
    fn there_is_room_for_so_many_themes_and_bytes() {
        let data = folder();
        let themes = Themes::open(data.path());
        let kept = |size: usize| {
            let files = [("w.png".to_owned(), Bytes::from(vec![0; size]))].into();
            Arc::new(Kept { name: "Big".into(), version: String::new(), files })
        };
        let refused = |themes: &Themes| {
            let new = themes.add(theme("New", 10));
            assert!(matches!(&new, Err(NotSaved::Mistake(why)) if why.contains("no room")), "{new:?}");
            assert!(!data.path().join("themes/new").exists());
        };
        lock(&themes.all).insert("big".into(), kept(MOST_BYTES));
        refused(&themes);
        assert_eq!(themes.add(theme("Big", 10)).expect("in its own place").0, "big");
        assert!(themes.add(theme("New", 10)).is_ok());
        themes.remove("new").expect("removed");

        // On the disk too, where someone may have put more.
        let big = data.path().join("themes/big");
        for n in 0..MOST_THEMES {
            let place = data.path().join(format!("themes/a{n}"));
            fs::create_dir(&place).expect("made");
            fs::copy(big.join(DESCRIPTION), place.join(DESCRIPTION)).expect("copied");
        }
        let themes = Themes::open(data.path());
        assert_eq!(themes.list().len(), MOST_THEMES);
        refused(&themes);
        themes.remove("a0").expect("removed");
        assert!(themes.add(theme("New", 10)).is_ok());
    }

    #[test]
    fn a_power_cut_loses_no_theme() {
        let data = folder();
        Themes::open(data.path()).add(theme("One", 10)).expect("kept");
        let at = |name: &str| data.path().join("themes").join(name);
        // Cut after the old one was moved aside, with the new one half written.
        fs::rename(at("one"), at("one.old")).expect("moves");
        fs::create_dir(at(NEW)).expect("made");
        fs::write(at(NEW).join(DESCRIPTION), b"").expect("written");
        assert_eq!(Themes::open(data.path()).list().len(), 1);
        assert!(at("one").exists() && !at("one.old").exists() && !at(NEW).exists());
        // Cut before the old one was removed.
        fs::create_dir(at("one.old")).expect("made");
        assert_eq!(Themes::open(data.path()).list().len(), 1);
        assert!(!at("one.old").exists());
    }

    #[test]
    fn names_become_safe() {
        for (file, name, folder) in [
            ("OldE-Black.etheme", "OldE-Black", "olde-black"),
            ("e13.ETHEME", "e13", "e13"),
            ("../../x y.tar.gz", "../../x y", "x-y"),
            ("plain.etheme", "plain", "theme-plain"),
            ("Ünï.etheme", "Ünï", "n"),
            ("\u{202e}", "\u{202e}", "theme"),
        ] {
            assert_eq!(title(file), name);
            assert_eq!(slug(name), folder);
            assert!(is_slug(folder), "{folder}");
        }
        for bad in ["", ".new", "..", "a/b", "a b", PLAIN] {
            assert!(!is_slug(bad), "{bad}");
        }
    }
}
