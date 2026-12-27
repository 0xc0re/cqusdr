//! The files of a theme, unpacked into memory. Their names are only ever looked up here, never on a disk.

use crate::Error;
use flate2::read::GzDecoder;
use std::{
    collections::{BTreeSet, HashMap},
    io::{self, Read},
};
use tar::EntryType;

const MOST_UNPACKED: u64 = 64 << 20;
/// Real themes unpack to less than ten times their size.
const MOST_RATIO: u64 = 100;
const MOST_FILES: usize = 4000;
/// Bigger ones are wallpapers and sounds, which are not needed.
const BIGGEST_FILE: u64 = 8 << 20;
const MOST_LINKS: usize = 8;
/// A longer path is no file of a real theme, and every lookup would copy it.
pub const LONGEST_PATH: usize = 512;

pub struct Archive {
    files: HashMap<String, Vec<u8>>,
    links: HashMap<String, String>,
    /// The folder that holds the theme, empty or ending in a slash.
    root: String,
}

impl Archive {
    pub fn read(file: &[u8]) -> Result<Self, Error> {
        if !file.starts_with(&[0x1f, 0x8b]) {
            return Err(Error::NotATheme);
        }
        let most = MOST_UNPACKED.min((file.len() as u64).saturating_mul(MOST_RATIO) + (1 << 20));
        let mut tar = tar::Archive::new(Bounded { inner: GzDecoder::new(file), left: most });
        let (mut files, mut links) = (HashMap::new(), HashMap::new());
        for (count, entry) in tar.entries().map_err(|e| broken(&e))?.enumerate() {
            let mut entry = entry.map_err(|e| broken(&e))?;
            if count >= MOST_FILES {
                return Err(Error::TooBig("it has too many files"));
            }
            if entry.path_bytes().len() > LONGEST_PATH {
                continue;
            }
            let Some(path) = plain(&String::from_utf8_lossy(&entry.path_bytes())) else { continue };
            match entry.header().entry_type() {
                EntryType::Regular | EntryType::Continuous if entry.size() <= BIGGEST_FILE => {
                    let mut bytes = Vec::new();
                    entry.read_to_end(&mut bytes).map_err(|e| broken(&e))?;
                    files.insert(path, bytes);
                }
                EntryType::Symlink => {
                    let target = entry
                        .link_name_bytes()
                        .filter(|t| t.len() <= LONGEST_PATH)
                        .map(|t| String::from_utf8_lossy(&t).into_owned());
                    if let Some(target) = target.and_then(|t| plain(&format!("{}{t}", folder_of(&path)))) {
                        links.insert(path, target);
                    }
                }
                _ => {}
            }
        }
        let mut found = Self { files, links, root: String::new() };
        found.root = found.find_root().ok_or(Error::NotATheme)?;
        Ok(found)
    }

    /// The file at a path the way the theme's settings write it, seen from the theme's folder.
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(&self.locate(path)?).map(Vec::as_slice)
    }

    /// The one true name of the file at `path`, however it was written.
    pub fn locate(&self, path: &str) -> Option<String> {
        if path.len() > LONGEST_PATH {
            return None;
        }
        let mut path = plain(&format!("{}{path}", self.root))?;
        for _ in 0..MOST_LINKS {
            match self.links.get(&path) {
                Some(target) => path.clone_from(target),
                None => return self.files.contains_key(&path).then_some(path),
            }
        }
        None
    }

    /// The folder nearest the top with a theme's main settings.
    fn find_root(&self) -> Option<String> {
        let names: BTreeSet<_> = self.files.keys().chain(self.links.keys()).collect();
        let folders = names.into_iter().filter(|n| matches!(n.rsplit('/').next(), Some("borders.cfg" | "init.cfg")));
        folders.map(|n| folder_of(n)).min_by_key(|f| f.matches('/').count()).map(String::from)
    }
}

/// The part of a path up to and with its last slash.
pub fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..=i])
}

/// A path without dots and doubled slashes, or none if it leaves the archive.
fn plain(path: &str) -> Option<String> {
    let mut parts = Vec::new();
    if path.starts_with('/') {
        return None;
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn broken(e: &io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::FileTooLarge => Error::TooBig("it unpacks to far more than its size"),
        _ => Error::Damaged("it can't be unpacked"),
    }
}

/// Fails once more than `left` bytes were read.
struct Bounded<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Bounded<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let got = self.inner.read(out)?;
        self.left = self.left.checked_sub(got as u64).ok_or(io::ErrorKind::FileTooLarge)?;
        Ok(got)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside() {
        assert_eq!(plain("./a//b/../c.png").as_deref(), Some("a/c.png"));
        for outside in ["../a", "a/../../b", "/etc/passwd", "", "."] {
            assert_eq!(plain(outside), None, "{outside}");
        }
    }
}
