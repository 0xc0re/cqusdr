//! Receivers of both kinds that are picked on the map, from made-up lists, one behind TLS.

use super::*;
use crate::elsewhere::{
    Claim,
    directory::{FILE, Sheet, Source, Trouble},
    kiwi::made_up as kiwi,
    line::made_up::{Front, Shows},
    list::Place,
};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path, sync::Mutex};

/// The answer that the page is tried with, for its names and coordinates.
const RECEIVERS: &str = include_str!("../../../../../web/tests/receivers.json");

/// The two sites with the lists. None doesn't answer.
#[derive(Default)]
struct Lists {
    book: Mutex<Option<String>>,
    kiwis: Mutex<Option<String>>,
}

impl Lists {
    fn of(&self, source: Source) -> &Mutex<Option<String>> {
        match source {
            Source::Receiverbook => &self.book,
            Source::Linkfanel => &self.kiwis,
        }
    }

    /// As these sites write them.
    fn say(&self, places: &[Value]) {
        let url = |p: &Value| {
            let scheme = if p["secure"] == true { "https" } else { "http" };
            format!("{scheme}://{}:{}", p["host"].as_str().expect("a host"), p["port"])
        };
        let text = |v: &Value| v.as_f64().map(|n| n.to_string()).unwrap_or_default();
        let users = |p: &Value| Some((p["most"].as_u64()? - p["free"].as_u64()?).to_string());
        let of = |kind: &'static str| places.iter().filter(move |p| p["kind"] == kind);
        let book = of("openwebrx").map(|p| {
            json!({ "label": p["name"], "location": { "coordinates": [p["lon"], p["lat"]] }, "receivers": [
                { "label": p["name"], "type": "OpenWebRX", "version": "1.2.134", "url": url(p) }
            ] })
        });
        let kiwis = of("kiwisdr").map(|p| {
            json!({
                "name": p["name"], "url": url(p), "gps": format!("({}, {})", text(&p["lat"]), text(&p["lon"])),
                "status": "active", "offline": "no", "ext_api": "4", "freq_offset": "0.000", "bands": "0-30000000",
                "users": users(p), "users_max": text(&p["most"]), "antenna": p["note"],
            })
        });
        *super::super::lock(&self.book) = Some(format!("var receivers = {};", Value::from_iter(book)));
        *super::super::lock(&self.kiwis) = Some(format!("var kiwisdr_com = {};", Value::from_iter(kiwis)));
    }
}

impl Fetch for Lists {
    fn fetch(&self, sheet: Sheet, _: Claim) -> BoxFuture<'static, Result<Vec<u8>, Trouble>> {
        let said = super::super::lock(self.of(sheet.source)).clone();
        Box::pin(async move { said.map(String::into_bytes).ok_or_else(|| Trouble::NoAnswer("HTTP 502".into())) })
    }
}

/// The same talker is heard at this KiwiSDR, by its own clock.
fn heard_at_kiwi(site: &kiwi::Site, there: There, air: Instant) {
    let sound = there.sound(air, site.began);
    site.change(|plan| {
        plan.voice = Arc::new(move |time, tuned| {
            let right = (tuned.freq_hz - CARRIER_HZ).abs() < 0.5 && tuned.modulation == "lsb";
            if right { sound(time) } else { 0.01 * sound(time + 0.66) }
        });
    });
}

fn heard_at(site: &Site, there: There, air: Instant) {
    let voice = there.voice(air, site.began);
    site.change(|plan| {
        plan.voice = Arc::new(move |n, tuned| {
            let right = tuned.freq_hz == CARRIER_HZ && tuned.modulation == "lsb";
            if right { voice(n) } else { 0.01 * voice(n + 7919) }
        });
    });
}

/// What the page is given for our band, and the id of each by its name.
async fn ids(station: &Station) -> HashMap<String, String> {
    let shown = station.hub.elsewhere.directory.lists(7.0e6, 7.3e6).await;
    shown.entries.into_iter().map(|entry| (entry.place.name, entry.place.id)).collect()
}

fn spot(name: &str, kind: &str, port: u16, secure: bool) -> Value {
    let host = format!("{}.receiver.example", name.to_lowercase());
    json!({ "name": name, "kind": kind, "lat": 41.2, "lon": -81.6, "host": host, "port": port, "secure": secure, "most": 8, "free": 2, "note": "" })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn both_kinds_from_the_map_are_heard_in_step_with_ours() {
    let (data, lists) = (tempfile::tempdir().expect("a folder"), Arc::new(Lists::default()));
    let station = Station::start_in(data, 0, Mode::Lsb, 3.0, &[], Some(lists.clone())).await;
    // One at the faster of the two rates, and with encryption.
    let pond = kiwi::Site::open(0, kiwi::Plan::at(20_250.0, 20_250.6)).await.expect("a port");
    let meadow = Site::open(0, Plan::default()).await.expect("a port");
    heard_at_kiwi(&pond, hill(14.0), station.air);
    heard_at(&meadow, coast(12.0), station.air);
    let shows = || Shows::good_for("127.0.0.1");
    let (before_pond, before_meadow) = (Front::open(pond.port, shows()).await, Front::open(meadow.port, shows()).await);
    lists
        .say(&[spot("Pond", "kiwisdr", before_pond.port, true), spot("Meadow", "openwebrx", before_meadow.port, true)]);
    let ids = ids(&station).await;
    let (a, b) = (&*ids["Pond"], &*ids["Meadow"]);
    let mut me = station.listener(Mode::Lsb).await;
    let mut heard = Vec::new();
    for only in [a, b] {
        me.ask(&[a, b], Play::Best, Some(only)).await;
        assert!(me.all_ready().await, "{:?}", me.now);
        me.listen(9.0, |_| false).await;
        heard.push(me.last(5.0).left());
    }
    println!("KiwiSDR {:.2?}, OpenWebRX {:.2?}; {:?}", heard[0], heard[1], me.now);
    assert!(heard.iter().all(|m| m.late_ms.abs() < 6.0 && m.db > 8.0), "{heard:?}");
    let now = me.now.clone().expect("told");
    let synced = |id: &str| now.place(id).why.as_deref().is_some_and(|why| why.starts_with("Synced: "));
    assert!(synced(a) && synced(b), "{now:?}");
    assert_eq!((pond.visits(), meadow.visits()), (1, 1));
    // Neither saw anything but the usual, and once we leave nobody is there.
    assert!(pond.said().iter().all(|said| said.starts_with("SET ")) && meadow.moves().is_empty());
    me.ask(&[b], Play::Best, None).await;
    let gone = async {
        while pond.here() > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(2), gone).await.expect("left");
    assert_eq!(meadow.here(), 1);
}

/// A file with lists that are this old, in hours.
fn write_lists(data: &Path, places: &[Value], [book_h, kiwis_h]: [f64; 2]) {
    let now = crate::hub::now_ms();
    let entries = |kind: &str| -> Vec<Value> {
        let of = places.iter().filter(|p| p["kind"] == kind);
        of.map(|p| {
            let mut place = p.clone();
            place.as_object_mut().expect("a place").retain(|name, _| {
                ["id", "name", "kind", "host", "port", "secure"].contains(&name.as_str())
            });
            let of: Place = serde_json::from_value(place.clone()).expect("a place");
            place["id"] = of.site_id().into();
            json!({ "place": place, "lat": p["lat"], "lon": p["lon"], "note": p["note"], "free": p["free"], "most": p["most"], "hears": null })
        })
        .collect()
    };
    let at = |hours: f64| now - (hours * 3.6e6) as u64;
    let file = json!({
        "asked_ms": { "receiverbook": at(book_h), "linkfanel": at(kiwis_h) }, "not_before_ms": {},
        "lists": [
            { "source": "receiverbook", "band": "40m", "at_ms": at(book_h), "entries": entries("openwebrx") },
            { "source": "linkfanel", "band": null, "at_ms": at(kiwis_h), "entries": entries("kiwisdr") },
        ],
    });
    std::fs::write(data.join(FILE), file.to_string()).expect("written");
}

/// Two bands to go between, both as wide as [`Antenna`] is. With FT8 there is a map.
const BANDS: &str = r#"
[[radios]]
id = "radio"
name = "Made up"
kind = "sdrplay"
on = true
[[radios.bands]]
id = "40m"
name = "40 m"
low_hz = 7000000.0
high_hz = 7300000.0
center_hz = 7200000.0
rate = 96000
background = [["ft8", 7190000.0]]
[[radios.bands]]
id = "80m"
name = "80 m"
low_hz = 3500000.0
high_hz = 4000000.0
center_hz = 3800000.0
rate = 96000
background = [["ft8", 3790000.0]]
"#;

/// To look at the page by hand, with the owner's key that it prints. It hears places as
/// only a test can. docs/development.md says how to start it, and what can be typed.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "stays for half an hour, for looking at the page"]
async fn a_station_to_look_at() {
    let (data, lists) = (tempfile::tempdir().expect("a folder"), Arc::new(Lists::default()));
    std::fs::write(data.path().join("station.toml"), "grid = \"FN42\"\n").expect("written");
    let says = |words: &str| kiwi::Plan { door: kiwi::Door::Says(words.into()), ..kiwi::Plan::default() };
    std::fs::write(data.path().join("radios.toml"), BANDS).expect("written");
    let mut kiwis = HashMap::new();
    for (name, there, plan) in [
        ("Canyon Pond", hill(14.0), kiwi::Plan::default()),
        ("Maple Ridge", coast(9.0), kiwi::Plan::at(20_250.0, 20_250.6)),
        ("Two Rivers", hill(5.0), kiwi::Plan::default()),
        ("Willow Farm", hill(0.0), says("MSG too_busy=4")),
        ("Pine Shelf", hill(0.0), says("MSG badp=1")),
        ("Sandy Point", hill(0.0), says("MSG ip_limit=60")),
        ("Foggy Bay", hill(0.0), says("MSG reason_disabled=Storm down")),
    ] {
        kiwis.insert(name, (kiwi::Site::open(0, plan).await.expect("a port"), there));
    }
    let mut others = HashMap::new();
    for (name, there) in [
        ("Meadow Hill", coast(10.0)),
        ("Lantern Hill", hill(8.0)),
        ("Elm Court", coast(0.0)),
        ("Mill Pond", coast(0.0)),
        ("Cedar Bend", coast(0.0)),
    ] {
        others.insert(name, (Site::open(0, Plan::default()).await.expect("a port"), there));
    }
    others["Elm Court"].0.change(|plan| (plan.center_hz, plan.rate_hz) = (14_175_000.0, 350_000.0));
    let mut fronts = Vec::new();
    let mut places: Vec<Value> =
        serde_json::from_str::<Value>(RECEIVERS).expect("json")["places"].as_array().expect("places").clone();
    // Nobody is at the others: a port of its own for each, where nothing listens.
    for (n, place) in places.iter_mut().enumerate() {
        let name = place["name"].as_str().expect("a name").to_string();
        let port = kiwis.get(&*name).map(|(s, _)| s.port).or(others.get(&*name).map(|(s, _)| s.port));
        let mut port = port.unwrap_or(20_100 + n as u16);
        if place["secure"] == true {
            let years = if name == "Cedar Bend" { (2001, 2002) } else { (2001, 3001) };
            let front = Front::open(port, Shows { years, ..Shows::good_for("127.0.0.1") }).await;
            port = front.port;
            fronts.push(front);
        }
        place["port"] = port.into();
    }
    // `CQ_LISTS` says how the lists are at the start: good, old, half or missing.
    match std::env::var("CQ_LISTS").as_deref() {
        Ok("missing") => {}
        Ok("half") => {
            lists.say(&places);
            *super::super::lock(&lists.book) = None;
        }
        Ok("old") => write_lists(data.path(), &places, [72.0, 0.2]),
        _ => {
            write_lists(data.path(), &places, [5.0, 0.2]);
            lists.say(&places);
        }
    }
    let station = Station::start_in(data, 8801, Mode::Lsb, 6.0, &[hill(14.0), coast(6.0)], Some(lists.clone())).await;
    kiwis.values().for_each(|(site, there)| heard_at_kiwi(site, *there, station.air));
    others.values().for_each(|(site, there)| heard_at(site, *there, station.air));
    println!("http://{}/ on {:.0} kHz, LSB, with the key {}", station.at, CARRIER_HZ / 1e3, station.key());
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || std::io::stdin().lines().map_while(Result::ok).try_for_each(|line| tell.send(line)));
    let obey = async {
        while let Some(line) = told.recv().await {
            match line.split_once(' ') {
                Some(("break", name)) => {
                    kiwis.get(name).inspect(|(site, _)| site.order(kiwi::Do::Break));
                    others.get(name).inspect(|(site, _)| site.order(Do::Break));
                }
                Some(("close", name)) => {
                    kiwis.get(name).inspect(|(site, _)| site.order(kiwi::Do::Close));
                    others.get(name).inspect(|(site, _)| site.order(Do::Close));
                }
                Some(("count", name)) => {
                    let kiwi = kiwis.get(name).map(|(site, _)| (site.visits(), site.here()));
                    let other = others.get(name).map(|(site, _)| (site.visits(), site.here()));
                    println!("{name}: visits and here {:?}", kiwi.or(other));
                }
                _ => println!("break NAME, close NAME or count NAME"),
            }
        }
        std::future::pending::<()>().await;
    };
    let _ = timeout(Duration::from_secs(1800), obey).await;
}
