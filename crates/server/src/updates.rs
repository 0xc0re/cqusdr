//! Another version of this program in the same data folder: before it changes anything there,
//! the settings are kept as they were. An older one that can't read them says how to go back.

use crate::{backup, dates::Date, files, hub::now_ms};
use anyhow::{Context, anyhow};
use std::{
    fs::{self, DirBuilder, Permissions},
    io::ErrorKind,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What it was built from, as far as `build.rs` could tell.
pub const COMMIT: Option<&str> = option_env!("CQ_COMMIT");
const BUILT_MS: Option<&str> = option_env!("CQ_BUILT_MS");

/// Holds the version that last worked with the settings.
const FILE: &str = "version";
/// The folder with the copies. No backup has it in it.
pub const BEFORE: &str = "before-updates";
const KEPT: usize = 3;
/// In the name of a copy when no file said the version, as before 0.2.0.
const UNKNOWN: &str = "unknown";

pub fn built_ms() -> Option<u64> {
    BUILT_MS?.parse().ok()
}

/// `cqusdr 0.2.0 (commit 1a2b3c4d5, built 2026-12-31)`
pub fn described() -> String {
    let commit = COMMIT.map(|c| format!("commit {c}"));
    let built = built_ms().map(|ms| format!("built {}", &Date::of(ms).iso()[..10]));
    let more: Vec<String> = commit.into_iter().chain(built).collect();
    if more.is_empty() { format!("cqusdr {VERSION}") } else { format!("cqusdr {VERSION} ({})", more.join(", ")) }
}

/// Whether this is the published image, which has fewer programs than one built with all decoders.
/// `Dockerfile` sets it there.
pub fn ready_made() -> bool {
    std::env::var_os("CQ_READY_MADE").is_some_and(|v| !v.is_empty())
}

/// What to type in the folder of `compose.yml` for an image with all programs, built there.
pub const BUILD_ALL: &str = "echo CQ_IMAGE=cqusdr >>.env && docker compose up --detach --build";

/// Of this version is the first image that was published. Who used Docker before has built one.
const FIRST_READY_MADE: [u32; 3] = [0, 3, 0];

/// What to say where the published image takes the place of one that was built by the owner.
pub fn fewer_programs(arrived: &Arrived, ready_made: bool) -> Option<String> {
    let Arrived::Changed { from, .. } = arrived else { return None };
    let before = from.as_deref().and_then(numbers).is_none_or(|v| v < FIRST_READY_MADE);
    (ready_made && before).then(|| {
        format!(
            "this is the ready-made image, and this station was built on its own computer before. Digital voice, digital \
             broadcasts and other modes whose programs it doesn't have are gone. The image from before is still there if nobody \
             removed it: to use it again, `echo CQ_IMAGE=cqusdr >>.env && docker compose up --detach`. To build this version \
             with all of them, `{BUILD_ALL}`"
        )
    })
}

/// What was found in the data folder.
#[derive(Debug, PartialEq)]
pub enum Arrived {
    /// No settings yet.
    New,
    Same,
    /// Another version was here before, if that is known, and where its settings are kept
    /// if that worked.
    Changed {
        from: Option<String>,
        kept: Option<PathBuf>,
    },
}

/// To be called with the version that runs now, before anything reads or writes the settings.
pub fn arrive(data: &Path, now: &str) -> anyhow::Result<Arrived> {
    arrive_at(data, now, now_ms())
}

fn arrive_at(data: &Path, now: &str, ms: u64) -> anyhow::Result<Arrived> {
    backup::is_whole(data)?;
    let before = match fs::read_to_string(data.join(FILE)) {
        Ok(text) => Some(text.trim().to_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            tracing::warn!("cannot read which version used {} last: {e}", data.display());
            None
        }
    };
    if before.as_deref() == Some(now) {
        return Ok(Arrived::Same);
    }
    if !data.join("config.toml").is_file() {
        note(data, now);
        return Ok(Arrived::New);
    }
    // It becomes part of a file's name, and may come from a backup somebody else had.
    let from = before.filter(|v| numbers(v).is_some());
    if let Some(theirs) = &from
        && let (Some(newer), Some(ours)) = (numbers(theirs), numbers(now))
        && newer > ours
        && let Err(why) = backup::check(data)
    {
        // Nothing is written, so that it is still known at the next start.
        return Err(too_new(data, theirs, now, &format!("{why:#}")));
    }
    let who = from.as_ref().map_or("an unknown version".into(), |v| format!("version {v}"));
    let kept = match keep(data, from.as_deref().unwrap_or(UNKNOWN), ms) {
        Ok(path) => {
            tracing::info!("{who} used these settings last, now it is {now}. They are kept in {}", path.display());
            Some(path)
        }
        Err(e) => {
            tracing::warn!("{who} used these settings last, now it is {now}. No copy of them was made: {e:#}");
            None
        }
    };
    note(data, now);
    Ok(Arrived::Changed { from, kept })
}

/// A full disk is no reason for a station not to start.
fn note(data: &Path, now: &str) {
    if let Err(e) = files::replace(data, FILE, format!("{now}\n").as_bytes()) {
        tracing::warn!("cannot note that version {now} uses {}: {e:#}", data.display());
    }
}

/// Major, minor and patch, to tell which is newer.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|p| {
        let plain = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        plain.then(|| p.parse().ok()).flatten()
    });
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

/// One of the copies, by what its name says.
#[derive(Debug, Clone, PartialEq)]
struct Copy {
    version: Option<[u32; 3]>,
    /// `20261231-140509`, in UTC.
    at: String,
    path: PathBuf,
}

impl Copy {
    /// None for a file that isn't ours.
    fn of(path: PathBuf) -> Option<Self> {
        let (rest, time) = path.file_name()?.to_str()?.strip_suffix(".tar")?.rsplit_once('-')?;
        let (version, day) = rest.rsplit_once('-')?;
        let digits = |text: &str, n| text.len() == n && text.bytes().all(|b| b.is_ascii_digit());
        let known = numbers(version);
        let ours = digits(day, 8) && digits(time, 6) && (known.is_some() || version == UNKNOWN);
        let at = format!("{day}-{time}");
        ours.then_some(Self { version: known, at, path })
    }
}

/// All there are, the newest first.
fn copies(folder: &Path) -> Vec<Copy> {
    let paths = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut all: Vec<Copy> = paths.filter_map(Copy::of).collect();
    all.sort_by(|a, b| b.at.cmp(&a.at));
    all
}

fn keep(data: &Path, version: &str, ms: u64) -> anyhow::Result<PathBuf> {
    let folder = data.join(BEFORE);
    match DirBuilder::new().mode(0o700).create(&folder) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => {
            return Err(e).with_context(|| format!("cannot create {}", folder.display()));
        }
        _ => {}
    }
    // One that was there may be open to others. The files in it are not.
    let _ = fs::set_permissions(&folder, Permissions::from_mode(0o700));
    let mut names = (0..100).map(|n| {
        let Date { year, month, day, hour, minute, second, .. } = Date::of(ms + n * 1000);
        folder.join(format!("{version}-{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}.tar"))
    });
    let path = names.find(|p| !p.exists()).with_context(|| format!("too many files in {}", folder.display()))?;
    let left = backup::write_quietly(data, &path)?;
    if !left.is_empty() {
        tracing::warn!("{} is without {}", path.display(), left.join(", "));
    }
    tidy(&folder, &path);
    Ok(path)
}

/// Removes all but the last few, and what a crash left half written. The one just made always
/// stays: the clock of a small computer can be wrong at the start.
fn tidy(folder: &Path, made: &Path) {
    let old = copies(folder).into_iter().map(|c| c.path).filter(|p| p != made).skip(KEPT - 1);
    let paths = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let half = paths.filter(|p| p.extension().is_some_and(|e| e == "new") && Copy::of(p.with_extension("")).is_some());
    for path in old.chain(half) {
        if let Err(e) = fs::remove_file(&path) {
            tracing::warn!("cannot remove {}: {e}", path.display());
        }
    }
}

fn too_new(data: &Path, theirs: &str, now: &str, why: &str) -> anyhow::Error {
    let data = fs::canonicalize(data).unwrap_or_else(|_| data.into());
    let folder = data.join(BEFORE);
    let first = format!(
        "version {theirs} wrote the settings in {}, and this is version {now}, which is older and can't read them. \
         Nothing was changed. It stopped at: {}\n",
        data.display(),
        why.trim()
    );
    let ours = numbers(now);
    // From before the versions that are too new for this one.
    let Some(copy) = copies(&folder).into_iter().find(|c| c.version <= ours) else {
        return anyhow!(
            "{first}There is no copy from version {now} or before in {}. Start version {theirs} again, or bring \
             back a backup of your own with --restore FILE --overwrite",
            folder.display()
        );
    };
    let program = std::env::current_exe().unwrap_or_else(|_| "cqusdr".into());
    let command = way_back(&copy.path, &data, &program, Path::new("/.dockerenv").exists());
    let (day, time) = (&copy.at[..8], &copy.at[9..]);
    anyhow!(
        "{first}To go back to the settings of {}-{}-{} {}:{} UTC, from before the update, stop the server and run \
         this as the user it runs as:\n{command}",
        &day[..4],
        &day[4..6],
        &day[6..],
        &time[..2],
        &time[2..4],
    )
}

/// What to type. In a container of `compose.yml` it is typed outside.
fn way_back(copy: &Path, data: &Path, program: &Path, in_container: bool) -> String {
    let program = if in_container { "docker compose run --rm --no-deps cqusdr".into() } else { quoted(program) };
    format!("{program} --restore {} --data {} --overwrite", quoted(copy), quoted(data))
}

/// As a shell takes it for one word.
fn quoted(path: &Path) -> String {
    let text = path.display().to_string();
    if text.chars().all(|c| c.is_alphanumeric() || "/._-+".contains(c)) {
        text
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn it_says_when_the_ready_made_image_replaces_one_built_here() {
        let from = |v: Option<&str>| Arrived::Changed { from: v.map(str::to_owned), kept: None };
        for before in [None, Some("0.1.0"), Some("0.2.1")] {
            assert!(fewer_programs(&from(before), true).is_some_and(|said| said.contains(BUILD_ALL)), "{before:?}");
            assert_eq!(fewer_programs(&from(before), false), None);
        }
        for other in [from(Some("0.3.0")), from(Some("1.0.0")), Arrived::New, Arrived::Same] {
            assert_eq!(fewer_programs(&other, true), None, "{other:?}");
        }
    }

    const NOON: u64 = 1_798_718_400_000; // 2026-12-31 12:00
    const MINUTE: u64 = 60_000;

    fn station() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a folder");
        Config::load(dir.path()).expect("settings");
        fs::write(dir.path().join("owner-key"), "k".repeat(40)).expect("written");
        dir
    }

    fn version(dir: &Path) -> String {
        fs::read_to_string(dir.join(FILE)).expect("there")
    }

    fn names(dir: &Path) -> Vec<String> {
        let all = fs::read_dir(dir.join(BEFORE)).into_iter().flatten().flatten();
        let mut all: Vec<_> = all.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        all.sort();
        all
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).expect("there").permissions().mode() & 0o777
    }

    /// Settings with something that no version knows.
    fn from_the_future(dir: &Path) {
        let path = dir.join("config.toml");
        let text = fs::read_to_string(&path).expect("there");
        fs::write(&path, format!("from_the_future = 1\n{text}")).expect("written");
    }

    #[test]
    fn a_new_folder_is_only_marked() {
        let dir = tempfile::tempdir().expect("a folder");
        assert_eq!(arrive_at(dir.path(), "0.2.0", NOON).expect("starts"), Arrived::New);
        assert_eq!((version(dir.path()).as_str(), names(dir.path()).len()), ("0.2.0\n", 0));
        assert!(!dir.path().join(BEFORE).exists());
        Config::load(dir.path()).expect("settings");
        assert_eq!(arrive_at(dir.path(), "0.2.0", NOON).expect("starts"), Arrived::Same);
        assert_eq!(names(dir.path()).len(), 0);
    }

    #[test]
    fn another_version_first_keeps_the_settings_of_the_one_before() {
        let dir = station();
        let came = arrive_at(dir.path(), "0.2.0", NOON).expect("starts");
        let first = dir.path().join(BEFORE).join("unknown-20261231-120000.tar");
        assert_eq!(came, Arrived::Changed { from: None, kept: Some(first.clone()) });
        assert_eq!((mode(&first), mode(&dir.path().join(BEFORE))), (0o600, 0o700));

        let came = arrive_at(dir.path(), "0.10.0", NOON + MINUTE).expect("starts");
        let second = dir.path().join(BEFORE).join("0.2.0-20261231-120100.tar");
        assert_eq!(came, Arrived::Changed { from: Some("0.2.0".into()), kept: Some(second.clone()) });
        assert_eq!(version(dir.path()), "0.10.0\n");

        // What comes back is of the version before, and says so. The copies aren't in it.
        let new = tempfile::tempdir().expect("a folder");
        backup::restore(&second, new.path(), false).expect("restored");
        assert_eq!(version(new.path()), "0.2.0\n");
        assert!(new.path().join("owner-key").exists() && !new.path().join(BEFORE).exists());
    }

    #[test]
    fn the_last_three_are_kept_when_versions_alternate() {
        let dir = station();
        fs::create_dir(dir.path().join(BEFORE)).expect("made");
        for name in ["my own.tar", "0.1.0-20200101-000000.tar.new", "0.1.0-20200101-000000.tar"] {
            fs::write(dir.path().join(BEFORE).join(name), "x").expect("written");
        }
        for (n, now) in ["0.2.0", "0.3.0", "0.2.0", "0.3.0", "0.2.0"].into_iter().enumerate() {
            arrive_at(dir.path(), now, NOON + n as u64 * MINUTE).expect("starts");
            assert_eq!(arrive_at(dir.path(), now, NOON).expect("starts"), Arrived::Same);
        }
        let last =
            ["0.2.0-20261231-120300.tar", "0.3.0-20261231-120200.tar", "0.3.0-20261231-120400.tar", "my own.tar"];
        assert_eq!(names(dir.path()), last);
        // The clock is wrong: the newest still stays.
        arrive_at(dir.path(), "0.3.0", 0).expect("starts");
        assert!(names(dir.path()).contains(&"0.2.0-19700101-000000.tar".into()), "{:?}", names(dir.path()));
        assert_eq!(names(dir.path()).len(), 4);
    }

    #[test]
    fn two_in_one_second_dont_replace_each_other() {
        let dir = station();
        for now in ["0.2.0", "0.3.0", "0.2.0", "0.3.0"] {
            assert!(matches!(arrive_at(dir.path(), now, NOON), Ok(Arrived::Changed { kept: Some(_), .. })));
        }
        assert_eq!(names(dir.path()).len(), 3);
    }

    #[test]
    fn it_starts_without_a_copy_when_none_can_be_made() {
        let dir = station();
        fs::write(dir.path().join(BEFORE), "in the way").expect("written");
        let came = arrive_at(dir.path(), "0.2.0", NOON).expect("starts");
        assert_eq!(came, Arrived::Changed { from: None, kept: None });
        assert_eq!(version(dir.path()), "0.2.0\n");
        // Nor can it be noted.
        fs::remove_file(dir.path().join(FILE)).expect("gone");
        fs::create_dir(dir.path().join(FILE)).expect("made");
        arrive_at(dir.path(), "0.2.0", NOON).expect("starts");
    }

    #[test]
    fn what_the_file_says_never_decides_where_a_copy_goes() {
        for odd in ["../../evil", "", "1", "1.2", "1.2.3.4", "+1.2.3", "0.2.0/x", "99999999999.0.0", "é"] {
            let dir = station();
            fs::write(dir.path().join(FILE), odd).expect("written");
            let came = arrive_at(dir.path(), "0.2.0", NOON).expect("starts");
            let kept = Some(dir.path().join(BEFORE).join("unknown-20261231-120000.tar"));
            assert_eq!(came, Arrived::Changed { from: None, kept }, "{odd:?}");
        }
    }

    #[test]
    fn an_older_version_says_who_wrote_the_settings_and_how_to_go_back() {
        let dir = station();
        arrive_at(dir.path(), "0.2.0", NOON).expect("starts");
        arrive_at(dir.path(), "0.3.0", NOON + MINUTE).expect("starts");
        arrive_at(dir.path(), "0.4.0", NOON + 2 * MINUTE).expect("starts");
        from_the_future(dir.path());
        let before = (names(dir.path()), version(dir.path()));
        // As often as a service tries it.
        for _ in 0..5 {
            let why = arrive(dir.path(), "0.2.1").expect_err("it can't read them").to_string();
            for part in
                ["version 0.4.0 wrote", "this is version 0.2.1", "config.toml", "from_the_future", "2026-12-31 12:01"]
            {
                assert!(why.contains(part), "{part}: {why}");
            }
            let copy = fs::canonicalize(dir.path()).expect("there").join(BEFORE).join("0.2.0-20261231-120100.tar");
            assert!(why.contains(&format!("--restore {}", copy.display())), "{why}");
        }
        assert_eq!((names(dir.path()), version(dir.path())), before, "nothing was changed");
        // The one it names works, and then so does the older version.
        let copy = dir.path().join(BEFORE).join("0.2.0-20261231-120100.tar");
        backup::restore(&copy, dir.path(), true).expect("restored");
        assert!(matches!(arrive(dir.path(), "0.2.1"), Ok(Arrived::Changed { from: Some(v), .. }) if v == "0.2.0"));
        Config::load(dir.path()).expect("it reads them");
    }

    /// Bringing back a backup also reads the list that is there, to forget nobody on it.
    #[test]
    fn the_way_back_works_when_the_list_of_whom_never_to_use_is_too_new() {
        let dir = station();
        fs::write(dir.path().join(FILE), "0.2.0\n").expect("written");
        arrive_at(dir.path(), "0.3.0", NOON).expect("starts");
        let never = dir.path().join("elsewhere-never.toml");
        fs::write(&never, "hosts = [\"since.example\"]\nwhy = [\"asked\"]\n").expect("written");
        let why = arrive(dir.path(), "0.2.0").expect_err("it can't read it").to_string();
        assert!(why.contains("0.2.0-20261231-120000.tar"), "{why}");
        let copy = dir.path().join(BEFORE).join("0.2.0-20261231-120000.tar");
        backup::restore(&copy, dir.path(), true).expect("what it says to type works");
        assert_eq!(arrive(dir.path(), "0.2.0").expect("starts"), Arrived::Same);
        assert!(fs::read_to_string(&never).expect("there").contains("since.example"), "still not used");

        // One without the part it knows could be about anything. To lose it silently would be worse.
        fs::write(&never, "never = [\"since.example\"]\n").expect("written");
        assert!(backup::restore(&copy, dir.path(), true).is_err());
    }

    #[test]
    fn an_older_version_goes_on_with_newer_settings_it_can_read() {
        let dir = station();
        fs::write(dir.path().join(FILE), "0.3.0\n").expect("written");
        let came = arrive_at(dir.path(), "0.2.0", NOON).expect("starts");
        assert!(matches!(came, Arrived::Changed { from: Some(v), kept: Some(_) } if v == "0.3.0"));
        assert_eq!(version(dir.path()), "0.2.0\n");
    }

    #[test]
    fn without_a_copy_it_says_so() {
        let dir = station();
        fs::write(dir.path().join(FILE), "0.3.0\n").expect("written");
        from_the_future(dir.path());
        let why = arrive(dir.path(), "0.2.0").expect_err("it can't read them").to_string();
        assert!(why.contains("There is no copy from version 0.2.0 or before"), "{why}");
    }

    #[test]
    fn the_way_back_can_be_typed_as_it_is() {
        let back = |data: &str, inside| {
            way_back(&Path::new(data).join("a.tar"), Path::new(data), Path::new("/usr/local/bin/cqusdr"), inside)
        };
        assert_eq!(back("/d", false), "/usr/local/bin/cqusdr --restore /d/a.tar --data /d --overwrite");
        assert_eq!(
            back("/data", true),
            "docker compose run --rm --no-deps cqusdr --restore /data/a.tar --data /data --overwrite"
        );
        let odd = r"/usr/local/bin/cqusdr --restore '/it'\''s $x/a.tar' --data '/it'\''s $x' --overwrite";
        assert_eq!(back("/it's $x", false), odd);
    }

    #[test]
    fn a_restore_that_broke_off_stays_as_it_is() {
        let dir = station();
        fs::write(dir.path().join("restore-unfinished"), "").expect("written");
        assert!(arrive(dir.path(), "0.2.0").is_err());
        assert!(!dir.path().join(FILE).exists() && !dir.path().join(BEFORE).exists());
    }
}
