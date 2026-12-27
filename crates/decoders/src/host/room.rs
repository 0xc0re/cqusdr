//! How much a program may write into its folder, and an end to one that goes on.
//!
//! The system itself stops a single file that grows too large; one thread looks at the
//! folders for everything else. What programs in a box write is seen too, since it is
//! the same folder.

use rustix::process::{Pid, Signal, kill_process_group};
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
    thread,
    time::{Duration, Instant},
};

const EVERY: Duration = Duration::from_millis(250);
/// Files and folders together. The most any was seen to make is 16, by SatDump.
const MOST_FILES: usize = 2000;
/// A box ends some seconds after its program was stopped, and can write until then.
const TRY_TO_REMOVE_FOR: Duration = Duration::from_secs(180);
const PREFIX: &str = "cqusdr-";

/// One running program as this thread knows it.
pub struct Watched {
    folder: PathBuf,
    room: u64,
    /// Gone once it was stopped, for then the number may be another program's.
    group: Mutex<Option<Pid>>,
    over: OnceLock<()>,
}

#[derive(Default)]
struct Watcher {
    programs: Vec<Weak<Watched>>,
    /// Folders that could not be removed yet.
    left: Vec<(PathBuf, Instant)>,
    runs: bool,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Do something with the watcher, and see to it that it runs.
fn tell(change: impl FnOnce(&mut Watcher)) {
    static WATCHER: OnceLock<Mutex<Watcher>> = OnceLock::new();
    let shared = WATCHER.get_or_init(Mutex::default);
    let mut watcher = lock(shared);
    change(&mut watcher);
    if !watcher.runs {
        let started = thread::Builder::new().name("decoder-room".into()).spawn(|| {
            loop {
                thread::sleep(EVERY);
                // Nothing is looked at while others wait for the lock.
                let (programs, left) = {
                    let mut watcher = lock(shared);
                    watcher.programs.retain(|p| p.strong_count() > 0);
                    (watcher.programs.clone(), std::mem::take(&mut watcher.left))
                };
                programs.iter().filter_map(Weak::upgrade).for_each(|p| p.look());
                let left = left.into_iter().filter(|(folder, since)| !remove(folder) && worth_trying(folder, *since));
                let left: Vec<_> = left.collect();
                lock(shared).left.extend(left);
            }
        });
        match started {
            Ok(_) => watcher.runs = true,
            Err(e) => tracing::error!("nobody watches how much decoder programs write: {e}"),
        }
    }
}

fn worth_trying(folder: &Path, since: Instant) -> bool {
    let go_on = since.elapsed() < TRY_TO_REMOVE_FOR;
    if !go_on {
        tracing::warn!("cannot remove {}; the next start will", folder.display());
    }
    go_on
}

impl Watched {
    pub fn new(folder: &Path, room: u64, group: Option<Pid>) -> Arc<Self> {
        let new = Arc::new(Self { folder: folder.into(), room, group: Mutex::new(group), over: OnceLock::new() });
        tell(|watcher| watcher.programs.push(Arc::downgrade(&new)));
        new
    }

    fn look(&self) {
        if self.over.get().is_none() && is_over(&self.folder, self.room) {
            // First, so that whoever sees the end knows why.
            let _ = self.over.set(());
            self.kill(&lock(&self.group));
        }
    }

    /// End all of it, helpers included. Once only: afterwards the number is free.
    pub fn stop(&self) {
        let mut group = lock(&self.group);
        self.kill(&group);
        *group = None;
    }

    fn kill(&self, group: &Option<Pid>) {
        if let Some(group) = *group {
            // Fails only when all of it has ended already.
            let _ = kill_process_group(group, Signal::KILL);
        }
    }

    /// Why it was stopped, if it wrote too much. Looks once more, for one that the
    /// system stopped before this thread came by.
    pub fn verdict(&self) -> Option<io::Error> {
        let is_over = self.over.get().is_some() || is_over(&self.folder, self.room);
        is_over.then(|| io::Error::other(format!("it wrote more than its {} MB", self.room >> 20)))
    }
}

/// Whether a folder holds more than `room` bytes on the disk, too many files, or
/// something that can't be looked into.
fn is_over(folder: &Path, room: u64) -> bool {
    let (mut files, mut bytes, mut folders) = (0, 0, vec![folder.to_path_buf()]);
    // Whatever goes away meanwhile takes up no room.
    let gone = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
    while let Some(folder) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) if gone(&e) => continue,
            Err(_) => return true,
        };
        for entry in entries.flatten() {
            files += 1;
            // Never follows a link.
            match entry.metadata() {
                Ok(of) if of.is_dir() => folders.push(entry.path()),
                Ok(of) => bytes += of.blocks() * 512,
                Err(e) if gone(&e) => {}
                Err(_) => return true,
            }
            if bytes >= room || files > MOST_FILES {
                return true;
            }
        }
    }
    false
}

/// A new folder only we can read. Dropping it removes it, whatever a program did to it.
pub struct PrivateFolder(PathBuf);

impl PrivateFolder {
    pub fn new(within: Option<&Path>) -> io::Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(PREFIX).permissions(PermissionsExt::from_mode(0o700));
        let made = within.map_or_else(|| builder.tempdir(), |folder| builder.tempdir_in(folder));
        made.map(|folder| Self(folder.keep()))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PrivateFolder {
    fn drop(&mut self) {
        if !remove(&self.0) {
            let left = (std::mem::take(&mut self.0), Instant::now());
            tell(|watcher| watcher.left.push(left));
        }
    }
}

/// Whether it is gone now.
fn remove(folder: &Path) -> bool {
    // Nearly always there are only files in it. Whatever else there is stays for now.
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let _ = fs::remove_file(entry.path());
    }
    let is_gone = |result: io::Result<()>| result.map_or_else(|e| e.kind() == io::ErrorKind::NotFound, |()| true);
    is_gone(fs::remove_dir(folder)) || {
        // A program can put thousands of folders into each other, and `remove_dir_all` would
        // end this whole server over them. It can also take away our rights to them.
        run("rm", &["-rf"], folder);
        folder.symlink_metadata().is_err() || {
            run("chmod", &["-R", "u+rwx"], folder);
            run("rm", &["-rf"], folder);
            folder.symlink_metadata().is_err()
        }
    }
}

fn run(program: &str, args: &[&str], folder: &Path) {
    let mut command = Command::new(program);
    command.args(args).arg("--").arg(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Err(e) = command.status() {
        tracing::warn!("cannot start {program}: {e}");
    }
}

/// Remove what a server that was killed left here.
pub fn clear(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(PREFIX) && entry.file_type()?.is_dir() {
            let path = entry.path();
            if !remove(&path) {
                tell(|watcher| watcher.left.push((path, Instant::now())));
            }
        }
    }
    Ok(())
}
