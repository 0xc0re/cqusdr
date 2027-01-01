//! Whether the station is well, for its owner alone: what needs them, and a few
//! facts for when nothing does. Everything here is known already, so asking is cheap.
//!
//! Something is only told once it has lasted, because a page that cries wolf is
//! ignored. The page has the words; this has the facts.

use crate::{
    address::home,
    hub::{Hub, now_ms},
    limits::RadioNumber,
    lock, metrics,
    reports::Site,
    settings, updates,
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long it counts that someone came without a proxy.
const DIRECT_COUNTS_FOR: Duration = Duration::from_secs(24 * 3600);
/// How long a proxy that isn't listed is remembered after the last one from there has left.
/// Longer than anybody takes from connecting to being in the room.
const PROXY_COUNTS_FOR: Duration = Duration::from_secs(10 * 60);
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
pub(crate) const LITTLE: u64 = 2_000_000_000;

/// Something only the owner can put right.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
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
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Lasting {
    #[serde(flatten)]
    pub need: Need,
    pub for_s: u64,
}

/// All there is to tell. Sizes are in bytes.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "OverviewAnswer"))]
pub(crate) struct Answer {
    version: &'static str,
    commit: Option<&'static str>,
    built_ms: Option<u64>,
    /// Whether it is the published Docker image, which has few programs.
    ready_made: bool,
    now_ms: u64,
    /// When the server was started.
    since_ms: u64,
    needs: Vec<Lasting>,
    radios: Vec<RadioNow>,
    visitors: usize,
    /// Decoders that run all the time, on the bands that are on.
    at_work: BTreeSet<String>,
    /// What was decoded, by band and decoder: how often, and when last.
    #[cfg_attr(test, ts(type = "{ [band in string]: { [decoder in string]: [count: number, last_ms: number] } }"))]
    found: HashMap<String, HashMap<String, (u64, u64)>>,
    /// Whether they work. Null where nobody set them up.
    captions: Option<bool>,
    /// False for recordings.
    on_air: bool,
    reports: Vec<Site>,
    gallery: Room,
    disk_free: Option<u64>,
    /// How many processor cores the radios keep busy, all together.
    busy: f32,
    memory: Option<u64>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct RadioNow {
    id: String,
    name: String,
    /// What the band is called.
    band: String,
    ok: bool,
    /// How far back someone can go.
    history_s: u64,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "OverviewGallery"))]
struct Room {
    used: u64,
    limit: u64,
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
    /// The proxy that isn't listed through which somebody last came, and when somebody from
    /// there was last seen here. Everyone it brings is counted at its address.
    proxy: Option<(IpAddr, Instant)>,
    /// Whether the log has it.
    said: bool,
    /// Who last came without a proxy, and when.
    direct: Option<(IpAddr, Instant)>,
}

/// Whether it still counts that someone came without a proxy at this time.
fn still_counts(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) < DIRECT_COUNTS_FOR
}

impl Watch {
    /// Whether the only home everyone is in is that proxy. A proxy speaks for all it
    /// brings, so where some come without a word, whoever had one made it up.
    fn is_proxy(&self, one_home: Option<IpAddr>, now: Instant) -> bool {
        let Some((proxy, _)) = self.proxy else { return false };
        if self.direct.is_some_and(|(who, at)| who == proxy && still_counts(at, now)) {
            return false;
        }
        one_home == Some(home(proxy))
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
pub(crate) fn is_low(free: u64, size: u64) -> bool {
    free < LITTLE.min(size / 10)
}

fn is_nearly_full(used: u64, limit: u64) -> bool {
    limit > 0 && NEARLY_FULL.contains(&(used as f64 / limit as f64))
}

impl Overview {
    /// Say once what it means that a proxy isn't listed. True if it was said now.
    pub fn say_proxy(&self, proxy: IpAddr, listeners: usize) -> bool {
        let new = !std::mem::replace(&mut lock(&self.watch).said, true);
        if new {
            tracing::warn!(
                "somebody came through a proxy at {}, which isn't listed as yours. Everyone who comes through it counts as \
                 one address: {listeners} can listen at once, and any one of them can keep the others out. If it is your \
                 proxy, list it in the settings under “Address and proxy”, or in trusted_proxies in config.toml",
                proxy.to_canonical()
            );
        }
        new
    }

    /// Someone came through a proxy that isn't listed.
    pub fn came_by_proxy(&self, proxy: IpAddr, now: Instant) {
        lock(&self.watch).proxy = Some((proxy.to_canonical(), now));
    }

    /// Someone from near came without a proxy.
    pub fn came_directly(&self, peer: IpAddr, now: Instant) {
        lock(&self.watch).direct = Some((peer.to_canonical(), now));
    }

    /// Called now and then, with the addresses of all who are here: forget who came without a
    /// proxy longer ago than it counts, and a proxy that brings nobody any more.
    pub fn tidy(&self, now: Instant, here: &HashSet<IpAddr>) {
        let mut watch = lock(&self.watch);
        watch.direct.take_if(|(_, at)| !still_counts(*at, now));
        if let Some((proxy, seen)) = &mut watch.proxy
            && here.iter().any(|at| home(*at) == home(*proxy))
        {
            *seen = now;
        }
        watch.proxy.take_if(|(_, seen)| now.saturating_duration_since(*seen) >= PROXY_COUNTS_FOR);
    }

    /// Whether anybody is remembered who came without a proxy.
    #[cfg(test)]
    pub fn remembers_direct(&self) -> bool {
        lock(&self.watch).direct.is_some()
    }

    /// Whether a proxy that isn't listed is remembered.
    #[cfg(test)]
    pub fn remembers_proxy(&self) -> bool {
        lock(&self.watch).proxy.is_some()
    }

    /// The proxy everyone comes through that isn't listed. One visitor alone who says
    /// so means nothing.
    pub fn unlisted_proxy(&self, hub: &Hub) -> Option<IpAddr> {
        let one_home = hub.everyone_from();
        let watch = lock(&self.watch);
        watch.is_proxy(one_home, Instant::now()).then_some(watch.proxy).flatten().map(|(proxy, _)| proxy)
    }

    /// The list is another one now, so look again.
    pub fn forget_proxy(&self) {
        let mut watch = lock(&self.watch);
        (watch.proxy, watch.said) = (None, false);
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

    fn describe(&self, hub: &Hub) -> Answer {
        let needs = self.look(hub, Instant::now());
        let (mut radios, mut at_work, mut busy) = (Vec::new(), BTreeSet::new(), 0.0);
        let mut found: HashMap<String, HashMap<String, _>> = HashMap::new();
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
            radios.push(RadioNow {
                id: device.id,
                name: device.name,
                band: now.band.name,
                ok: tuner.known_trouble().is_none(),
                history_s: tuner.reaches_s(),
            });
        }
        let gallery = &hub.workshop.gallery;
        Answer {
            version: updates::VERSION,
            commit: updates::COMMIT,
            built_ms: updates::built_ms(),
            ready_made: updates::ready_made(),
            now_ms: now_ms(),
            since_ms: self.since_ms,
            needs,
            radios,
            visitors: hub.visitors(),
            at_work,
            found,
            captions: captions(hub),
            on_air: hub.workshop.parts.on_air,
            reports: hub.workshop.reports.sites(),
            gallery: Room { used: gallery.used(), limit: gallery.limit() },
            disk_free: hub.disk_free(),
            busy,
            memory: metrics::memory_bytes(),
        }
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
    fn the_log_tells_of_a_proxy_once_until_the_list_is_another() {
        let (overview, gate) = (Overview::default(), "172.18.0.1".parse().expect("an address"));
        assert_eq!([0; 3].map(|_| overview.say_proxy(gate, 8)), [true, false, false]);
        overview.forget_proxy();
        assert!(overview.say_proxy(gate, 8));
    }

    #[test]
    fn a_proxy_that_one_visitor_makes_up_is_none() {
        let (gate, now) = (IpAddr::from([172, 18, 0, 1]), Instant::now());
        let mut watch = Watch { proxy: Some((gate, now)), ..Watch::default() };
        assert!(watch.is_proxy(Some(gate), now), "all of them say so");
        assert!(!watch.is_proxy(None, now), "others are elsewhere");
        watch.direct = Some((gate, now));
        assert!(!watch.is_proxy(Some(gate), now), "others come from there without a word of a proxy");
        assert!(watch.is_proxy(Some(gate), now + DIRECT_COUNTS_FOR), "there is one by now");
    }

    #[test]
    fn who_came_directly_is_forgotten_after_a_day_and_not_before() {
        let (overview, gate, now) = (Overview::default(), IpAddr::from([172, 18, 0, 1]), Instant::now());
        overview.came_by_proxy(gate, now);
        overview.came_directly(gate, now);
        let just_before = now + DIRECT_COUNTS_FOR - Duration::from_secs(1);
        overview.tidy(just_before, &HashSet::from([gate]));
        assert!(overview.remembers_direct());
        assert!(!lock(&overview.watch).is_proxy(Some(gate), just_before), "it still counts");
        overview.tidy(now + DIRECT_COUNTS_FOR, &HashSet::from([gate]));
        assert!(!overview.remembers_direct());
    }

    #[test]
    fn a_proxy_is_forgotten_ten_minutes_after_the_last_it_brought_and_not_before() {
        for (peer, counted_at) in [
            ("::ffff:172.18.0.1", "172.18.0.1"),
            ("172.18.0.1", "172.18.0.1"),
            ("fd00:1:2:3::9", "fd00:1:2:3::"),
            ("fd00:1:2:3::9", "fd00:1:2:4::"),
        ]
        // another of its networks
        {
            let (peer, at): (IpAddr, IpAddr) = (peer.parse().expect("one"), counted_at.parse().expect("one"));
            let (overview, start) = (Overview::default(), Instant::now());
            let is_told = |now| lock(&overview.watch).is_proxy(Some(home(at)), now);
            overview.came_by_proxy(peer, start);
            assert!(is_told(start), "at once");
            // Someone stays for two days.
            let days = 2 * DIRECT_COUNTS_FOR;
            for time in [PROXY_COUNTS_FOR, DIRECT_COUNTS_FOR, days] {
                overview.tidy(start + time, &HashSet::from([at]));
                assert!(overview.remembers_proxy() && is_told(start + time), "{peer} after {time:?}");
            }
            let (others, left) = (HashSet::from([IpAddr::from([10, 0, 0, 9])]), start + days);
            overview.tidy(left + PROXY_COUNTS_FOR - Duration::from_secs(1), &others);
            assert!(overview.remembers_proxy(), "they may come back");
            overview.tidy(left + PROXY_COUNTS_FOR, &others);
            assert!(!overview.remembers_proxy(), "{peer}");
        }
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
