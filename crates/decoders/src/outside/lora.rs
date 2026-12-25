//! What small radios say to each other with LoRa. `lorarx` finds the packets
//! and checks them; this reads their contents, as far as they are open: the
//! public channel of Meshtastic is, private ones and LoRaWAN stay sealed.

use super::{aprs, message};
use crate::host::Reply;
use aes::{
    Aes128,
    cipher::{BlockEncrypt, KeyInit},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use cq_proto::decoder::Position;
use serde_json::Value;

/// The key every Meshtastic radio is sold with.
const MESHTASTIC_KEY: [u8; 16] =
    [0xD4, 0xF1, 0xBB, 0x3A, 0x20, 0x29, 0x07, 0x59, 0xF0, 0xBC, 0xFF, 0xAB, 0xCF, 0x4E, 0x69, 0x01];
const LONGEST: usize = 240;

/// The bytes of a packet that arrived whole.
fn packet(v: &Value) -> Option<Vec<u8>> {
    if v["crc"].as_i64()? != 1 {
        return None;
    }
    STANDARD.decode(v["payload"].as_str()?).ok()
}

fn heard(v: &Value, reply: Reply) -> Reply {
    Reply { snr_db: v["snr"].as_f64().map(|s| s as f32), ..reply }
}

fn number<const N: usize>(b: &[u8], from: usize) -> Option<[u8; N]> {
    b.get(from..from + N)?.try_into().ok()
}

fn words(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(LONGEST).collect();
    Some(clean.trim().to_owned()).filter(|t| !t.is_empty())
}

fn place(lat: f64, lon: f64, altitude_m: Option<f64>) -> Option<Position> {
    let real = lat.abs() <= 90.0 && lon.abs() <= 180.0 && (lat != 0.0 || lon != 0.0);
    real.then_some(Position { lat, lon, radius_km: 0.0, altitude_ft: altitude_m.map(|m| (m * 3.280_84) as i32) })
}

/// The packet as it was sent, behind the mark that says it is APRS.
pub fn aprs_bytes(v: &Value) -> Option<Vec<u8>> {
    packet(v)?.strip_prefix(&[0x3C, 0xFF, 0x01]).map(<[u8]>::to_vec)
}

pub fn lora_aprs(v: &Value) -> Option<Reply> {
    let text = words(&aprs_bytes(v)?)?;
    aprs::read(&format!("[0] {text}")).map(|r| heard(v, r))
}

pub fn meshtastic(v: &Value) -> Option<Reply> {
    let bytes = packet(v)?;
    let (to, from, id) =
        (u32::from_le_bytes(number(&bytes, 0)?), u32::from_le_bytes(number(&bytes, 4)?), number::<4>(&bytes, 8)?);
    let sealed = bytes.get(16..).filter(|b| !b.is_empty())?;
    let name = format!("!{from:08x}");
    let to = if to == u32::MAX { String::new() } else { format!(" to !{to:08x}") };
    // How this packet's stream of key bytes begins: its number and its sender.
    let mut start = [0; 16];
    start[..4].copy_from_slice(&id);
    start[8..12].copy_from_slice(&from.to_le_bytes());
    let open = unlock(sealed, start);
    let (says, at) = told(&open).unwrap_or_else(|| (format!("{} bytes on a private channel", sealed.len()), None));
    Some(heard(v, message(format!("{name}{to}: {says}"), Some(name), None, at)))
}

fn unlock(sealed: &[u8], start: [u8; 16]) -> Vec<u8> {
    let cipher = Aes128::new(&MESHTASTIC_KEY.into());
    let mut out = Vec::with_capacity(sealed.len());
    for (n, part) in (0_u32..).zip(sealed.chunks(16)) {
        let mut block = start;
        block[12..].copy_from_slice(&n.to_be_bytes());
        let mut block = block.into();
        cipher.encrypt_block(&mut block);
        out.extend(part.iter().zip(block).map(|(a, b)| a ^ b));
    }
    out
}

/// None when it was sealed with another key, which reads as nonsense.
fn told(open: &[u8]) -> Option<(String, Option<Position>)> {
    let fields = fields(open)?;
    let Field::Number(port) = field(&fields, 1)? else { return None };
    let Field::Bytes(content) = field(&fields, 2)? else { return None };
    Some(match port {
        1 => (words(content)?, None),
        3 => {
            let inner = self::fields(content)?;
            let part = |n: u32| match field(&inner, n) {
                Some(Field::Four(x)) => Some(f64::from(*x) / 1e7),
                _ => None,
            };
            let height = match field(&inner, 3) {
                Some(Field::Number(m)) => Some(*m as i32 as f64),
                _ => None,
            };
            ("is here".into(), Some(place(part(1)?, part(2)?, height)?))
        }
        4 => {
            let inner = self::fields(content)?;
            let Field::Bytes(name) = field(&inner, 2)? else { return None };
            (format!("is called {}", words(name)?), None)
        }
        67 => ("sends how it is doing".into(), None),
        5 | 70 | 71 | 73 => ("talks to the network".into(), None),
        6..=300 => (format!("something of kind {port}"), None),
        _ => return None,
    })
}

enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    Four(i32),
}

fn field<'a, 'b>(fields: &'b [(u32, Field<'a>)], n: u32) -> Option<&'b Field<'a>> {
    fields.iter().find(|(k, _)| *k == n).map(|(_, f)| f)
}

/// Protocol buffers, as far as these messages use them.
fn fields(mut b: &[u8]) -> Option<Vec<(u32, Field<'_>)>> {
    let mut found = Vec::new();
    while !b.is_empty() {
        let key = varint(&mut b)?;
        let value = match key & 7 {
            0 => Field::Number(varint(&mut b)?),
            1 => {
                b = b.get(8..)?;
                continue;
            }
            2 => {
                let len = usize::try_from(varint(&mut b)?).ok()?;
                let (now, later) = b.split_at_checked(len)?;
                b = later;
                Field::Bytes(now)
            }
            5 => {
                let four = i32::from_le_bytes(number(b, 0)?);
                b = &b[4..];
                Field::Four(four)
            }
            _ => return None,
        };
        found.push((u32::try_from(key >> 3).ok()?, value));
    }
    Some(found)
}

fn varint(b: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (first, rest) = b.split_first()?;
        *b = rest;
        value |= u64::from(first & 0x7F) << shift;
        if first & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

pub fn lorawan(v: &Value) -> Option<Reply> {
    let bytes = packet(v)?;
    let hex = |b: &[u8]| b.iter().rev().map(|x| format!("{x:02X}")).collect::<String>();
    let size = bytes.len();
    let (name, says) = match bytes.first()? >> 5 {
        0 => (hex(bytes.get(9..17)?), "wants to join its network".into()),
        kind @ 2..=5 => {
            let what = if kind % 2 == 0 { "sends" } else { "is sent" };
            (hex(bytes.get(1..5)?), format!("{what} {size} sealed bytes"))
        }
        _ => return None,
    };
    Some(heard(v, message(format!("Device {name} {says}"), Some(name), None, None)))
}

/// Paragliders, people on the ground and weather stations.
pub fn fanet(v: &Value) -> Option<Reply> {
    let bytes = packet(v)?;
    let head = *bytes.first()?;
    let id = u16::from_le_bytes(number(&bytes, 2)?);
    let name = format!("{:02X}{id:04X}", bytes.get(1)?);
    // Some have further headers: to whom, and a signature.
    let more = if head & 0x80 == 0 { None } else { Some(*bytes.get(4)?) };
    let skip = more.map_or(0, |m| 1 + 3 * usize::from(m & 0x20 != 0) + 4 * usize::from(m & 0x10 != 0));
    let body = bytes.get(4 + skip..)?;
    let signed = |from: usize| -> Option<f64> {
        let [a, b, c] = number(body, from)?;
        Some(f64::from(i32::from_le_bytes([0, a, b, c]) >> 8))
    };
    let spot = |from: usize, height| place(signed(from)? / 93_206.0, signed(from + 3)? / 46_603.0, height);
    let (says, at) = match head & 0x3F {
        1 => {
            let kind = u16::from_le_bytes(number(body, 6)?);
            let height = f64::from(kind & 0x7FF) * if kind & 0x800 == 0 { 1.0 } else { 4.0 };
            let craft = [
                "Something",
                "A paraglider",
                "A hang glider",
                "A balloon",
                "A glider",
                "An airplane",
                "A helicopter",
                "A drone",
            ];
            let craft = craft[usize::from(kind >> 12 & 7)];
            (format!("{craft} at {height:.0} m"), Some(spot(0, Some(height))?))
        }
        2 => (format!("is called {}", words(body)?), None),
        3 => (words(body.get(1..)?)?, None),
        4 => (weather(body)?, Some(spot(1 + usize::from(body.first()? & 1), None)?)),
        7 => {
            let what = match body.get(6)? >> 4 {
                1 => "Someone walking",
                2 => "A vehicle",
                3 => "A bicycle",
                4 => "A boat",
                8 => "Needs a ride",
                9 => "Landed well",
                12 => "Needs technical help",
                13 => "Needs medical help",
                14 | 15 => "Distress call",
                _ => "Someone on the ground",
            };
            (what.into(), Some(spot(0, None)?))
        }
        _ => return None,
    };
    Some(heard(v, message(format!("{name}: {says}"), Some(name), None, at)))
}

/// What a station on the ground measures, in the order of its first bits.
fn weather(body: &[u8]) -> Option<String> {
    let has = *body.first()?;
    // Behind one or two bytes of what there is, and the place.
    let mut rest = body.get(7 + usize::from(has & 1)..)?.iter();
    let mut says = String::from(if has & 0x80 == 0 { "Weather station" } else { "Station on the internet" });
    if has & 0x40 != 0 {
        says += &format!(", {:.1} °C", f32::from(*rest.next()? as i8) / 2.0);
    }
    if has & 0x20 != 0 {
        let from = f32::from(*rest.next()?) * 360.0 / 256.0;
        let mut speed = || rest.next().map(|b| f32::from(b & 0x7F) * if b & 0x80 == 0 { 0.2 } else { 1.0 });
        says += &format!(", wind from {from:.0}° at {:.0} km/h, gusts {:.0}", speed()?, speed()?);
    }
    if has & 0x10 != 0 {
        says += &format!(", humidity {:.0}%", f32::from(*rest.next()?) * 0.4);
    }
    Some(says)
}

pub fn meshcore(v: &Value) -> Option<Reply> {
    let bytes = packet(v)?;
    let head = *bytes.first()?;
    // Two of the four kinds of route carry four bytes of codes first.
    let from = if matches!(head & 3, 0 | 3) { 5 } else { 1 };
    // How many stations it came by, and how many bytes each of them takes.
    let path = *bytes.get(from)?;
    let body = bytes.get(from + 1 + usize::from(path & 0x3F) * (usize::from(path >> 6) + 1)..)?;
    let kind = head >> 2 & 15;
    let (name, says, at) = match kind {
        4 => {
            // Its key, the time and a signature, then what it says about itself.
            let about = body.get(100..)?;
            let flags = *about.first()?;
            let mut rest = 1;
            let mut at = None;
            if flags & 0x10 != 0 {
                let part = |i| Some(f64::from(i32::from_le_bytes(number(about, i)?)) / 1e6);
                at = place(part(1)?, part(5)?, None);
                rest += 8;
            }
            rest += 2 * usize::from(flags & 0x20 != 0) + 2 * usize::from(flags & 0x40 != 0);
            let name = words(about.get(rest..)?).filter(|_| flags & 0x80 != 0)?;
            let what = match flags & 15 {
                2 => "is a repeater",
                3 => "is a chat room",
                4 => "is a sensor",
                _ => "is here",
            };
            (name, what.to_owned(), at)
        }
        2 | 5 | 6 => ("Someone".into(), format!("writes {} sealed bytes", body.len()), None),
        _ => return None,
    };
    Some(heard(v, message(format!("{name} {says}"), Some(name).filter(|n| n != "Someone"), None, at)))
}

/// A kind, a number and flags, then `FROM,RELAY>TO`, the kind again, the words,
/// a zero, two bytes about the radio and the sum of everything so far.
pub fn meshcom(v: &Value) -> Option<Reply> {
    let bytes = packet(v)?;
    let kind = *bytes.first()?;
    if !matches!(kind, b':' | b'!' | b'@') {
        return None;
    }
    let until = |from: usize, end: u8| Some(from + bytes.get(from..)?.iter().position(|b| *b == end)?);
    let path = until(6, b'>')?;
    let to = until(path + 1, kind)?;
    let body = until(to + 1, 0)?;
    let sum = bytes.get(..body + 3)?.iter().fold(0_u16, |sum, b| sum.wrapping_add(u16::from(*b)));
    if u16::from_be_bytes(number(&bytes, body + 3)?) != sum {
        return None;
    }
    let call = |b: &[u8]| {
        let first = std::str::from_utf8(b.split(|b| *b == b',').next()?).ok()?;
        let good = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
        Some(first.to_owned()).filter(|c| (3..=9).contains(&c.len()) && c.bytes().all(good))
    };
    let from = call(&bytes[6..path])?;
    let said = words(&bytes[to + 1..body]).unwrap_or_default();
    let (to, says, at) = match kind {
        b':' => {
            // An answer is asked for with a number at the end.
            let said =
                said.rsplit_once('{').filter(|(_, n)| n.bytes().all(|b| b.is_ascii_digit())).map_or(&*said, |s| s.0);
            (words(&bytes[path + 1..to]).filter(|to| to != "*"), said.trim().to_owned(), None)
        }
        b'!' => {
            let (at, rest) = aprs::position("", &format!("!{said}"))?;
            (None, here(&rest), Some(at))
        }
        _ => (None, "asks who is near".into(), None),
    };
    let whom = to.as_ref().map(|to| format!(" to {to}")).unwrap_or_default();
    Some(heard(v, message(format!("{from}{whom}: {says}"), Some(from), to, at)))
}

/// `hello/B=100/T=21.5`: its own words, then what it measures.
fn here(rest: &str) -> String {
    let mut parts = rest.split('/');
    let own = parts.next().unwrap_or_default().trim();
    let mut says = vec![if own.is_empty() { "is here" } else { own }.to_owned()];
    for (name, value) in parts.filter_map(|p| p.split_once('=')) {
        let Ok(value) = value.trim().parse::<f32>() else { continue };
        says.extend(match name {
            "B" => Some(format!("battery {value:.0}%")),
            "T" => Some(format!("{value:.1} \u{b0}C")),
            "H" => Some(format!("humidity {value:.0}%")),
            _ => None,
        });
    }
    says.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::Payload;
    use serde_json::json;

    fn sent(bytes: &[u8]) -> Value {
        json!({"crc": 1, "snr": 7.5, "payload": STANDARD.encode(bytes)})
    }

    fn parts(reply: Option<Reply>) -> (String, Option<(f64, f64)>) {
        match reply.expect("read").payload {
            Payload::Message { text, position, .. } => {
                (text, position.map(|p| ((p.lat * 1e4).round() / 1e4, (p.lon * 1e4).round() / 1e4)))
            }
            other => panic!("{other:?}"),
        }
    }

    fn mesh(open: &[u8]) -> Value {
        let mut bytes = vec![0xFF, 0xFF, 0xFF, 0xFF, 0x78, 0x56, 0x34, 0x12, 9, 0, 0, 0, 3, 8, 0, 0];
        let mut start = [0; 16];
        start[0] = 9;
        start[8..12].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
        bytes.extend(unlock(open, start));
        sent(&bytes)
    }

    #[test]
    fn meshtastic_in_the_open() {
        assert_eq!(parts(meshtastic(&mesh(b"\x08\x01\x12\x05hello"))), ("!12345678: hello".into(), None));
        let mut position = vec![0x08, 3, 0x12, 10, 0x0D];
        position.extend(424_000_000_i32.to_le_bytes());
        position.push(0x15);
        position.extend((-712_000_000_i32).to_le_bytes());
        assert_eq!(parts(meshtastic(&mesh(&position))), ("!12345678: is here".into(), Some((42.4, -71.2))));
        assert_eq!(parts(meshtastic(&mesh(b"\x08\x04\x12\x05\x12\x03Ann"))).0, "!12345678: is called Ann");
        let (sealed, _) = parts(meshtastic(&mesh(&[0xFF; 20])));
        assert_eq!(sealed, "!12345678: 20 bytes on a private channel");
    }

    #[test]
    fn the_key_is_the_published_one() {
        // "AQ==" in the settings stands for this key.
        assert_eq!(STANDARD.encode(MESHTASTIC_KEY), "1PG7OiApB1nwvP+rz05pAQ==");
    }

    #[test]
    fn the_others() {
        let aprs = [&[0x3C, 0xFF, 1][..], b"K1ABC-7>APLT00,WIDE1-1:!4903.50N/07201.75W>hello"].concat();
        assert_eq!(parts(lora_aprs(&sent(&aprs))), ("K1ABC-7: hello".into(), Some((49.0583, -72.0292))));
        let data = [0x40, 0x34, 0x12, 0x01, 0x26, 0, 1, 0, 1, 9, 9, 9, 9];
        assert_eq!(parts(lorawan(&sent(&data))).0, "Device 26011234 sends 13 sealed bytes");
        let mut glider = vec![0x01, 0x11, 0x34, 0x12];
        glider.extend(&((47.0 * 93_206.0) as i32).to_le_bytes()[..3]);
        glider.extend(&((-11.5 * 46_603.0) as i32).to_le_bytes()[..3]);
        glider.extend((0x1000_u16 | 1500).to_le_bytes());
        assert_eq!(parts(fanet(&sent(&glider))), ("111234: A paraglider at 1500 m".into(), Some((47.0, -11.5))));
        // The same with a longer header, for one receiver and signed.
        glider[0] |= 0x80;
        glider.splice(4..4, [0x30, 1, 2, 3, 9, 9, 9, 9]);
        assert_eq!(parts(fanet(&sent(&glider))), ("111234: A paraglider at 1500 m".into(), Some((47.0, -11.5))));
        let spot = [&((47.0 * 93_206.0) as i32).to_le_bytes()[..3], &((-11.5 * 46_603.0) as i32).to_le_bytes()[..3]];
        let station = [&[4, 0x11, 0x34, 0x12, 0x70][..], &spot.concat(), &[0xF6, 64, 50, 0x80 | 30, 100]].concat();
        let says = "111234: Weather station, -5.0 °C, wind from 90° at 10 km/h, gusts 30, humidity 40%";
        assert_eq!(parts(fanet(&sent(&station))), (says.into(), Some((47.0, -11.5))));
        let walker = [&[7, 0x11, 0x34, 0x12][..], &spot.concat(), &[0x10]].concat();
        assert_eq!(parts(fanet(&sent(&walker))), ("111234: Someone walking".into(), Some((47.0, -11.5))));
        let mut node = vec![4 << 2 | 1, 0];
        node.extend([0; 100]);
        node.push(0x92);
        node.extend(42_400_000_i32.to_le_bytes());
        node.extend((-71_200_000_i32).to_le_bytes());
        node.extend(b"Hilltop");
        assert_eq!(parts(meshcore(&sent(&node))), ("Hilltop is a repeater".into(), Some((42.4, -71.2))));
        // Passed on by two stations, each named with two bytes.
        node[1] = 1 << 6 | 2;
        node.splice(2..2, [1, 2, 3, 4]);
        assert_eq!(parts(meshcore(&sent(&node))), ("Hilltop is a repeater".into(), Some((42.4, -71.2))));
    }

    fn com(text: &[u8]) -> Vec<u8> {
        let mut bytes = vec![text[0], 0x44, 0x33, 0x22, 0x11, 0x45];
        bytes.extend(&text[1..]);
        bytes.extend([0, 4, 3]);
        let sum: u16 = bytes.iter().map(|b| u16::from(*b)).sum();
        bytes.extend(sum.to_be_bytes());
        bytes.extend([35, 4, b'k', 0x7E]);
        bytes
    }

    #[test]
    fn meshcom_words_and_places() {
        let read = |text: &[u8]| parts(meshcom(&sent(&com(text))));
        assert_eq!(read(b":N0CALL-1,N1CALL-12>*:hello: all"), ("N0CALL-1: hello: all".into(), None));
        assert_eq!(read(b":N0CALL-1>N1CALL-12:Test{042"), ("N0CALL-1 to N1CALL-12: Test".into(), None));
        assert_eq!(
            read(b"!N0CALL-1>*!4830.00N/01615.00E#/B=100/A=000656/T=21.5"),
            ("N0CALL-1: is here, battery 100%, 21.5 \u{b0}C".into(), Some((48.5, 16.25)))
        );
        let mut wrong = com(b":N0CALL-1>*:hello");
        wrong[14] ^= 1;
        assert!(meshcom(&sent(&wrong)).is_none());
        let whole = com(b"!N0CALL-1>*!4830.00N/01615.00E#/B=1");
        for end in 0..whole.len() {
            let _ = meshcom(&sent(&whole[..end]));
        }
    }

    #[test]
    fn cut_off_and_random_packets_are_harmless() {
        let mut x = 1_u32;
        for len in 0..120 {
            for _ in 0..40 {
                let bytes: Vec<u8> = (0..len)
                    .map(|_| {
                        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        (x >> 24) as u8
                    })
                    .collect();
                for read in [lora_aprs, meshtastic, lorawan, fanet, meshcore, meshcom] {
                    let _ = read(&sent(&bytes));
                }
                let _ = told(&bytes);
            }
        }
        assert!(meshtastic(&json!({"crc": 0, "payload": "AAAA"})).is_none());
        assert!(lorawan(&json!({"crc": 1, "payload": "%%%"})).is_none());
    }
}
