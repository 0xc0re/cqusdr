//! Finds radios that are plugged in, with the listing programs that come with
//! their drivers. Looking opens a radio for a moment, which would interrupt it,
//! so a driver whose radio is on is left out unless the owner agrees.

use crate::{
    hub::{Hub, now_ms},
    lock,
    plan::{self, Region},
    programs::{self, Program, Runs, is_serial},
    radios::{Device, Kind, Profile, Radios},
    settings,
};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use cq_decoders::host::find_program;
use cq_proto::Mode;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// For each kind of radio.
const TIME_LIMIT: Duration = Duration::from_secs(12);
const FAREWELL: Duration = Duration::from_secs(1);
/// More than any list of radios.
const MOST_OUTPUT: u64 = 64 << 10;
const MOST_FOUND: usize = 16;
const LONGEST_NAME: usize = 40;
/// Asking for a stick with this number makes `rtl_test` show its list and end.
/// Without it, it would go on and use the first one.
const NO_SUCH_STICK: &str = "cqusdr-only-looks";

const KINDS: [Kind; 7] =
    [Kind::RtlSdr, Kind::Sdrplay, Kind::Airspy, Kind::AirspyHf, Kind::HackRf, Kind::LimeSdr, Kind::PlutoSdr];

/// The search that runs, or what the last one gave.
#[derive(Default)]
pub struct Finder {
    now: Arc<Mutex<Search>>,
}

#[derive(Debug, Clone, Default)]
struct Search {
    running: bool,
    /// When it ended.
    at_ms: Option<u64>,
    found: Vec<Found>,
    notes: Vec<String>,
}

/// A radio that is plugged in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Found {
    kind: Kind,
    name: String,
    serial: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadioInUse"))]
struct InUse {
    id: String,
    name: String,
}

/// The programs to look with, as far as they are installed.
#[derive(Debug, Clone, Default)]
struct Tools {
    /// Ours, or the one that comes with SoapySDR. Both list in the same way.
    soapy: Option<PathBuf>,
    rtl: Option<PathBuf>,
}

impl Tools {
    fn here() -> Self {
        let find = |name: &str| find_program(Path::new(name)).ok();
        Self { soapy: find("cqusdr-soapy").or_else(|| find("SoapySDRUtil")), rtl: find("rtl_test") }
    }

    fn can_look_for(&self, kind: Kind) -> bool {
        self.soapy.is_some() || kind == Kind::RtlSdr && self.rtl.is_some()
    }

    /// Only ever asks for one driver, so that no other radio is touched.
    fn look_for(&self, kind: Kind) -> Result<Vec<Found>, String> {
        let Some(driver) = kind.driver() else { return Ok(Vec::new()) };
        if let Some(rtl) = self.rtl.as_ref().filter(|_| kind == Kind::RtlSdr) {
            return Ok(sticks(&listing(rtl, &["-d", NO_SUCH_STICK], TIME_LIMIT)?));
        }
        let Some(soapy) = &self.soapy else { return Ok(Vec::new()) };
        Ok(devices(&listing(soapy, &[&format!("--find=driver={driver}")], TIME_LIMIT)?, kind))
    }
}

/// Run a program that only says something and ends.
pub(crate) fn listing(path: &Path, args: &[&str], limit: Duration) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut running = programs::start(path, args).map_err(|e| format!("{name} can't be run: {e}"))?;
    let read = |from: Option<Box<dyn Read + Send>>| {
        let (tell, told) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(from) = from {
                let _ = from.take(MOST_OUTPUT).read_to_end(&mut bytes);
            }
            // Nobody waits any more after the time limit.
            let _ = tell.send(bytes);
        });
        told
    };
    let out = read(running.child.stdout.take().map(|o| Box::new(o) as _));
    let err = read(running.child.stderr.take().map(|o| Box::new(o) as _));
    let until = Instant::now() + limit;
    while !running.has_ended() && Instant::now() < until {
        thread::sleep(Duration::from_millis(20));
    }
    let in_time = running.has_ended();
    running.end(FAREWELL).map_err(|e| format!("{name} failed: {e}"))?;
    if !in_time {
        return Err(format!("{name} did not answer within {} seconds", limit.as_secs()));
    }
    let text = |told: std::sync::mpsc::Receiver<Vec<u8>>| told.recv_timeout(FAREWELL).unwrap_or_default();
    let mut all = text(out);
    all.push(b'\n');
    all.extend(text(err));
    Ok(String::from_utf8_lossy(&all).into_owned())
}

/// What `cqusdr-soapy --find` and `SoapySDRUtil --find` list: "Found device 0", then lines like "  serial = 123".
fn devices(text: &str, kind: Kind) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for block in text.split("Found device ").skip(1) {
        let of = |key: &str| {
            let mut pairs = block.lines().filter_map(|l| l.split_once('='));
            pairs.find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim()).filter(|v| !v.is_empty())
        };
        if of("driver").is_none_or(|driver| Some(driver) != kind.driver()) {
            continue;
        }
        let serial = of("serial").filter(|s| is_serial(s)).map(String::from);
        // The label is made for people but ends with details, as in "HackRF One #0 1234".
        let label = of("device").or(of("label")).unwrap_or_default();
        let label = label.split(" [").next().and_then(|l| l.split(" #").next()).unwrap_or_default();
        let words = label.split_whitespace().filter(|w| Some(*w) != serial.as_deref() && !is_count(w));
        push(&mut found, Found { kind, name: words.collect::<Vec<_>>().join(" "), serial });
    }
    found
}

/// "Dev0", as the SDRplay's driver counts them.
fn is_count(word: &str) -> bool {
    word.strip_prefix("Dev").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// What `rtl_test` lists: "  0:  Realtek, RTL2838UHIDIR, SN: 00000001".
fn sticks(text: &str) -> Vec<Found> {
    let mut found = Vec::new();
    for line in text.lines() {
        let Some((number, rest)) = line.trim_start().split_once(':') else { continue };
        let Some((what, serial)) = rest.rsplit_once(", SN:") else { continue };
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let serial = Some(serial.trim()).filter(|s| is_serial(s)).map(String::from);
        push(&mut found, Found { kind: Kind::RtlSdr, name: what.replace(',', " "), serial });
    }
    found
}

/// Tidy its name, and leave out one that is listed twice: an RSPduo is there once for each way to use it.
fn push(found: &mut Vec<Found>, mut one: Found) {
    let words: String = one.name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    one.name = words.chars().take(LONGEST_NAME).collect::<String>().trim_end().into();
    if one.name.is_empty() {
        one.name = maker(one.kind).into();
    }
    let twice = found.iter().any(|f| f.serial.is_some() && f.serial == one.serial);
    if !twice && found.len() < MOST_FOUND {
        found.push(one);
    }
}

fn maker(kind: Kind) -> &'static str {
    match kind {
        Kind::Sdrplay => "SDRplay",
        Kind::RtlSdr => "RTL-SDR",
        Kind::Airspy => "Airspy",
        Kind::AirspyHf => "Airspy HF+",
        Kind::HackRf => "HackRF",
        Kind::LimeSdr => "LimeSDR",
        Kind::PlutoSdr => "PlutoSDR",
        Kind::Other => "Radio",
    }
}

/// Radios that are on and that looking for this kind might interrupt.
fn interrupted(radios: &Radios, kind: Kind) -> impl Iterator<Item = &Device> {
    radios.radios.iter().filter(move |r| {
        let driver = match &r.runs {
            Some(Runs::Here { driver: Some(driver), .. }) => Some(driver.as_str()),
            _ => r.kind.driver(),
        };
        // One whose driver nobody named could be any of them.
        r.on && driver.is_none_or(|d| Some(d) == kind.driver())
    })
}

/// What may be looked for, and which radios that are on keep us from the rest.
/// `agreed` are the radios the owner lets us interrupt. While this server plays
/// a recording, another one may use the radio that is on in the settings.
fn allowed(radios: &Radios, agreed: &[String]) -> (Vec<Kind>, Vec<InUse>) {
    let (mut kinds, mut in_use) = (Vec::new(), Vec::new());
    for kind in KINDS {
        let mut free = true;
        for r in interrupted(radios, kind).filter(|r| !agreed.contains(&r.id)) {
            free = false;
            let one = InUse { id: r.id.clone(), name: r.name.clone() };
            if !in_use.contains(&one) {
                in_use.push(one);
            }
        }
        if free {
            kinds.push(kind);
        }
    }
    (kinds, in_use)
}

impl Finder {
    /// Look in the background. False if a search runs already.
    fn look(&self, tools: Tools, kinds: Vec<Kind>) -> std::io::Result<bool> {
        {
            let mut now = lock(&self.now);
            if now.running {
                return Ok(false);
            }
            now.running = true;
            now.notes.clear();
        }
        let ours = self.now.clone();
        let started = thread::Builder::new().name("find-radios".into()).spawn(move || {
            let mut notes = Vec::new();
            for kind in kinds {
                let result = tools.look_for(kind);
                let mut now = lock(&ours);
                now.found.retain(|f| f.kind != kind);
                match result {
                    Ok(found) => now.found.extend(found),
                    Err(why) => notes.push(format!("Looking for {}: {why}.", maker(kind))),
                }
            }
            let mut now = lock(&ours);
            let mistaken = mistaken_numbers(&now.found);
            notes.extend(mistaken);
            now.running = false;
            now.at_ms = Some(now_ms());
            now.notes = notes;
        });
        if started.is_err() {
            lock(&self.now).running = false;
        }
        started.map(|_| true)
    }
}

/// The programs for sticks take "00000001" for the second stick, not for the
/// one with that number, once there are two.
fn mistaken_numbers(found: &[Found]) -> Option<String> {
    let sticks: Vec<_> = found.iter().filter(|f| f.kind == Kind::RtlSdr).collect();
    let as_count = |s: &str| u64::from_str_radix(s, 8).or(s.parse()).is_ok_and(|n| n < sticks.len() as u64);
    let mut serials = HashSet::new();
    let same = sticks.iter().filter_map(|f| f.serial.as_deref()).any(|s| !serials.insert(s) || as_count(s));
    (sticks.len() > 1 && (same || serials.len() < sticks.len())).then(|| {
        "These sticks can't be told apart by their serial numbers. Give each a number of its own first, with rtl_eeprom -s."
            .into()
    })
}

/// How it would be started here, with what is installed.
fn usual_program(kind: Kind) -> Program {
    let known = [Program::RtlConnector, Program::RtlTcp, Program::SoapyConnector];
    let otherwise = if kind == Kind::RtlSdr { Program::RtlTcp } else { Program::SoapyConnector };
    known.into_iter().find(|p| p.drives(kind) && p.is_installed()).unwrap_or(otherwise)
}

/// The radio as it would be added: switched off, with a few bands.
fn device(found: &Found, radios: &Radios, region: Region) -> Device {
    let name = if found.kind == Kind::RtlSdr { "RTL-SDR" } else { &found.name };
    let has = |name: &str| radios.radios.iter().any(|r| r.name == name);
    let numbered = (2..).map(|n| format!("{} {n}", name.chars().take(LONGEST_NAME - 4).collect::<String>()));
    let name = [name.to_owned()].into_iter().chain(numbered).find(|n| !has(n)).unwrap_or_default();
    let mut device = Device {
        id: radios.new_id(&name),
        name,
        kind: found.kind,
        on: false,
        antenna: None,
        gain: None,
        ppm: 0.0,
        block_fm: found.kind == Kind::Sdrplay,
        block_dab: found.kind == Kind::Sdrplay,
        bias_tee: false,
        stick: None,
        runs: Some(Runs::Here { program: usual_program(found.kind), driver: None, serial: found.serial.clone() }),
        rest: Vec::new(),
        bands: Vec::new(),
    };
    let mut all = radios.clone();
    for mut band in first_bands(found.kind, region) {
        band.id = all.new_id(&band.name);
        device.bands.push(band.clone());
        // So that the next one gets another id.
        if let Some(r) = all.radios.first_mut() {
            r.bands.push(band);
        }
    }
    device
}

/// A radio of this kind with a few bands, for a station that begins with one. How to get at it is
/// said on the command line.
pub fn first_radio(kind: Kind, region: Region) -> Radios {
    let found = Found { kind, name: maker(kind).into(), serial: None };
    let none = Radios { radios: Vec::new() };
    Radios { radios: vec![Device { on: true, runs: None, ..device(&found, &none, region) }] }
}

/// Heard nearly everywhere, and with any antenna.
const FM: &str = "FM radio";

/// A few bands most people would want, as far as this kind of radio can hear
/// them. The same ones as on a first start where they are the same, since one
/// band on two radios is one button only with the same name and edges.
pub fn first_bands(kind: Kind, region: Region) -> Vec<Profile> {
    let mut bands = Vec::new();
    let mut add =
        |name: &str, low_hz: f64, high_hz: f64, opens_with: Option<(f64, Mode)>, always: Vec<(String, f64)>| {
            let center_hz = ((low_hz + high_hz) / 2000.0).round() * 1000.0;
            let wide = high_hz - low_hz;
            // The very edges may be missing: nothing much is sent there.
            let enough = |rate: &&u32| 2.0 * f64::from(**rate) * cq_proto::usable_part(**rate) >= wide * 0.97;
            let Some(rate) = kind.usual_rates().iter().find(enough) else { return };
            if !(kind.covers(low_hz) && kind.covers(high_hz) && kind.covers(center_hz)) {
                return;
            }
            bands.push(Profile {
                id: String::new(),
                name: name.into(),
                low_hz,
                high_hz,
                center_hz,
                rate: *rate,
                owner_only: false,
                opens_with,
                gain: None,
                segments: Some(region.parts(low_hz, high_hz)),
                background: always,
                recorders: Vec::new(),
            });
        };
    for (name, inside_hz) in
        [("80 m", 3.6e6), ("40 m", 7.1e6), ("30 m", 10.12e6), ("20 m", 14.2e6), ("15 m", 21.2e6), ("10 m", 28.5e6)]
    {
        let Some((low, high)) = region.band_around(inside_hz) else { continue };
        let common = |(id, hz): &(String, f64)| {
            ["ft8", "ft4", "wspr"].contains(&id.as_str()) && *hz >= low && hz + 3000.0 <= high
        };
        add(name, low, high, None, region.dials().filter(common).collect());
    }
    add("49 m broadcast", 5.9e6, 6.2e6, None, vec![]);
    add("31 m broadcast", 9.4e6, 9.9e6, None, vec![]);
    add("CB", 26.96e6, 27.41e6, None, vec![]);
    add(FM, 97.1e6, 98.9e6, None, vec![]);
    add("Airport and planes", 118.2e6, 119.8e6, None, vec![]);
    let aprs = |hz: f64| vec![("aprs".to_owned(), hz)];
    match region {
        Region::Americas => {
            add("2 m", 145.1e6, 146.9e6, None, vec![]);
            add("APRS", 144.1e6, 144.7e6, None, aprs(144.39e6));
            let alerts = [162.4e6, 162.475e6, 162.55e6].map(|hz| ("alerts".to_owned(), hz));
            add("Weather radio", 162.3e6, 162.6e6, None, alerts.into());
            add("70 cm", 442.1e6, 443.9e6, None, vec![]);
        }
        Region::EuropeAfrica => {
            add("2 m", 144.1e6, 145.9e6, None, vec![]);
            add("APRS", 144.5e6, 145.1e6, None, aprs(144.8e6));
            add("70 cm", 438.1e6, 439.9e6, None, vec![]);
        }
        Region::AsiaOceania => {
            add("2 m", 144.1e6, 145.9e6, None, vec![]);
            add("70 cm", 438.1e6, 439.9e6, None, vec![]);
        }
    }
    // A radio begins on the first. One that can't hear shortwave would begin on 10 m, where there is often nothing.
    if !kind.covers(7.1e6)
        && let Some(fm) = bands.iter().position(|b| b.name == FM)
    {
        bands[..=fm].rotate_right(1);
    }
    bands
}

// What the settings page asks for

/// The search for radios that are plugged in, as the page shows it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadioSearch"))]
pub struct Answer {
    running: bool,
    /// When it ended.
    at_ms: Option<u64>,
    found: Vec<Offered>,
    notes: Vec<String>,
    in_use: Vec<InUse>,
    can_look: CanLook,
}

/// A radio that was found.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadioFound"))]
struct Offered {
    kind: Kind,
    name: String,
    serial: Option<String>,
    /// The name of a radio in the settings that is this one.
    there: Option<String>,
    /// The name of one that could be.
    perhaps: Option<String>,
    /// How it would be added.
    device: Device,
}

/// What the programs here can look for.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct CanLook {
    /// RTL-SDR.
    sticks: bool,
    others: bool,
}

fn describe(hub: &Hub) -> Answer {
    let search = lock(&hub.finder.now).clone();
    let (radios, tools) = (hub.radios().radios, Tools::here());
    let found = search
        .found
        .iter()
        .map(|f| {
            let of_kind = || radios.radios.iter().filter(|r| r.kind == f.kind);
            let serial = |r: &Device| match &r.runs {
                Some(Runs::Here { serial, .. }) => serial.clone(),
                _ => None,
            };
            let there = of_kind().find(|r| f.serial.is_some() && serial(r) == f.serial);
            let perhaps = of_kind().find(|r| serial(r).is_none());
            Offered {
                kind: f.kind,
                name: f.name.clone(),
                serial: f.serial.clone(),
                there: there.map(|r| r.name.clone()),
                perhaps: perhaps.map(|r| r.name.clone()),
                device: device(f, &radios, plan::here()),
            }
        })
        .collect();
    let (_, in_use) = allowed(&radios, &[]);
    let can_look = CanLook { sticks: tools.can_look_for(Kind::RtlSdr), others: tools.soapy.is_some() };
    Answer { running: search.running, at_ms: search.at_ms, found, notes: search.notes, in_use, can_look }
}

pub async fn state(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match settings::owner(&hub, &headers) {
        Ok(()) => Json(describe(&hub)).into_response(),
        Err(no) => no.into_response(),
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadioLook"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Look {
    /// The ids of the radios the owner agreed to interrupt.
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    interrupt: Vec<String>,
}

pub async fn look(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body(&hub, request, 4096).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(Look { interrupt }) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "That makes no sense.").into_response();
    };
    let tools = Tools::here();
    let (mut kinds, in_use) = allowed(&hub.radios().radios, &interrupt);
    kinds.retain(|k| tools.can_look_for(*k));
    if kinds.is_empty() {
        let why = if in_use.is_empty() {
            "There is no program here to look with. Install rtl-sdr for RTL-SDR sticks, or cqusdr-soapy for others."
        } else {
            "Every radio that could be looked for is in use."
        };
        return (StatusCode::UNPROCESSABLE_ENTITY, why).into_response();
    }
    match hub.finder.look(tools, kinds) {
        Ok(_) => Json(describe(&hub)).into_response(),
        Err(e) => {
            tracing::error!("cannot look for radios: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "The server could not start looking.").into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    const SOAPY: &str = "######################################################
##     Soapy SDR -- the SDR abstraction library     ##
######################################################

Found device 0
  driver = sdrplay
  label = SDRplay Dev0 RSP1A 0001112223
  serial = 0001112223

Found device 1
  driver = sdrplay
  label = SDRplay Dev1 RSPduo 0004445556 - Dual Tuner
  mode = DT
  serial = 0004445556

Found device 2
  driver = sdrplay
  label = SDRplay Dev1 RSPduo 0004445556 - Single Tuner
  mode = ST
  serial = 0004445556

";

    #[test]
    fn reads_what_soapy_lists() {
        let one =
            |name: &str, serial: &str| Found { kind: Kind::Sdrplay, name: name.into(), serial: Some(serial.into()) };
        assert_eq!(
            devices(SOAPY, Kind::Sdrplay),
            [one("SDRplay RSP1A", "0001112223"), one("SDRplay RSPduo - Dual Tuner", "0004445556")]
        );
        assert!(devices(SOAPY, Kind::Airspy).is_empty(), "another driver than asked for");
        let hack = "Found device 0\n  device = HackRF One\n  driver = hackrf\n  label = HackRF One #0 000000000000000088869dc3\n  serial = 000000000000000088869dc3\n";
        assert_eq!(devices(hack, Kind::HackRf)[0].name, "HackRF One");
        let lime = "Found device 0\n  driver = lime\n  label = LimeSDR-USB [USB 3.0] 9060B00462220\n  serial = 0009060B00462220\n";
        assert_eq!(devices(lime, Kind::LimeSdr)[0].name, "LimeSDR-USB");
        let pluto = "Found device 0\n  device = PlutoSDR\n  driver = plutosdr\n  uri = usb:3.5.5\n";
        assert_eq!(
            devices(pluto, Kind::PlutoSdr)[0],
            Found { kind: Kind::PlutoSdr, name: "PlutoSDR".into(), serial: None }
        );
    }

    #[test]
    fn reads_what_the_stick_program_lists() {
        let text = "Found 2 device(s):\n  0:  Realtek, RTL2838UHIDIR, SN: 00000001\n  1:  Nooelec, NESDR SMArt v5, SN: 5511\n\nNo matching devices found.\n";
        let found = sticks(text);
        assert_eq!(
            found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["Realtek RTL2838UHIDIR", "Nooelec NESDR SMArt v5"]
        );
        assert_eq!(found[1].serial.as_deref(), Some("5511"));
        assert!(mistaken_numbers(&found).is_some(), "1 is also the second stick");
        assert!(mistaken_numbers(&found[1..]).is_none());
        assert!(sticks("No supported devices found.\n").is_empty());
    }

    #[test]
    fn strange_lists_do_no_harm() {
        let odd =
            format!("Found device 0\n driver = airspy\n serial = a,b=c\n label = \x1b[1m{}\u{7}\n", "é".repeat(500));
        let found = devices(&odd, Kind::Airspy);
        assert_eq!((found[0].serial.as_ref(), found[0].name.chars().count()), (None, LONGEST_NAME));
        assert!(!found[0].name.contains(char::is_control));
        let many: String = (0..500).map(|n| format!("  {n}:  a, b, SN: {n}\n")).collect();
        assert_eq!(sticks(&many).len(), MOST_FOUND);
        assert!(devices("Found device Found device = = =\n=", Kind::Airspy).is_empty());
        assert_eq!(sticks("0:, SN:")[0].name, "RTL-SDR");
    }

    #[test]
    fn a_radio_that_is_on_is_left_alone_until_the_owner_agrees() {
        let mut radios = Radios::default();
        let (kinds, in_use) = allowed(&radios, &[]);
        assert!(!kinds.contains(&Kind::Sdrplay) && kinds.len() == KINDS.len() - 1);
        assert_eq!(in_use, [InUse { id: "radio".into(), name: "SDRplay RSP1a".into() }]);
        assert_eq!(allowed(&radios, &["other".into()]).1.len(), 1);
        assert_eq!(allowed(&radios, &["radio".into()]), (KINDS.to_vec(), vec![]));
        // One of an unknown kind may use any driver.
        radios.radios[0].kind = Kind::Other;
        assert!(allowed(&radios, &[]).0.is_empty());
        radios.radios[0].runs =
            Some(Runs::Here { program: Program::SoapyConnector, driver: Some("hackrf".into()), serial: None });
        assert_eq!(allowed(&radios, &[]).0.len(), KINDS.len() - 1);
    }

    #[test]
    fn found_radios_come_with_bands_they_can_hear() {
        for region in [Region::Americas, Region::EuropeAfrica, Region::AsiaOceania] {
            for kind in KINDS {
                let found = Found { kind, name: maker(kind).into(), serial: Some("1".into()) };
                let mut radios = Radios::default();
                for _ in 0..2 {
                    let new = device(&found, &radios, region);
                    assert!(!new.on && !new.bands.is_empty(), "{kind:?}");
                    radios.radios.push(new);
                    radios.check().unwrap_or_else(|e| panic!("{kind:?} {region:?}: {e:#}"));
                }
                // It must work as the only one too.
                let mut alone = Radios { radios: radios.radios.split_off(2) };
                alone.radios[0].on = true;
                alone.check().expect("valid");
            }
        }
        for kind in KINDS.into_iter().chain([Kind::Other]) {
            first_radio(kind, Region::Americas).check().unwrap_or_else(|e| panic!("{kind:?}: {e:#}"));
        }
        let names = |kind| first_bands(kind, Region::Americas).into_iter().map(|b| b.name).collect::<Vec<_>>();
        assert_eq!(names(Kind::PlutoSdr), ["70 cm"]);
        // A stick hears that with any antenna, and on 10 m there is often nothing.
        assert_eq!(names(Kind::RtlSdr)[..3], ["FM radio", "10 m", "CB"]);
        assert_eq!(names(Kind::Sdrplay)[0], "80 m");
        assert!(names(Kind::AirspyHf).contains(&"40 m".into()) && !names(Kind::AirspyHf).contains(&"70 cm".into()));
    }

    /// Only then are they one button when two radios have them.
    #[test]
    fn the_same_bands_have_the_same_names_and_edges_as_on_a_first_start() {
        let built_in = [Radios::default(), {
            let dir = tempfile::tempdir().expect("a folder");
            Radios::prepare(dir.path(), Kind::RtlSdr).expect("written");
            Radios::open(dir.path(), &crate::config::Config::default()).expect("valid")
        }];
        let mut same = 0;
        for old in built_in.iter().flat_map(|r| &r.radios[0].bands) {
            let new = first_bands(Kind::Sdrplay, Region::Americas);
            if let Some(b) = new.iter().find(|b| b.name == old.name && b.name != "Weather radio") {
                assert_eq!((b.low_hz, b.high_hz), (old.low_hz, old.high_hz), "{}", b.name);
                same += 1;
            }
        }
        assert!(same >= 8, "{same}");
    }

    fn stand_in(dir: &Path, name: &str, script: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("written");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("made to run");
        path
    }

    #[test]
    fn looks_one_driver_at_a_time_and_not_for_ever() {
        let dir = tempfile::tempdir().expect("a folder");
        let asked = dir.path().join("asked");
        let script = format!(
            "echo \"$@\" >> {}; printf 'Found device 0\\n  driver = airspy\\n  serial = 77\\n'",
            asked.display()
        );
        let tools = Tools { soapy: Some(stand_in(dir.path(), "SoapySDRUtil", &script)), rtl: None };
        assert_eq!(tools.look_for(Kind::Airspy).expect("a list")[0].serial.as_deref(), Some("77"));
        assert!(tools.look_for(Kind::Sdrplay).expect("a list").is_empty());
        assert_eq!(fs::read_to_string(asked).expect("asked"), "--find=driver=airspy\n--find=driver=sdrplay\n");

        let slow = stand_in(dir.path(), "slow", "echo begun; sleep 600");
        let began = Instant::now();
        let why = listing(&slow, &[], Duration::from_millis(300)).expect_err("too slow");
        assert!(why.contains("did not answer") && began.elapsed() < Duration::from_secs(5), "{why}");
        let endless = stand_in(dir.path(), "endless", "yes");
        let text = listing(&endless, &[], Duration::from_secs(20)).expect("ends when nobody reads on");
        assert!(text.len() as u64 <= MOST_OUTPUT + 200);
    }

    #[test]
    fn a_search_goes_on_beside_everything_else() {
        let dir = tempfile::tempdir().expect("a folder");
        let rtl = stand_in(dir.path(), "rtl_test", "echo '  0:  Realtek, RTL2838UHIDIR, SN: 9' >&2; sleep 0.3; exit 1");
        let finder = Finder::default();
        let tools = Tools { soapy: None, rtl: Some(rtl) };
        assert!(finder.look(tools.clone(), vec![Kind::RtlSdr]).expect("a thread"));
        assert!(!finder.look(tools, vec![Kind::RtlSdr]).expect("no second one"));
        let until = Instant::now() + Duration::from_secs(10);
        while lock(&finder.now).running && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        let now = lock(&finder.now);
        assert_eq!((now.running, now.found.len(), now.notes.len()), (false, 1, 0));
    }
}
