//! Saving a backup from the settings page. Only whoever signed in with the owner's key
//! gets it, because that key is in it.

use super::{is_whole, listed, pack};
use crate::{
    dates::Date,
    files,
    gallery::serve::pieces,
    http::session_cookie,
    hub::{Hub, NotSaved, now_ms},
    serving::Stay,
    settings,
};
use anyhow::ensure;
use axum::{
    Extension,
    body::Body,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::StreamExt;
use std::{
    fs::{self, File},
    io::{Seek, Write},
    path::Path,
    sync::Arc,
};

/// It has no name on the disk. Ends in `.new`, so no backup takes along what a crash leaves.
const UNSENT: &str = "settings-copy.new";
/// Far more than settings, themes and a map need.
const MOST: u64 = 1 << 30;
/// Left on the disk for the station.
const SPARE: u64 = 100 << 20;
/// What the archive has around each file, at most.
const AROUND: u64 = 2048;

const NEEDS_KEY: (StatusCode, &str) = (
    StatusCode::FORBIDDEN,
    "The owner's key is in this file, so it is only for whoever signs in with that key. Sign in with it instead of your name.",
);

struct Copy {
    file: File,
    bytes: u64,
    /// Files that belong in it and are links or too large.
    left_out: usize,
}

/// `free` is the room on the disk, if that is known.
fn copy(dir: &Path, free: Option<u64>) -> Result<Copy, NotSaved> {
    let failed = |e: anyhow::Error| {
        tracing::error!("cannot make a copy of the settings: {e:#}");
        NotSaved::Failed
    };
    let look = || {
        is_whole(dir)?;
        ensure!(dir.join("config.toml").is_file(), "there are no settings in {}", dir.display());
        listed(dir, None)
    };
    let (kept, mut left) = look().map_err(failed)?;
    let size = |path| fs::metadata(dir.join(path)).map_or(0, |m| m.len()) + AROUND;
    let size: u64 = kept.iter().map(size).sum();
    if size > MOST {
        return Err(NotSaved::Mistake("This is too much for a browser. Use cqusdr --backup FILE instead.".into()));
    }
    if free.is_some_and(|free| free < size + SPARE) {
        return Err(NotSaved::Mistake("There is too little room on the station's disk to make the copy.".into()));
    }
    // Whole folders, such as the gallery, are left out on purpose, as the page says.
    left.retain(|name| !fs::symlink_metadata(dir.join(name)).is_ok_and(|m| m.is_dir()));
    if !left.is_empty() {
        tracing::warn!("a copy of the settings was made without {}", left.join(", "));
    }
    let make = || {
        let mut file = files::nameless(dir, UNSENT)?;
        pack(dir, &kept, &file)?;
        file.flush()?;
        file.rewind()?;
        let bytes = file.metadata()?.len();
        Ok(Copy { file, bytes, left_out: left.len() })
    };
    make().map_err(failed)
}

pub async fn save(State(hub): State<Arc<Hub>>, stay: Option<Extension<Stay>>, request: Request) -> Response {
    let session = session_cookie(request.headers()).unwrap_or_default().to_owned();
    // Asks for the right page and an owner.
    if let Err(no) = settings::body(&hub, request, 16).await {
        return no.into_response();
    }
    if !hub.auth.has_key(&session) {
        return NEEDS_KEY.into_response();
    }
    let Ok(turn) = hub.saving_copy.clone().try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "A copy is being saved already. Try again in a moment.")
            .into_response();
    };
    let here = hub.clone();
    // Goes on when the browser is gone, and holds its turn until it is done.
    let made = tokio::task::spawn_blocking(move || (copy(&here.data, here.disk_free()), turn)).await;
    let (Copy { file, bytes, left_out }, turn) = match made {
        Ok((Ok(copy), turn)) => (copy, turn),
        Ok((Err(NotSaved::Mistake(why)), _)) => return (StatusCode::UNPROCESSABLE_ENTITY, why).into_response(),
        _ => {
            let why = "The server could not make the copy. Try again; its log says why.";
            return (StatusCode::INTERNAL_SERVER_ERROR, why).into_response();
        }
    };
    // They may have been signed out while it was made.
    if !hub.auth.has_key(&session) {
        return NEEDS_KEY.into_response();
    }
    tracing::info!("the owner saves a copy of the settings and keys");
    let sent = pieces(tokio::fs::File::from_std(file), bytes).inspect(move |_| {
        let _ = &turn;
        // The server ends connections that take too long, unless they get somewhere.
        if let Some(Extension(stay)) = &stay {
            stay.longer();
        }
    });
    let Date { year, month, day, .. } = Date::of(now_ms());
    let name = format!("attachment; filename=\"cqusdr-settings-{year:04}-{month:02}-{day:02}.tar\"");
    Response::builder()
        .header(header::CONTENT_TYPE, "application/x-tar")
        .header(header::CONTENT_DISPOSITION, name)
        .header(header::CONTENT_LENGTH, bytes)
        .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
        .header("x-left-out", left_out)
        .body(Body::from_stream(sent))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{backup::restore, config::Config};
    use std::{
        io::Read,
        os::unix::fs::{PermissionsExt, symlink},
    };

    fn names(dir: &Path) -> Vec<String> {
        let all = fs::read_dir(dir).expect("reads").map(|e| e.expect("reads").file_name());
        let mut all: Vec<_> = all.map(|n| n.to_string_lossy().into_owned()).collect();
        all.sort();
        all
    }

    #[test]
    fn a_copy_leaves_nothing_behind_and_can_be_brought_back() {
        let dir = tempfile::tempdir().expect("a folder");
        Config::load(dir.path()).expect("settings");
        fs::create_dir(dir.path().join("gallery")).expect("made");
        fs::write(dir.path().join(UNSENT), "from a crash").expect("written");
        let mut made = copy(dir.path(), None).expect("made");
        assert_eq!(names(dir.path()), ["config.toml", "gallery"], "it has no name");
        let about = made.file.metadata().expect("open");
        assert_eq!((about.permissions().mode() & 0o777, about.len()), (0o600, made.bytes));
        assert_eq!(made.left_out, 0, "the gallery is no surprise");

        let mut bytes = Vec::new();
        made.file.read_to_end(&mut bytes).expect("read");
        let (away, new) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        fs::write(away.path().join("a.tar"), bytes).expect("written");
        restore(&away.path().join("a.tar"), new.path(), false).expect("restored");
        let read = |dir: &Path| fs::read(dir.join("config.toml")).expect("there");
        assert_eq!(read(dir.path()), read(new.path()));

        symlink("config.toml", dir.path().join("bookmarks.json")).expect("a link");
        assert_eq!(copy(dir.path(), None).expect("made").left_out, 1);
    }

    #[test]
    fn it_takes_no_room_the_station_needs() {
        let dir = tempfile::tempdir().expect("a folder");
        assert!(matches!(copy(dir.path(), None), Err(NotSaved::Failed)), "there is no station");
        Config::load(dir.path()).expect("settings");
        assert!(matches!(copy(dir.path(), Some(SPARE)), Err(NotSaved::Mistake(_))));
        assert!(copy(dir.path(), Some(2 * SPARE)).is_ok());
        // Files without anything in them, which only look large.
        fs::create_dir(dir.path().join("map")).expect("made");
        for n in 0..17 {
            let file = File::create(dir.path().join(format!("map/{n}.bin"))).expect("made");
            file.set_len(super::super::LARGEST).expect("set");
        }
        assert!(matches!(copy(dir.path(), None), Err(NotSaved::Mistake(why)) if why.contains("--backup")));
        assert_eq!(names(dir.path()), ["config.toml", "map"]);
    }
}
