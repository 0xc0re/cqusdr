//! The settings from `config.toml` that the owner can change on the page. They count
//! at once, and are written back into that file with everything else in it left alone.
//!
//! The file is read again before every change. So what was written into it by hand
//! meanwhile stays, and two owners can't undo each other's work unseen: each says what
//! a setting was on their page, and is told if it isn't that any more.

use crate::{
    address,
    config::Config,
    config_edit::{self as edit, Part},
    files,
    hub::{Hub, NotSaved},
    links, overview,
    settings::{answer, body, owner},
    voices::{Net, minutes, within_hz},
};
use anyhow::ensure;
use axum::{
    Json,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use cq_proto::Mode;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::{IpAddr, SocketAddr},
    path::Path,
    sync::Arc,
    time::Instant,
};
use toml::Value;

const FILE: &str = "config.toml";
/// The keys of that file that are changed here.
const MINE: [&str; 6] = ["chat", "speech", "nets", "links", "trusted_proxies", "origins"];
const MOST_NETS: usize = 50;
/// Of proxies, and of addresses of the site.
const MOST_ENTRIES: usize = 16;
const LONGEST_NAME: usize = 40;
const LONGEST_ORIGIN: usize = 200;
const LONGEST_NET: u32 = 24 * 60;
/// What a net can be in. Speech is all it is about.
const NET_MODES: [Mode; 6] = [Mode::Usb, Mode::Lsb, Mode::Cw, Mode::Am, Mode::Sam, Mode::Fm];

/// How much visitors may have at once. What else limits them stays in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MostAtOnce"))]
#[serde(default)]
pub struct Most {
    pub listeners: usize,
    /// For each of them.
    pub receivers: u8,
}

impl Default for Most {
    fn default() -> Self {
        Self { listeners: 100, receivers: 4 }
    }
}

impl Most {
    /// Whether a page may choose these. More than that takes a look at the other limits, too.
    fn is_sane(self) -> bool {
        (1..=1000).contains(&self.listeners) && (1..=16).contains(&self.receivers)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(default)]
pub struct Options {
    /// Whether listeners can write to each other.
    pub chat: bool,
    /// Where a whisper.cpp server listens, for captions.
    pub speech: Option<SocketAddr>,
    pub nets: Vec<Net>,
    pub links: links::Settings,
    pub trusted_proxies: Vec<IpAddr>,
    pub origins: Vec<String>,
    pub limits: Most,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            chat: true,
            speech: None,
            nets: Vec::new(),
            links: links::Settings::default(),
            trusted_proxies: Vec::new(),
            origins: Vec::new(),
            limits: Most::default(),
        }
    }
}

impl Options {
    pub fn of(config: &Config) -> Self {
        Self {
            chat: config.chat,
            speech: config.speech,
            nets: config.nets.clone(),
            links: config.links,
            trusted_proxies: config.trusted_proxies.clone(),
            origins: config.origins.clone(),
            limits: Most { listeners: config.limits.listeners, receivers: config.limits.receivers },
        }
    }

    /// Whatever else is in the file is no concern of this.
    fn read(text: &str) -> Result<Self, String> {
        let options: Self = toml::from_str(text).map_err(|e| mistake(text, &e))?;
        options.check().map_err(|e| format!("{e:#}"))?;
        Ok(options)
    }

    pub fn check(&self) -> anyhow::Result<()> {
        ensure!(
            self.speech.is_none_or(|s| s.ip().is_loopback()),
            "speech must be on this machine: what is said on the air is sent there. Only the command line can name another, with --speech"
        );
        self.links.check()?;
        for net in &self.nets {
            ensure!(net.starts_min.is_none_or(|m| m < 24 * 60), "net {}: starts_min must be below 1440", net.name);
            ensure!(net.days.iter().all(|d| (1..=7).contains(d)), "net {}: days are 1 to 7", net.name);
        }
        Ok(())
    }
}

/// Without the line itself, which may hold a secret.
fn mistake(text: &str, e: &toml::de::Error) -> String {
    let line = e.span().map(|at| text[..at.start.min(text.len())].matches('\n').count() + 1);
    let first = e.message().lines().next().unwrap_or_default().to_owned();
    line.map_or(first.clone(), |n| format!("line {n}: {first}"))
}

/// One setting: what it was on the page that changes it, and what it is to be.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "OptionsChange"))]
#[serde(tag = "set", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Change {
    Chat {
        was: bool,
        now: bool,
    },
    Speech {
        was: Option<SocketAddr>,
        now: Option<SocketAddr>,
    },
    Control {
        was: Option<SocketAddr>,
        now: Option<SocketAddr>,
    },
    Raw {
        was: Option<SocketAddr>,
        now: Option<SocketAddr>,
    },
    Sound {
        was: bool,
        now: bool,
    },
    /// A net that comes has none before, and one that goes none after it.
    Net {
        #[cfg_attr(test, ts(type = "(Pick<Net, 'name' | 'freq_hz'> & Partial<Net>) | null"))]
        was: Option<Net>,
        #[cfg_attr(test, ts(type = "(Pick<Net, 'name' | 'freq_hz'> & Partial<Net>) | null"))]
        now: Option<Net>,
        /// Where one that comes goes in the list. Left out, it is the last.
        #[serde(default)]
        #[cfg_attr(test, ts(optional = nullable))]
        at: Option<usize>,
    },
    TrustedProxies {
        was: Vec<IpAddr>,
        now: Vec<String>,
    },
    Origins {
        was: Vec<String>,
        now: Vec<String>,
    },
    Limits {
        was: Most,
        now: Most,
    },
}

impl Change {
    /// The file with this change, and what it says then.
    fn apply(self, text: &str, old: &Options) -> Result<(String, Options), NotSaved> {
        let address = |at: Option<SocketAddr>| at.map(|at| Value::String(at.to_string()));
        let (mut new, before) = (old.clone(), text);
        let text = match self {
            Self::Chat { was, now } => {
                replace(&mut new.chat, &was, now)?;
                edit::put(text, Part::Top, "chat", Some(Value::Boolean(now)))
            }
            Self::Speech { was, now } => {
                replace(&mut new.speech, &was, now)?;
                has_port(now)?;
                edit::put(text, Part::Top, "speech", address(now))
            }
            Self::Control { was, now } => {
                replace(&mut new.links.control, &was, now)?;
                has_port(now)?;
                edit::put(text, Part::Links, "control", address(now))
            }
            Self::Raw { was, now } => {
                replace(&mut new.links.raw, &was, now)?;
                has_port(now)?;
                edit::put(text, Part::Links, "raw", address(now))
            }
            Self::Sound { was, now } => {
                replace(&mut new.links.sound, &was, now)?;
                edit::put(text, Part::Links, "sound", now.then_some(Value::Boolean(true)))
            }
            Self::Net { was, now, at: place } => {
                let now = now.map(tidy_net).transpose().map_err(NotSaved::Mistake)?;
                let at = was.as_ref().map(|was| new.nets.iter().position(|n| is_same(n, was)));
                // Taken away twice, or by two.
                if at == Some(None) && now.is_none() {
                    return Ok((text.to_owned(), new));
                }
                let at = at.map(|at| at.ok_or(NotSaved::Outdated)).transpose()?;
                match (at, now) {
                    (Some(at), Some(now)) => {
                        let was = std::mem::replace(&mut new.nets[at], now.clone());
                        edit::change_net(text, at, &was, &now)
                    }
                    (Some(at), None) => {
                        new.nets.remove(at);
                        edit::remove_net(text, at)
                    }
                    // Pressed twice, or added by two.
                    (None, Some(now)) if new.nets.iter().any(|n| is_same(n, &now)) => Some(text.to_owned()),
                    (None, Some(now)) => {
                        if new.nets.len() >= MOST_NETS {
                            return Err(NotSaved::Mistake(format!("{MOST_NETS} nets are the most there can be.")));
                        }
                        let place = place.unwrap_or(usize::MAX).min(new.nets.len());
                        new.nets.insert(place, now.clone());
                        edit::add_net(text, place, &now)
                    }
                    (None, None) => Some(text.to_owned()),
                }
            }
            Self::TrustedProxies { was, now } => {
                let read = |typed: &String| typed.trim().parse::<IpAddr>().map(|ip| ip.to_canonical());
                let now: Vec<IpAddr> = now.iter().map(read).collect::<Result<_, _>>().map_err(|_| {
                    NotSaved::Mistake("A proxy's address is made of numbers, such as 172.18.0.1.".into())
                })?;
                if now.iter().any(|ip| ip.is_unspecified() || ip.is_multicast()) {
                    return Err(NotSaved::Mistake("No proxy has that address.".into()));
                }
                let known: Vec<IpAddr> = new.trusted_proxies.iter().map(IpAddr::to_canonical).collect();
                let was: Vec<IpAddr> = was.iter().map(IpAddr::to_canonical).collect();
                let (keep, add) = list(&known, &was, now)?;
                let words: Vec<String> = add.iter().map(ToString::to_string).collect();
                retain(&mut new.trusted_proxies, &keep);
                new.trusted_proxies.extend(add);
                edit::put_list(text, "trusted_proxies", &keep, &words)
            }
            Self::Origins { was, now } => {
                let same = |all: Vec<String>, known: &[String]| {
                    let one = |o: String| if known.contains(&o) { Ok(o) } else { tidy_origin(&o) };
                    all.into_iter().map(one).collect::<Result<Vec<_>, _>>().map_err(NotSaved::Mistake)
                };
                let now = same(now, &new.origins)?;
                let (keep, add) = list(&new.origins, &was, now)?;
                retain(&mut new.origins, &keep);
                new.origins.extend(add.iter().cloned());
                edit::put_list(text, "origins", &keep, &add)
            }
            Self::Limits { was, now } => {
                replace(&mut new.limits, &was, now)?;
                if !now.is_sane() {
                    return Err(NotSaved::Mistake("From 1 to 1000 listeners, and 1 to 16 receivers for each.".into()));
                }
                let put = |text: &str, key, value| edit::put(text, Part::Limits, key, Some(Value::Integer(value)));
                put(text, "listeners", now.listeners as i64)
                    .and_then(|text| put(&text, "receivers", i64::from(now.receivers)))
            }
        };
        let (Some(control), Some(raw)) = (new.links.control, new.links.raw) else { return is_right(before, text, new) };
        if control.port() == raw.port() && old.links != new.links {
            return Err(NotSaved::Mistake("Each needs a port of its own.".into()));
        }
        is_right(before, text, new)
    }
}

/// Read what was written, so that a file in an unusual form is refused and not spoiled.
fn is_right(before: &str, text: Option<String>, new: Options) -> Result<(String, Options), NotSaved> {
    new.check().map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
    let good = |text: &String| Options::read(text).as_ref() == Ok(&new) && the_rest(text) == the_rest(before);
    let text = text.filter(good).ok_or_else(|| {
        NotSaved::Mistake(
            "config.toml is written in a way this page can't change. Change it there, and restart cqusdr.".into(),
        )
    })?;
    Ok((text, new))
}

/// What the file says that this has no part in.
fn the_rest(text: &str) -> Option<toml::Table> {
    let mut all: toml::Table = text.parse().ok()?;
    all.retain(|key, _| !MINE.contains(&key));
    // The finer limits stay in the file.
    if let Some(Value::Table(limits)) = all.get_mut("limits") {
        limits.retain(|key, _| !["listeners", "receivers"].contains(&key));
        if limits.is_empty() {
            all.remove("limits");
        }
    }
    Some(all)
}

fn replace<T: PartialEq>(here: &mut T, was: &T, now: T) -> Result<(), NotSaved> {
    // Somebody else wanted the same.
    if *here != *was && *here != now {
        return Err(NotSaved::Outdated);
    }
    *here = now;
    Ok(())
}

/// Which of these stay, and what is new.
fn list<T: PartialEq + Clone>(here: &[T], was: &[T], now: Vec<T>) -> Result<(Vec<bool>, Vec<T>), NotSaved> {
    // Pressed twice, or by two who want the same.
    if here != was && !(here.len() == now.len() && here.iter().all(|one| now.contains(one))) {
        return Err(NotSaved::Outdated);
    }
    let mut add: Vec<T> = Vec::new();
    for one in &now {
        if !here.contains(one) && !add.contains(one) {
            add.push(one.clone());
        }
    }
    let keep: Vec<bool> = here.iter().map(|one| now.contains(one)).collect();
    if !add.is_empty() && keep.iter().filter(|k| **k).count() + add.len() > MOST_ENTRIES {
        return Err(NotSaved::Mistake(format!("{MOST_ENTRIES} are the most there can be.")));
    }
    Ok((keep, add))
}

fn retain<T>(all: &mut Vec<T>, keep: &[bool]) {
    let mut keep = keep.iter();
    all.retain(|_| keep.next().copied().unwrap_or(true));
}

fn has_port(at: Option<SocketAddr>) -> Result<(), NotSaved> {
    if at.is_some_and(|at| at.port() == 0) {
        return Err(NotSaved::Mistake("A port is a number from 1 to 65535.".into()));
    }
    Ok(())
}

/// A frequency may lose its last digits on the way through a browser.
fn is_same(a: &Net, b: &Net) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() < 0.01;
    near(a.freq_hz, b.freq_hz)
        && near(a.within_hz, b.within_hz)
        && *a == Net { freq_hz: a.freq_hz, within_hz: a.within_hz, ..b.clone() }
}

/// Written the usual way, or what is wrong with it.
fn tidy_net(mut net: Net) -> Result<Net, String> {
    net.name = net.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let short = !net.name.is_empty() && net.name.chars().count() <= LONGEST_NAME;
    if !short || net.name.contains(char::is_control) {
        return Err(format!("Give the net a name of up to {LONGEST_NAME} letters."));
    }
    if !(1000.0..=10e9).contains(&net.freq_hz) {
        return Err("Say on which frequency the net is.".into());
    }
    if !(0.0..=10_000.0).contains(&net.within_hz) {
        net.within_hz = within_hz();
    }
    if net.mode.is_some_and(|m| !NET_MODES.contains(&m)) {
        return Err("A net can't be in that mode.".into());
    }
    if net.starts_min.is_none() {
        (net.minutes, net.days) = (minutes(), Vec::new());
    }
    if !(1..=LONGEST_NET).contains(&net.minutes) || net.starts_min.is_some_and(|m| m >= 24 * 60) {
        return Err("A net begins at a time of day and lasts up to 24 hours.".into());
    }
    if !net.days.iter().all(|d| (1..=7).contains(d)) {
        return Err("The days are 1 to 7.".into());
    }
    net.days.sort_unstable();
    net.days.dedup();
    if net.days.len() == 7 {
        net.days.clear();
    }
    Ok(net)
}

/// As browsers say it: `https://radio.example.org`, with a port if it isn't the usual one.
fn tidy_origin(typed: &str) -> Result<String, String> {
    let no = || "An address looks like https://radio.example.org, without anything after the name.".to_owned();
    let typed = typed.trim().to_lowercase();
    let (kind, rest) = typed.split_once("://").unwrap_or(("https", &typed));
    let place = rest.strip_suffix('/').unwrap_or(rest);
    let (name, port) = match place.rsplit_once(':') {
        Some((name, port)) if !place.ends_with(']') => (name, Some(port)),
        _ => (place, None),
    };
    let bare = name.strip_prefix('[').and_then(|n| n.strip_suffix(']'));
    let good = match bare {
        Some(ip) => ip.parse::<std::net::Ipv6Addr>().is_ok(),
        None => {
            let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
            name.split('.').all(part)
        }
    };
    if !matches!(kind, "http" | "https") || !good || place.len() > LONGEST_ORIGIN {
        return Err(no());
    }
    let port = port.map(|p| p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(no)).transpose()?;
    let port = port.filter(|p| *p != if kind == "https" { 443 } else { 80 });
    Ok(format!("{kind}://{name}{}", port.map(|p| format!(":{p}")).unwrap_or_default()))
}

/// Whether the owner's own page goes on working with these. What it comes through and
/// where it is open can't be taken away from there.
fn keeps_you_in(peer: IpAddr, headers: &HeaderMap, now: &Options, new: &Options) -> Result<(), String> {
    if new.origins != now.origins && !address::origin_allowed(headers, &new.origins) {
        let here = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok()).unwrap_or("there");
        return Err(format!(
            "You are at {here} now, and the page would stop working. Open it at another address first."
        ));
    }
    if through(peer, headers, &now.trusted_proxies).is_some() && through(peer, headers, &new.trusted_proxies).is_none()
    {
        return Err(format!("You come through {} now, so it has to stay.", peer.to_canonical()));
    }
    Ok(())
}

/// The listed proxy a request came through.
fn through(peer: IpAddr, headers: &HeaderMap, trusted: &[IpAddr]) -> Option<IpAddr> {
    let peer = peer.to_canonical();
    let listed = trusted.iter().any(|t| t.to_canonical() == peer);
    (listed && headers.contains_key("x-forwarded-for")).then_some(peer)
}

pub async fn show(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    match owner(&hub, &headers) {
        Ok(()) => describe(hub, peer.ip(), headers).await,
        Err(no) => no.into_response(),
    }
}

pub async fn change(
    State(hub): State<Arc<Hub>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
) -> Response {
    let headers = request.headers().clone();
    let body = match body(&hub, request, 8192).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(change) = serde_json::from_slice::<Change>(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    // Goes on by itself, so that a page that leaves can't stop it half way.
    let (all, asked) = (hub.clone(), headers.clone());
    let done = tokio::spawn(async move { keep(&all, peer.ip(), &asked, change).await }).await;
    match answer(done.unwrap_or(Err(NotSaved::Failed))) {
        Ok(no) => no,
        Err(()) => describe(hub, peer.ip(), headers).await,
    }
}

async fn keep(hub: &Arc<Hub>, peer: IpAddr, headers: &HeaderMap, change: Change) -> Result<(), NotSaved> {
    let _one = hub.changing_options.lock().await;
    let (data, now) = (hub.data.clone(), hub.options());
    let (asked, before) = (headers.clone(), now.clone());
    let new = tokio::task::spawn_blocking(move || {
        let text = fs::read_to_string(data.join(FILE)).map_err(|e| failed(&e.into()))?;
        let old = Options::read(&text).map_err(|why| {
            NotSaved::Mistake(format!("There is a mistake in config.toml, so nothing was changed: {why}"))
        })?;
        let (new_text, new) = change.apply(&text, &old)?;
        // Only what was changed counts from now on. The rest of the file waits for a restart.
        let new = only_the_changed(&before, &old, new);
        keeps_you_in(peer, &asked, &before, &new).map_err(NotSaved::Mistake)?;
        if new_text != text {
            write(&data, &new_text).map_err(|e| failed(&e))?;
        }
        Ok(new)
    });
    let new = new.await.unwrap_or(Err(NotSaved::Failed))?;
    if new.chat != now.chat {
        hub.clear_chat();
    }
    if new.speech != now.speech {
        let _ = tokio::task::spawn_blocking(move || cq_decoders::set_speech_server(new.speech)).await;
    }
    if new.nets != now.nets {
        hub.workshop.voices.set_nets(new.nets.clone());
    }
    if new.trusted_proxies != now.trusted_proxies {
        hub.overview.forget_proxy();
        // They may seem to come from elsewhere now, where a rule about countries would keep them out.
        hub.door.owner_came_from(address::client(peer, headers, &new.trusted_proxies), Instant::now());
    }
    let links = new.links;
    hub.set_options(new);
    links::change(hub, links).await.map_err(|e| failed(&e))
}

fn failed(e: &anyhow::Error) -> NotSaved {
    tracing::error!("cannot change {FILE}: {e:#}");
    NotSaved::Failed
}

/// What runs `now`, with what one change made of the file: `old` to `new`.
fn only_the_changed(now: &Options, old: &Options, new: Options) -> Options {
    fn pick<T: PartialEq + Clone>(now: &T, old: &T, new: T) -> T {
        if *old == new { now.clone() } else { new }
    }
    Options {
        chat: pick(&now.chat, &old.chat, new.chat),
        speech: pick(&now.speech, &old.speech, new.speech),
        nets: pick(&now.nets, &old.nets, new.nets),
        links: links::Settings {
            control: pick(&now.links.control, &old.links.control, new.links.control),
            raw: pick(&now.links.raw, &old.links.raw, new.links.raw),
            sound: pick(&now.links.sound, &old.links.sound, new.links.sound),
        },
        trusted_proxies: pick(&now.trusted_proxies, &old.trusted_proxies, new.trusted_proxies),
        origins: pick(&now.origins, &old.origins, new.origins),
        limits: pick(&now.limits, &old.limits, new.limits),
    }
}

/// The file may be a link to one that is kept elsewhere.
fn write(data: &Path, text: &str) -> anyhow::Result<()> {
    let path = fs::canonicalize(data.join(FILE))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(FILE);
    files::replace(path.parent().unwrap_or(data), name, text.as_bytes())
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "OptionsAnswer"))]
pub(crate) struct Answer {
    options: Options,
    /// What is wrong in the file.
    mistake: Option<String>,
    /// Whether the file says something else than what counts now.
    restart: bool,
    /// Whether captions work. Null where nobody set them up.
    captions: Option<bool>,
    /// Whoever started the server chose this one, so the page can only show it.
    speech_given: Option<String>,
    /// The proxy on the list that this request came through.
    through: Option<IpAddr>,
    /// A proxy that isn't on the list and seems to be one.
    unlisted: Option<IpAddr>,
}

/// What is in the file, how that goes, and what the owner should know about it.
async fn describe(hub: Arc<Hub>, peer: IpAddr, headers: HeaderMap) -> Response {
    // It asks the disk and the speech recognition, which may take a moment.
    let all = tokio::task::spawn_blocking(move || {
        let now = hub.options();
        let text = fs::read_to_string(hub.data.join(FILE));
        let kept = text.as_ref().map_err(|_| "it can't be read".to_owned()).and_then(|t| Options::read(t));
        // Also what this page has no part in would keep the next start from working.
        let whole = text.as_ref().ok().and_then(|t| Config::parse(t).err()).map(|e| match e.downcast_ref() {
            Some(e) => mistake(text.as_deref().unwrap_or_default(), e),
            None => format!("{e:#}"),
        });
        let trouble = kept.as_ref().err().cloned().or(whole);
        let shown = kept.unwrap_or_else(|_| (*now).clone());
        let near = address::is_unlisted_proxy(peer, &headers, &now.trusted_proxies).then(|| peer.to_canonical());
        Answer {
            restart: shown != *now,
            options: shown,
            mistake: trouble,
            captions: overview::captions(&hub),
            speech_given: cq_decoders::given_speech_server().map(|given| given.name),
            through: through(peer, &headers, &now.trusted_proxies),
            unlisted: near.or_else(|| hub.overview.unlisted_proxy(&hub)),
        }
    });
    match all.await {
        Ok(all) => Json(all).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULTS: &str = include_str!("default-config.toml");

    fn change(json: &str, text: &str) -> Result<(String, Options), NotSaved> {
        let change: Change = serde_json::from_str(json).unwrap_or_else(|e| panic!("{e}: {json}"));
        change.apply(text, &Options::read(text).expect("valid"))
    }
    fn why(result: Result<(String, Options), NotSaved>) -> String {
        match result {
            Err(NotSaved::Mistake(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    const LIMITS: &str = r#"{"listeners":100,"receivers":4}"#;

    #[test]
    fn limits_that_make_no_sense_are_refused() {
        for now in [(0, 4), (1001, 4), (40, 0), (40, 17)] {
            let now = format!(r#"{{"listeners":{},"receivers":{}}}"#, now.0, now.1);
            let words = why(change(&format!(r#"{{"set":"limits","was":{LIMITS},"now":{now}}}"#), DEFAULTS));
            assert!(words.contains("1000"), "{words}");
        }
    }

    #[test]
    fn each_setting_can_be_changed_and_changed_back() {
        let net = r#"{"name":" Evening  net ","freq_hz":3905000,"starts_min":90,"minutes":45,"days":[3,1,3]}"#;
        let kept = r#"{"name":"Evening net","freq_hz":3905000,"starts_min":90,"minutes":45,"days":[1,3]}"#;
        for (one, was, now, back) in [
            ("chat", "true", "false", "false"),
            ("speech", "null", r#""127.0.0.1:8178""#, r#""127.0.0.1:8178""#),
            ("control", "null", r#""0.0.0.0:4532""#, r#""0.0.0.0:4532""#),
            ("raw", "null", r#""127.0.0.1:1235""#, r#""127.0.0.1:1235""#),
            ("sound", "false", "true", "true"),
            ("net", "null", net, kept),
            ("trusted_proxies", "[]", r#"["127.0.0.1","::ffff:172.18.0.1"]"#, r#"["127.0.0.1","172.18.0.1"]"#),
            ("limits", LIMITS, r#"{"listeners":40,"receivers":2}"#, r#"{"listeners":40,"receivers":2}"#),
            ("origins", "[]", r#"["Radio.example.org/"]"#, r#"["https://radio.example.org"]"#),
        ] {
            let go = |was: &str, now: &str, text: &str| {
                change(&format!(r#"{{"set":"{one}","was":{was},"now":{now}}}"#), text)
            };
            let (there, options) = go(was, now, DEFAULTS).expect(one);
            assert_ne!(options, Options::read(DEFAULTS).expect("valid"), "{one}");
            assert_eq!(Options::of(&Config::parse(&there).expect(one)), options, "{one}");
            let (again, options) = go(back, was, &there).expect(one);
            assert_eq!(options, Options::read(DEFAULTS).expect("valid"), "{one}");
            let words = |text: &str| text.lines().filter(|l| l.starts_with('#')).count();
            assert_eq!(words(&again), words(DEFAULTS), "{one} leaves the comments alone: {again}");
        }
    }

    #[test]
    fn whoever_comes_second_is_told() {
        let (text, _) = change(r#"{"set":"origins","was":[],"now":["a.example"]}"#, DEFAULTS).expect("valid");
        let late = change(r#"{"set":"origins","was":[],"now":["b.example"]}"#, &text);
        assert_eq!(late, Err(NotSaved::Outdated));
        let gone = r#"{"set":"net","was":{"name":"x","freq_hz":1e6},"now":{"name":"y","freq_hz":1e6}}"#;
        assert_eq!(change(gone, DEFAULTS), Err(NotSaved::Outdated));
        // On a slow line people press twice, which is no quarrel.
        for again in [
            r#"{"set":"net","was":{"name":"x","freq_hz":1e6},"now":null}"#,
            r#"{"set":"origins","was":[],"now":["a.example"]}"#,
            r#"{"set":"origins","was":["https://b.example","https://a.example"],"now":["https://a.example"]}"#,
        ] {
            assert_eq!(change(again, &text).expect(again).0, text);
        }
        // Two who add a net each have both, and two who want the same are no trouble.
        let add = |name: &str| format!(r#"{{"set":"net","was":null,"now":{{"name":"{name}","freq_hz":1e6}}}}"#);
        let (text, _) = change(&add("one"), DEFAULTS).expect("valid");
        let (text, _) = change(&add("two"), &text).expect("valid");
        assert_eq!(change(&add("two"), &text).expect("valid").1.nets.len(), 2);
        assert!(change(r#"{"set":"sound","was":true,"now":false}"#, DEFAULTS).is_ok());
    }

    #[test]
    fn nonsense_is_refused() {
        for json in [
            r#"{"set":"speech","was":null,"now":"192.168.1.5:80"}"#,
            r#"{"set":"speech","was":null,"now":"127.0.0.1:0"}"#,
            r#"{"set":"control","was":null,"now":"127.0.0.1:0"}"#,
            r#"{"set":"trusted_proxies","was":[],"now":["0.0.0.0"]}"#,
            r#"{"set":"trusted_proxies","was":[],"now":["my proxy"]}"#,
            r#"{"set":"net","was":null,"now":{"name":"","freq_hz":1e6}}"#,
            r#"{"set":"net","was":null,"now":{"name":"a\u0000b","freq_hz":1e6}}"#,
            r#"{"set":"net","was":null,"now":{"name":"x","freq_hz":-1}}"#,
            r#"{"set":"net","was":null,"now":{"name":"x","freq_hz":1e6,"mode":"dmr"}}"#,
            r#"{"set":"net","was":null,"now":{"name":"x","freq_hz":1e6,"starts_min":1440}}"#,
            r#"{"set":"net","was":null,"now":{"name":"x","freq_hz":1e6,"starts_min":1,"minutes":0}}"#,
            r#"{"set":"net","was":null,"now":{"name":"x","freq_hz":1e6,"starts_min":1,"days":[8]}}"#,
        ] {
            assert!(!why(change(json, DEFAULTS)).is_empty(), "{json}");
        }
        for bad in ["", "ftp://x.example", "https://x.example/page", "a b", "x:0", "x:y", "é.example", "[1", "*.x"] {
            assert!(tidy_origin(bad).is_err(), "{bad}");
        }
        assert_eq!(tidy_origin("HTTP://10.0.0.1:8095/"), Ok("http://10.0.0.1:8095".into()));
        assert_eq!(tidy_origin("https://x.example:443"), Ok("https://x.example".into()));
        assert_eq!(tidy_origin("http://[::1]:80"), Ok("http://[::1]".into()));
        let many: Vec<String> = (0..17).map(|n| format!("10.0.0.{n}")).collect();
        let many = serde_json::json!({ "set": "trusted_proxies", "was": [], "now": many }).to_string();
        assert!(why(change(&many, DEFAULTS)).contains("16"));
        let (text, _) = change(r#"{"set":"raw","was":null,"now":"127.0.0.1:4532"}"#, DEFAULTS).expect("valid");
        assert!(why(change(r#"{"set":"control","was":null,"now":"0.0.0.0:4532"}"#, &text)).contains("port"));
    }

    #[test]
    fn unknown_lines_stay_and_an_unusual_file_is_refused_whole() {
        let later = format!("from_a_later_version = {{ a = 1 }} # keep me\n{DEFAULTS}");
        let (text, _) = change(r#"{"set":"chat","was":true,"now":false}"#, &later).expect("valid");
        assert_eq!(text, later.replace("chat = true", "chat = false"));
        // An example inside a long text is no example, and the text is somebody else's.
        let text = format!("later = \"\"\"\n# speech = \"x\"\n\"\"\"\n{}", DEFAULTS.replace("# speech =", "# talk ="));
        assert!(why(change(r#"{"set":"speech","was":null,"now":"127.0.0.1:1"}"#, &text)).contains("restart"));
        let odd = DEFAULTS.replace("[links]", "").replace("chat = true", "links = {}");
        assert!(why(change(r#"{"set":"sound","was":false,"now":true}"#, &odd)).contains("restart"));
    }

    #[test]
    fn nobody_locks_themselves_out() {
        let ip = |s: &str| s.parse::<IpAddr>().expect("address");
        let headers = |pairs: &[(&'static str, &str)]| {
            pairs.iter().map(|(k, v)| (k.parse().expect("name"), v.parse().expect("value"))).collect::<HeaderMap>()
        };
        let now = Options {
            trusted_proxies: vec![ip("127.0.0.1"), ip("10.0.0.2")],
            origins: vec!["https://a.example".into(), "https://b.example".into()],
            ..Options::default()
        };
        let with = |proxies: &[&str], origins: &[&str]| Options {
            trusted_proxies: proxies.iter().map(|p| ip(p)).collect(),
            origins: origins.iter().map(|o| (*o).into()).collect(),
            ..now.clone()
        };
        let (both, all) = (["127.0.0.1", "10.0.0.2"], ["https://a.example", "https://b.example"]);
        let far = headers(&[("host", "inside:8095"), ("origin", "https://a.example"), ("x-forwarded-for", "9.9.9.9")]);
        let ok = |headers: &HeaderMap, new: Options| keeps_you_in(ip("::ffff:127.0.0.1"), headers, &now, &new).is_ok();
        assert!(ok(&far, with(&both, &["https://a.example"])));
        assert!(!ok(&far, with(&both, &["https://b.example"])));
        assert!(ok(&far, with(&["127.0.0.1"], &all)));
        assert!(!ok(&far, with(&["10.0.0.2"], &all)));
        // At home, without the proxy, neither matters.
        let home = headers(&[("host", "localhost:8095"), ("origin", "http://localhost:8095")]);
        assert!(ok(&home, with(&[], &[])));
    }

    #[test]
    fn a_mistake_is_told_without_the_line_it_is_in() {
        let secret = "metrics_token = \"abc\ndef\"\n";
        let why = Options::read(secret).expect_err("a mistake");
        assert!(why.starts_with("line ") && !why.contains("abc"), "{why}");
    }
}
