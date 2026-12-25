//! What ships say about themselves (AIS, ITU-R M.1371), as Dire Wolf prints it:
//! `[0.3] AIS>APDW16:{DA!AIVDM,1,1,,A,<six bits per letter>,0*5C`.

use crate::host::Reply;
use cq_proto::decoder::Position;
use std::collections::{HashMap, VecDeque};

/// Ships whose names are remembered.
const KNOWN: usize = 1000;
/// The longest message there is, five slots, in letters.
const LONGEST: usize = 200;

/// Ships tell their names seldom and their places often.
#[derive(Default)]
pub struct Fleet {
    names: HashMap<u32, String>,
    oldest: VecDeque<u32>,
}

impl Fleet {
    pub fn read(&mut self, line: &str) -> Option<Reply> {
        let bits = Bits::of(line)?;
        let kind = bits.number(0, 6)?;
        let id = bits.number(8, 30)?;
        let (says, at) = match kind {
            1..=3 => {
                let what = match bits.number(38, 4)? {
                    1 => "at anchor",
                    5 => "moored",
                    6 => "aground",
                    7 => "fishing",
                    _ => "",
                };
                moving(&bits, what, bits.number(50, 10)?, 61, bits.number(116, 12)?)?
            }
            18 | 19 => moving(&bits, "", bits.number(46, 10)?, 57, bits.number(112, 12)?)?,
            4 => ("a station on land".into(), Some(place(&bits, 79)?)),
            21 => {
                self.learn(id, bits.words(43, 20)?);
                ("a buoy or beacon".into(), Some(place(&bits, 164)?))
            }
            9 => ("an aircraft that searches and rescues".into(), Some(place(&bits, 61)?)),
            5 => {
                self.learn(id, bits.words(112, 20)?);
                let to = bits.words(302, 20)?;
                (if to.is_empty() { "tells its name".into() } else { format!("bound for {to}") }, None)
            }
            24 if bits.number(38, 2)? == 0 => {
                self.learn(id, bits.words(40, 20)?);
                ("tells its name".into(), None)
            }
            _ => return None,
        };
        // Two ships may have one name, and one ship has none until it tells it. Its number never changes.
        let number = format!("{id:09}");
        let (called, from) = match self.names.get(&id) {
            Some(name) => (name.clone(), format!("{name} {number}")),
            None => (format!("Ship {number}"), format!("Ship {number}")),
        };
        Some(super::message(format!("{called}: {says}"), Some(from), None, at))
    }

    fn learn(&mut self, id: u32, name: String) {
        if name.is_empty() {
            return;
        }
        if self.names.insert(id, name).is_none() {
            self.oldest.push_back(id);
            if self.oldest.len() > KNOWN
                && let Some(gone) = self.oldest.pop_front()
            {
                self.names.remove(&gone);
            }
        }
    }
}

fn moving(bits: &Bits, what: &str, speed: u32, at: usize, course: u32) -> Option<(String, Option<Position>)> {
    // These stand for "not known", as places beyond the poles do.
    let speed = (speed < 1023).then(|| f64::from(speed) / 10.0);
    let mut says = match speed {
        _ if !what.is_empty() => what.to_owned(),
        Some(knots) if knots < 0.5 => "not moving".into(),
        Some(knots) => format!("{knots:.1} knots"),
        None => "is here".into(),
    };
    if course < 3600 && what.is_empty() && speed.is_some_and(|s| s >= 0.5) {
        let names = ["north", "northeast", "east", "southeast", "south", "southwest", "west", "northwest"];
        says += " ";
        says += names[(course as usize + 225) / 450 % 8];
    }
    Some((says, Some(place(bits, at)?)))
}

fn place(bits: &Bits, at: usize) -> Option<Position> {
    let degrees = |at, len| Some(f64::from(bits.signed(at, len)?) / 600_000.0);
    let (lon, lat) = (degrees(at, 28)?, degrees(at + 28, 27)?);
    let real = lat.abs() <= 90.0 && lon.abs() <= 180.0 && (lat != 0.0 || lon != 0.0);
    real.then_some(Position { lat, lon, radius_km: 0.0, altitude_ft: None })
}

/// A message, one bit in each.
struct Bits(Vec<bool>);

impl Bits {
    fn of(line: &str) -> Option<Self> {
        let sentence = line.split_once("!AIVDM,")?.1;
        let (body, sum) = sentence.split_once('*')?;
        let right = format!("AIVDM,{body}").bytes().fold(0, |sum, b| sum ^ b);
        if u8::from_str_radix(sum.get(..2)?, 16) != Ok(right) {
            return None;
        }
        // How many parts there are, which it is, their number and the channel come first.
        let mut parts = body.split(',');
        if parts.next()? != "1" {
            return None;
        }
        let letters = parts.nth(3)?;
        if letters.len() > LONGEST {
            return None;
        }
        let mut bits = Vec::with_capacity(letters.len() * 6);
        for letter in letters.bytes() {
            let value = match letter {
                48..=87 => letter - 48,
                96..=119 => letter - 56,
                _ => return None,
            };
            bits.extend((0..6).rev().map(|i| value >> i & 1 == 1));
        }
        Some(Self(bits))
    }

    fn number(&self, at: usize, len: usize) -> Option<u32> {
        Some(self.0.get(at..at + len)?.iter().fold(0, |n, bit| n << 1 | u32::from(*bit)))
    }

    fn signed(&self, at: usize, len: usize) -> Option<i32> {
        let spare = 32 - len;
        Some(((self.number(at, len)? << spare) as i32) >> spare)
    }

    fn words(&self, at: usize, letters: usize) -> Option<String> {
        let mut text = String::new();
        for i in 0..letters {
            match self.number(at + i * 6, 6)? as u8 {
                0 => break,
                n @ 1..32 => text.push(char::from(n + 64)),
                n => text.push(char::from(n)),
            }
        }
        Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::Payload;

    /// Builds a message from numbers and how many bits each takes.
    fn sent(fields: &[(i64, usize)]) -> String {
        let mut bits: Vec<bool> = fields
            .iter()
            .flat_map(|(n, len)| (0..*len).rev().map(move |i| n.checked_shr(i as u32).unwrap_or(0) & 1 == 1))
            .collect();
        while !bits.len().is_multiple_of(6) {
            bits.push(false);
        }
        let letters: String = bits
            .chunks(6)
            .map(|six| six.iter().fold(0_u8, |n, b| n << 1 | u8::from(*b)))
            .map(|n| char::from(if n < 40 { n + 48 } else { n + 56 }))
            .collect();
        let body = format!("AIVDM,1,1,,A,{letters},0");
        let sum = body.bytes().fold(0, |sum, b| sum ^ b);
        format!("[0.3] AIS>APDW16:{{DA!{body}*{sum:02X}")
    }

    fn letters(text: &str, len: usize) -> Vec<(i64, usize)> {
        (0..len).map(|i| (text.as_bytes().get(i).map_or(0, |b| i64::from(b & 63)), 6)).collect()
    }

    fn parts(reply: Option<Reply>) -> (String, Option<(f64, f64)>) {
        match reply.expect("read").payload {
            Payload::Message { text, position, .. } => (text, position.map(|p| (p.lat, p.lon))),
            other => panic!("{other:?}"),
        }
    }

    fn under_way(id: i64, status: i64, speed: i64, lon: i64) -> String {
        sent(&[
            (1, 6),
            (0, 2),
            (id, 30),
            (status, 4),
            (0, 8),
            (speed, 10),
            (0, 1),
            (lon, 28),
            (30_000_000, 27),
            (900, 12),
            (0, 40),
        ])
    }

    #[test]
    fn a_ship_gets_its_name_once_it_told_it() {
        let mut fleet = Fleet::default();
        let west = -72_600_000;
        assert_eq!(
            parts(fleet.read(&under_way(1_234_567, 0, 123, west))),
            ("Ship 001234567: 12.3 knots east".into(), Some((50.0, -121.0)))
        );
        let mut naming = vec![(5, 6), (0, 2), (1_234_567, 30), (0, 74)];
        naming.extend(letters("TEST SHIP", 20));
        naming.push((0, 70));
        naming.extend(letters("NOWHERE", 20));
        naming.push((0, 2));
        assert_eq!(parts(fleet.read(&sent(&naming))), ("TEST SHIP: bound for NOWHERE".into(), None));
        assert_eq!(parts(fleet.read(&under_way(1_234_567, 1, 0, west))).0, "TEST SHIP: at anchor");
        let Payload::Message { from, .. } = fleet.read(&under_way(1_234_567, 1, 0, west)).expect("read").payload else {
            panic!("a message")
        };
        assert_eq!(from.as_deref(), Some("TEST SHIP 001234567"));
        // 181 degrees east stands for a place that isn't known.
        assert!(fleet.read(&under_way(1_234_567, 0, 0, 181 * 600_000)).is_none());
    }

    #[test]
    fn a_published_example() {
        // From "AIVDM/AIVDO protocol decoding" by Eric S. Raymond.
        let line = "x!AIVDM,1,1,,B,177KQJ5000G?tO`K>RA1wUbN0TKH,0*5C";
        let (text, at) = parts(Fleet::default().read(line));
        let (lat, lon) = at.expect("a place");
        assert_eq!(text, "Ship 477553000: moored");
        assert!((lat - 47.582_833).abs() < 1e-5 && (lon + 122.345_833).abs() < 1e-5, "{lat} {lon}");
    }

    #[test]
    fn nothing_hostile_breaks_it() {
        let whole = under_way(1, 0, 1, 1);
        let mut fleet = Fleet::default();
        for end in 0..whole.len() {
            assert!(fleet.read(&whole[..end]).is_none());
        }
        assert!(fleet.read("!AIVDM,1,1,,A,\u{e9}\u{e9},0*00").is_none());
        // Messages of every kind, cut off anywhere.
        for kind in 0..28 {
            for len in 0..60 {
                let _ = fleet.read(&sent(&[(kind, 6), (0, 2), (-1, 30), (-1, len), (-1, len), (-1, len)]));
            }
        }
        for id in 0..3000 {
            fleet.learn(id, "A".into());
        }
        assert!(fleet.names.len() <= KNOWN && fleet.oldest.len() <= KNOWN);
    }
}
