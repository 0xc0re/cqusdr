//! What this station keeps by itself, for how long, and forgetting it: the page
//! "What is kept", at `/api/kept`. Only for the owner. Bookmarks, settings, themes and people are
//! no part of it.
//!
//! The choices are in `DIR/kept.toml`. Until the owner makes one, the command line
//! decides how much of the radio is kept, and `config.toml` for how long pictures
//! and recordings are. The memory from the command line is also the most there is:
//! whoever starts the server knows what the computer has to spare.

use crate::{
    config::Config,
    files,
    gallery::Kind as Item,
    http,
    hub::{Hub, NotSaved},
    lock, settings,
};
use anyhow::{Context, ensure};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const FILE: &str = "kept.toml";
const NOTE: &str = "# Written by the settings page. Stop the server before changing it by hand.\n\n";
const GB: f64 = 1e9;
const MEMORY_GB: [f64; 14] = [0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0];
const MINUTES: [u32; 3] = [5, 15, 60];
const USUAL_MINUTES: u32 = 15;
const DAYS: [u32; 3] = [1, 7, 30];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "KeptKind"))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// What the radios received, for going back in time.
    History,
    /// What was decoded, as text.
    Messages,
    /// Who was heard in the last day.
    Heard,
    Pictures,
    Recordings,
}

const KINDS: [Kind; 5] = [Kind::History, Kind::Messages, Kind::Heard, Kind::Pictures, Kind::Recordings];

/// What the owner chose. Whether to keep who was heard is a setting of the station.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Choices {
    #[serde(skip_serializing_if = "Option::is_none")]
    history_gb: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_minutes: Option<u32>,
    /// 0 for as long as there is room, as in `config.toml`.
    #[serde(skip_serializing_if = "Option::is_none")]
    picture_days: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recording_days: Option<u32>,
}

impl Choices {
    fn open(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let mistake = || format!("mistake in {}", path.display());
        let all: Self = toml::from_str(&text).with_context(mistake)?;
        all.check().with_context(mistake)?;
        Ok(all)
    }

    fn check(&self) -> anyhow::Result<()> {
        ensure!(self.history_gb.is_none_or(|gb| (0.01..=1000.0).contains(&gb)), "history_gb must be 0.01 to 1000");
        ensure!(self.message_minutes.is_none_or(|m| (1..=1440).contains(&m)), "message_minutes must be 1 to 1440");
        Ok(())
    }

    fn save(&self, dir: &Path) -> anyhow::Result<()> {
        files::replace(dir, FILE, format!("{NOTE}{}", toml::to_string(self)?).as_bytes())
    }
}

/// How long everything is kept now.
#[derive(Default)]
pub struct Keeping {
    dir: PathBuf,
    /// From the command line, in bytes.
    most_history: u64,
    /// From `config.toml`.
    usual_days: u32,
    choices: Mutex<Choices>,
    /// What counted at the start. It may be a number written by hand, and stays on offer.
    first: Choices,
    /// Held from looking at a choice until another one counts.
    changing: Mutex<()>,
}

/// Something to choose: the number to keep, and what the page calls it.
struct Offer<T> {
    amount: T,
    value: String,
    name: String,
}

impl Keeping {
    pub fn open(dir: &Path, config: &Config, most_history: u64) -> anyhow::Result<Self> {
        let first = Choices::open(dir)?;
        let choices = Mutex::new(first.clone());
        Ok(Self { dir: dir.into(), most_history, usual_days: config.gallery_days, choices, first, ..Self::default() })
    }

    /// Memory for going back in time, for all radios together.
    pub fn history_bytes(&self) -> u64 {
        let chosen = lock(&self.choices).history_gb;
        chosen.map_or(self.most_history, |gb| ((gb * GB).round() as u64).min(self.most_history))
    }

    pub fn message_seconds(&self) -> u64 {
        u64::from(self.message_minutes()) * 60
    }

    fn message_minutes(&self) -> u32 {
        lock(&self.choices).message_minutes.unwrap_or(USUAL_MINUTES)
    }

    /// 0 for as long as there is room.
    pub fn days(&self, of: Item) -> u32 {
        let choices = lock(&self.choices);
        let chosen = match of {
            Item::Picture => choices.picture_days,
            Item::Recording => choices.recording_days,
        };
        chosen.unwrap_or(self.usual_days)
    }

    fn memory_offers(&self) -> Vec<Offer<f64>> {
        let (most, now) = (self.most_history as f64 / GB, self.history_bytes() as f64 / GB);
        let first = self.first.history_gb.unwrap_or(most);
        let usual = MEMORY_GB.into_iter().chain([first]).filter(|gb| *gb < most);
        let mut all: Vec<f64> = usual.chain([most, now]).collect();
        all.sort_by(f64::total_cmp);
        all.dedup();
        all.into_iter().map(|gb| Offer { amount: gb, value: format!("{gb}gb"), name: memory(gb) }).collect()
    }

    fn time_offers(&self) -> Vec<Offer<u32>> {
        let name = |minutes| if minutes == 60 { "1 hour".into() } else { many(minutes, "minute") };
        let all = numbers(&MINUTES, &[self.message_minutes(), self.first.message_minutes.unwrap_or(USUAL_MINUTES)]);
        all.into_iter().map(|n| Offer { amount: n, value: format!("{n}m"), name: name(n) }).collect()
    }

    fn day_offers(&self, of: Item) -> Vec<Offer<u32>> {
        let first = match of {
            Item::Picture => self.first.picture_days,
            Item::Recording => self.first.recording_days,
        };
        let mut all = numbers(&DAYS, &[self.usual_days, self.days(of), first.unwrap_or(self.usual_days)]);
        // The longest comes last.
        all.sort_by_key(|n| n.wrapping_sub(1));
        let name = |days| if days == 0 { "While there is room".into() } else { many(days, "day") };
        all.into_iter().map(|n| Offer { amount: n, value: format!("{n}d"), name: name(n) }).collect()
    }

    /// Write down another choice. It counts when this returns.
    fn choose(&self, change: impl FnOnce(&mut Choices)) -> Result<(), NotSaved> {
        let mut new = lock(&self.choices).clone();
        change(&mut new);
        new.save(&self.dir).map_err(|e| {
            tracing::error!("cannot keep how long things are kept: {e:#}");
            NotSaved::Failed
        })?;
        *lock(&self.choices) = new;
        Ok(())
    }
}

fn heard_offers() -> Vec<Offer<bool>> {
    let offer = |amount, value: &str, name: &str| Offer { amount, value: value.into(), name: name.into() };
    vec![offer(false, "off", "Not at all"), offer(true, "24h", "24 hours")]
}

fn numbers(usual: &[u32], more: &[u32]) -> Vec<u32> {
    let mut all = [usual, more].concat();
    all.sort_unstable();
    all.dedup();
    all
}

fn many(n: u32, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn memory(gb: f64) -> String {
    if gb < 1.0 { format!("{} MB", (gb * 1000.0).round()) } else { format!("{} GB", (gb * 100.0).round() / 100.0) }
}

/// What the station keeps, as the page shows it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "KeptAnswer"))]
pub struct Answer {
    #[cfg_attr(test, ts(as = "Vec<Described>"))]
    kinds: [Described; KINDS.len()],
    /// Bytes.
    disk_free: Option<u64>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "KeptItem"))]
struct Described {
    id: Kind,
    keep: String,
    choices: Vec<Choice>,
    items: Option<u64>,
    bytes: Option<u64>,
    /// How far back someone can go now.
    reaches_s: Option<u64>,
    /// Whether another choice only counts after a restart.
    restart: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "KeptChoice"))]
struct Choice {
    value: String,
    name: String,
}

/// The one that counts now, and all there are.
fn choices<T: PartialEq>(offers: Vec<Offer<T>>, now: &T) -> (String, Vec<Choice>) {
    let keep = offers.iter().find(|o| o.amount == *now).map(|o| o.value.clone()).unwrap_or_default();
    (keep, offers.into_iter().map(|o| Choice { value: o.value, name: o.name }).collect())
}

fn picked<T>(offers: Vec<Offer<T>>, value: &str) -> Result<T, NotSaved> {
    let found = offers.into_iter().find(|o| o.value == value).map(|o| o.amount);
    found.ok_or_else(|| NotSaved::Mistake("That can't be chosen here.".into()))
}

fn item(kind: Kind) -> Item {
    if kind == Kind::Recordings { Item::Recording } else { Item::Picture }
}

impl Hub {
    fn describe_kind(&self, kind: Kind) -> Described {
        let (shop, keeping) = (&self.workshop, &self.workshop.keeping);
        let (mut items, mut bytes, mut reaches_s) = (None, None, None);
        let (keep, choices) = match kind {
            Kind::History => {
                for tuner in self.tuners() {
                    bytes = tuner.bench.radio.held_bytes().map(|b| b + bytes.unwrap_or(0)).or(bytes);
                    reaches_s = reaches_s.max(Some(tuner.reaches_s()));
                }
                choices(keeping.memory_offers(), &(keeping.history_bytes() as f64 / GB))
            }
            Kind::Messages => {
                items = Some(self.tuners().iter().map(|t| t.memory.len() as u64).sum());
                choices(keeping.time_offers(), &keeping.message_minutes())
            }
            Kind::Heard => {
                let (count, size) = shop.heard.size();
                (items, bytes) = (Some(count), Some(size));
                choices(heard_offers(), &!shop.reports.station().forget_heard)
            }
            Kind::Pictures | Kind::Recordings => {
                let (count, size) = shop.gallery.size(item(kind));
                (items, bytes) = (Some(count), Some(size));
                choices(keeping.day_offers(item(kind)), &keeping.days(item(kind)))
            }
        };
        Described { id: kind, keep, choices, items, bytes, reaches_s, restart: false }
    }

    fn describe_kept(&self) -> Answer {
        Answer { kinds: KINDS.map(|kind| self.describe_kind(kind)), disk_free: self.disk_free() }
    }

    /// Keep something for longer or shorter from now on. What is too old by that is
    /// gone when this returns.
    fn keep_for(&self, Change { id: kind, was, now }: &Change) -> Result<(), NotSaved> {
        let (shop, keeping) = (&self.workshop, &self.workshop.keeping);
        let _one = lock(&keeping.changing);
        if self.describe_kind(*kind).keep != *was {
            return Err(NotSaved::Outdated);
        }
        match kind {
            Kind::History => {
                let gb = picked(keeping.memory_offers(), now)?;
                keeping.choose(|c| c.history_gb = Some(gb))?;
                self.share_history(&self.tuners());
            }
            Kind::Messages => {
                let minutes = picked(keeping.time_offers(), now)?;
                keeping.choose(|c| c.message_minutes = Some(minutes))?;
                self.tuners().iter().for_each(|t| t.forget_old_messages());
            }
            Kind::Heard => self.keep_heard(picked(heard_offers(), now)?)?,
            Kind::Pictures | Kind::Recordings => {
                let item = item(*kind);
                let days = picked(keeping.day_offers(item), now)?;
                keeping.choose(|c| match item {
                    Item::Picture => c.picture_days = Some(days),
                    Item::Recording => c.recording_days = Some(days),
                })?;
                shop.gallery.keep_for(item, days);
                shop.gallery.tidy(crate::hub::now_ms());
            }
        }
        Ok(())
    }

    /// Forget now what is kept of these. `session` is that of the page that asks,
    /// which forgets it by itself.
    fn forget(&self, kinds: &[Kind], session: &str) {
        for kind in KINDS.iter().filter(|k| kinds.contains(k)) {
            match kind {
                // Listeners see at once how far back they can go now.
                Kind::History => self.tuners().iter().for_each(|t| t.forget_history()),
                Kind::Messages => {
                    self.tuners().iter().for_each(|t| t.memory.clear());
                    self.pages_are_outdated(session);
                }
                // Pages forget it when they ask again, because its volume is another one.
                Kind::Heard => self.workshop.heard.forget(),
                Kind::Pictures | Kind::Recordings => self.workshop.gallery.clear(item(*kind)),
            }
        }
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "KeptChange"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    id: Kind,
    was: String,
    now: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "KeptClear"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Clear {
    clear: Vec<Kind>,
}

const LONGEST: usize = 1024;

pub async fn show(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match settings::owner(&hub, &headers) {
        Ok(()) => work(hub, |_| Ok(())).await,
        Err(no) => no.into_response(),
    }
}

pub async fn change(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body(&hub, request, LONGEST).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(change) = serde_json::from_slice::<Change>(&body) else {
        return (StatusCode::BAD_REQUEST, "That makes no sense.").into_response();
    };
    work(hub, move |hub| hub.keep_for(&change)).await
}

pub async fn clear(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let session = http::session_cookie(request.headers()).unwrap_or_default().to_owned();
    let body = match settings::body(&hub, request, LONGEST).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(Clear { clear }) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "That makes no sense.").into_response();
    };
    let forget = move |hub: &Hub| {
        hub.forget(&clear, &session);
        Ok(())
    };
    work(hub, forget).await
}

/// Do this where waiting for the disk holds nobody up, and answer with what is kept then.
async fn work(hub: Arc<Hub>, what: impl FnOnce(&Hub) -> Result<(), NotSaved> + Send + 'static) -> Response {
    let done = tokio::task::spawn_blocking(move || what(&hub).map(|()| hub.describe_kept())).await;
    match done {
        Ok(done) => settings::answer(done).unwrap_or_else(|kept| Json(kept).into_response()),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Whether the server could start with the choices in this folder.
pub fn check(dir: &Path) -> anyhow::Result<()> {
    Choices::open(dir).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(dir: &Path, most_gb: f64) -> Keeping {
        Keeping::open(dir, &Config::default(), (most_gb * GB) as u64).expect("opens")
    }
    fn values<T>(offers: Vec<Offer<T>>) -> Vec<String> {
        offers.into_iter().map(|o| o.value).collect()
    }
    fn names<T>(offers: Vec<Offer<T>>) -> Vec<String> {
        offers.into_iter().map(|o| o.name).collect()
    }

    #[test]
    fn choices_last_and_never_take_more_memory_than_the_command_line_gives() {
        let dir = tempfile::tempdir().expect("a folder");
        let keeping = open(dir.path(), 3.0);
        assert_eq!((keeping.history_bytes(), keeping.message_seconds()), (3_000_000_000, 900));
        assert_eq!(values(keeping.memory_offers()), ["0.25gb", "0.5gb", "1gb", "2gb", "3gb"]);
        keeping.choose(|c| c.history_gb = Some(2.0)).expect("saved");
        keeping.choose(|c| c.message_minutes = Some(5)).expect("saved");
        assert_eq!(open(dir.path(), 3.0).history_bytes(), 2_000_000_000);
        assert_eq!(open(dir.path(), 3.0).message_seconds(), 300);
        let less = open(dir.path(), 1.5);
        assert_eq!((less.history_bytes(), names(less.memory_offers()).pop()), (1_500_000_000, Some("1.5 GB".into())));
        assert_eq!(names(open(dir.path(), 0.05).memory_offers()), ["50 MB"]);
        assert_eq!(names(open(dir.path(), 100.0).memory_offers()).len(), MEMORY_GB.len() + 1);
    }

    #[test]
    fn what_counts_now_can_always_be_chosen() {
        let dir = tempfile::tempdir().expect("a folder");
        let keeping = Keeping { usual_days: 0, ..open(dir.path(), 1.0) };
        assert_eq!(names(keeping.day_offers(Item::Picture)), ["1 day", "7 days", "30 days", "While there is room"]);
        fs::write(dir.path().join(FILE), "message_minutes = 45\npicture_days = 90\n").expect("written");
        let keeping = open(dir.path(), 1.0);
        assert_eq!(names(keeping.time_offers()), ["5 minutes", "15 minutes", "45 minutes", "1 hour"]);
        assert_eq!(values(keeping.day_offers(Item::Picture)), ["1d", "7d", "30d", "90d"]);
        assert_eq!(values(keeping.day_offers(Item::Recording)), ["1d", "7d", "30d"]);
        // Also after another choice, or Undo could not bring it back.
        keeping.choose(|c| (c.message_minutes, c.picture_days) = (Some(5), Some(1))).expect("saved");
        assert_eq!(picked(keeping.time_offers(), "45m"), Ok(45));
        assert_eq!(picked(keeping.day_offers(Item::Picture), "90d"), Ok(90));
    }

    #[test]
    fn a_mistake_is_found_before_anything_is_deleted() {
        let dir = tempfile::tempdir().expect("a folder");
        for text in ["history_gb = nan", "history_gb = -1", "message_minutes = 0", "picture_days = -1", "days = 3"] {
            fs::write(dir.path().join(FILE), text).expect("written");
            assert!(check(dir.path()).is_err(), "{text}");
        }
    }
}
