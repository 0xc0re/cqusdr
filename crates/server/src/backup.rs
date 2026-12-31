//! All settings and keys of a station in one file, to keep somewhere safe or to
//! move to another computer. It is a plain tar archive. The command line writes and
//! brings back such files; the settings page can only save one.

pub mod serve;

use crate::{
    auth,
    blocked::Blocked,
    bookmarks,
    config::Config,
    deeds::Deeds,
    door::Rules,
    elsewhere::{
        directory,
        guests::Guests,
        list::List,
        never::{self, Never},
        registry,
    },
    files::{self, LOCK},
    hub::now_ms,
    keeping,
    markers::Markers,
    names::Names,
    people::People,
    radios::Radios,
    reports::station::{Secrets, Station},
    robots::{self, Robots},
    updates,
};
use anyhow::{Context, bail, ensure};
use std::{
    collections::BTreeSet,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
};
use tar::{Archive, Builder, EntryType, Header};

/// The first file in it, which says what it is.
const MARK: &str = "cqusdr-backup";
/// Folders with something the owner put there. The gallery is left out: it may be
/// many gigabytes, and what is in it is no setting.
const FOLDERS: [&str; 2] = ["themes", "map"];
/// Who is signed in now is no setting, and an old backup must not bring back
/// someone who signed out. Nor is when another site last refused us, and
/// what lists of others said can be asked again.
const LEFT_OUT: [&str; 5] = [LOCK, "owner-sessions", UNFINISHED, registry::FILE, directory::FILE];
/// There from before the first file of a restore is moved until after the last. It
/// names the folders, one a line, that hold what was there before.
const UNFINISHED: &str = "restore-unfinished";
/// What the server keeps in folders of its own, so no file may take their place.
const NOT_FILES: [&str; 4] = ["gallery", "heard", "tmp", updates::BEFORE];
const DEEPEST: usize = 4;
const MOST_FILES: usize = 100_000;
const LARGEST: u64 = 64 << 20;
const MOST_BYTES: u64 = 4 << 30;
/// Left on the disk for the station, when nobody watches how much a copy takes.
const SPARE: u64 = 100 << 20;
/// What the archive has around each file, at most.
const AROUND: u64 = 2048;

/// Every file to keep below `dir`, by its path from there, and what is left out.
fn listed(dir: &Path, not: Option<&Path>) -> anyhow::Result<(Vec<PathBuf>, Vec<String>)> {
    let (mut kept, mut left) = (Vec::new(), Vec::new());
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        let inside = dir.join(&folder);
        for entry in fs::read_dir(&inside).with_context(|| format!("cannot read {}", inside.display()))? {
            let entry = entry?;
            let (path, kind) = (folder.join(entry.file_name()), entry.file_type()?);
            let name = entry.file_name().to_string_lossy().into_owned();
            let top = folder.as_os_str().is_empty();
            if kind.is_symlink() {
                left.push(path.display().to_string());
            } else if kind.is_dir() {
                if !top || FOLDERS.contains(&name.as_str()) {
                    ensure!(path.components().count() < DEEPEST, "{} is too deep", inside.display());
                    folders.push(path);
                } else {
                    left.push(name);
                }
            } else if kind.is_file() && !name.ends_with(".new") && !(top && LEFT_OUT.contains(&name.as_str())) {
                if not.is_some_and(|not| entry.path().canonicalize().is_ok_and(|p| p == not)) {
                    continue; // the backup itself
                }
                if entry.metadata()?.len() > LARGEST {
                    left.push(path.display().to_string());
                } else {
                    kept.push(path);
                }
            }
        }
    }
    kept.sort();
    left.sort();
    Ok((kept, left))
}

/// Works while the server runs, because it replaces its files in one step.
pub fn write(dir: &Path, to: &Path, overwrite: bool) -> anyhow::Result<()> {
    is_whole(dir)?;
    ensure!(dir.join("config.toml").is_file(), "there are no settings in {}", dir.display());
    if to == Path::new("-") {
        let (kept, left) = listed(dir, None)?;
        pack(dir, &kept, io::stdout().lock())?;
        report(kept.len(), &left);
        return Ok(());
    }
    ensure!(overwrite || !to.exists(), "{} is there already; --overwrite replaces it", to.display());
    let (count, left) = into_file(dir, to, |_| Ok(()))?;
    report(count, &left);
    Ok(())
}

/// The same for the server itself, into a file that isn't there yet. It leaves room for the
/// station, and says which files are missing in it although they belong there.
pub fn write_quietly(dir: &Path, to: &Path) -> anyhow::Result<Vec<String>> {
    is_whole(dir)?;
    let (_, left) = into_file(dir, to, |kept| {
        let free = rustix::fs::statvfs(dir).ok().map(|s| s.f_bavail.saturating_mul(s.f_frsize));
        has_room(size_of(dir, kept), free)
    })?;
    to.parent().into_iter().for_each(on_disk);
    Ok(surprises(dir, left))
}

fn has_room(size: u64, free: Option<u64>) -> anyhow::Result<()> {
    let mb = |bytes: u64| bytes.div_ceil(1_000_000);
    let Some(free) = free.filter(|free| *free < size + SPARE) else { return Ok(()) };
    bail!(
        "there are {} MB free on the disk, and it takes {} MB with {} MB left for the station",
        free / 1_000_000,
        mb(size + SPARE),
        mb(SPARE)
    )
}

/// How much an archive of these can take.
fn size_of(dir: &Path, kept: &[PathBuf]) -> u64 {
    kept.iter().map(|path| fs::metadata(dir.join(path)).map_or(0, |m| m.len()) + AROUND).sum()
}

/// Whole folders, such as the gallery, are left out on purpose. These are not.
fn surprises(dir: &Path, mut left: Vec<String>) -> Vec<String> {
    left.retain(|name| !fs::symlink_metadata(dir.join(name)).is_ok_and(|m| m.is_dir()));
    left
}

fn into_file(
    dir: &Path,
    to: &Path,
    look: impl FnOnce(&[PathBuf]) -> anyhow::Result<()>,
) -> anyhow::Result<(usize, Vec<String>)> {
    // Beside it first, so that a full disk doesn't cost the old one.
    let name = to.file_name().with_context(|| format!("{} is not a file", to.display()))?;
    let new = to.with_file_name(format!("{}.new", name.to_string_lossy()));
    let file = files::create(&new).with_context(|| format!("cannot write {}", new.display()))?;
    let itself = to.canonicalize().ok();
    let done = listed(dir, itself.as_deref()).and_then(|(kept, left)| {
        look(&kept)?;
        pack(dir, &kept, &file)?;
        file.sync_all()?;
        fs::rename(&new, to).with_context(|| format!("cannot write {}", to.display()))?;
        Ok((kept.len(), left))
    });
    done.inspect_err(|_| drop(fs::remove_file(&new)))
}

fn report(count: usize, left: &[String]) {
    eprintln!("Kept {count} files. Whoever has this backup can sign in as the owner, so keep it safe.");
    if !left.is_empty() {
        eprintln!("Left out: {}.", left.join(", "));
    }
}

fn pack(dir: &Path, kept: &[PathBuf], to: impl Write) -> anyhow::Result<()> {
    let mut archive = Builder::new(to);
    let mut add = |path: &Path, content: &[u8]| {
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Regular);
        header.set_size(content.len() as u64);
        header.set_mode(0o600);
        header.set_mtime(now_ms() / 1000);
        archive.append_data(&mut header, path, content)
    };
    add(Path::new(MARK), format!("{}\n", env!("CARGO_PKG_VERSION")).as_bytes())?;
    for path in kept {
        let content = fs::read(dir.join(path)).with_context(|| format!("cannot read {}", path.display()))?;
        add(path, &content)?;
    }
    archive.into_inner()?.flush()?;
    Ok(())
}

fn unfinished(dir: &Path) -> anyhow::Result<Option<Vec<String>>> {
    let path = dir.join(UNFINISHED);
    match fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text.lines().map(str::to_owned).collect())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Fails after a restore that broke off. With half of its files a station would start
/// as a new one, with a new owner's key.
pub fn is_whole(dir: &Path) -> anyhow::Result<()> {
    let Some(aside) = unfinished(dir)? else { return Ok(()) };
    let before =
        if aside.is_empty() { String::new() } else { format!(" What was there before is in {}.", aside.join(" and ")) };
    bail!(
        "bringing back a backup into {} was not finished.{before} Do it again with --restore FILE --overwrite, \
         or put those files back yourself and delete {UNFINISHED}",
        dir.display()
    )
}

/// Puts the settings of a backup in place. What was there goes into a folder of its own.
pub fn restore(from: &Path, dir: &Path, overwrite: bool) -> anyhow::Result<()> {
    let _ours = files::claim(dir)?;
    let (mut old, _) = listed(dir, from.canonicalize().ok().as_deref())?;
    old.retain(|p| p.components().count() == 1);
    old.extend(FOLDERS.iter().map(PathBuf::from).filter(|f| dir.join(f).is_dir()));
    ensure!(
        overwrite || old.is_empty(),
        "{} has settings already; --overwrite puts them aside and brings back these",
        dir.display()
    );
    let new = dir.join("restore.new");
    match fs::remove_dir_all(&new) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            return Err(e).with_context(|| format!("cannot remove {}", new.display()));
        }
        _ => {}
    }
    private_folder(&new)?;
    let input: Box<dyn Read> = if from == Path::new("-") {
        Box::new(io::stdin().lock())
    } else {
        Box::new(File::open(from).with_context(|| format!("cannot read {}", from.display()))?)
    };
    let done = unpack(input, &new).and_then(|count| {
        check(&new)?;
        // Whoever asked not to be used, before the backup or after it, is still not used. One that
        // broke off before may have put that list aside.
        for folder in unfinished(dir)?.unwrap_or_default().iter().map(Path::new).chain([dir]) {
            never::join(folder, &new)?;
        }
        swap(dir, &new, &old)?;
        Ok(count)
    });
    let _ = fs::remove_dir_all(&new);
    eprintln!("Brought back {} files into {}.", done?, dir.display());
    Ok(())
}

/// Everything has been looked at by now, so that what can go wrong here is the disk or the power.
fn swap(dir: &Path, new: &Path, old: &[PathBuf]) -> anyhow::Result<()> {
    let names: Vec<_> = fs::read_dir(new)?.map(|e| Ok(e?.file_name())).collect::<io::Result<_>>()?;
    for name in names.iter().filter(|n| !old.iter().any(|o| o.as_os_str() == *n)) {
        ensure!(!dir.join(name).is_dir(), "{} is a folder here and a file in the backup", name.display());
    }
    // One that broke off before may have put aside what counts.
    let mut aside = unfinished(dir)?.unwrap_or_default();
    let folder = if old.is_empty() { None } else { Some(aside_folder(dir)?) };
    aside.extend(folder.iter().map(|f| f.display().to_string()));
    files::replace(dir, UNFINISHED, aside.join("\n").as_bytes())?;
    on_disk(dir);

    if let Some(folder) = &folder {
        for path in old {
            fs::rename(dir.join(path), folder.join(path))
                .with_context(|| format!("cannot put {} aside", path.display()))?;
        }
        on_disk(folder);
    }
    // Another station's sessions, or older ones of this.
    let _ = fs::remove_file(dir.join("owner-sessions"));
    for name in &names {
        fs::rename(new.join(name), dir.join(name)).with_context(|| format!("cannot bring back {}", name.display()))?;
    }
    on_disk(dir);
    fs::remove_file(dir.join(UNFINISHED))?;
    on_disk(dir);
    if !aside.is_empty() {
        eprintln!("The settings that were there are in {}.", aside.join(" and "));
    }
    Ok(())
}

/// A new one each time, or a second restore would write over what the first put aside.
fn aside_folder(dir: &Path) -> anyhow::Result<PathBuf> {
    let now = now_ms() / 1000;
    for number in now..now + 100 {
        let path = dir.join(format!("before-restore-{number}"));
        match DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).with_context(|| format!("cannot create {}", path.display())),
        }
    }
    bail!("there are too many folders before-restore-… in {}", dir.display())
}

/// Sees to it that names changed in a folder last through a power cut, where the disk can do that.
fn on_disk(folder: &Path) {
    let _ = File::open(folder).and_then(|f| f.sync_all());
}

fn private_folder(path: &Path) -> anyhow::Result<()> {
    let made = DirBuilder::new().mode(0o700).recursive(true).create(path);
    made.with_context(|| format!("cannot create {}", path.display()))
}

/// Someone may have changed the file on its way, so nothing in it decides where it goes.
fn unpack(from: impl Read, to: &Path) -> anyhow::Result<usize> {
    let mut archive = Archive::new(from.take(MOST_BYTES));
    let (mut count, mut marked, mut folders) = (0, false, BTreeSet::new());
    for entry in archive.entries().context("this is not a backup")? {
        let entry = entry.context("this is not a backup, or it is damaged")?;
        let path = entry.path().context("this is not a backup")?.into_owned();
        if !marked {
            ensure!(path == Path::new(MARK), "this is not a backup of cqusdr");
            marked = true;
            continue;
        }
        ensure!(entry.header().entry_type() == EntryType::Regular && belongs(&path), "it has something odd in it");
        ensure!(entry.size() <= LARGEST && count < MOST_FILES, "there is too much in it");
        let target = to.join(&path);
        if let Some(folder) = target.parent() {
            private_folder(folder)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&target)
            .with_context(|| format!("cannot write {}", target.display()))?;
        let (size, mut content) = (entry.size(), entry.take(LARGEST));
        ensure!(io::copy(&mut content, &mut file)? == size, "it ends too early");
        file.sync_all()?;
        folders.extend(path.ancestors().skip(1).map(|f| to.join(f)));
        count += 1;
    }
    ensure!(marked && count > 0, "there is nothing in it");
    folders.iter().for_each(|f| on_disk(f));
    Ok(count)
}

/// Whether `write` could have put this there.
fn belongs(path: &Path) -> bool {
    let parts: Vec<_> = path.components().collect();
    let plain = parts.iter().all(|p| matches!(p, Component::Normal(_)));
    let name = |n: usize| parts[n].as_os_str().to_string_lossy();
    match parts.len() {
        0 => false,
        1 => {
            let name = name(0);
            let known = [&LEFT_OUT[..], &FOLDERS, &NOT_FILES].concat();
            plain && !known.contains(&&*name) && !name.ends_with(".new") && !name.starts_with("before-restore-")
        }
        n => plain && n <= DEEPEST && FOLDERS.contains(&&*name(0)),
    }
}

/// Better to find out now than when the server doesn't start. Writes nothing.
pub(crate) fn check(dir: &Path) -> anyhow::Result<()> {
    let Some(config) = read(dir, "config.toml")? else { bail!("it has no settings in it") };
    Config::parse(&config).context("mistake in its config.toml")?;
    check_beside(dir)
}

fn read(dir: &Path, name: &str) -> anyhow::Result<Option<String>> {
    match fs::read_to_string(dir.join(name)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {name}")),
    }
}

/// All but `config.toml`, without which the server starts, too. Writes nothing.
pub(crate) fn check_beside(dir: &Path) -> anyhow::Result<()> {
    let read = |name| read(dir, name);
    if let Some(radios) = read("radios.toml")? {
        Radios::parse(&radios).context("mistake in its radios.toml")?;
    }
    People::open(dir)?;
    Rules::open(dir)?;
    keeping::check(dir)?;
    List::open(dir)?;
    Never::open(dir)?;
    Guests::open(dir)?;
    Station::open(dir)?;
    Secrets::open(dir)?;
    Markers::open(dir)?;
    Blocked::open(dir)?;
    Deeds::open(dir)?;
    Names::open(dir, bookmarks::open(dir)?)?;
    // These two make a new one if there is none, which is for the server to do.
    if read(auth::KEY_FILE)?.is_some() {
        auth::read_key(dir)?;
    }
    if read(robots::FILE)?.is_some() {
        Robots::open(dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};

    const OLD_KEY: &str = "kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk";

    fn station() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a folder");
        Config::load(dir.path()).expect("settings");
        Radios::default().save(dir.path()).expect("radios");
        for (name, text) in [
            ("owner-key", OLD_KEY),
            ("station-secrets.toml", ""),
            ("owner-sessions", "x"),
            ("people.json", r#"{"people":[]}"#),
            ("door.json", "{}"),
            ("deeds.json", r#"[{"at_ms":1,"who":"Ann","what":"Removed a chat message"}]"#),
            ("elsewhere.toml", "[[places]]\nname = \"Hill\"\nhost = \"receiver.example\"\n"),
            (
                "elsewhere-more.toml",
                "[[places]]\nname = \"Pond\"\nkind = \"kiwisdr\"\nhost = \"pond.receiver.example\"\n",
            ),
            ("elsewhere-never.toml", "hosts = [\"no.receiver.example\"]\n"),
            ("elsewhere-visitors.toml", "open = true\n"),
            (registry::FILE, "{}"),
            (directory::FILE, "{}"),
            ("countries.bin", "lands"),
            ("page-key", OLD_KEY),
            ("radios.toml.new", "half"),
            ("themes/wood/theme.json", "{}"),
            ("map/7-1-2.bin", "land"),
            ("gallery/1.png", "picture"),
            ("bin/program", "large"),
        ] {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().expect("a folder")).expect("made");
            fs::write(path, text).expect("written");
        }
        dir
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).expect("there").permissions().mode() & 0o777
    }

    #[test]
    fn everything_but_the_gallery_and_sessions_moves() {
        let (old, new) = (station(), tempfile::tempdir().expect("a folder"));
        let file = old.path().join("backup.tar"); // in the way of itself
        write(old.path(), &file, false).expect("written");
        assert!(write(old.path(), &file, false).is_err(), "it is there already");
        fs::set_permissions(&file, Permissions::from_mode(0o644)).expect("set");
        write(old.path(), &file, true).expect("replaced");
        assert_eq!(mode(&file), 0o600);

        restore(&file, new.path(), false).expect("restored");
        for name in [
            "config.toml",
            "radios.toml",
            "owner-key",
            "station-secrets.toml",
            "people.json",
            "door.json",
            "deeds.json",
            "elsewhere.toml",
            "elsewhere-more.toml",
            "elsewhere-never.toml",
            "elsewhere-visitors.toml",
            "countries.bin",
            "page-key",
            "themes/wood/theme.json",
        ] {
            let read = |dir: &Path| fs::read(dir.join(name)).expect(name);
            assert_eq!(read(old.path()), read(new.path()), "{name}");
            assert_eq!(mode(&new.path().join(name)), 0o600, "{name}");
        }
        assert!(new.path().join("map/7-1-2.bin").exists());
        let left = [
            "owner-sessions",
            registry::FILE,
            directory::FILE,
            "gallery",
            "bin",
            "radios.toml.new",
            "backup.tar",
            MARK,
            "restore.new",
        ];
        for name in left {
            assert!(!new.path().join(name).exists(), "{name}");
        }
    }

    #[test]
    fn a_copy_by_itself_leaves_room_for_the_station() {
        let dir = station();
        let to = dir.path().join(updates::BEFORE).join("a.tar");
        assert!(write_quietly(dir.path(), &to).is_err(), "there is no folder for it");
        fs::create_dir(dir.path().join(updates::BEFORE)).expect("made");
        assert_eq!(write_quietly(dir.path(), &to).expect("written"), Vec::<String>::new());
        let there = |name: &str| dir.path().join(updates::BEFORE).join(name).exists();
        assert!(there("a.tar") && !there("a.tar.new"));
        assert!(has_room(5_000_000, None).is_ok() && has_room(5_000_000, Some(5_000_000 + SPARE)).is_ok());
        let why = has_room(5_000_000, Some(3_999_999)).expect_err("too little").to_string();
        assert!(why.contains("3 MB free") && why.contains("takes 110 MB with 105 MB left"), "{why}");
        fs::remove_file(dir.path().join("owner-key")).expect("gone");
        std::os::unix::fs::symlink("page-key", dir.path().join("owner-key")).expect("a link");
        assert_eq!(write_quietly(dir.path(), &to).expect("written"), ["owner-key"]);
    }

    #[test]
    fn settings_are_only_replaced_when_asked_and_never_lost() {
        let (old, new) = (station(), station());
        let away = tempfile::tempdir().expect("a folder");
        let file = away.path().join("b.tar");
        write(old.path(), &file, false).expect("written");
        fs::write(new.path().join("owner-key"), "other").expect("written");
        fs::write(new.path().join("bookmarks.toml"), "mine").expect("written");
        assert!(restore(&file, new.path(), false).is_err());
        assert_eq!(fs::read_to_string(new.path().join("owner-key")).expect("there"), "other");

        let held = files::claim(new.path()).expect("free");
        let why = restore(&file, new.path(), true).expect_err("a server runs").to_string();
        assert!(why.contains("stop it first"), "{why}");
        drop(held);

        restore(&file, new.path(), true).expect("restored");
        assert_eq!(fs::read_to_string(new.path().join("owner-key")).expect("there"), OLD_KEY);
        assert!(!new.path().join("bookmarks.toml").exists() && !new.path().join("owner-sessions").exists());
        assert!(new.path().join("gallery/1.png").exists(), "what is no setting stays");
        let aside = fs::read_dir(new.path()).expect("reads").filter_map(Result::ok);
        let aside = aside.map(|e| e.path()).find(|p| p.to_string_lossy().contains("before-restore")).expect("kept");
        assert_eq!(fs::read_to_string(aside.join("owner-key")).expect("there"), "other");
        assert_eq!(mode(&aside), 0o700);
    }

    #[test]
    fn whoever_is_never_to_be_used_stays_so() {
        let (old, new) = (station(), station());
        let away = tempfile::tempdir().expect("a folder");
        let list = |dir: &Path, hosts: &str| {
            fs::write(dir.join(never::FILE), format!("hosts = [{hosts}]")).expect("written");
        };
        let has = |host: &str| Never::open(new.path()).expect("reads").has(host);
        list(old.path(), "\"then.example\"");
        let file = away.path().join("b.tar");
        write(old.path(), &file, false).expect("written");
        list(new.path(), "\"since.example\"");
        restore(&file, new.path(), true).expect("restored");
        assert!(has("then.example") && has("since.example"));
        assert_eq!(mode(&new.path().join(never::FILE)), 0o600);

        // From one made before there was such a list.
        fs::remove_file(old.path().join(never::FILE)).expect("gone");
        write(old.path(), &file, true).expect("written");
        restore(&file, new.path(), true).expect("restored");
        assert!(has("then.example") && has("since.example"));

        // The power went while the list was already aside.
        let aside = new.path().join("before-restore-1");
        fs::create_dir(&aside).expect("made");
        fs::rename(new.path().join(never::FILE), aside.join(never::FILE)).expect("moved");
        fs::write(new.path().join(UNFINISHED), aside.display().to_string()).expect("written");
        restore(&file, new.path(), true).expect("restored");
        assert!(has("then.example") && has("since.example"));

        // To lose it without a word would be worse than to stop.
        list(new.path(), "5");
        let why = format!("{:#}", restore(&file, new.path(), true).expect_err("a mistake"));
        assert!(why.contains(never::FILE) && new.path().join("owner-key").exists(), "{why}");
    }

    /// An archive as someone else could make it.
    fn made_up(files: &[(&str, EntryType, &str)]) -> Vec<u8> {
        let mut archive = Builder::new(Vec::new());
        for (path, kind, text) in files {
            let mut header = Header::new_gnu();
            header.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
            header.set_entry_type(*kind);
            header.set_size(text.len() as u64);
            if *kind == EntryType::Symlink {
                header.set_link_name("/etc").expect("fits");
            }
            header.set_cksum();
            archive.append(&header, text.as_bytes()).expect("added");
        }
        archive.into_inner().expect("made")
    }

    #[test]
    fn odd_archives_change_nothing() {
        let dir = tempfile::tempdir().expect("a folder");
        let data = dir.path().join("inner/data");
        let (mark, plain) = ((MARK, EntryType::Regular, "1"), EntryType::Regular);
        let config = include_str!("default-config.toml");
        let good = made_up(&[mark, ("config.toml", plain, config)]);
        for (name, bytes) in [
            ("no archive", b"hello".to_vec()),
            ("empty", Vec::new()),
            ("another archive", made_up(&[("config.toml", plain, config)])),
            ("only a mark", made_up(&[mark])),
            ("outside", made_up(&[mark, ("../evil", plain, "x"), ("config.toml", plain, config)])),
            ("a root", made_up(&[mark, ("/tmp/cqusdr-evil", plain, "x")])),
            ("a link", made_up(&[mark, ("themes", EntryType::Symlink, ""), ("themes/a", plain, "x")])),
            ("sessions", made_up(&[mark, ("owner-sessions", plain, "x"), ("config.toml", plain, config)])),
            ("another folder", made_up(&[mark, ("gallery/1.png", plain, "x"), ("config.toml", plain, config)])),
            ("twice", made_up(&[mark, ("config.toml", plain, config), ("config.toml", plain, config)])),
            ("odd people", made_up(&[mark, ("config.toml", plain, config), ("people.json", plain, "[]]")])),
            ("odd rules", made_up(&[mark, ("config.toml", plain, config), ("door.json", plain, "{")])),
            ("odd choices", made_up(&[mark, ("config.toml", plain, config), ("kept.toml", plain, "days = 3")])),
            ("odd bookmarks", made_up(&[mark, ("config.toml", plain, config), ("bookmarks.json", plain, "[")])),
            ("odd station", made_up(&[mark, ("config.toml", plain, config), ("station.toml", plain, "call = 5")])),
            ("odd secrets", made_up(&[mark, ("config.toml", plain, config), ("station-secrets.toml", plain, "[")])),
            ("odd markers", made_up(&[mark, ("config.toml", plain, config), ("markers.json", plain, "[")])),
            ("odd blocks", made_up(&[mark, ("config.toml", plain, config), ("blocked.json", plain, "[")])),
            ("odd places", made_up(&[mark, ("config.toml", plain, config), ("elsewhere.toml", plain, "places = 5")])),
            (
                "odd places of the newer kinds",
                made_up(&[mark, ("config.toml", plain, config), ("elsewhere-more.toml", plain, "places = 5")]),
            ),
            (
                "odd addresses",
                made_up(&[mark, ("config.toml", plain, config), ("elsewhere-never.toml", plain, "hosts = 5")]),
            ),
            ("odd guide", made_up(&[mark, ("config.toml", plain, config), ("guide.json", plain, "{")])),
            ("a short key", made_up(&[mark, ("config.toml", plain, config), ("owner-key", plain, "k")])),
            ("a short secret", made_up(&[mark, ("config.toml", plain, config), ("page-key", plain, "p")])),
            ("a file for a folder", made_up(&[mark, ("config.toml", plain, config), ("gallery", plain, "x")])),
            ("half a file", made_up(&[mark, ("config.toml", plain, config), ("a.new", plain, "x")])),
            ("the mark of a restore", made_up(&[mark, ("config.toml", plain, config), (UNFINISHED, plain, "x")])),
            ("a mistake", made_up(&[mark, ("config.toml", plain, "station = 5")])),
            ("cut off", good[..good.len() / 2].to_vec()),
        ] {
            let file = dir.path().join("odd.tar");
            fs::write(&file, bytes).expect("written");
            assert!(restore(&file, &data, false).is_err(), "{name}");
            let there: Vec<_> = fs::read_dir(&data).expect("reads").map(|e| e.expect("reads").file_name()).collect();
            assert_eq!(there, [LOCK], "{name}");
        }
        assert!(!dir.path().join("inner/evil").exists() && !Path::new("/tmp/cqusdr-evil").exists());
        fs::write(dir.path().join("good.tar"), good).expect("written");
        restore(&dir.path().join("good.tar"), &data, false).expect("the good one works");
    }

    #[test]
    fn a_file_never_takes_the_place_of_a_folder_here() {
        let new = station();
        let file = new.path().join("odd.tar");
        let config = include_str!("default-config.toml");
        let odd = [
            (MARK, EntryType::Regular, "1"),
            ("config.toml", EntryType::Regular, config),
            ("bin", EntryType::Regular, "x"),
        ];
        fs::write(&file, made_up(&odd)).expect("written");
        fs::write(new.path().join("owner-key"), "other").expect("written");
        assert!(restore(&file, new.path(), true).is_err());
        assert_eq!(fs::read_to_string(new.path().join("owner-key")).expect("there"), "other", "nothing was moved");
        assert_eq!(set_aside(new.path()).len(), 0);
        is_whole(new.path()).expect("it is as it was");
    }

    fn set_aside(dir: &Path) -> Vec<PathBuf> {
        let all = fs::read_dir(dir).expect("reads").map(|e| e.expect("reads").path());
        let mut found: Vec<_> = all.filter(|p| p.to_string_lossy().contains("before-restore-")).collect();
        found.sort();
        found
    }

    /// It breaks off after the first files went aside, as in a power cut: a folder that
    /// may not be written to can't be moved.
    #[test]
    fn a_restore_that_broke_off_is_noticed_and_can_be_done_again() {
        let (old, new) = (station(), station());
        let away = tempfile::tempdir().expect("a folder");
        let file = away.path().join("b.tar");
        write(old.path(), &file, false).expect("written");
        fs::write(new.path().join("owner-key"), "other").expect("written");
        let themes = new.path().join("themes");
        fs::set_permissions(&themes, Permissions::from_mode(0o500)).expect("set");
        if fs::rename(&themes, away.path().join("themes")).is_ok() {
            eprintln!("skipped: this user may move everything");
            return;
        }
        assert!(restore(&file, new.path(), true).is_err());
        assert!(!new.path().join("owner-key").exists(), "it broke off half way");
        let aside = set_aside(new.path());
        assert_eq!(aside.len(), 1);
        let why = is_whole(new.path()).expect_err("it is not whole").to_string();
        assert!(why.contains(&aside[0].display().to_string()), "{why}");
        let why = write(new.path(), &file, true).expect_err("half a station is no backup").to_string();
        assert!(why.contains("not finished"), "{why}");

        fs::set_permissions(&themes, Permissions::from_mode(0o700)).expect("set");
        restore(&file, new.path(), true).expect("done again");
        is_whole(new.path()).expect("whole");
        assert_eq!(fs::read_to_string(new.path().join("owner-key")).expect("there"), OLD_KEY);
        assert_eq!(fs::read_to_string(aside[0].join("owner-key")).expect("still there"), "other");
        assert_eq!(set_aside(new.path()).len(), 2);
    }
}
