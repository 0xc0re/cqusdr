//! What an aircraft says about itself 1090 MHz: name, place, height and speed.
//! `dump1090` finds the messages and checks them; this reads their contents.

use crate::host::Reply;
use cq_proto::decoder::Position;
use std::{
    collections::HashMap,
    f64::consts::PI,
    time::{Duration, Instant},
};

/// Halves of a position further apart than this don't belong together.
const PAIR: Duration = Duration::from_secs(10);
/// How often one aircraft is reported.
const EVERY: Duration = Duration::from_secs(5);
const MOST: usize = 1000;
const LETTERS: &[u8; 64] = b"#ABCDEFGHIJKLMNOPQRSTUVWXYZ##### ###############0123456789######";

#[derive(Default)]
struct Craft {
    call: Option<String>,
    altitude_ft: Option<i32>,
    speed_kt: Option<u32>,
    /// The latest even and odd half of a position.
    halves: [Option<(Half, Instant)>; 2],
    told: Option<Instant>,
}

#[derive(Clone, Copy)]
struct Half {
    lat: f64,
    lon: f64,
}

#[derive(Default)]
pub struct Sky(HashMap<u32, Craft>);

impl Sky {
    /// One line of `dump1090 --raw`: `*8da11b00ea13a004013c0880890c;`
    pub fn read(&mut self, line: &str, now: Instant) -> Option<Reply> {
        let hex = line.trim().strip_prefix('*')?.strip_suffix(';')?;
        if hex.len() != 28 || !hex.is_ascii() {
            return None;
        }
        let mut m = [0_u8; 14];
        for (i, byte) in m.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
        }
        // Only this kind carries its own address and a check that covers all of it.
        if m[0] >> 3 != 17 || remainder(&m) != 0 {
            return None;
        }
        let address = u32::from_be_bytes([0, m[1], m[2], m[3]]);
        if self.0.len() >= MOST && !self.0.contains_key(&address) {
            self.0.clear();
        }
        let craft = self.0.entry(address).or_default();
        let bits = m[4..11].iter().fold(0_u64, |all, b| all << 8 | u64::from(*b));
        let field = |from: u32, len: u32| (bits >> (56 - from - len)) & ((1 << len) - 1);
        match field(0, 5) {
            1..=4 => {
                let call: String = (0..8).map(|i| char::from(LETTERS[field(8 + 6 * i, 6) as usize])).collect();
                let call = call.trim();
                if !call.is_empty() && !call.contains('#') {
                    craft.call = Some(call.into());
                }
                None
            }
            19 if matches!(field(5, 3), 1 | 2) => {
                let times = if field(5, 3) == 2 { 4.0 } else { 1.0 };
                let (east, north) = (field(14, 10), field(25, 10));
                if east > 0 && north > 0 {
                    craft.speed_kt = Some(((east as f64 - 1.0).hypot(north as f64 - 1.0) * times) as u32);
                }
                None
            }
            9..=18 => {
                craft.altitude_ft = altitude(field(8, 12)).or(craft.altitude_ft);
                let scale = f64::from(1 << 17);
                let half = Half { lat: field(22, 17) as f64 / scale, lon: field(39, 17) as f64 / scale };
                let odd = field(21, 1) as usize;
                craft.halves[odd] = Some((half, now));
                let ((even, t0), (other, t1)) = (craft.halves[0]?, craft.halves[1]?);
                if t0.max(t1).duration_since(t0.min(t1)) > PAIR {
                    return None;
                }
                if craft.told.is_some_and(|t| now.duration_since(t) < EVERY) {
                    return None;
                }
                let (lat, lon) = place(even, other, odd == 1)?;
                craft.told = Some(now);
                Some(craft.report(address, lat, lon))
            }
            _ => None,
        }
    }
}

impl Craft {
    fn report(&self, address: u32, lat: f64, lon: f64) -> Reply {
        let name = self.call.clone().unwrap_or_else(|| format!("{address:06X}"));
        let mut text = name.clone();
        if let Some(ft) = self.altitude_ft {
            text += &format!(", {ft} ft");
        }
        if let Some(kt) = self.speed_kt {
            text += &format!(", {kt} knots");
        }
        let position = Some(Position { lat, lon, radius_km: 0.0, altitude_ft: self.altitude_ft });
        super::message(text, Some(name), None, position)
    }
}

/// Zero for an undamaged message.
fn remainder(m: &[u8; 14]) -> u32 {
    m.iter().fold(0_u32, |mut crc, byte| {
        crc ^= u32::from(*byte) << 16;
        for _ in 0..8 {
            crc <<= 1;
            if crc & 0x100_0000 != 0 {
                crc ^= 0x1FF_F409;
            }
        }
        crc
    })
}

/// Height in steps of 25 feet; the older steps of 100 are not read.
fn altitude(code: u64) -> Option<i32> {
    let steps = (code >> 5) << 4 | (code & 15);
    (code & 16 != 0).then(|| steps as i32 * 25 - 1000)
}

/// Longitude zones at a latitude.
fn zones(lat: f64) -> f64 {
    let lat = lat.abs();
    if lat >= 87.0 {
        return if lat > 87.0 { 1.0 } else { 2.0 };
    }
    let a = 1.0 - (PI / 30.0).cos();
    (2.0 * PI / (1.0 - a / lat.to_radians().cos().powi(2)).acos()).floor()
}

/// Works out the place from an even and an odd half. None when the aircraft
/// changed zones between them.
fn place(even: Half, odd: Half, odd_is_newer: bool) -> Option<(f64, f64)> {
    let j = (59.0 * even.lat - 60.0 * odd.lat + 0.5).floor();
    let north = |zones: f64, part: f64| {
        let lat = 360.0 / zones * (j.rem_euclid(zones) + part);
        if lat >= 270.0 { lat - 360.0 } else { lat }
    };
    let (lat0, lat1) = (north(60.0, even.lat), north(59.0, odd.lat));
    if zones(lat0) != zones(lat1) || !(-90.0..=90.0).contains(&lat0) {
        return None;
    }
    let (lat, part, less) = if odd_is_newer { (lat1, odd.lon, 1.0) } else { (lat0, even.lon, 0.0) };
    let around = zones(lat);
    let m = (even.lon * (around - 1.0) - odd.lon * around + 0.5).floor();
    let n = (around - less).max(1.0);
    let lon = 360.0 / n * (m.rem_euclid(n) + part);
    Some((lat, if lon >= 180.0 { lon - 360.0 } else { lon }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::Payload;

    // The worked examples of the Mode S textbook by J. Sun, "The 1090 MHz Riddle".
    #[test]
    fn reads_the_textbook_examples() {
        let (mut sky, now) = (Sky::default(), Instant::now());
        assert!(sky.read("*8D40621D58C386435CC412692AD6;", now).is_none(), "one half says nothing yet");
        let found = sky.read("*8D40621D58C382D690C8AC2863A7;", now).expect("a position");
        let Payload::Message { text, from, position: Some(p), .. } = found.payload else { panic!("no position") };
        assert_eq!((text.as_str(), from.as_deref()), ("40621D, 38000 ft", Some("40621D")));
        assert!((p.lat - 52.2572).abs() < 0.001 && (p.lon - 3.91937).abs() < 0.001, "{p:?}");

        sky.read("*8D4840D6202CC371C32CE0576098;", now);
        assert_eq!(sky.0[&0x48_40D6].call.as_deref(), Some("KLM1023"));
        sky.read("*8D485020994409940838175B284F;", now);
        assert_eq!(sky.0[&0x48_5020].speed_kt, Some(159));
    }

    #[test]
    fn damaged_and_odd_lines_are_ignored() {
        let (mut sky, now) = (Sky::default(), Instant::now());
        for line in
            ["", "*;", "*8D40621D58C386435CC412692AD7;", "*02a1859f632097;", "*zz40621D58C386435CC412692AD6;", "é"]
        {
            assert!(sky.read(line, now).is_none(), "{line}");
        }
        assert!(sky.0.is_empty());
    }
}
