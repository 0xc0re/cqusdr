//! Reads what the programs print, most of it JSON. All of it came in by radio,
//! so every field may be missing or nonsense.

use super::message;
use crate::host::Reply;
use cq_proto::decoder::Position;
use serde_json::Value;

const LONGEST: usize = 300;

/// Printable text on one line.
fn words(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONGEST).collect()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(words).filter(|s| !s.is_empty())
}

fn place(lat: &Value, lon: &Value, altitude_ft: Option<f64>) -> Option<Position> {
    let (lat, lon) = (lat.as_f64()?, lon.as_f64()?);
    let real = lat.abs() <= 90.0 && lon.abs() <= 180.0 && (lat != 0.0 || lon != 0.0);
    real.then_some(Position { lat, lon, radius_km: 0.0, altitude_ft: altitude_ft.map(|a| a as i32) })
}

/// The aircraft and its words, from the same block in three programs' output.
/// Most messages only say "received", which nobody needs to read.
fn airline(name: Option<String>, flight: Option<String>, says: Option<String>, at: Option<Position>) -> Option<Reply> {
    let craft = match (&flight, &name) {
        (Some(f), Some(n)) => format!("{f} ({n})"),
        (Some(one), None) | (None, Some(one)) => one.clone(),
        (None, None) => return None,
    };
    if says.is_none() && at.is_none() {
        return None;
    }
    let text = says.map_or_else(|| craft.clone(), |s| format!("{craft}: {s}"));
    Some(message(text, flight.or(name), None, at))
}

fn registration(v: &Value) -> Option<String> {
    text(v).map(|r| r.trim_start_matches('.').to_owned()).filter(|r| !r.is_empty())
}

pub fn acars(v: &Value) -> Option<Reply> {
    airline(registration(&v["tail"]), text(&v["flight"]), text(&v["text"]), None)
}

pub fn vdl2(v: &Value) -> Option<Reply> {
    let v = &v["vdl2"];
    let (avlc, acars) = (&v["avlc"], &v["avlc"]["acars"]);
    let address = || text(&avlc["src"]["addr"]).filter(|_| avlc["src"]["type"] == "Aircraft");
    let told = avlc["xid"]["vdl_params"].as_array().and_then(|all| all.iter().find(|p| p["name"] == "ac_location"));
    let at = told.and_then(|p| {
        let v = &p["value"];
        // The place is only given to a tenth of a degree.
        place(&v["loc"]["lat"], &v["loc"]["lon"], v["alt"].as_f64()).map(|p| Position { radius_km: 8.0, ..p })
    });
    let reply =
        airline(registration(&acars["reg"]).or_else(address), text(&acars["flight"]), text(&acars["msg_text"]), at)?;
    Some(Reply { snr_db: strength(v), ..reply })
}

fn strength(v: &Value) -> Option<f32> {
    Some((v["sig_level"].as_f64()? - v["noise_level"].as_f64()?) as f32)
}

pub fn hfdl(v: &Value) -> Option<Reply> {
    let v = &v["hfdl"];
    let (lpdu, inner) = (&v["lpdu"], &v["lpdu"]["hfnpdu"]);
    let acars = &inner["acars"];
    let flight = text(&acars["flight"]).or_else(|| text(&inner["flight_id"]));
    let at = place(&inner["pos"]["lat"], &inner["pos"]["lon"], None);
    let name = registration(&acars["reg"]).or_else(|| {
        let known = &lpdu["src"]["ac_info"]["icao"];
        known.as_str().or_else(|| lpdu["ac_info"]["icao"].as_str()).map(words)
    });
    let reply = airline(name, flight, text(&acars["msg_text"]), at)?;
    // The program is given the carrier, which is 1440 Hz below the middle of the signal.
    Some(Reply { snr_db: strength(v), offset_hz: 1440.0, ..reply })
}

pub fn uat(v: &Value) -> Option<Reply> {
    let name = text(&v["callsign"]).or_else(|| text(&v["address"]).map(|a| a.to_uppercase()))?;
    let height = v["pressure_altitude"].as_f64().or_else(|| v["geometric_altitude"].as_f64());
    let at = place(&v["position"]["lat"], &v["position"]["lon"], height)?;
    let height = height.map_or(String::new(), |ft| format!(", {ft:.0} ft"));
    let speed = v["ground_speed"].as_f64().map_or(String::new(), |kt| format!(", {kt:.0} knots"));
    Some(message(format!("{name}{height}{speed}"), Some(name), None, Some(at)))
}

/// Remembers what a broadcaster said, because it says it over and over.
#[derive(Default)]
pub struct Station {
    said: Vec<String>,
}

impl Station {
    pub fn read(&mut self, line: &str) -> Option<Reply> {
        let v: Value = serde_json::from_str(line).ok()?;
        let call = text(&v["callsign"]);
        let said = match (text(&v["ps"]), text(&v["radiotext"])) {
            (Some(ps), _) => call.iter().cloned().chain([ps]).collect::<Vec<_>>().join(", "),
            (None, Some(song)) => song,
            (None, None) => return None,
        };
        if self.said.contains(&said) {
            return None;
        }
        if self.said.len() == 20 {
            self.said.remove(0);
        }
        self.said.push(said.clone());
        Some(message(said, call, None, None))
    }
}

/// Any of hundreds of gadgets, so show what it sent under its own names.
pub fn sensor(v: &Value) -> Option<Reply> {
    const DULL: [&str; 14] = [
        "time", "model", "id", "mic", "mod", "freq", "freq1", "freq2", "rssi", "snr", "noise", "raw_msg", "protocol",
        "data",
    ];
    let model = text(&v["model"])?;
    if model == "Wireless-MBus" {
        return meter(v);
    }
    let id = match &v["id"] {
        Value::Null => String::new(),
        Value::String(s) => format!(" {}", words(s)),
        other => format!(" {other}"),
    };
    let mut says = Vec::new();
    for (key, value) in v.as_object()?.iter().filter(|(k, _)| !DULL.contains(&k.as_str())) {
        let value = match value {
            Value::String(s) => words(s),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        says.push(match key.as_str() {
            "temperature_C" => format!("{value} °C"),
            "temperature_F" => format!("{value} °F"),
            "humidity" => format!("humidity {value}%"),
            "battery_ok" => if value == "0" { "battery low" } else { "battery good" }.into(),
            key => format!("{} {value}", words(key).replace('_', " ")),
        });
    }
    let name = format!("{}{id}", model.replace('-', " "));
    let offset_hz = v["freq"].as_f64().or_else(|| v["freq1"].as_f64()).unwrap_or(0.0) * 1e6;
    let reply = message(words(&format!("{name}: {}", says.join(", "))), Some(name), None, None);
    let near = offset_hz.abs() < 125_000.0;
    Some(Reply {
        snr_db: v["snr"].as_f64().map(|s| s as f32),
        offset_hz: if near { offset_hz as f32 } else { 0.0 },
        ..reply
    })
}

/// A wireless M-Bus meter. Most seal what they measure, and the program reads
/// the sealed bytes as if they were open, so its numbers count only when the
/// message is one of the open kinds.
fn meter(v: &Value) -> Option<Reply> {
    let number = v["id"].as_u64()?;
    let kind = text(&v["type_string"]).unwrap_or_else(|| "Some".into());
    let mut says = format!("{kind} meter {number}");
    if let Some(maker) = text(&v["M"]) {
        says += &format!(" by {maker}");
    }
    // 0x78 has no header; the headers of 0x72 and 0x7A say how it is sealed.
    let open = match v["CI"].as_u64() {
        Some(0x78) => true,
        Some(0x72 | 0x7A) => v["CW"].as_u64().is_some_and(|w| w & 0x1F00 == 0),
        _ => false,
    };
    if open {
        for (key, value) in v.as_object()?.iter().filter(|(k, _)| k.starts_with("inst_")) {
            // `inst_volume_0` with "123.000 m3".
            let what = key.trim_start_matches("inst_").trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
            if let Some(value) = text(value) {
                says += &format!(", {} {value}", words(what).replace('_', " "));
            }
        }
    }
    let reply = message(words(&says), Some(format!("Meter {number}")), None, None);
    Some(Reply { snr_db: v["snr"].as_f64().map(|s| s as f32), ..reply })
}

/// `*** 184258   8  0.5 1500 &  K1ABC W9XYZ EN37`
pub fn msk144(line: &str) -> Option<Reply> {
    let mut parts = line.strip_prefix("*** ")?.split_whitespace();
    let (_time, snr, _delay) = (parts.next()?, parts.next()?, parts.next()?);
    let offset_hz = parts.next()?.parse().ok()?;
    parts.next().filter(|mark| *mark == "&")?;
    let payload = crate::wsjt::message(&parts.collect::<Vec<_>>().join(" "))?;
    Some(Reply { seconds: None, offset_hz, snr_db: Some(snr.parse().ok()?), drift: None, payload })
}

pub fn balloon(v: &Value) -> Option<Reply> {
    // Until its number is known, a second or two, it is given as a row of x.
    let name = text(&v["id"]).filter(|n| !n.contains("xxx"))?;
    let meters = v["alt"].as_f64()?;
    // Before it knows where it is, it may say it is at the North Pole.
    let lost = v["sats"] == 0 || v["lat"].as_f64()?.abs() == 90.0;
    let at = if lost { None } else { Some(place(&v["lat"], &v["lon"], Some(meters * 3.280_84))?) };
    let mut says = format!("Balloon {name}");
    says += &if lost { ", does not know its place yet".into() } else { format!(", {meters:.0} m up") };
    if let Some(climb) = v["vel_v"].as_f64().filter(|_| !lost) {
        says += &format!(", {} at {:.0} m/s", if climb < 0.0 { "falling" } else { "rising" }, climb.abs());
    }
    if let Some(temp) = v["temp"].as_f64() {
        says += &format!(", {temp:.0} °C");
    }
    Some(message(says, Some(name), None, at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::Payload;
    use serde_json::json;

    fn parts(reply: Option<Reply>) -> (String, Option<(f64, f64)>) {
        match reply.map(|r| r.payload) {
            Some(Payload::Message { text, position, .. }) => (text, position.map(|p| (p.lat, p.lon))),
            Some(Payload::Stream { text }) => (text, None),
            other => panic!("{other:?}"),
        }
    }

    // Made-up aircraft and stations throughout.
    #[test]
    fn aircraft_messages() {
        let line = json!({"tail": "N00XX", "flight": "XX0001", "text": "ON TIME\r\n GATE 5", "label": "H1"});
        assert_eq!(parts(acars(&line)), ("XX0001 (N00XX): ON TIME GATE 5".into(), None));
        assert!(acars(&json!({"tail": "N00XX", "text": ""})).is_none(), "says nothing");

        let moved = json!({"vdl2": {"sig_level": -10.0, "noise_level": -40.0, "avlc": {
            "src": {"addr": "ABCDEF", "type": "Aircraft"},
            "xid": {"vdl_params": [{"name": "x", "value": 1},
                {"name": "ac_location", "value": {"loc": {"lat": 42.9, "lon": -71.1}, "alt": 1000}}]}}}});
        assert_eq!(vdl2(&moved).and_then(|r| r.snr_db), Some(30.0));
        assert_eq!(parts(vdl2(&moved)), ("ABCDEF".into(), Some((42.9, -71.1))));

        let far = json!({"hfdl": {"sig_level": -30.0, "noise_level": -40.0, "lpdu": {"hfnpdu": {
            "flight_id": "XX0002", "pos": {"lat": 21.5, "lon": -157.0}}}}});
        assert_eq!(parts(hfdl(&far)), ("XX0002".into(), Some((21.5, -157.0))));

        let small = json!({"address": "abcdef", "position": {"lat": 43.0, "lon": -71.0}, "pressure_altitude": 2500, "ground_speed": 90});
        assert_eq!(parts(uat(&small)), ("ABCDEF, 2500 ft, 90 knots".into(), Some((43.0, -71.0))));
    }

    #[test]
    fn a_station_says_things_once() {
        let mut station = Station::default();
        let name = r#"{"pi":"0x0001","callsign":"KXYZ","ps":"Radio 1 "}"#;
        assert_eq!(parts(station.read(name)), ("KXYZ, Radio 1".into(), None));
        assert!(station.read(name).is_none());
        assert_eq!(parts(station.read(r#"{"radiotext":"A song"}"#)), ("A song".into(), None));
        assert!(station.read(r#"{"pi":"0x0001"}"#).is_none() && station.read("nonsense").is_none());
    }

    #[test]
    fn sensors_meteors_and_balloons() {
        let v = json!({"time": "now", "model": "Acme-TH", "id": 7, "battery_ok": 1, "temperature_C": 21.5, "freq": 0.01, "snr": 12.0});
        let reply = sensor(&v).expect("read");
        assert_eq!((reply.offset_hz, reply.snr_db), (10_000.0, Some(12.0)));
        assert_eq!(parts(Some(reply)), ("Acme TH 7: battery good, 21.5 °C".into(), None));

        let reply = msk144("*** 184258   8  0.5 1500 &  K1ABC W9XYZ EN37      ").expect("read");
        assert_eq!((reply.snr_db, reply.offset_hz), (Some(8.0), 1500.0));
        assert!(msk144("MSK144 depth: 3").is_none());

        let v = json!({"id": "X0000001", "lat": 42.8, "lon": -71.3, "alt": 12000.4, "vel_v": -5.2, "temp": -50.3});
        assert_eq!(parts(balloon(&v)).0, "Balloon X0000001, 12000 m up, falling at 5 m/s, -50 °C");
        let v = json!({"id": "X0000001", "lat": 90.0, "lon": 0.0, "alt": 150.0, "vel_v": 0.0, "sats": 0, "temp": 24.0});
        assert_eq!(parts(balloon(&v)), ("Balloon X0000001, does not know its place yet, 24 °C".into(), None));
        assert!(balloon(&json!({"id": "DFM-xxxxxxxx", "lat": 42.8, "lon": -71.3, "alt": 100.0})).is_none());
    }

    #[test]
    fn meters_tell_only_what_is_open() {
        let mut v = json!({"model": "Wireless-MBus", "mode": "T", "M": "XYZ", "id": 12345678, "type_string": "Water",
            "CI": 0x7A, "CW": 0x0500, "inst_volume_0": "12.345 m3", "snr": 20.0});
        assert_eq!(parts(sensor(&v)).0, "Water meter 12345678 by XYZ");
        v["CW"] = 0.into();
        assert_eq!(parts(sensor(&v)).0, "Water meter 12345678 by XYZ, volume 12.345 m3");
        v["CI"] = 0x8D.into();
        assert_eq!(parts(sensor(&v)).0, "Water meter 12345678 by XYZ");
    }

    #[test]
    fn nonsense_is_ignored() {
        for v in [
            json!(null),
            json!([1]),
            json!({"vdl2": 3}),
            json!({"hfdl": {"lpdu": []}}),
            json!({"id": "", "lat": 1e9, "lon": 0, "alt": 1}),
        ] {
            for read in [acars, vdl2, hfdl, uat, sensor, balloon] {
                assert!(read(&v).is_none(), "{v}");
            }
        }
    }
}
