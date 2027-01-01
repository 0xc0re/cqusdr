//! Tells others what this station hears, if its owner wants that: public sites,
//! and a broker of the owner's own. Only from a real antenna, only live, and only
//! from the decoders that always run, and for the map of NORA and Mondrian from the
//! owner's own receivers: nothing a visitor does or anybody replays gets out. Nor does
//! anything that was said, whatever is switched on.
//!
//! Decoders only put things in short queues here. Each site has a thread that
//! empties its own, so one that is down or slow holds up nothing else.

mod aprs;
mod hamdv;
mod links;
mod mqtt;
mod net;
mod pskreporter;
mod sondehub;
pub mod station;
mod wsprnet;

use crate::{lock, plan::Region};
use cq_decoders::{RawLines, voice::Caught};
use cq_proto::{Decoded, Epoch, Mode, Payload};
use links::{Links, Sites};
use serde::Serialize;
use station::{KnownSecrets, Secrets, Station};
use std::{
    collections::HashMap,
    net::{ToSocketAddrs, UdpSocket},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Between packets, and a random part so that not all stations send at once.
const PSK_EVERY: Duration = Duration::from_secs(5 * 60);
const PSK_SPREAD_S: u64 = 60;
/// The same station on the same band is news again after this long.
const NEWS_AGAIN: Duration = Duration::from_secs(60 * 60);
/// Packets with the list of fields: the first few, then one an hour.
const DESCRIBED: u32 = 3;
const DESCRIBE_EVERY: Duration = Duration::from_secs(55 * 60);
const MOST_WAITING: usize = 400;
const MOST_BEACONS: usize = 100;
const BETWEEN_FORMS: Duration = Duration::from_millis(200);
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const REFUSED: &str = "it did not take the last report";

#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub call: String,
    pub grid: Option<String>,
    pub freq_hz: f64,
    pub snr_db: i8,
    pub mode: &'static str,
    pub at_ms: u64,
    /// Only beacons say.
    pub power_dbm: Option<u8>,
}

struct Beacon {
    spot: Spot,
    dial_hz: f64,
    drift: f32,
}

/// How reporting to one site is going.
#[derive(Debug, Clone, Default, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ReportProgress"))]
pub struct Progress {
    pub sent: u64,
    pub last_ms: Option<u64>,
    pub trouble: Option<String>,
    /// The first and the last failure since something was taken.
    #[serde(skip)]
    failed: Option<(u64, u64)>,
}

/// One that is switched on, and how it goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ReportSite"))]
pub struct Site {
    pub id: &'static str,
    pub sent: u64,
    pub last_ms: Option<u64>,
    /// It was tried for a day, and nothing was taken.
    #[serde(skip)]
    pub is_refused: bool,
}

/// The station and its reports, for the settings page.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "StationReports"))]
pub struct Described {
    pub station: Station,
    /// Which band plan applies where the grid square is.
    pub region_guess: Region,
    /// False for recordings, of which nothing is reported.
    pub on_air: bool,
    pub pskreporter: Progress,
    pub wsprnet: Progress,
    pub aprs: Progress,
    pub sondehub: Progress,
    pub hamdv: Progress,
    pub mqtt: Progress,
    /// Which ones there are.
    pub secrets: KnownSecrets,
}

pub struct Reports {
    /// False for recordings, which must never be reported.
    on_air: bool,
    inner: Mutex<Inner>,
    sites: Sites,
}

#[derive(Default)]
struct Inner {
    station: Station,
    spots: Vec<Spot>,
    beacons: Vec<Beacon>,
    beacons_due: Option<Instant>,
    /// When a station was last reported, by call sign, band and mode.
    known: HashMap<(String, u32, &'static str), Instant>,
    psk: Progress,
    wspr: Progress,
    links: Links,
}

impl Reports {
    pub fn new(station: Station, secrets: Secrets, on_air: bool) -> Arc<Self> {
        Self::to(Sites::default(), station, secrets, on_air)
    }

    fn to(sites: Sites, station: Station, secrets: Secrets, on_air: bool) -> Arc<Self> {
        let links = Links::new(secrets);
        Arc::new(Self { on_air, inner: Mutex::new(Inner { station, links, ..Inner::default() }), sites })
    }

    pub fn station(&self) -> Station {
        lock(&self.inner).station.clone()
    }

    pub fn change(&self, station: Station) {
        let mut inner = lock(&self.inner);
        if inner.station.reports_like(&station) {
            inner.station = station;
            return;
        }
        // What was heard under another name is not reported under this one.
        inner.spots.clear();
        inner.beacons.clear();
        inner.known.clear();
        inner.links.forget();
        (inner.psk.failed, inner.wspr.failed) = (None, None);
        inner.station = station;
    }

    pub fn secrets(&self) -> Secrets {
        lock(&self.inner).links.secrets.clone()
    }

    pub fn change_secrets(&self, secrets: Secrets) {
        lock(&self.inner).links.secrets = secrets;
    }

    pub fn describe(&self) -> Described {
        let inner = lock(&self.inner);
        let links = &inner.links;
        Described {
            region_guess: inner.station.guess(),
            station: inner.station.clone(),
            on_air: self.on_air,
            pskreporter: inner.psk.clone(),
            wsprnet: inner.wspr.clone(),
            aprs: links.aprs.clone(),
            sondehub: links.sondehub.clone(),
            hamdv: links.hamdv.clone(),
            mqtt: links.mqtt.clone(),
            secrets: links.secrets.known(),
        }
    }

    /// Those that are switched on, unless this is a recording.
    pub fn sites(&self) -> Vec<Site> {
        let inner = lock(&self.inner);
        let (s, links) = (&inner.station, &inner.links);
        let all = [
            ("pskreporter", s.pskreporter, &inner.psk),
            ("wsprnet", s.wsprnet, &inner.wspr),
            ("aprs", s.aprs, &links.aprs),
            ("sondehub", s.sondehub, &links.sondehub),
            ("hamdv", s.hamdv, &links.hamdv),
            ("mqtt", s.mqtt, &links.mqtt),
        ];
        let on = all.into_iter().filter(|(_, on, _)| *on && self.on_air);
        on.map(|(id, _, p)| Site { id, sent: p.sent, last_ms: p.last_ms, is_refused: p.is_refused() }).collect()
    }

    /// Something an always-running decoder found, tuned to `dial_hz`.
    pub fn heard(&self, item: &Decoded, dial_hz: f64, epoch: &Epoch) {
        if !self.on_air {
            return;
        }
        self.tell_broker(item, epoch);
        let Some(spot) = spot(item, epoch) else { return };
        let mut inner = lock(&self.inner);
        if spot.call == inner.station.call {
            return;
        }
        if spot.mode == "WSPR" {
            if inner.station.wsprnet {
                inner.beacon(Beacon { spot, dial_hz, drift: item.drift.unwrap_or(0.0) });
            }
        } else if inner.station.pskreporter {
            inner.spot(spot, Instant::now());
        }
    }

    /// The owner's receiver is on this mode, told several times a second.
    pub fn listens(&self, mode: Mode, freq_hz: f64) {
        self.map_of(mode, |place, known| place.listens(known, freq_hz, Instant::now()));
    }

    /// And follows a signal there, told about once a second.
    pub fn catches(&self, mode: Mode, freq_hz: f64, caught: Caught) {
        self.map_of(mode, |place, known| place.catches(known, freq_hz, caught, Instant::now()));
    }

    fn map_of(&self, mode: Mode, tell: impl FnOnce(&mut hamdv::Place, &'static str)) {
        let Some(known) = hamdv::name(mode).filter(|_| self.on_air) else { return };
        let mut inner = lock(&self.inner);
        if inner.station.hamdv {
            tell(&mut inner.links.place, known);
        }
    }

    /// What wants a program's own lines, if any of it is ever passed on.
    pub fn raw_lines(self: &Arc<Self>, decoder: &str, freq_hz: f64) -> Option<RawLines> {
        let wanted = self.on_air && (links::is_packet(decoder) || sondehub::is_balloon(decoder));
        let (reports, decoder) = (self.clone(), decoder.to_owned());
        wanted.then(|| Arc::new(move |line: &[u8]| reports.printed(&decoder, line, freq_hz)) as RawLines)
    }

    /// Called now and then: nothing waits for a site that is away for longer than a day.
    pub fn tidy(&self, now: Instant) {
        let mut inner = lock(&self.inner);
        inner.known.retain(|_, told| now.saturating_duration_since(*told) < NEWS_AGAIN);
        let oldest_ms = now_ms().saturating_sub(DAY_MS);
        inner.spots.retain(|s| s.at_ms >= oldest_ms);
        inner.links.tidy(now);
    }

    /// Send what gathers, for as long as the server runs.
    pub fn start(self: &Arc<Self>) -> std::io::Result<()> {
        if !self.on_air {
            return Ok(());
        }
        let (one, two) = (self.clone(), self.clone());
        thread::Builder::new().name("report-psk".into()).spawn(move || one.send_spots())?;
        thread::Builder::new().name("report-wspr".into()).spawn(move || two.send_beacons())?;
        self.start_links()?;
        Ok(())
    }

    fn send_spots(&self) {
        let sender: u32 = random();
        let (mut socket, mut sequence, mut packets) = (None, 0_u32, 0_u32);
        let mut described = Instant::now();
        loop {
            thread::sleep(PSK_EVERY + Duration::from_secs(u64::from(random()) % PSK_SPREAD_S));
            self.send_waiting(|station, spots| {
                let describe = packets < DESCRIBED || described.elapsed() > DESCRIBE_EVERY;
                let now = (now_ms() / 1000) as u32;
                let packet = pskreporter::packet(station, spots, now, sequence, sender, describe);
                let sent = send_packet(&mut socket, &packet);
                if sent.is_ok() {
                    sequence = sequence.wrapping_add(spots.len() as u32);
                    packets += 1;
                    if describe {
                        described = Instant::now();
                    }
                }
                sent
            });
        }
    }

    /// All spots that wait, a packet at a time. After a failure they wait for the next round.
    fn send_waiting(&self, mut send: impl FnMut(&Station, &[Spot]) -> std::io::Result<()>) {
        loop {
            let (station, spots) = {
                let mut inner = lock(&self.inner);
                let n = inner.spots.len().min(pskreporter::MOST);
                (inner.station.clone(), inner.spots.drain(..n).collect::<Vec<_>>())
            };
            if spots.is_empty() {
                return;
            }
            let sent = send(&station, &spots);
            let failed = sent.is_err();
            let mut inner = lock(&self.inner);
            inner.psk.note(sent.map(|()| spots.len() as u64), "pskreporter.info");
            if failed {
                return inner.put_back(&station, spots);
            }
            drop(inner);
            thread::sleep(Duration::from_secs(1));
        }
    }

    fn send_beacons(&self) {
        loop {
            thread::sleep(Duration::from_secs(1));
            let (station, beacons) = {
                let mut inner = lock(&self.inner);
                if inner.beacons_due.is_none_or(|due| Instant::now() < due) {
                    continue;
                }
                inner.beacons_due = None;
                (inner.station.clone(), std::mem::take(&mut inner.beacons))
            };
            for b in beacons {
                let Some(form) = wsprnet::form(&station, &b.spot, b.dial_hz, b.drift) else { continue };
                // Not tried again: one that timed out may have arrived, and twice is worse than never.
                let sent = wsprnet::post(wsprnet::HOST, 80, &form);
                let failed = sent.is_err();
                lock(&self.inner).wspr.note(sent.map(u64::from), "wsprnet.org");
                if failed {
                    break;
                }
                thread::sleep(BETWEEN_FORMS);
            }
        }
    }
}

impl Inner {
    fn spot(&mut self, spot: Spot, now: Instant) {
        let key = (spot.call.clone(), (spot.freq_hz / 1e6) as u32, spot.mode);
        self.known.retain(|_, told| now.duration_since(*told) < NEWS_AGAIN);
        if self.spots.len() < MOST_WAITING && !self.known.contains_key(&key) {
            self.known.insert(key, now);
            self.spots.push(spot);
        }
    }

    fn put_back(&mut self, station: &Station, mut spots: Vec<Spot>) {
        // Heard under other settings than those of now.
        if !self.station.reports_like(station) {
            return;
        }
        spots.append(&mut self.spots);
        spots.truncate(MOST_WAITING);
        self.spots = spots;
    }

    fn beacon(&mut self, beacon: Beacon) {
        // They arrive together at the end of a slot; wait for the rest, and not as long as everyone else.
        self.beacons_due.get_or_insert_with(|| Instant::now() + Duration::from_secs(5 + u64::from(random()) % 20));
        // Two radios may hear it on two bands at once, and both are news.
        let near = |b: &Beacon| {
            b.spot.call == beacon.spot.call
                && b.spot.at_ms.abs_diff(beacon.spot.at_ms) < 60_000
                && (b.spot.freq_hz - beacon.spot.freq_hz).abs() < 100_000.0
        };
        if let Some(same) = self.beacons.iter_mut().find(|b| near(b)) {
            if beacon.spot.snr_db > same.spot.snr_db {
                *same = beacon;
            }
        } else if self.beacons.len() < MOST_BEACONS {
            self.beacons.push(beacon);
        }
    }
}

impl Progress {
    fn note(&mut self, sent: std::io::Result<u64>, site: &str) {
        self.note_at(sent, site, now_ms());
    }

    fn note_at(&mut self, sent: std::io::Result<u64>, site: &str, at_ms: u64) {
        if matches!(sent, Ok(count) if count > 0) {
            self.failed = None;
        } else {
            self.failed = Some((self.failed.map_or(at_ms, |(first, _)| first), at_ms));
        }
        match sent {
            Ok(count) => {
                self.sent += count;
                self.last_ms = Some(at_ms);
                self.trouble = (count == 0).then(|| REFUSED.into());
            }
            Err(e) => {
                tracing::warn!("cannot report to {site}: {e}");
                self.trouble = Some(e.to_string());
            }
        }
    }

    /// It works, or starts anew.
    fn is_fine(&mut self) {
        (self.trouble, self.failed) = (None, None);
    }

    /// Having nothing to tell for a day is no failure, so only tries count.
    fn is_refused(&self) -> bool {
        self.failed.is_some_and(|(first, last)| last.saturating_sub(first) >= DAY_MS)
    }
}

fn send_packet(socket: &mut Option<UdpSocket>, packet: &[u8]) -> std::io::Result<()> {
    let to = (pskreporter::HOST, pskreporter::PORT).to_socket_addrs()?.find(|a| a.is_ipv4());
    let to = to.ok_or_else(|| std::io::Error::other("its address is unknown"))?;
    if socket.is_none() {
        // Kept, because they want all packets from one port.
        *socket = Some(UdpSocket::bind("0.0.0.0:0")?);
    }
    socket.as_ref().map_or(Ok(0), |s| s.send_to(packet, to)).map(|_| ())
}

/// Anything will do; it only keeps stations apart.
fn random() -> u32 {
    getrandom::u32().unwrap_or(0)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Who was heard, if the message says so beyond doubt.
fn spot(item: &Decoded, epoch: &Epoch) -> Option<Spot> {
    let mode = match item.decoder.as_str() {
        "ft8" => "FT8",
        "ft4" => "FT4",
        "wspr" => "WSPR",
        "jt65" => "JT65",
        "jt9" => "JT9",
        "fst4" => "FST4",
        "q65" => "Q65",
        "msk144" => "MSK144",
        _ => return None,
    };
    let Payload::Message { text, from: Some(call), .. } = &item.payload else { return None };
    let words: Vec<&str> = text.split_whitespace().collect();
    // A call sign in brackets was looked up from a few bits and may be another's.
    if words.iter().any(|w| w.trim_matches(['<', '>']) == call && w.starts_with('<')) && mode != "WSPR" {
        return None;
    }
    let beacon = mode == "WSPR";
    let grid = if beacon { words.get(1).filter(|_| words.len() == 3) } else { words.last() };
    let grid = grid.filter(|g| station::is_grid(g) && **g != "RR73").map(|g| (*g).to_owned());
    let power_dbm = if beacon { Some(words.last()?.parse().ok()?) } else { None };
    Some(Spot {
        call: call.clone(),
        grid,
        freq_hz: item.freq_hz,
        snr_db: item.snr_db?.clamp(-128.0, 127.0) as i8,
        mode,
        at_ms: epoch.time_ms(item.at.sample),
        power_dbm,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::{At, privacy::Topic};

    const EPOCH: Epoch = Epoch { id: 1, center_hz: 7e6, rate: 1000, started_ms: 1_000_000 };

    // Example call signs, which belong to nobody.
    fn item(decoder: &str, text: &str, from: &str) -> Decoded {
        let payload = Payload::Message { text: text.into(), from: Some(from.into()), to: None, position: None };
        let at = At { epoch: 1, sample: 5000 };
        let topic = Topic::HamContact;
        Decoded { decoder: decoder.into(), at, freq_hz: 7_075_000.0, snr_db: Some(-9.6), drift: None, topic, payload }
    }

    fn reports(on_air: bool) -> Arc<Reports> {
        let station = Station {
            call: "K1ABC".into(),
            grid: "FN42".into(),
            pskreporter: true,
            wsprnet: true,
            ..Station::default()
        };
        Reports::new(station, Secrets::default(), on_air)
    }

    #[test]
    fn reads_who_was_heard() {
        let s = spot(&item("ft8", "CQ W9XYZ EN37", "W9XYZ"), &EPOCH).expect("a spot");
        assert_eq!((s.grid.as_deref(), s.snr_db, s.at_ms, s.mode), (Some("EN37"), -9, 1_005_000, "FT8"));
        assert_eq!(spot(&item("ft8", "K2ABC W9XYZ RR73", "W9XYZ"), &EPOCH).and_then(|s| s.grid), None);
        let s = spot(&item("wspr", "W9XYZ EN37 30", "W9XYZ"), &EPOCH).expect("a spot");
        assert_eq!((s.grid.as_deref(), s.power_dbm), (Some("EN37"), Some(30)));
        assert!(spot(&item("ft8", "K2ABC <W9XYZ> -05", "W9XYZ"), &EPOCH).is_none(), "looked up");
        assert!(spot(&item("aprs", "W9XYZ: hi", "W9XYZ"), &EPOCH).is_none());
    }

    #[test]
    fn a_new_name_for_visitors_keeps_what_waits() {
        let r = reports(true);
        r.heard(&item("ft8", "CQ W9XYZ EN37", "W9XYZ"), 7_074_000.0, &EPOCH);
        let waiting = || lock(&r.inner).spots.len();
        r.change(Station { name: "Hill top".into(), about: "Mostly at night.".into(), ..r.station() });
        assert_eq!((waiting(), r.station().name.as_str()), (1, "Hill top"));
        r.heard(&item("ft8", "CQ W9XYZ EN37", "W9XYZ"), 7_074_000.0, &EPOCH);
        assert_eq!(waiting(), 1, "it is not news again");
        r.change(Station { call: "K2ABC".into(), ..r.station() });
        assert_eq!(waiting(), 0);
    }

    #[test]
    fn each_station_once_and_never_from_a_recording() {
        let r = reports(true);
        for decoder in ["ft8", "ft8", "ft4", "wspr", "wspr"] {
            r.heard(&item(decoder, "W9XYZ EN37 30", "W9XYZ"), 7_074_000.0, &EPOCH);
        }
        r.heard(&item("ft8", "CQ K1ABC FN42", "K1ABC"), 7_074_000.0, &EPOCH);
        let elsewhere = Decoded { freq_hz: 14_097_100.0, ..item("wspr", "W9XYZ EN37 30", "W9XYZ") };
        r.heard(&elsewhere, 14_095_600.0, &EPOCH);
        let count = |r: &Reports| {
            let inner = lock(&r.inner);
            (inner.spots.len(), inner.beacons.len())
        };
        assert_eq!(count(&r), (2, 2), "twice the same, and our own");
        r.change(Station { pskreporter: false, wsprnet: false, ..r.station() });
        r.heard(&item("ft8", "CQ W9XYZ EN37", "W9XYZ"), 7_074_000.0, &EPOCH);
        assert_eq!(count(&r), (0, 0), "switched off");

        let recording = reports(false);
        recording.heard(&item("ft8", "CQ W9XYZ EN37", "W9XYZ"), 7_074_000.0, &EPOCH);
        assert_eq!(count(&recording), (0, 0));
    }

    #[test]
    fn spots_wait_while_the_site_can_not_be_reached() {
        let r = reports(true);
        let hear = |n: u32| {
            let call = format!("W{}X{}", n % 10, ["AA", "BB", "CC", "DD", "EE"][n as usize / 10]);
            r.heard(&item("ft8", &format!("CQ {call} EN37"), &call), 7_074_000.0, &EPOCH);
        };
        let waiting = || lock(&r.inner).spots.iter().map(|s| s.call.clone()).collect::<Vec<_>>();
        (0..50).for_each(hear);
        let (all, mut tries) = (waiting(), 0);
        r.send_waiting(|_, _| {
            tries += 1;
            Err(std::io::Error::other("no way there"))
        });
        assert_eq!((tries, all.len(), waiting()), (1, 50, all.clone()), "all of them, in their order");
        let mut told = Vec::new();
        r.send_waiting(|_, spots| {
            told.extend(spots.iter().map(|s| s.call.clone()));
            Ok(())
        });
        assert!(told == all && waiting().is_empty());

        // Never under another name, nor for longer than a day.
        r.change(Station { call: "K2ABC".into(), ..r.station() });
        hear(1);
        r.send_waiting(|_, _| {
            r.change(Station { call: "K3ABC".into(), ..r.station() });
            Err(std::io::Error::other("no way there"))
        });
        assert_eq!(waiting().len(), 0);
        hear(1);
        r.tidy(Instant::now());
        assert_eq!(waiting().len(), 0, "the epoch of this test is long ago");
    }

    #[test]
    fn a_site_that_takes_nothing_for_a_day_is_refusing() {
        let mut progress = Progress::default();
        let failed = || Err(std::io::Error::other("no way there"));
        progress.note_at(failed(), "x", 1000);
        assert!(!progress.is_refused(), "a day without news is not a day of trying");
        progress.note_at(Ok(0), "x", 1000 + DAY_MS - 1);
        assert!(!progress.is_refused());
        progress.note_at(failed(), "x", 1000 + DAY_MS);
        assert!(progress.is_refused());
        progress.note_at(Ok(3), "x", 2000 + DAY_MS);
        assert!(!progress.is_refused() && progress.sent == 3);
    }

    #[test]
    fn only_sites_that_are_switched_on_are_told_of() {
        let r = reports(true);
        lock(&r.inner).psk.failed = Some((0, DAY_MS));
        let told = |r: &Reports| r.sites().iter().map(|s| (s.id, s.is_refused)).collect::<Vec<_>>();
        assert_eq!(told(&r), [("pskreporter", true), ("wsprnet", false)]);
        r.change(Station { pskreporter: false, ..r.station() });
        r.change(Station { pskreporter: true, ..r.station() });
        assert_eq!(told(&r), [("pskreporter", false), ("wsprnet", false)], "it starts anew");
        assert_eq!(reports(false).sites(), [], "never from a recording");
    }

    #[test]
    fn a_station_is_news_again_after_an_hour() {
        let mut inner = Inner::default();
        let spot = spot(&item("ft8", "CQ W9XYZ EN37", "W9XYZ"), &EPOCH).expect("a spot");
        let now = Instant::now();
        for minutes in [0, 30, 61] {
            inner.spot(spot.clone(), now + Duration::from_secs(minutes * 60));
        }
        assert_eq!(inner.spots.len(), 2);
    }
}
