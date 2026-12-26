//! Live sound of the chosen receiver as an endless WAV file, for players and for
//! programs behind them. Over plain HTTP or a websocket, and only with the token.

use super::{
    Links,
    feed::{self, Client, SOUND_RATE},
};
use crate::{hub::Hub, limits::Slot, serving::Stay};
use axum::{
    Extension,
    body::{Body, Bytes},
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::stream;
use serde::Deserialize;
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};

/// Pieces of 20 ms that may wait for a slow line. Later ones are lost.
const WAITING: usize = 100;
const SEND_TIME: Duration = Duration::from_secs(20);

#[derive(Deserialize)]
pub struct Key {
    #[serde(default)]
    token: String,
}

pub async fn listen(
    State(hub): State<Arc<Hub>>,
    stay: Option<Extension<Stay>>,
    Query(Key { token }): Query<Key>,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let links = &hub.links;
    if !links.settings().sound {
        return (StatusCode::NOT_FOUND, "There is nothing here.").into_response();
    }
    let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()?.strip_prefix("Bearer "));
    if !links.token_is(bearer.unwrap_or(&token)) {
        return (StatusCode::FORBIDDEN, "This needs the token the owner has.").into_response();
    }
    let Some(slot) = links.sound_slot() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "Too many programs are listening.").into_response();
    };
    let sound = match Sound::start(links, slot) {
        Ok(sound) => sound,
        Err(e) => {
            tracing::error!("cannot start the live sound: {e}");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    if let Ok(upgrade) = upgrade {
        return upgrade.max_message_size(1024).on_upgrade(move |socket| sound.into_socket(socket));
    }
    let pieces = stream::unfold((sound, stay), |(mut sound, stay)| async move {
        // The server ends connections that take too long, unless they get somewhere.
        if let Some(Extension(stay)) = &stay {
            stay.longer();
        }
        let piece = sound.next().await?;
        Some((Ok::<_, std::convert::Infallible>(piece), (sound, stay)))
    });
    ([(header::CONTENT_TYPE, "audio/wav")], Body::from_stream(pieces)).into_response()
}

/// What is on its way to one program.
struct Sound {
    begun: bool,
    pieces: mpsc::Receiver<Bytes>,
    end: watch::Receiver<u32>,
    _slot: Slot,
}

impl Sound {
    fn start(links: &Links, slot: Slot) -> std::io::Result<Self> {
        let (out, pieces) = mpsc::channel(WAITING);
        let end = links.streams.subscribe();
        feed::start(links.ears.clone(), Client::Sound { state: links.watch(), out })?;
        Ok(Self { begun: false, pieces, end, _slot: slot })
    }

    async fn next(&mut self) -> Option<Bytes> {
        if !self.begun {
            self.begun = true;
            return Some(header());
        }
        tokio::select! {
            _ = self.end.changed() => None,
            piece = self.pieces.recv() => piece,
        }
    }

    async fn into_socket(mut self, mut socket: WebSocket) {
        loop {
            tokio::select! {
                piece = self.next() => {
                    let Some(piece) = piece else { return };
                    if !matches!(timeout(SEND_TIME, socket.send(Message::Binary(piece))).await, Ok(Ok(()))) {
                        return;
                    }
                }
                // There is nothing to say to it.
                said = socket.recv() => if !matches!(said, Some(Ok(Message::Ping(_) | Message::Pong(_)))) { return },
            }
        }
    }
}

/// One channel of 16-bit samples. The lengths are the most there can be, which players
/// take for a file without an end.
fn header() -> Bytes {
    const LONGEST: [u8; 4] = u32::MAX.to_le_bytes();
    let mut out = Vec::with_capacity(44);
    out.extend(b"RIFF");
    out.extend(LONGEST);
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(SOUND_RATE.to_le_bytes());
    out.extend((SOUND_RATE * 2).to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(LONGEST);
    out.into()
}
