//! Keeping the owner's files whole.

use anyhow::{Context, bail};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{ErrorKind, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, fchown},
    path::Path,
    thread,
    time::{Duration, Instant},
};

pub const LOCK: &str = "in-use";
const ENDING: Duration = Duration::from_secs(2);

/// Make sure that no other cqusdr works in this folder, for as long as the file is held.
pub fn claim(dir: &Path) -> anyhow::Result<File> {
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let path = dir.join(LOCK);
    let mut open = OpenOptions::new();
    open.write(true).create(true).truncate(false).mode(0o600);
    let file = open.open(&path).with_context(|| format!("cannot write in {}", dir.display()))?;
    let began = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => break,
            // One that is just ending, or a program it is just starting, holds it a moment longer.
            Err(TryLockError::WouldBlock) if began.elapsed() < ENDING => thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::WouldBlock) => bail!("another cqusdr is using {}; stop it first", dir.display()),
            // Some network folders can't do this.
            Err(TryLockError::Error(e)) => {
                tracing::warn!("cannot tell whether another cqusdr uses this folder: {e}");
                break;
            }
        }
    }
    Ok(file)
}

/// Replace a file in one step, so a crash leaves the old or the new one.
/// Only the user who runs the server can read it.
pub fn replace(dir: &Path, name: &str, content: &[u8]) -> anyhow::Result<()> {
    replace_for(None, dir, name, content)
}

/// The same for a file that has to belong to someone else: user and group.
pub fn replace_for(owner: Option<(u32, u32)>, dir: &Path, name: &str, content: &[u8]) -> anyhow::Result<()> {
    let (path, new) = (dir.join(name), dir.join(format!("{name}.new")));
    let mut file = create(&new).with_context(|| format!("cannot write {}", new.display()))?;
    // Before it has its name, so that nobody ever finds one they can't read.
    if let Some((user, group)) = owner.filter(|(user, _)| file.metadata().is_ok_and(|m| m.uid() != *user)) {
        fchown(&file, Some(user), Some(group)).with_context(|| format!("the server can't read {}", new.display()))?;
    }
    fill(&mut file, content).with_context(|| format!("cannot write {}", new.display()))?;
    fs::rename(&new, &path).with_context(|| format!("cannot write {}", path.display()))
}

/// Here is where a full disk shows.
fn fill(file: &mut File, content: &[u8]) -> std::io::Result<()> {
    file.write_all(content)?;
    #[cfg(test)]
    tests::while_writing();
    file.sync_all()
}

/// A new file, for this user alone. Never opens what is there already: that may
/// be left over from a crash, or a link somebody put there.
pub fn create(path: &Path) -> std::io::Result<File> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

/// A file for this user alone that is gone as soon as nobody holds it, also after a crash.
pub fn nameless(dir: &Path, name: &str) -> std::io::Result<File> {
    let path = dir.join(name);
    create(&path)?;
    let file = OpenOptions::new().read(true).write(true).open(&path);
    fs::remove_file(&path)?;
    file
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        cell::RefCell,
        os::unix::fs::{PermissionsExt, symlink},
        sync::{Arc, mpsc},
    };

    thread_local! {
        static MEANWHILE: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
    }

    pub fn while_writing() {
        MEANWHILE.with_borrow_mut(|all| all.iter_mut().for_each(|one| one()));
    }

    /// Fails if `read` has to wait for the disk while `write` replaces a file.
    pub fn others_go_on<T>(read: impl Fn() + Send + Sync + 'static, write: impl FnOnce() -> T) -> T {
        let (read, (tell, told)) = (Arc::new(read), mpsc::channel());
        MEANWHILE.set(Some(Box::new(move || {
            let (read, (done, is_done)) = (read.clone(), mpsc::channel());
            thread::spawn(move || {
                read();
                let _ = done.send(());
            });
            let _ = tell.send(is_done.recv_timeout(ENDING).is_ok());
        })));
        let result = write();
        MEANWHILE.set(None);
        let went: Vec<bool> = told.iter().collect();
        assert!(!went.is_empty() && went.iter().all(|w| *w), "someone waited: {went:?}");
        result
    }

    #[test]
    fn a_full_disk_is_said_with_the_file_it_met() {
        let mut full = OpenOptions::new().write(true).open("/dev/full").expect("Linux has it");
        assert_eq!(fill(&mut full, b"x").expect_err("full").kind(), ErrorKind::StorageFull);
        let dir = tempfile::tempdir().expect("a folder");
        fs::create_dir(dir.path().join("a.new")).expect("in the way");
        let said = format!("{:#}", replace(dir.path(), "a", b"x").expect_err("in the way"));
        assert!(said.starts_with("cannot write ") && said.contains("a.new: "), "{said}");
    }

    #[test]
    fn a_link_in_the_way_is_not_followed() {
        let dir = tempfile::tempdir().expect("a folder");
        let other = dir.path().join("other");
        fs::write(&other, "untouched").expect("written");
        symlink(&other, dir.path().join("a.new")).expect("a link");
        replace(dir.path(), "a", b"secret").expect("written");
        assert_eq!(fs::read(&other).expect("there"), b"untouched");
        let about = fs::symlink_metadata(dir.path().join("a")).expect("there");
        assert!(about.is_file() && about.permissions().mode() & 0o777 == 0o600);
        assert_eq!(fs::read(dir.path().join("a")).expect("there"), b"secret");
    }
}
