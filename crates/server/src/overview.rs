//! Whether the station is well, for its owner alone: what needs them, and a few
//! facts for when nothing does. Everything here is known already, so asking is cheap.
//!
//! Something is only told once it has lasted, because a page that cries wolf is
//! ignored. The page has the words; this has the facts.

use crate::{
    hub::{Hub, now_ms},
    limits::RadioNumber,
    lock, metrics, settings,
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long it counts that someone came without a proxy.
const DIRECT_COUNTS_FOR: Duration = Duration::from_secs(24 * 3600);
const CAPTIONS: &str = "captions";
const MINUTE: Duration = Duration::from_secs(60);
/// Radio that was left out counts for this long, and only if it happened this often
/// over this long: a burst may be a backup that begins.
const LOSSES_COUNT_FOR: Duration = Duration::from_secs(10 * 60);
const MOST_LOSSES: usize = 3;
const LOSSES_GO_ON_FOR: Duration = Duration::from_secs(2 * 60);
/// A gallery drops its oldest things by itself, and is always about full from then on.
/// So only the way there is news, while something can still be saved.
const NEARLY_FULL: std::ops::Range<f64> = 0.90..0.97;

/// Bytes on the disk.
const LITTLE: u64 = 2_000_000_000;

/// Something only the owner can put right.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Need {
    /// A radio sends nothing.
    Radio {
        radio: String,
        name: String,
    },
    /// Decoders that are switched on and have no program. The band is one of theirs.
    Program {
        radio: String,
        band: String,
        decoders: BTreeSet<String>,
    },
    /// Decoders of the band that is on whose program is there but only fails.
    Failing {
        radio: String,
        band: String,
        decoders: BTreeSet<String>,
    },
    /// The speech recognition that is set up doesn't answer.
    Captions,
    /// This site took nothing for a day, though there was something to tell.
    Report {
        site: &'static str,
    },
    Gallery,
    /// Little is left where the station keeps its things.
    Disk {
        free: u64,
    },
    /// The computer was too slow for this radio.
    Busy {
        radio: String,
        name: String,
        band: String,
        lost_s: u64,
    },
    /// Everyone comes through a proxy that isn't listed.
    Proxy,
}

impl Need {
    /// The same trouble has the same name, however far it has got.
    fn key(&self) -> String {
        match self {
            Self::Radio { radio, .. } => format!("radio {radio}"),
            Self::Program { .. } => "program".into(),
            Self::Failing { .. } => "failing".into(),
            Self::Captions => CAPTIONS.into(),
            Self::Report { site } => format!("report {site}"),
            Self::Gallery => "gallery".into(),
            Self::Disk { .. } => "disk".into(),
            Self::Busy { radio, .. } => format!("busy {radio}"),
            Self::Proxy => "proxy".into(),
        }
    }

    /// How long it has to last before it is told. Two of them count for themselves.
    fn patience(&self) -> Duration {
        match self {
            Self::Radio { .. } => MINUTE / 2,
            Self::Program { .. } | Self::Disk { .. } => MINUTE,
            // Longer than any of them takes for one run, so a run that goes well comes first.
            Self::Failing { .. } => 3 * MINUTE,
            Self::Captions | Self::Proxy => 2 * MINUTE,
            Self::Gallery => 10 * MINUTE,
            Self::Report { .. } | Self::Busy { .. } => Duration::ZERO,
        }
    }
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Lasting {
    #[serde(flatten)]
    pub need: Need,
    pub for_s: u64,
}

pub struct Overview {
    since_ms: u64,
    watch: Mutex<Watch>,
}

impl Default for Overview {
    fn default() -> Self {
        Self { since_ms: now_ms(), watch: Mutex::default() }
    }
}

#[derive(Default)]
struct Watch {
    since: HashMap<String, Instant>,
    losses: HashMap<RadioNumber, Losses>,
    /// Who last came through a proxy that isn't listed, as this server counts them.
    proxy: Option<IpAddr>,
    /// Where that proxy is.
    proxy_at: Option<IpAddr>,
    /// Who last came without a proxy, and when.
    direct: Option<(IpAddr, Instant)>,
}

impl Watch {
    /// Whether the only home everyone is in is that proxy. A proxy speaks for all it
    /// brings, so where some come without a word, whoever had one made it up.
    fn is_proxy(&self, one_home: Option<IpAddr>, now: Instant) -> bool {
        let is_recent = |at| now.saturating_duration_since(at) < DIRECT_COUNTS_FOR;
        if self.direct.is_some_and(|(who, at)| Some(who) == self.proxy_at && is_recent(at)) {
            return false;
        }
        one_home.is_some() && one_home == self.proxy.map(crate::address::home)
    }

    /// Which of these have lasted. Whatever is missing now starts anew when it comes back.
    fn lasting(&mut self, now: Instant, all: Vec<Need>) -> Vec<Lasting> {
        let keys: Vec<String> = all.iter().map(Need::key).collect();
        self.since.retain(|key, _| keys.contains(key));
        let with_time = all.into_iter().zip(keys).filter_map(|(need, key)| {
            let lasted = now.saturating_duration_since(*self.since.entry(key).or_insert(now));
            (lasted >= need.patience()).then_some(Lasting { need, for_s: lasted.as_secs() })
        });
        with_time.collect()
    }
}

/// Radio that one engine left out.
#[derive(Default)]
struct Losses {
    samples: u64,
    lately: VecDeque<(Instant, f64)>,
}

impl Losses {
    /// Seconds lost lately, if that goes on.
    fn note(&mut self, now: Instant, samples: u64, rate: u32) -> Option<f64> {
        let more = samples.saturating_sub(std::mem::replace(&mut self.samples, samples));
        if more > 0 {
            self.lately.push_back((now, more as f64 / f64::from(rate.max(1))));
        }
        self.lately.retain(|(at, _)| now.saturating_duration_since(*at) < LOSSES_COUNT_FOR);
        let (first, last) = (self.lately.front()?.0, self.lately.back()?.0);
        let goes_on = self.lately.len() >= MOST_LOSSES && last.saturating_duration_since(first) >= LOSSES_GO_ON_FOR;
        goes_on.then(|| self.lately.iter().map(|(_, s)| s).sum())
    }
}

/// Whether so little is free that the station soon can't keep anything. Small disks
/// may be fuller than big ones.
fn is_low(free: u64, size: u64) -> bool {
    free < LITTLE.min(size / 10)
}

fn is_nearly_full(used: u64, limit: u64) -> bool {
    limit > 0 && NEARLY_FULL.contains(&(used as f64 / limit as f64))
}

impl Overview {
    /// Someone came through a proxy that isn't listed.
    pub fn came_by_proxy(&self, address: IpAddr, proxy: IpAddr) {
        let mut watch = lock(&self.watch);
        (watch.proxy, watch.proxy_at) = (Some(address), Some(proxy.to_canonical()));
    }

    /// Someone from near came without a proxy.
    pub fn came_directly(&self, peer: IpAddr, now: Instant) {
        lock(&self.watch).direct = Some((peer.to_canonical(), now));
    }

    /// The proxy everyone comes through that isn't listed. One visitor alone who says
    /// so means nothing.
    pub fn unlisted_proxy(&self, hub: &Hub) -> Option<IpAddr> {
        let one_home = hub.everyone_from();
        let watch = lock(&self.watch);
        watch.is_proxy(one_home, Instant::now()).then_some(watch.proxy_at).flatten()
    }

    /// The list is another one now, so look again.
    pub fn forget_proxy(&self) {
        let mut watch = lock(&self.watch);
        (watch.proxy, watch.proxy_at) = (None, None);
    }

    /// Called every few seconds, so that it is known how long something has lasted.
    pub fn look(&self, hub: &Hub, now: Instant) -> Vec<Lasting> {
        let decoders = &hub.workshop.parts.decoders;
        let (mut needs, mut missing, mut failing) = (Vec::new(), None, None);
        let tuners = hub.tuners();
        for tuner in &tuners {
            let (device, on) = (tuner.device(), tuner.bands.now().band);
            if tuner.known_trouble().is_some() {
                needs.push(Need::Radio { radio: device.id.clone(), name: device.name.clone() });
            }
            for band in &device.bands {
                for (id, hz) in &band.background {
                    let list = if decoders.unavailable(id).is_some() {
                        &mut missing
                    } else if (on.low_hz..=on.high_hz).contains(hz) && decoders.fails(id) {
                        &mut failing
                    } else {
                        continue;
                    };
                    let place = (device.id.clone(), band.id.clone(), BTreeSet::new());
                    let (_, _, all) = list.get_or_insert(place);
                    all.insert(id.clone());
                }
            }
        }
        needs.extend(missing.map(|(radio, band, decoders)| Need::Program { radio, band, decoders }));
        needs.extend(failing.map(|(radio, band, decoders)| Need::Failing { radio, band, decoders }));
        if captions(hub) == Some(false) {
            needs.push(Need::Captions);
        }
        let sites = hub.workshop.reports.sites();
        needs.extend(sites.into_iter().filter(|s| s.is_refused).map(|s| Need::Report { site: s.id }));
        let gallery = &hub.workshop.gallery;
        if is_nearly_full(gallery.used(), gallery.limit()) {
            needs.push(Need::Gallery);
        }
        if let Some((free, _)) = hub.disk().filter(|(free, size)| is_low(*free, *size)) {
            needs.push(Need::Disk { free });
        }
        let one_home = hub.everyone_from();
        let mut watch = lock(&self.watch);
        if watch.is_proxy(one_home, now) {
            needs.push(Need::Proxy);
        }
        watch.losses.retain(|number, _| tuners.iter().any(|t| t.number == *number));
        for tuner in &tuners {
            let at = tuner.bands.now();
            let losses = watch.losses.entry(tuner.number).or_default();
            if let Some(lost_s) = losses.note(now, tuner.live.skipped(), at.epoch.rate) {
                let (device, lost_s) = (tuner.device(), lost_s.ceil() as u64);
                needs.push(Need::Busy { radio: device.id, name: device.name, band: at.band.id, lost_s });
            }
        }
        watch.lasting(now, needs)
    }

    fn describe(&self, hub: &Hub) -> serde_json::Value {
        let needs = self.look(hub, Instant::now());
        let (mut radios, mut at_work, mut busy) = (Vec::new(), BTreeSet::new(), 0.0);
        let mut found: HashMap<String, HashMap<String, (u64, u64)>> = HashMap::new();
        for tuner in hub.tuners() {
            let (device, now) = (tuner.device(), tuner.bands.now());
            if tuner.known_trouble().is_none() {
                busy += tuner.live.busy();
            }
            for (id, hz) in device.bands.iter().flat_map(|b| &b.background) {
                let runs = (now.band.low_hz..=now.band.high_hz).contains(hz);
                if runs && hub.workshop.parts.decoders.unavailable(id).is_none() {
                    at_work.insert(id.clone());
                }
            }
            for f in tuner.memory.found() {
                found.entry(f.band).or_default().insert(f.decoder, (f.count, f.last_ms));
            }
            radios.push(serde_json::json!({
                "id": device.id,
                "name": device.name,
                "band": now.band.name,
                "ok": tuner.known_trouble().is_none(),
                "history_s": tuner.reaches_s(),
            }));
        }
        let gallery = &hub.workshop.gallery;
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "now_ms": now_ms(),
            "since_ms": self.since_ms,
            "needs": needs,
            "radios": radios,
            "visitors": hub.visitors(),
            "at_work": at_work,
            "found": found,
            "captions": captions(hub),
            "on_air": hub.workshop.parts.on_air,
            "reports": hub.workshop.reports.sites(),
            "gallery": { "used": gallery.used(), "limit": gallery.limit() },
            "disk_free": hub.disk_free(),
            "busy": busy,
            "memory": metrics::memory_bytes(),
        })
    }
}

/// Whether captions work. None where nobody set them up.
pub fn captions(hub: &Hub) -> Option<bool> {
    if let Some(given) = cq_decoders::given_speech_server() {
        return given.answers;
    }
    hub.options().speech.map(|_| hub.workshop.parts.decoders.unavailable(CAPTIONS).is_none())
}

pub async fn show(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    if let Err(no) = settings::owner(&hub, &headers) {
        return no.into_response();
    }
    // It asks the speech recognition and the disk, which may take a moment.
    match tokio::task::spawn_blocking(move || hub.overview.describe(&hub)).await {
        Ok(all) => Json(all).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_told_after_it_has_lasted_and_forgotten_when_it_is_over() {
        let radio = Need::Radio { radio: "a".into(), name: "A".into() };
        let program = Need::Program { radio: "a".into(), band: "b".into(), decoders: ["ft8".into()].into() };
        for (need, seconds) in [
            (radio, 30),
            (program, 60),
            (Need::Disk { free: 1 }, 60),
            (Need::Captions, 120),
            (Need::Proxy, 120),
            (Need::Gallery, 600),
        ] {
            let (mut watch, start) = (Watch::default(), Instant::now());
            let mut look = |s: u64, there: bool| {
                let all = if there { vec![need.clone()] } else { Vec::new() };
                watch.lasting(start + Duration::from_secs(s), all).first().map(|l| l.for_s)
            };
            assert_eq!([look(0, true), look(seconds - 1, true)], [None; 2], "{need:?}");
            assert_eq!(look(seconds, true), Some(seconds), "{need:?}");
            assert_eq!(look(seconds + 1, false), None, "{need:?}");
            assert_eq!(look(seconds + 2, true), None, "{need:?} starts anew");
        }
    }

    #[test]
    fn a_proxy_that_one_visitor_makes_up_is_none() {
        let (gate, now) = (IpAddr::from([172, 18, 0, 1]), Instant::now());
        let mut watch = Watch { proxy: Some(gate), proxy_at: Some(gate), ..Watch::default() };
        assert!(watch.is_proxy(Some(gate), now), "all of them say so");
        assert!(!watch.is_proxy(None, now), "others are elsewhere");
        watch.direct = Some((gate, now));
        assert!(!watch.is_proxy(Some(gate), now), "others come from there without a word of a proxy");
        assert!(watch.is_proxy(Some(gate), now + DIRECT_COUNTS_FOR), "there is one by now");
    }

    #[test]
    fn more_of_the_same_does_not_start_anew() {
        let (mut watch, start) = (Watch::default(), Instant::now());
        let program = |ids: &[&str]| Need::Program {
            radio: "a".into(),
            band: "b".into(),
            decoders: ids.iter().map(|id| (*id).into()).collect(),
        };
        assert!(watch.lasting(start, vec![program(&["ft8"])]).is_empty());
        assert_eq!(watch.lasting(start + MINUTE, vec![program(&["ft8", "wspr"])]).len(), 1);
    }

    #[test]
    fn a_computer_is_too_busy_when_it_goes_on() {
        let (mut losses, start) = (Losses::default(), Instant::now());
        let mut note = |minutes: u32, samples| losses.note(start + MINUTE * minutes, samples, 1000);
        assert_eq!([note(0, 0), note(1, 2000), note(2, 2000), note(3, 4000), note(4, 4000)], [None; 5], "twice");
        assert_eq!(note(5, 5500), Some(5.5));
        assert_eq!(note(10, 5500), Some(5.5));
        assert_eq!(note(11, 5500), None, "the first is long ago");
        let mut burst = Losses::default();
        for (seconds, samples) in [(0, 0), (5, 1000), (10, 2000), (15, 3000), (60, 3000)] {
            assert_eq!(burst.note(start + Duration::from_secs(seconds), samples, 1000), None, "over at once");
        }
    }

    #[test]
    fn a_disk_is_nearly_full_by_its_size() {
        let gb = |n: f64| (n * 1e9) as u64;
        for (free, size, low) in
            [(2.1, 900.0, false), (1.9, 900.0, true), (0.9, 8.0, false), (0.7, 8.0, true), (0.0, 0.0, false)]
        {
            assert_eq!(is_low(gb(free), gb(size)), low, "{free} of {size} GB");
        }
    }

    #[test]
    fn a_gallery_that_turns_over_by_itself_is_no_news() {
        assert_eq!(
            [0, 899, 900, 969, 970, 1000].map(|used| is_nearly_full(used, 1000)),
            [false, false, true, true, false, false]
        );
        assert!(!is_nearly_full(0, 0));
    }
}
