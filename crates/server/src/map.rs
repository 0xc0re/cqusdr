//! The detailed map around the station, from `DATA/map`, and roughly where the
//! station is. `tools/map-data.py` makes the files. They are read once at the
//! start, so no request reaches the disk.

use crate::hub::Hub;
use axum::{
    Json,
    extract::{Path as Name, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};

const MAX_FILE: u64 = 4 << 20;
const MAX_FILES: usize = 256;
const MAX_ALL: usize = 64 << 20;
const KEEP: &str = "public, max-age=31536000, immutable";

#[derive(Debug, Default)]
pub struct Map {
    squares: BTreeMap<String, Square>,
}

#[derive(Debug)]
struct Square {
    bytes: axum::body::Bytes,
    /// Changes with the content, so browsers may keep the file for good.
    version: String,
}

impl Map {
    /// A missing folder is fine: the page then has only the map of the world.
    pub fn load(folder: &Path) -> Self {
        let (mut squares, mut all) = (BTreeMap::new(), 0);
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name().into_string().ok();
            let Some(square) = name.as_deref().and_then(|n| n.strip_suffix(".bin")).filter(|n| is_square(n)) else {
                continue;
            };
            let size = path.metadata().ok().filter(|m| m.is_file() && m.len() <= MAX_FILE).map(|m| m.len() as usize);
            let Some(size) = size.filter(|size| squares.len() < MAX_FILES && all + size <= MAX_ALL) else {
                tracing::warn!("left out {}", path.display());
                continue;
            };
            match fs::read(&path) {
                Ok(bytes) => {
                    all += size;
                    let version = Sha256::digest(&bytes)[..6].iter().map(|b| format!("{b:02x}")).collect();
                    squares.insert(square.to_owned(), Square { bytes: bytes.into(), version });
                }
                Err(e) => tracing::warn!("cannot read {}: {e}", path.display()),
            }
        }
        Self { squares }
    }

    fn versions(&self) -> BTreeMap<&str, &str> {
        self.squares.iter().map(|(name, s)| (name.as_str(), s.version.as_str())).collect()
    }
}

/// Like "7-38-47": the level, and which of the 128 squares across and down.
fn is_square(name: &str) -> bool {
    let number = |n: Option<&str>| n.is_some_and(|n| n.parse::<u8>().is_ok_and(|i| i < 128 && i.to_string() == n));
    let mut parts = name.split('-');
    parts.next() == Some("7") && number(parts.next()) && number(parts.next()) && parts.next().is_none()
}

/// Everyone may know the big square the station is in, about 100 km wide, but nothing finer.
pub(crate) fn coarse(grid: &str) -> Option<&str> {
    grid.get(..4)
}

/// What there is to draw besides the world.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MapAnswer"))]
pub(crate) struct Answer<'a> {
    /// The big square the station is in.
    grid: Option<&'a str>,
    /// The version of each square there is a finer map of, by its name.
    detail: BTreeMap<&'a str, &'a str>,
    /// The version of the markers. Null while there are none.
    markers: Option<String>,
}

pub async fn describe(State(hub): State<Arc<Hub>>) -> Response {
    let station = hub.workshop.reports.station();
    let answer = Answer { grid: coarse(&station.grid), detail: hub.map.versions(), markers: hub.markers.version() };
    Json(answer).into_response()
}

#[derive(Deserialize)]
pub struct Wanted {
    #[serde(default)]
    v: String,
}

pub async fn square(State(hub): State<Arc<Hub>>, Name(name): Name<String>, Query(wanted): Query<Wanted>) -> Response {
    let Some(square) = name.strip_suffix(".bin").and_then(|n| hub.map.squares.get(n)) else {
        return (StatusCode::NOT_FOUND, "There is nothing here.").into_response();
    };
    let keep = if wanted.v == square.version { KEEP } else { "no-store" };
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream")),
        (header::CACHE_CONTROL, HeaderValue::from_static(keep)),
    ];
    (headers, square.bytes.clone()).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_squares_of_the_map() {
        let folder = tempfile::tempdir().expect("a folder");
        for name in ["7-38-47.bin", "7-1-128.bin", "7-01-2.bin", "7-1.bin", "8-1-1.bin", "7-1-1-1.bin", "notes.txt"] {
            fs::write(folder.path().join(name), name).expect("a file");
        }
        fs::write(folder.path().join("7-2-2.bin"), vec![0; MAX_FILE as usize + 1]).expect("a file");
        fs::create_dir(folder.path().join("7-3-3.bin")).expect("a folder");
        let map = Map::load(folder.path());
        assert_eq!(map.versions().into_keys().collect::<Vec<_>>(), ["7-38-47"]);
        assert_eq!(map.squares["7-38-47"].version.len(), 12);
        assert!(Map::load(Path::new("/nowhere")).squares.is_empty());
    }

    #[test]
    fn says_only_roughly_where_the_station_is() {
        assert_eq!(coarse("FN42ll"), Some("FN42"));
        assert_eq!(coarse("FN42"), Some("FN42"));
        assert_eq!(coarse(""), None);
    }
}
