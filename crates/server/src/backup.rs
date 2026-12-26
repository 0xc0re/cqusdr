//! All settings and keys of a station in one file, to keep somewhere safe or to
//! move to another computer. It is a plain tar archive.

use crate::{
    config::Config,
    door::Rules,
    files::{self, LOCK},
    hub::now_ms,
    keeping,
    people::People,
    radios::Radios,
};
use anyhow::{Context, bail, ensure};
use std::{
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
/// someone who signed out.
const LEFT_OUT: [&str; 2] = [LOCK, "owner-sessions"];
const DEEPEST: usize = 4;
const MOST_FILES: usize = 100_000;
const LARGEST: u64 = 64 << 20;
const MOST_BYTES: u64 = 4 << 30;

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
    ensure!(dir.join("config.toml").is_file(), "there are no settings in {}", dir.display());
    if to == Path::new("-") {
        let (count, left) = pack(dir, None, io::stdout().lock())?;
        report(count, &left);
        return Ok(());
    }
    ensure!(overwrite || !to.exists(), "{} is there already; --overwrite replaces it", to.display());
    // Beside it first, so that a full disk doesn't cost the old one.
    let name = to.file_name().with_context(|| format!("{} is not a file", to.display()))?;
    let new = to.with_file_name(format!("{}.new", name.to_string_lossy()));
    let file = files::create(&new).with_context(|| format!("cannot write {}", new.display()))?;
    let itself = to.canonicalize().ok();
    let done = pack(dir, itself.as_deref(), &file).and_then(|done| {
        file.sync_all()?;
        fs::rename(&new, to).with_context(|| format!("cannot write {}", to.display()))?;
        Ok(done)
    });
    let (count, left) = done.inspect_err(|_| drop(fs::remove_file(&new)))?;
    report(count, &left);
    Ok(())
}

fn report(count: usize, left: &[String]) {
    eprintln!("Kept {count} files. Whoever has this backup can sign in as the owner, so keep it safe.");
    if !left.is_empty() {
        eprintln!("Left out: {}.", left.join(", "));
    }
}

fn pack(dir: &Path, not: Option<&Path>, to: impl Write) -> anyhow::Result<(usize, Vec<String>)> {
    let (kept, left) = listed(dir, not)?;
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
    for path in &kept {
        let content = fs::read(dir.join(path)).with_context(|| format!("cannot read {}", path.display()))?;
        add(path, &content)?;
    }
    archive.into_inner()?.flush()?;
    Ok((kept.len(), left))
}

/// Puts the settings of a backup in place. What was there goes into a folder of its own.
pub fn restore(from: &Path, dir: &Path, overwrite: bool) -> anyhow::Result<()> {
    let _ours = files::claim(dir)?;
    let (mut old, _) = listed(dir, from.canonicalize().ok().as_deref())?;
    old.retain(|p| p.components().count() == 1);
    old.extend(FOLDERS.iter().map(PathBuf::from).filter(|f| dir.join(f).exists()));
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
        if !old.is_empty() {
            let aside = dir.join(format!("before-restore-{}", now_ms() / 1000));
            private_folder(&aside)?;
            for path in &old {
                fs::rename(dir.join(path), aside.join(path))
                    .with_context(|| format!("cannot put {} aside", path.display()))?;
            }
            eprintln!("The settings that were there are in {}.", aside.display());
        }
        // Another station's sessions, or older ones of this.
        let _ = fs::remove_file(dir.join("owner-sessions"));
        for entry in fs::read_dir(&new)? {
            let entry = entry?;
            fs::rename(entry.path(), dir.join(entry.file_name()))?;
        }
        Ok(count)
    });
    let _ = fs::remove_dir_all(&new);
    eprintln!("Brought back {} files into {}.", done?, dir.display());
    Ok(())
}

fn private_folder(path: &Path) -> anyhow::Result<()> {
    let made = DirBuilder::new().mode(0o700).recursive(true).create(path);
    made.with_context(|| format!("cannot create {}", path.display()))
}

/// Someone may have changed the file on its way, so nothing in it decides where it goes.
fn unpack(from: impl Read, to: &Path) -> anyhow::Result<usize> {
    let mut archive = Archive::new(from.take(MOST_BYTES));
    let (mut count, mut marked) = (0, false);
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
        count += 1;
    }
    ensure!(marked && count > 0, "there is nothing in it");
    Ok(count)
}

/// Whether `write` could have put this there.
fn belongs(path: &Path) -> bool {
    let parts: Vec<_> = path.components().collect();
    let plain = parts.iter().all(|p| matches!(p, Component::Normal(_)));
    let name = |n: usize| parts[n].as_os_str().to_string_lossy();
    match parts.len() {
        0 => false,
        1 => plain && !LEFT_OUT.contains(&&*name(0)) && !FOLDERS.contains(&&*name(0)),
        n => plain && n <= DEEPEST && FOLDERS.contains(&&*name(0)),
    }
}

/// Better to find out now than when the server doesn't start.
fn check(dir: &Path) -> anyhow::Result<()> {
    let read = |name: &str| match fs::read_to_string(dir.join(name)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {name}")),
    };
    let Some(config) = read("config.toml")? else { bail!("it has no settings in it") };
    Config::parse(&config).context("mistake in its config.toml")?;
    if let Some(radios) = read("radios.toml")? {
        Radios::parse(&radios).context("mistake in its radios.toml")?;
    }
    People::open(dir)?;
    Rules::open(dir)?;
    keeping::check(dir)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};

    fn station() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a folder");
        Config::load(dir.path()).expect("settings");
        Radios::default().save(dir.path()).expect("radios");
        for (name, text) in [
            ("owner-key", "k"),
            ("station-secrets.toml", "s"),
            ("owner-sessions", "x"),
            ("people.json", r#"{"people":[]}"#),
            ("door.json", "{}"),
            ("countries.bin", "lands"),
            ("page-key", "p"),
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
            "countries.bin",
            "page-key",
            "themes/wood/theme.json",
        ] {
            let read = |dir: &Path| fs::read(dir.join(name)).expect(name);
            assert_eq!(read(old.path()), read(new.path()), "{name}");
            assert_eq!(mode(&new.path().join(name)), 0o600, "{name}");
        }
        assert!(new.path().join("map/7-1-2.bin").exists());
        for name in ["owner-sessions", "gallery", "bin", "radios.toml.new", "backup.tar", MARK, "restore.new"] {
            assert!(!new.path().join(name).exists(), "{name}");
        }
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
        assert_eq!(fs::read_to_string(new.path().join("owner-key")).expect("there"), "k");
        assert!(!new.path().join("bookmarks.toml").exists() && !new.path().join("owner-sessions").exists());
        assert!(new.path().join("gallery/1.png").exists(), "what is no setting stays");
        let aside = fs::read_dir(new.path()).expect("reads").filter_map(Result::ok);
        let aside = aside.map(|e| e.path()).find(|p| p.to_string_lossy().contains("before-restore")).expect("kept");
        assert_eq!(fs::read_to_string(aside.join("owner-key")).expect("there"), "other");
        assert_eq!(mode(&aside), 0o700);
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
}
