//! What the owner's settings page asks for. Everything here needs the owner's session,
//! or for a few things that of a helper: see [`crate::people::Right`].

use crate::{
    address::{self, shortened},
    blocked::Block,
    bookmarks::{self, Bookmark, Done},
    deeds::Kind,
    hub::{Guest, Hub, Kept, NotSaved, now_ms},
    openwebrx,
    people::{Rank, Right, Standing},
    place::Sun,
    plan, programs,
    radios::Radios,
    reports, tuner,
};
use axum::{
    Json,
    body::{Body, to_bytes},
    extract::{Query, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use cq_proto::Role;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, net::IpAddr, sync::Arc};

/// Far more than the most radios with the most bands need.
const MOST_SETTINGS: usize = 2 << 20;
/// OpenWebRX keeps its settings in one file of a few hundred kilobytes at most.
const MOST_IMPORT: usize = 4 << 20;

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadiosChange"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    revision: u64,
    radios: Radios,
}

pub async fn radios(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match owner(&hub, &headers) {
        Ok(()) => Json(describe(&hub, &hub.radios())).into_response(),
        Err(no) => no.into_response(),
    }
}

pub async fn change_radios(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match body(&hub, request, MOST_SETTINGS).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(Change { revision, radios }) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    let done = aside(&hub, move |hub| hub.change_radios(revision, radios)).await;
    answer(done).unwrap_or_else(|kept| Json(describe(&hub, &kept)).into_response())
}

pub async fn station(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match owner(&hub, &headers) {
        Ok(()) => Json(about_station(&hub)).into_response(),
        Err(no) => no.into_response(),
    }
}

/// With the name and sentence that count while the owner has given none here.
fn about_station(hub: &Hub) -> StationAnswer {
    let about = hub.workshop.reports.describe();
    StationAnswer { about, usual_name: hub.config.station.clone(), usual_about: cq_web::ABOUT }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct StationAnswer {
    #[serde(flatten)]
    about: reports::Described,
    usual_name: String,
    usual_about: &'static str,
}

/// Passwords only go in. What comes back says whether there is one.
pub async fn change_secrets(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match body(&hub, request, 1024).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(new) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    let done = aside(&hub, move |hub| hub.change_secrets(new)).await;
    answer(done).unwrap_or_else(|()| Json(about_station(&hub)).into_response())
}

pub async fn change_station(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match body(&hub, request, 4096).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(station) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    let done = aside(&hub, move |hub| hub.change_station(station)).await;
    answer(done).unwrap_or_else(|()| Json(about_station(&hub)).into_response())
}

/// Some fields of the station, by what they were on the page that changes them and what
/// they are to be.
#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "PartChange"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Part {
    #[cfg_attr(test, ts(type = "Record<string, unknown>"))]
    pub was: Map<String, Value>,
    #[cfg_attr(test, ts(type = "Record<string, unknown>"))]
    pub now: Map<String, Value>,
}

/// `here` with some fields changed, if they still are what they `was`.
pub(crate) fn with(
    here: &impl Serialize,
    was: &Map<String, Value>,
    now: Map<String, Value>,
) -> Result<Value, NotSaved> {
    let nonsense = || NotSaved::Mistake("Those settings make no sense.".into());
    let Ok(Value::Object(mut all)) = serde_json::to_value(here) else { return Err(nonsense()) };
    // What is empty may be left out on either side.
    let word = |v: Option<&Value>| v.filter(|v| **v != "").cloned().unwrap_or_default();
    for (key, new) in now {
        let old = word(all.get(&key));
        // On a slow line a switch is pressed twice, and somebody else may have wanted the same.
        if old != word(was.get(&key)) && old != word(Some(&new)) {
            return Err(NotSaved::Outdated);
        }
        if new.is_null() {
            all.remove(&key)
        } else {
            all.insert(key, new)
        };
    }
    Ok(Value::Object(all))
}

/// The same for a few fields only. What somebody else changed meanwhile stays.
pub async fn change_part_of_station(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match body(&hub, request, 8192).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(Part { was, now }) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    let done = aside(&hub, move |hub| hub.change_part_of_station(&was, now)).await;
    answer(done).unwrap_or_else(|()| Json(about_station(&hub)).into_response())
}

pub async fn listeners(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match allowed(&hub, &headers, Right::MindListeners) {
        Ok(standing) => Json(guests(&hub, &standing)).into_response(),
        Err(no) => no.into_response(),
    }
}

/// Helpers see as much of an address as it takes to tell people apart, and a name
/// instead of a network where they can take back a block.
fn guests(hub: &Hub, standing: &Standing) -> ListenersAnswer {
    let whole = standing.may(Right::Everything);
    let mut here = hub.guests();
    let blocked = hub.blocked.list(now_ms());
    if whole {
        let lands = hub.door.lands();
        for guest in &mut here {
            guest.country = lands.as_ref().and_then(|l| l.of(guest.ip));
        }
        let known =
            |(ip, Block { until_ms, by }): (IpAddr, Block)| (ip.to_string(), KeptOut { until_ms, by, id: None });
        return ListenersAnswer { here, blocked: blocked.into_iter().map(known).collect() };
    }
    for guest in &mut here {
        guest.address = shortened(guest.ip);
    }
    let known = |(ip, b): (IpAddr, Block)| {
        let id = b.by.is_some().then(|| hub.blocked.id(ip));
        (shortened(ip), KeptOut { until_ms: b.until_ms, by: b.by, id })
    };
    ListenersAnswer { here, blocked: blocked.into_iter().map(known).collect() }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ListenersAnswer {
    here: Vec<Guest>,
    /// Each with its network, or for a helper the beginning of that.
    blocked: Vec<(String, KeptOut)>,
}

/// A [`Block`] as the page is told of it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct KeptOut {
    /// Null for good.
    until_ms: Option<u64>,
    /// The helper who did it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    by: Option<String>,
    /// For a helper, who can take this one back: what to call it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    id: Option<String>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ListenersChange"))]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Guests {
    /// With `hours` they stay out that long, and with 0 for good.
    SendAway {
        id: u64,
        #[cfg_attr(test, ts(optional = nullable))]
        hours: Option<u32>,
    },
    /// For the owner, who knows the address.
    Allow { network: IpAddr },
    /// For a helper: the id of a block that a helper made.
    LetIn { id: String },
}

pub async fn change_listeners(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let headers = request.headers().clone();
    let body = match body_for(&hub, request, 1024, Right::MindListeners).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let not_saved = |e: anyhow::Error| {
        tracing::error!("cannot keep who is blocked: {e:#}");
        NotSaved::Failed
    };
    let Ok(change) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "That makes no sense.").into_response();
    };
    let needed = if matches!(change, Guests::Allow { .. }) { Right::Everything } else { Right::MindListeners };
    let asked = headers.clone();
    let work = move |hub: &Arc<Hub>| {
        // It may have waited for its turn. Who does it is asked together with whether they may, or
        // what a helper does while they are signed out would count as the owner's.
        let standing = match allowed(hub, &asked, needed) {
            Ok(standing) => standing,
            Err(no) => return Ok(Err(no)),
        };
        let helper = standing.helper();
        match change {
            Guests::SendAway { id, hours } => {
                let until = |hours: u32| (hours > 0).then(|| now_ms() + u64::from(hours) * 3_600_000);
                let by = helper.map(String::from);
                hub.send_away(id, hours.map(|h| Block { until_ms: until(h), by }), helper)?;
            }
            Guests::Allow { network } => hub.blocked.allow(network, now_ms()).map_err(not_saved)?,
            Guests::LetIn { id } => {
                if let Some((network, kept)) = hub.blocked.allow_by_id(&id, now_ms()) {
                    if let Some(name) = helper {
                        hub.did(name, Kind::LetIn, format!("Let {} in again", shortened(network)));
                    }
                    kept.map_err(not_saved)?;
                }
            }
        }
        Ok(Ok(()))
    };
    answer(aside(&hub, work).await).unwrap_or_else(|done| match done.and_then(|()| allowed(&hub, &headers, needed)) {
        Ok(standing) => Json(guests(&hub, &standing)).into_response(),
        Err(no) => no.into_response(),
    })
}

#[derive(Deserialize)]
pub struct Stretch {
    low: f64,
    high: f64,
}

#[derive(Deserialize)]
pub struct Where {
    band: Option<String>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct AlwaysOn {
    decoder: String,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    freq_hz: f64,
}

/// What is always decoded on a band that is on now, for everyone who may read it.
pub async fn always(State(hub): State<Arc<Hub>>, Query(at): Query<Where>, headers: HeaderMap) -> Response {
    let role = if owner(&hub, &headers).is_ok() { Role::Owner } else { Role::Visitor };
    let one = |(decoder, freq_hz)| AlwaysOn { decoder, freq_hz };
    Json(hub.always_on(role, at.band.as_deref()).into_iter().map(one).collect::<Vec<_>>()).into_response()
}

/// Which shortwave stations are on now, for everyone.
pub async fn guide(State(hub): State<Arc<Hub>>, Query(Stretch { low, high }): Query<Stretch>) -> Response {
    Json(hub.workshop.names.on_now(low, high, now_ms())).into_response()
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct GuideImported {
    /// How many.
    programs: usize,
}

pub async fn import_guide(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match body(&hub, request, MOST_IMPORT).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    match hub.import_guide(&String::from_utf8_lossy(&body)) {
        Ok(programs) => Json(GuideImported { programs }).into_response(),
        Err(why) => (StatusCode::UNPROCESSABLE_ENTITY, why).into_response(),
    }
}

/// For everyone. How far away each is, and an order that comes from that, would together tell
/// exactly where the station is, so only the owner gets it.
pub async fn bookmarks(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    Json(bookmarks_for(&hub, &headers)).into_response()
}

fn bookmarks_for(hub: &Hub, headers: &HeaderMap) -> Vec<Bookmark> {
    let mut all = hub.bookmarks();
    if owner(hub, headers).is_err() {
        all.iter_mut().for_each(|b| b.km = None);
        bookmarks::in_public_order(&mut all);
    }
    all
}

pub async fn change_bookmarks(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let headers = request.headers().clone();
    let helper = helper(&hub, &headers);
    let body = match body_for(&hub, request, MOST_SETTINGS, Right::EditBookmarks).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(mut change) = serde_json::from_slice::<bookmarks::Change>(&body) else {
        return (StatusCode::BAD_REQUEST, "Those bookmarks make no sense.").into_response();
    };
    // What a helper's page shows is only roughly how far away they are.
    if owner(&hub, &headers).is_err() {
        change.add.iter_mut().for_each(|b| b.km = None);
    }
    let mut outdated = false;
    let result = hub.change_bookmarks(|all| {
        change.apply(all).map_err(|name| {
            outdated = true;
            format!("Somebody else changed or removed {name} meanwhile.")
        })
    });
    if let (Ok(Some(deed)), Some(name)) = (result.as_ref().map(Done::words), helper) {
        hub.did(&name, Kind::Bookmarks, deed);
    }
    let mut response = answer(result).unwrap_or_else(|_| Json(bookmarks_for(&hub, &headers)).into_response());
    if outdated {
        *response.status_mut() = StatusCode::CONFLICT;
    }
    response
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct BookmarksImported {
    bookmarks: Vec<Bookmark>,
    new: usize,
    left_out: usize,
}

pub async fn import_bookmarks(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let headers = request.headers().clone();
    let helper = helper(&hub, &headers);
    let body = match body_for(&hub, request, MOST_IMPORT, Right::EditBookmarks).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let text = String::from_utf8_lossy(&body);
    answer(hub.change_bookmarks(|all| bookmarks::import(&text, all))).unwrap_or_else(|(new, left_out)| {
        if let Some(name) = helper.filter(|_| new > 0) {
            hub.did(&name, Kind::Bookmarks, format!("Bookmarks for everyone: {new} added from a file"));
        }
        Json(BookmarksImported { bookmarks: bookmarks_for(&hub, &headers), new, left_out }).into_response()
    })
}

/// Do this where waiting for the disk holds nobody up.
pub(crate) async fn aside<T: Send + 'static>(
    hub: &Arc<Hub>,
    what: impl FnOnce(&Arc<Hub>) -> Result<T, NotSaved> + Send + 'static,
) -> Result<T, NotSaved> {
    let hub = hub.clone();
    tokio::task::spawn_blocking(move || what(&hub)).await.unwrap_or(Err(NotSaved::Failed))
}

/// What went wrong as an answer, or the result to make one from.
pub fn answer<T>(result: Result<T, NotSaved>) -> Result<Response, T> {
    Ok(match result {
        Ok(result) => return Err(result),
        Err(NotSaved::Outdated) => {
            (StatusCode::CONFLICT, "These settings were changed somewhere else meanwhile.").into_response()
        }
        Err(NotSaved::Mistake(why)) => (StatusCode::UNPROCESSABLE_ENTITY, why).into_response(),
        Err(NotSaved::Failed) => {
            (StatusCode::INTERNAL_SERVER_ERROR, "The server could not write them to its disk.").into_response()
        }
    })
}

/// Shows what an import would give. Nothing changes until the owner saves it.
pub async fn import(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match body(&hub, request, MOST_IMPORT).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let import = std::str::from_utf8(&body)
        .map_err(|_| "That is not a settings.json file.".into())
        .and_then(|text| openwebrx::import(text, &hub.radios().radios));
    match import {
        Ok(import) => Json(import).into_response(),
        Err(why) => (StatusCode::UNPROCESSABLE_ENTITY, why).into_response(),
    }
}

fn describe(hub: &Hub, kept: &Kept) -> RadiosAnswer {
    RadiosAnswer {
        revision: kept.revision,
        radios: kept.radios.clone(),
        running: hub.tuners().iter().map(|t| t.report()).collect(),
        dials: plan::dials().collect(),
        history_bytes: hub.workshop.keeping.history_bytes(),
        installed: programs::installed(),
        programs: programs::describe(hub),
        sun: hub.workshop.reports.station().place().map(|p| p.sun(now_ms())),
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct RadiosAnswer {
    revision: u64,
    radios: Radios,
    running: Vec<tuner::Report>,
    /// Every decoder that can always run, with each frequency it is used on.
    #[cfg_attr(test, ts(as = "Vec<(String, cq_proto::types::Hz)>"))]
    dials: Vec<(String, f64)>,
    history_bytes: u64,
    /// Which programs could be started here.
    installed: BTreeMap<programs::Program, bool>,
    /// By the id of the radio.
    programs: BTreeMap<String, programs::Seen>,
    /// Null while nobody said where the station is.
    sun: Option<Sun>,
}

pub(crate) type No = (StatusCode, &'static str);

pub(crate) fn rank(hub: &Hub, headers: &HeaderMap) -> Rank {
    standing(hub, headers).rank
}

fn standing(hub: &Hub, headers: &HeaderMap) -> Standing {
    crate::http::session_cookie(headers).map_or(Standing::VISITOR, |session| hub.auth.standing(session))
}

/// The name of the helper who asks, if it is one.
fn helper(hub: &Hub, headers: &HeaderMap) -> Option<String> {
    standing(hub, headers).helper().map(String::from)
}

/// Whether whoever asks has this right now, and who they are.
pub(crate) fn allowed(hub: &Hub, headers: &HeaderMap, right: Right) -> Result<Standing, No> {
    let standing = standing(hub, headers);
    match standing.rank {
        _ if standing.may(right) => Ok(standing),
        Rank::Visitor if right == Right::Everything => Err((StatusCode::UNAUTHORIZED, "Sign in as the owner first.")),
        Rank::Visitor => Err((StatusCode::UNAUTHORIZED, "Sign in as the owner or a helper first.")),
        _ => Err((StatusCode::FORBIDDEN, right.not_given())),
    }
}

pub(crate) fn owner(hub: &Hub, headers: &HeaderMap) -> Result<(), No> {
    allowed(hub, headers, Right::Everything).map(|_| ())
}

/// Reads a large body, but only from the owner's own page.
pub(crate) async fn body(hub: &Hub, request: Request<Body>, most: usize) -> Result<axum::body::Bytes, No> {
    body_for(hub, request, most, Right::Everything).await
}

/// The same for whoever has this right.
pub(crate) async fn body_for(
    hub: &Hub,
    request: Request<Body>,
    most: usize,
    right: Right,
) -> Result<axum::body::Bytes, No> {
    if !address::origin_allowed(request.headers(), &hub.options().origins) {
        return Err((StatusCode::FORBIDDEN, "This page may not do that."));
    }
    allowed(hub, request.headers(), right)?;
    let headers = request.headers().clone();
    let body = to_bytes(request.into_body(), most).await;
    // It may have taken its time, and they may have lost the right meanwhile.
    allowed(hub, &headers, right)?;
    body.map_err(|_| (StatusCode::PAYLOAD_TOO_LARGE, "That is too much."))
}
