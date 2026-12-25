//! Tells sondehub.org where weather balloons are. What it takes is described at
//! <https://github.com/projecthorus/sondehub-infra/wiki/API-(Beta)>. It wants to
//! know new programs before it listens to them, so the owner may have to ask.

use super::{
    net::{self, Request},
    station::{Station, middle},
};
use crate::dates::Date;
use serde_json::{Map, Value, json};
use std::io;

pub const HOST: &str = "api.v2.sondehub.org";
/// Frames in one report; a balloon sends one a second.
pub const MOST: usize = 200;
/// Fewer satellites than this give no real position.
const FEWEST_SATELLITES: u64 = 4;

/// What the site calls each kind: its maker, its name there, and what our
/// programs put before its number.
const KINDS: [(&str, &str, &str, &str); 5] = [
    ("RS41", "Vaisala", "RS41", ""),
    ("DFM", "Graw", "DFM", "DFM-"),
    ("M10", "Meteomodem", "M10", "M10-"),
    ("M20", "Meteomodem", "M20", "M20-"),
    ("MTS01", "Meteosis", "MTS01", "MTS01-"),
];

pub fn is_balloon(decoder: &str) -> bool {
    matches!(decoder, "rs41" | "dfm" | "m10" | "m20" | "mts01")
}

/// One frame as the site wants it, from the line a program printed. None when
/// anything it needs is missing or can't be true.
pub fn frame(line: &[u8], freq_hz: f64, received_ms: u64) -> Option<Value> {
    let v: Value = serde_json::from_slice(line).ok()?;
    let kind = v["type"].as_str()?;
    let (_, maker, name, prefix) = KINDS.iter().find(|k| kind.starts_with(k.0))?;
    let id = v["id"].as_str()?;
    let serial = id.strip_prefix(prefix).unwrap_or(id);
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if serial.len() < 4 || serial.len() > 24 || !plain(serial) || serial.bytes().all(|b| matches!(b, b'0' | b'x')) {
        return None;
    }
    let number = |key: &str, low: f64, high: f64| v[key].as_f64().filter(|n| (low..=high).contains(n));
    let (lat, lon) = (number("lat", -90.0, 90.0)?, number("lon", -180.0, 180.0)?);
    let alt = number("alt", -500.0, 50_000.0)?;
    // The programs say one of the poles when a balloon doesn't know where it is.
    if lat.abs() == 90.0 || lat == 0.0 && lon == 0.0 || v["sats"].as_u64().is_some_and(|n| n < FEWEST_SATELLITES) {
        return None;
    }
    let mut out = Map::new();
    let mut put = |key: &str, value: Value| out.insert(key.into(), value);
    put("software_name", "cqusdr".into());
    put("software_version", env!("CARGO_PKG_VERSION").into());
    put("time_received", Date::of(received_ms).iso().into());
    put("manufacturer", (*maker).into());
    put("type", (*name).into());
    put("serial", serial.into());
    put("frame", v["frame"].as_u64()?.into());
    // As the balloon says it, which may differ from UTC by the leap seconds.
    put("datetime", time(v["datetime"].as_str()?, received_ms)?.into());
    for (key, value) in [("lat", lat), ("lon", lon), ("alt", alt)] {
        put(key, value.into());
    }
    put("frequency", json!((freq_hz / 1000.0).round() / 1000.0));
    for (theirs, ours, low, high) in [
        ("temp", "temp", -150.0, 100.0),
        ("humidity", "humidity", 0.0, 110.0),
        ("pressure", "pressure", 0.0, 1200.0),
        ("vel_h", "vel_h", 0.0, 200.0),
        ("vel_v", "vel_v", -200.0, 200.0),
        ("heading", "heading", 0.0, 360.0),
        ("batt", "batt", 0.0, 50.0),
        ("burst_timer", "bt", 0.0, 65_534.0),
        ("sats", "sats", 0.0, 64.0),
    ] {
        if number(ours, low, high).is_some() {
            put(theirs, v[ours].clone());
        }
    }
    // `dfm09mod` puts the model behind a number: "0xA:DFM09".
    let model = v["subtype"].as_str().and_then(|s| s.split_once(':')).map(|(_, model)| model);
    let subtype = if *name == "DFM" { model } else { v["subtype"].as_str().filter(|_| *name == "RS41") };
    for (key, value) in [
        ("subtype", subtype),
        ("ref_datetime", v["ref_datetime"].as_str()),
        ("ref_position", v["ref_position"].as_str()),
    ] {
        if let Some(value) = value.filter(|s| s.len() <= 20 && plain(s)) {
            put(key, value.into());
        }
    }
    Some(out.into())
}

/// A balloon's own time, if it is well-formed and says today. Around midnight
/// that may be another date, and its clock may run ahead.
fn time(said: &str, received_ms: u64) -> Option<&str> {
    let shape = |(i, b): (usize, u8)| match i {
        4 | 7 => b == b'-',
        10 => b == b'T',
        13 | 16 => b == b':',
        19 => b == b'.',
        23 => b == b'Z',
        _ => b.is_ascii_digit(),
    };
    let hour = 3_600_000;
    let (low, high) = (Date::of(received_ms.saturating_sub(hour)).iso(), Date::of(received_ms + hour).iso());
    let good = said.len() == 24 && said.bytes().enumerate().all(shape) && *said > *low && *said < *high;
    good.then_some(said)
}

/// Sends frames. True when the site took them, false when it never will.
pub fn send((host, port): &(String, u16), station: &Station, frames: &[Value], now_ms: u64) -> io::Result<bool> {
    // Four characters are too rough to put a pin on a map.
    let place = middle(&station.grid).filter(|_| station.grid.len() == 6).map(|(lat, lon)| json!([lat, lon, 0.0]));
    let signed = |frame: &Value| {
        let mut frame = frame.clone();
        frame["uploader_callsign"] = station.call.as_str().into();
        if let Some(place) = &place {
            frame["uploader_position"] = place.clone();
        }
        frame
    };
    let body = serde_json::to_vec(&frames.iter().map(signed).collect::<Vec<_>>())?;
    let date = format!("Date: {}\r\nAccept: text/plain\r\n", Date::of(now_ms).http());
    let request = Request { method: "PUT", path: "/sondes/telemetry", kind: "application/json", more: &date };
    match net::ask(host, *port, &request, &body)? {
        (200, _) => Ok(true),
        (status @ (100..=199 | 300..=399 | 429 | 500..), _) => Err(io::Error::other(format!("it answered {status}"))),
        (status, why) => {
            let why: String = why.chars().filter(|c| !c.is_control()).take(200).collect();
            tracing::warn!("sondehub.org did not take a report: {status} {why}");
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 24 December 2026, 19:58:00.4
    const NOW: u64 = 1_798_142_280_400;
    // In the form rs41mod prints, with a balloon that never flew.
    const LINE: &str = r#"{ "type": "RS41", "frame": 4711, "id": "X0000001", "datetime": "2026-12-24T19:58:17.001Z", "lat": 42.80000, "lon": -71.30000, "alt": 12000.40000, "vel_h": 20.10000, "heading": 270.00000, "vel_v": -5.20000, "sats": 9, "bt": 65535, "batt": 2.70, "temp": -50.3, "humidity": 12.0, "subtype": "RS41-SGP", "ref_datetime": "GPS", "ref_position": "GPS" }"#;

    #[test]
    fn a_frame_with_everything() {
        let v = frame(LINE.as_bytes(), 404_000_123.0, NOW).expect("complete");
        assert_eq!(
            v,
            json!({"software_name": "cqusdr", "software_version": env!("CARGO_PKG_VERSION"),
                "time_received": "2026-12-24T19:58:00.400Z", "manufacturer": "Vaisala", "type": "RS41",
                "subtype": "RS41-SGP", "serial": "X0000001", "frame": 4711, "datetime": "2026-12-24T19:58:17.001Z",
                "lat": 42.8, "lon": -71.3, "alt": 12000.4, "vel_h": 20.1, "heading": 270.0, "vel_v": -5.2, "sats": 9,
                "batt": 2.7, "temp": -50.3, "humidity": 12.0, "frequency": 404.0, "ref_datetime": "GPS",
                "ref_position": "GPS"})
        );
        let dfm =
            LINE.replace("\"RS41\"", "\"DFM\"").replace("RS41-SGP", "0xB:DFM17").replace("X0000001", "DFM-19012345");
        let v = frame(dfm.as_bytes(), 404e6, NOW).expect("complete");
        assert_eq!((&v["type"], &v["subtype"], &v["serial"]), (&json!("DFM"), &json!("DFM17"), &json!("19012345")));
        let v = frame(dfm.replace("0xB:DFM17", "?").as_bytes(), 404e6, NOW).expect("complete");
        assert!(v.get("subtype").is_none(), "a model nobody knows is not told");
    }

    #[test]
    fn what_cannot_be_true_is_not_told() {
        for (is, was) in [
            ("\"lat\": 0.0, \"lon\": 0.0", "\"lat\": 42.80000, \"lon\": -71.30000"),
            ("\"lat\": 99.0", "\"lat\": 42.80000"),
            ("\"lat\": 90.0", "\"lat\": 42.80000"),
            ("\"sats\": 3", "\"sats\": 9"),
            ("\"alt\": 1e9", "\"alt\": 12000.40000"),
            ("\"frame\": -1", "\"frame\": 4711"),
            ("2025-12-24", "2026-12-24"),
            ("2026-12-24T1é:58", "2026-12-24T19:58"),
            ("X1", "X0000001"),
            ("X000 001", "X0000001"),
            ("LMS6", "RS41\", \"frame"),
        ] {
            let line = LINE.replacen(was, is, 1);
            assert_ne!(line, LINE);
            assert!(frame(line.as_bytes(), 404e6, NOW).is_none(), "{is}");
        }
        assert!(frame(b"[]", 404e6, NOW).is_none() && frame(b"\xff", 404e6, NOW).is_none());
    }
}
