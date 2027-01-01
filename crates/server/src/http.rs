//! Pages, sign-in, health and the way in to the websocket.

use crate::{
    address,
    auth::{Busy, COOKIE, SESSION_LIFE},
    backup, changes, check, deeds, door, elsewhere, finding,
    gallery::serve,
    heard,
    hub::{Hub, now_ms, sent_away},
    keeping,
    limits::{Full, Slot, Slots, Who},
    links, lock, map, markers, metrics, options, overview,
    people::{self, Rank},
    programs, repeaters, robots,
    serving::Prompt,
    session::{self, Visit},
    settings, themes,
};
use axum::{
    Extension, Json, Router,
    body::{Body, Bytes, HttpBody},
    extract::{ConnectInfo, DefaultBodyLimit, Request, State, WebSocketUpgrade},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use http_body::{Frame, SizeHint};
use serde::Deserialize;
use std::{
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Duration, Instant},
};

const MAX_MESSAGE: usize = 4096;
pub const KEEP: &str = "public, max-age=31536000, immutable";
const REQUEST_TIME: Duration = Duration::from_secs(10);
/// For the large files there are, and for making a backup. Only the owner's are waited for.
const LARGE_TIME: Duration = Duration::from_secs(110);

const HEADERS: [(HeaderName, HeaderValue); 7] = [
    (
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; \
             connect-src 'self'; worker-src 'self'; media-src 'self' blob:; manifest-src 'self'; base-uri 'none'; \
             form-action 'self'; frame-ancestors 'none'",
        ),
    ),
    (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
    (header::REFERRER_POLICY, HeaderValue::from_static("no-referrer")),
    (HeaderName::from_static("cross-origin-opener-policy"), HeaderValue::from_static("same-origin")),
    (HeaderName::from_static("cross-origin-resource-policy"), HeaderValue::from_static("same-origin")),
    (
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=()"),
    ),
];

type Peer = ConnectInfo<SocketAddr>;

/// The files that name the station, made again when the owner calls it something else.
#[derive(Default)]
struct Front(Mutex<Option<Named>>);

struct Named {
    called: (String, String),
    files: Vec<(&'static str, cq_web::File)>,
}

impl Front {
    fn get(&self, hub: &Hub, path: &str) -> Option<cq_web::File> {
        if !matches!(path, cq_web::PAGE | cq_web::MANIFEST) {
            return None;
        }
        let called = hub.called();
        let mut kept = lock(&self.0);
        if kept.as_ref().is_none_or(|k| k.called != called) {
            let files = hub.workshop.parts.assets.front(&called.0, &called.1);
            *kept = Some(Named { called, files });
        }
        kept.as_ref()?.files.iter().find(|(name, _)| *name == path).map(|(_, file)| file.clone())
    }
}

/// [`crate::serving`] tells it who is asking.
pub fn router(hub: Arc<Hub>, requests: Arc<Slots>) -> Router {
    // What a station has to offer is not for those its owner blocked.
    let offered = Router::new()
        .route("/api/always", get(settings::always))
        .route("/api/map", get(map::describe))
        .route("/api/markers", get(markers::list).post(markers::change))
        .route("/api/guide", get(settings::guide).post(settings::import_guide))
        .route("/api/bookmarks", get(settings::bookmarks).post(settings::change_bookmarks))
        .route("/api/gallery", get(serve::list).post(serve::change))
        .route("/api/gallery/{id}", get(serve::file))
        .route("/api/heard", get(heard::read).post(heard::change))
        // The owner's, and what they open to visitors.
        .route("/api/elsewhere", get(elsewhere::web::show).put(elsewhere::web::change))
        .route("/api/elsewhere/map", post(elsewhere::directory::web::show))
        .route_layer(middleware::from_fn_with_state(hub.clone(), only_welcome));
    Router::new()
        .merge(offered)
        .route("/ws", get(websocket))
        .route("/healthz", get(health))
        // Whoever has its token may listen from anywhere.
        .route("/api/sound.wav", get(links::sound::listen))
        .route("/robots.txt", get(async || robots::RULES))
        .route("/api/sign-in", post(sign_in))
        .route("/api/sign-out", post(sign_out))
        .route("/api/radios", get(settings::radios).put(settings::change_radios))
        .route("/api/radios/import", post(settings::import))
        .route("/api/radios/find", get(finding::state).post(finding::look))
        .route("/api/radios/program", get(programs::state).post(programs::restart))
        .route("/api/overview", get(overview::show))
        .route("/api/changes", get(changes::show))
        .route("/api/check", post(check::start))
        .route("/api/backup", post(backup::serve::save))
        .route(
            "/api/station",
            get(settings::station).put(settings::change_station).patch(settings::change_part_of_station),
        )
        .route("/api/options", get(options::show).put(options::change))
        .route("/api/kept", get(keeping::show).put(keeping::change).post(keeping::clear))
        .route("/api/station/secrets", put(settings::change_secrets))
        .route("/metrics", get(metrics::text))
        .route("/metrics.json", get(metrics::json))
        .route("/api/listeners", get(settings::listeners).post(settings::change_listeners))
        .route("/api/people", get(people::list).post(people::change))
        .route("/api/deeds", get(deeds::show))
        .route("/api/door", get(door::show).put(door::change).patch(door::change_part))
        .route("/api/door/countries", post(door::take_countries))
        .route("/api/links", get(links::web::links).post(links::web::change))
        .route("/api/links/follow", get(links::web::follow))
        .route("/api/elsewhere/visitors", get(elsewhere::guests::show).put(elsewhere::guests::change))
        .route("/api/elsewhere/never", get(elsewhere::never::show).put(elsewhere::never::change))
        .route("/map/{name}", get(map::square))
        .route("/api/markers/import", post(markers::import))
        .route("/api/bookmarks/import", post(settings::import_bookmarks))
        .route("/api/bookmarks/repeaters", post(repeaters::read))
        .route("/api/themes", get(themes::list).post(themes::upload))
        .route("/api/themes/{slug}", delete(themes::remove))
        .route("/themes/{slug}/{file}", get(themes::file))
        .fallback(asset)
        .layer(Extension(Arc::new(Front::default())))
        .layer(DefaultBodyLimit::max(1024))
        .layer(middleware::from_fn_with_state((hub.clone(), requests), a_few_at_once))
        .layer(middleware::from_fn(add_headers))
        .with_state(hub)
}

async fn add_headers(request: Request, next: Next) -> Response {
    // A body that never comes must not hold the connection. For a websocket this
    // is only the answer that starts it.
    let path = request.uri().path();
    let front = path == "/";
    let patience = patience(request.method(), path);
    let answer = tokio::time::timeout(patience, next.run(request)).await;
    let mut response = answer.unwrap_or_else(|_| StatusCode::REQUEST_TIMEOUT.into_response());
    for (name, value) in HEADERS {
        response.headers_mut().insert(name, value);
    }
    if !front {
        response.headers_mut().insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    }
    response.headers_mut().entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    response
}

/// How long an answer may take, what is sent for it included.
fn patience(method: &Method, path: &str) -> Duration {
    // The last two ask others first.
    const LARGE: [&str; 5] = ["/api/themes", "/api/door/countries", "/api/backup", "/api/elsewhere/map", "/api/check"];
    if method == Method::POST && LARGE.contains(&path) { LARGE_TIME } else { REQUEST_TIME }
}

/// Behind a proxy all connections come from one place, so this counts what each
/// address behind it asks for at the same time, until the answer has left.
async fn a_few_at_once(
    State((hub, requests)): State<(Arc<Hub>, Arc<Slots>)>,
    ConnectInfo(peer): Peer,
    request: Request,
    next: Next,
) -> Response {
    let from = client(&hub, peer, request.headers());
    let slot = requests.take(Who::Visitor(from)).ok();
    if slot.is_none() && settings::rank(&hub, request.headers()) == Rank::Visitor {
        return (StatusCode::TOO_MANY_REQUESTS, "Too many requests from your address at once.").into_response();
    }
    next.run(request).await.map(|body| Body::new(Held { body, _slot: slot }))
}

/// An answer that gives something back once it has been sent or given up.
struct Held {
    body: Body,
    _slot: Option<Slot>,
}

impl HttpBody for Held {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// The owner and those they added get in from anywhere.
async fn only_welcome(State(hub): State<Arc<Hub>>, ConnectInfo(peer): Peer, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let from = client(&hub, peer, headers);
    let blocked = hub.blocked.by_helper(from, now_ms());
    let kept_out = blocked.is_some() || hub.door.shuts_out(from);
    if kept_out && settings::rank(&hub, headers) == Rank::Visitor {
        return turned_away(blocked == Some(true));
    }
    next.run(request).await
}

fn turned_away(by_helper: bool) -> Response {
    let who = if by_helper { "A helper" } else { "The owner" };
    (StatusCode::FORBIDDEN, format!("{who} of this station doesn't let you in.")).into_response()
}

async fn websocket(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): Peer,
    Extension(prompt): Extension<Prompt>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    // Read once: with another list of proxies further down, a visitor could pass for a proxy.
    let options = hub.options();
    if !address::origin_allowed(&headers, &options.origins) {
        return (StatusCode::FORBIDDEN, "This page may not connect here.").into_response();
    }
    let address = address::client(peer.ip(), &headers, &options.trusted_proxies);
    let rank = settings::rank(&hub, &headers);
    let session = session_cookie(&headers).filter(|_| rank != Rank::Visitor).map(String::from);
    let refuse = |upgrade: WebSocketUpgrade, status: StatusCode, why: &'static str| match hub
        .refused
        .take(Who::Visitor(address))
    {
        Ok(slot) => upgrade.max_message_size(MAX_MESSAGE).max_frame_size(MAX_MESSAGE).on_upgrade(async move |socket| {
            session::refuse(socket, why).await;
            drop(slot);
        }),
        Err(_) => (status, why).into_response(),
    };
    if let Some(by_helper) = hub.blocked.by_helper(address, now_ms()).filter(|_| session.is_none()) {
        return refuse(upgrade, StatusCode::FORBIDDEN, sent_away(by_helper));
    }
    let robots = &hub.door.robots;
    let pass = cookie_of(&headers, robots::COOKIE);
    // Others may share the address with a program, and have loaded the page.
    let is_out = || !pass.is_some_and(|p| robots.is_pass(p, now_ms())) && robots.is_out(address, Instant::now());
    if session.is_none() && hub.door.minds_robots(address) && is_out() {
        return (StatusCode::TOO_MANY_REQUESTS, "This is for people with a browser. Open the page instead.")
            .into_response();
    }
    let loaded = robots.has_loaded_page(address, pass, Instant::now(), now_ms());
    let who = if rank == Rank::Owner { Who::Owner } else { Who::Visitor(address) };
    let slot = match hub.connections.take(who) {
        Ok(slot) => slot,
        Err(Full::Everyone) => {
            return refuse(
                upgrade,
                StatusCode::SERVICE_UNAVAILABLE,
                "The radio is full. You get in as soon as someone leaves.",
            );
        }
        Err(Full::Address) => {
            let why = "Too many windows are open from your address. Close one, and this one goes on.";
            return refuse(upgrade, StatusCode::TOO_MANY_REQUESTS, why);
        }
    };
    if address::is_unlisted_proxy(peer.ip(), &headers, &options.trusted_proxies) {
        hub.overview.came_by_proxy(peer.ip(), Instant::now());
    } else if address::is_direct(peer.ip(), &headers) {
        hub.overview.came_directly(peer.ip(), Instant::now());
    }
    prompt.on();
    upgrade
        .max_message_size(MAX_MESSAGE)
        .max_frame_size(MAX_MESSAGE)
        .on_upgrade(move |socket| session::run(socket, hub, Visit { address, session, loaded, slot }))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub(crate) struct SignIn {
    /// Of someone the owner added. The owner's key goes without one.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    name: Option<String>,
    key: String,
}

async fn sign_in(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): Peer,
    headers: HeaderMap,
    Json(SignIn { name, key }): Json<SignIn>,
) -> Response {
    if !address::origin_allowed(&headers, &hub.options().origins) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !hub.tries.allow(client(&hub, peer, &headers), Instant::now()) {
        return (StatusCode::TOO_MANY_REQUESTS, "Too many tries. Wait a minute.").into_response();
    }
    let name = name.filter(|n| !n.trim().is_empty());
    let token = match &name {
        None => {
            let auth = hub.auth.clone();
            tokio::task::spawn_blocking(move || auth.sign_in(&key)).await.unwrap_or(None)
        }
        Some(name) => match hub.auth.sign_in_as(name, &key).await {
            Ok(token) => token,
            Err(Busy) => {
                return (StatusCode::SERVICE_UNAVAILABLE, "Too many are signing in. Try again in a minute.")
                    .into_response();
            }
        },
    };
    match token {
        Some(token) => {
            let secure = address::is_https(peer.ip(), &headers, &hub.options().trusted_proxies);
            (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie(COOKIE, &token, SESSION_LIFE, secure))])
                .into_response()
        }
        None if name.is_some() => {
            (StatusCode::UNAUTHORIZED, "That name and pass-phrase don't belong together.").into_response()
        }
        None => (StatusCode::UNAUTHORIZED, "That is not the owner's key.").into_response(),
    }
}

async fn sign_out(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    if !address::origin_allowed(&headers, &hub.options().origins) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let gone = match session_cookie(&headers).map(String::from) {
        Some(session) => tokio::task::spawn_blocking(move || hub.sign_out(&session)).await.unwrap_or(false),
        None => true,
    };
    let status = if gone { StatusCode::NO_CONTENT } else { StatusCode::INTERNAL_SERVER_ERROR };
    (status, [(header::SET_COOKIE, cookie(COOKIE, "", Duration::ZERO, false))]).into_response()
}

/// Well as long as any radio works, since the others go on without it. `radio`
/// is the first one, and `radios` are all of them. What exactly is wrong, and
/// which of the owner's own bands a radio is on, is only for the owner.
async fn health(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    let owner = settings::owner(&hub, &headers).is_ok();
    let tuners = hub.tuners();
    let radios: Vec<_> = tuners.iter().map(|t| if owner { t.report() } else { t.report().for_strangers() }).collect();
    let ok = radios.iter().any(|r| r.trouble.is_none());
    let status = if ok { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    let body = serde_json::json!({
        "ok": ok,
        "radio": radios.first(),
        "radios": radios,
        "listeners": hub.listeners(),
        "receivers_open": hub.receivers.used(),
        "live_channels": tuners.iter().map(|t| t.live.running()).sum::<usize>(),
        "extra_playheads": hub.playheads.used(),
        "decoders": hub.workshop.decoder_slots.used(),
    });
    (status, Json(body)).into_response()
}

async fn asset(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): Peer,
    Extension(front): Extension<Arc<Front>>,
    request: Request,
) -> Response {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = match request.uri().path().trim_start_matches('/') {
        "" => "index.html",
        path => path,
    };
    // Old pages may ask for the files of a version that is gone. They get today's, but may not keep them.
    let (path, keep) = match path.strip_prefix("v-").and_then(|p| p.split_once('/')) {
        Some((version, file)) => (file, version == cq_web::version()),
        None => (path, false),
    };
    let named = front.get(&hub, path);
    let keep = keep && named.is_none();
    let Some(file) = named.or_else(|| hub.workshop.parts.assets.get(path)) else {
        return (StatusCode::NOT_FOUND, "There is nothing here.").into_response();
    };
    let headers = [(header::CONTENT_TYPE, file.kind), (header::CACHE_CONTROL, if keep { KEEP } else { "no-store" })];
    // Only what is the same for everyone and holds no secret has a compressed form.
    let has_small = file.gzip.is_some();
    let mut response = match file.gzip {
        Some(gzip) if takes_gzip(request.headers()) => {
            (headers, [(header::CONTENT_ENCODING, "gzip")], gzip).into_response()
        }
        _ => (headers, file.plain).into_response(),
    };
    if has_small {
        response.headers_mut().insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    if path == "index.html" {
        let (headers, options) = (request.headers(), hub.options());
        let trusted = &options.trusted_proxies;
        let from = address::client(peer.ip(), headers, trusted);
        if address::is_unlisted_proxy(peer.ip(), headers, trusted) {
            hub.overview.say_proxy(peer.ip(), hub.config.limits.listeners_per_address);
        }
        // The same for everyone that day, and only where it is asked for.
        if hub.door.minds_robots(from) {
            let pass = hub.door.robots.loads_page(from, Instant::now(), now_ms());
            let secure = address::is_https(peer.ip(), headers, trusted);
            if let Ok(value) = cookie(robots::COOKIE, &pass, robots::LIFE, secure).parse() {
                response.headers_mut().insert(header::SET_COOKIE, value);
            }
        }
    }
    response
}

/// Whether a browser said that it can read gzip. What it names itself counts more than `*`.
pub(crate) fn takes_gzip(headers: &HeaderMap) -> bool {
    let lines = headers.get_all(header::ACCEPT_ENCODING).iter().filter_map(|v| v.to_str().ok());
    let (mut named, mut any) = (None, false);
    for offer in lines.flat_map(|l| l.split(',')) {
        let mut parts = offer.split(';').map(str::trim);
        let name = parts.next().unwrap_or_default();
        let weight = parts.find_map(|p| p.strip_prefix("q=").or(p.strip_prefix("Q=")));
        let wanted = weight.is_none_or(|q| q.trim().parse::<f32>().is_ok_and(|q| q > 0.0));
        if name.eq_ignore_ascii_case("gzip") {
            named = Some(wanted);
        } else if name == "*" {
            any = wanted;
        }
    }
    named.unwrap_or(any)
}

pub(crate) fn client(hub: &Hub, peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    address::client(peer.ip(), headers, &hub.options().trusted_proxies)
}

pub fn session_cookie(headers: &HeaderMap) -> Option<&str> {
    cookie_of(headers, COOKIE)
}

fn cookie_of<'a>(headers: &'a HeaderMap, wanted: &str) -> Option<&'a str> {
    let lines = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok());
    let mut pairs = lines.flat_map(|l| l.split(';')).filter_map(|p| p.trim().split_once('='));
    pairs.find(|(name, _)| *name == wanted).map(|(_, value)| value)
}

fn cookie(name: &str, value: &str, life: Duration, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{name}={value}; Path=/; Max-Age={}; HttpOnly; SameSite=Strict{secure}", life.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_few_requests_may_take_long() {
        assert_eq!(patience(&Method::POST, "/api/elsewhere/map"), LARGE_TIME);
        assert_eq!(patience(&Method::GET, "/api/elsewhere/map"), REQUEST_TIME);
        assert_eq!(patience(&Method::PUT, "/api/elsewhere/never"), REQUEST_TIME);
    }

    #[test]
    fn gzip_goes_only_to_those_who_take_it() {
        let takes = |words: &str| {
            let words = HeaderValue::from_str(words).expect("a header");
            takes_gzip(&HeaderMap::from_iter([(header::ACCEPT_ENCODING, words)]))
        };
        for yes in ["gzip", "br, GZIP;q=0.5", "deflate , gzip ; q=1.0", "*", "br;q=0, *;q=0.1"] {
            assert!(takes(yes), "{yes}");
        }
        for no in ["", "br", "gzip;q=0", "*, gzip;q=0", "gzip; q=0.000", "gzip;q=lots", "xgzip", "*;q=0", ";;,,="] {
            assert!(!takes(no), "{no}");
        }
        assert!(!takes_gzip(&HeaderMap::new()));
    }
}
