//! What the owner's page asks: which receiver other programs steer, and what they did
//! to it. Everything here needs the owner's session.

use super::{Refused, State as Now};
use crate::{
    http::session_cookie,
    hub::{Hub, NotSaved},
    serving::Stay,
    settings::{aside, body, owner},
};
use axum::{
    Extension, Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse, Response,
        sse::{Event, Sse},
    },
};
use cq_proto::RxSpec;
use futures_util::stream;
use serde::{Deserialize, Serialize};
use std::{convert::Infallible, net::SocketAddr, sync::Arc, time::Duration};
use tokio::time::sleep;

/// Often enough that proxies keep the line open and a signed-out page is let go soon.
const STILL_HERE: Duration = Duration::from_secs(10);

pub async fn links(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match owner(&hub, &headers) {
        Ok(()) => Json(describe(&hub)).into_response(),
        Err(no) => no.into_response(),
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "LinksChange"))]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Change {
    /// Choose this receiver, or say how it is set now. `seen` is the last change by a
    /// program that the page knows of.
    Choose {
        id: String,
        seen: u64,
        spec: RxSpec,
    },
    Release {
        id: String,
    },
    NewToken,
}

pub async fn change(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let session = session_cookie(request.headers()).unwrap_or_default().to_owned();
    let body = match body(&hub, request, 1024).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(change) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "That makes no sense.").into_response();
    };
    match change {
        Change::Choose { id, seen, spec } => match hub.links.choose(&id, spec, seen, &hub.heard_by(&session)) {
            Ok(()) => {}
            Err(Refused::Impossible(why)) => return (StatusCode::UNPROCESSABLE_ENTITY, why).into_response(),
            Err(_) => return (StatusCode::CONFLICT, Json(describe(&hub))).into_response(),
        },
        Change::Release { id } => hub.links.release(&id),
        Change::NewToken => {
            if !hub.links.settings().sound {
                return (StatusCode::UNPROCESSABLE_ENTITY, "Live sound is off.").into_response();
            }
            let renew = |hub: &Arc<Hub>| {
                hub.links.renew_token().map_err(|e| {
                    tracing::error!("cannot renew the token: {e:#}");
                    NotSaved::Failed
                })
            };
            if aside(&hub, renew).await.is_err() {
                return (StatusCode::INTERNAL_SERVER_ERROR, "The server could not write it to its disk.")
                    .into_response();
            }
        }
    }
    Json(describe(&hub)).into_response()
}

/// What is null is switched off.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "LinksAnswer"))]
pub(crate) struct Answer {
    control: Option<Port>,
    raw: Option<Port>,
    sound: Option<Sound>,
    state: Now,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "LinksPort"))]
#[serde(untagged)]
enum Port {
    Open { at: SocketAddr, used: usize },
    Shut { trouble: String },
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "LinksSound"))]
struct Sound {
    token: String,
    used: usize,
}

fn describe(hub: &Hub) -> Answer {
    let links = &hub.links;
    let port = |listening: &Option<Result<SocketAddr, String>>, used: usize| {
        listening.as_ref().map(|l| match l {
            Ok(at) => Port::Open { at: *at, used },
            Err(why) => Port::Shut { trouble: why.clone() },
        })
    };
    let listening = crate::lock(&links.listening);
    let sound = || Sound { token: crate::lock(&links.token).clone(), used: links.sound.used() };
    Answer {
        control: port(&listening.control, links.controllers.used()),
        raw: port(&listening.raw, links.raw.used()),
        sound: links.settings().sound.then(sound),
        state: links.state(),
    }
}

/// Tells the page at once when a program turned the knob.
pub async fn follow(State(hub): State<Arc<Hub>>, stay: Option<Extension<Stay>>, headers: HeaderMap) -> Response {
    if let Err(no) = owner(&hub, &headers) {
        return no.into_response();
    }
    let session = session_cookie(&headers).unwrap_or_default().to_owned();
    let mut news = hub.links.watch();
    news.mark_changed();
    let end = hub.links.streams.subscribe();
    let events = stream::unfold((hub, news, end, stay), move |(hub, mut news, mut end, stay)| {
        let session = session.clone();
        async move {
            if let Some(Extension(stay)) = &stay {
                stay.longer();
            }
            let event = tokio::select! {
                _ = end.changed() => return None,
                changed = news.changed() => {
                    changed.ok()?;
                    let state = news.borrow_and_update().clone();
                    Event::default().json_data(state).ok()?
                }
                () = sleep(STILL_HERE) => Event::default().comment(""),
            };
            hub.auth.is_owner(&session).then_some((Ok::<_, Infallible>(event), (hub, news, end, stay)))
        }
    });
    Sse::new(events).into_response()
}
