//! The gallery over HTTP: a list, the files, and taking away.

use super::{Item, Kind};
use crate::{hub::Hub, settings};
use axum::{
    Json,
    body::{Body, Bytes},
    extract::{Path, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use cq_proto::{Mode, Role};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, SeekFrom},
    ops::Range,
    sync::Arc,
};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
};

/// Shown at once. The page asks for more.
const PAGE: usize = 60;
const PIECE: u64 = 64 << 10;
const MOST_REMOVED: usize = 1000;

fn role(hub: &Hub, headers: &HeaderMap) -> Role {
    if settings::owner(hub, headers).is_ok() { Role::Owner } else { Role::Visitor }
}

#[derive(Deserialize)]
pub struct Wanted {
    /// Only items older than this one.
    before: Option<u64>,
    /// Only this part of the spectrum.
    low: Option<f64>,
    high: Option<f64>,
    kind: Option<Kind>,
}

pub async fn list(State(hub): State<Arc<Hub>>, Query(wanted): Query<Wanted>, headers: HeaderMap) -> Response {
    let (gallery, role) = (&hub.workshop.gallery, role(&hub, &headers));
    let band = wanted.low.unwrap_or(0.0)..=wanted.high.unwrap_or(f64::INFINITY);
    let fits = |i: &Item| band.contains(&i.freq_hz) && wanted.kind.is_none_or(|k| k == i.kind);
    let mut items = gallery.list(role, wanted.before.unwrap_or(u64::MAX), PAGE + 1, fits);
    let more = items.len() > PAGE;
    items.truncate(PAGE);
    let items = items.into_iter().map(Seen::from).collect();
    // How full it is would tell visitors about recordings.
    let room = (role == Role::Owner).then(|| {
        // If they stay as long as there is room, or one kind longer than the other, no number is right.
        let of = [Kind::Picture, Kind::Recording].map(|kind| gallery.days(kind));
        let days = Some(of[0]).filter(|days| *days > 0 && of[0] == of[1]);
        let (used, limit) = (gallery.used(), gallery.limit());
        Room { used, limit, days }
    });
    Json(Answer { items, more, room }).into_response()
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "GalleryAnswer"))]
pub(crate) struct Answer {
    items: Vec<Seen>,
    /// Whether there are older ones.
    more: bool,
    /// Only for the owner.
    room: Option<Room>,
}

/// In bytes.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "GalleryRoom"))]
struct Room {
    used: u64,
    limit: u64,
    /// How long everything stays, if one number says it.
    days: Option<u32>,
}

/// What everyone who may see an [`Item`] is told of it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "GalleryItem"))]
struct Seen {
    id: u64,
    kind: Kind,
    decoder: String,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    freq_hz: f64,
    mode: Option<Mode>,
    at_ms: u64,
    seconds: f32,
    /// Of a picture, or 0.
    width: u32,
    height: u32,
    bytes: u64,
}

impl From<Item> for Seen {
    fn from(item: Item) -> Self {
        let Item { id, kind, decoder, freq_hz, mode, at_ms, seconds, width, height, bytes, .. } = item;
        Self { id, kind, decoder, freq_hz, mode, at_ms, seconds, width, height, bytes }
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "GalleryChange"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    remove: Vec<u64>,
}

pub async fn change(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body(&hub, request, 32 << 10).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    match serde_json::from_slice(&body) {
        Ok(Change { remove }) if remove.len() <= MOST_REMOVED => {
            let gallery = hub.workshop.gallery.clone();
            match tokio::task::spawn_blocking(move || gallery.remove(&remove)).await {
                Ok(()) => StatusCode::NO_CONTENT.into_response(),
                Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            }
        }
        _ => (StatusCode::BAD_REQUEST, "That makes no sense.").into_response(),
    }
}

/// A picture or a recording. What someone may not see is simply not there.
pub async fn file(State(hub): State<Arc<Hub>>, Path(id): Path<u64>, headers: HeaderMap) -> Response {
    let gone = || (StatusCode::NOT_FOUND, "There is nothing here.").into_response();
    let Some((item, path)) = hub.workshop.gallery.find(role(&hub, &headers), id) else { return gone() };
    let Ok(mut file) = File::open(path).await else { return gone() };
    let (kind, keep) = match item.kind {
        Kind::Picture => ("image/png", "private, max-age=86400"),
        // Nothing of it stays in a browser after signing out.
        Kind::Recording => ("audio/wav", "no-store"),
    };
    // Players ask for a part when someone jumps ahead.
    let asked = headers.get(header::RANGE).and_then(|r| r.to_str().ok()).and_then(|r| part(r, item.bytes));
    let (status, Range { start, end }) = match asked {
        None => (StatusCode::OK, 0..item.bytes),
        Some(part) if part.is_empty() => {
            return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{}", item.bytes))])
                .into_response();
        }
        Some(part) => (StatusCode::PARTIAL_CONTENT, part),
    };
    if start > 0 && file.seek(SeekFrom::Start(start)).await.is_err() {
        return gone();
    }
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, keep)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, end - start);
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{}/{}", end - 1, item.bytes));
    }
    response
        .body(Body::from_stream(pieces(file, end - start)))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Read as the browser takes it, so a slow one costs no memory.
pub(crate) fn pieces(file: File, left: u64) -> impl Stream<Item = io::Result<Bytes>> {
    futures_util::stream::unfold((file, left), |(mut file, left)| async move {
        if left == 0 {
            return None;
        }
        let mut piece = vec![0; left.min(PIECE) as usize];
        match file.read(&mut piece).await {
            Ok(0) => Some((Err(io::ErrorKind::UnexpectedEof.into()), (file, 0))),
            Ok(n) => {
                piece.truncate(n);
                Some((Ok(Bytes::from(piece)), (file, left - n as u64)))
            }
            Err(e) => Some((Err(e), (file, 0))),
        }
    })
}

/// The part a `Range` header asks for: empty when there is no such part, `None`
/// when it is of a kind that may be ignored.
fn part(range: &str, size: u64) -> Option<Range<u64>> {
    let (from, to) = range.strip_prefix("bytes=")?.split_once('-')?;
    let number = |s: &str| s.parse::<u64>().ok().filter(|_| s.bytes().all(|b| b.is_ascii_digit()));
    let part = match (from, to) {
        ("", last) => size.saturating_sub(number(last)?)..size,
        (from, "") => number(from)?..size,
        (from, to) => {
            let (from, to) = (number(from)?, number(to)?);
            if to < from {
                return None;
            }
            from..to.saturating_add(1).min(size)
        }
    };
    Some(if part.start >= part.end { 0..0 } else { part })
}

#[cfg(test)]
mod tests {
    use super::part;

    #[test]
    fn parts_never_reach_beyond_the_file() {
        for (range, want) in [
            ("bytes=0-", Some(0..100)),
            ("bytes=10-19", Some(10..20)),
            ("bytes=90-18446744073709551615", Some(90..100)),
            ("bytes=-30", Some(70..100)),
            ("bytes=-500", Some(0..100)),
            ("bytes=100-", Some(0..0)),
            ("bytes=-0", Some(0..0)),
            ("bytes=20-10", None),
            ("bytes=1-2,5-6", None),
            ("bytes=+1-2", None),
            ("bytes=99999999999999999999-", None),
            ("lines=1-2", None),
            ("", None),
        ] {
            assert_eq!(part(range, 100), want, "{range}");
        }
        assert_eq!(part("bytes=0-", 0), Some(0..0));
    }
}
