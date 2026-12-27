//! Reads APRS packets as Dire Wolf prints them: who, where, and what they say.

use crate::host::Reply;
use cq_proto::decoder::Position;

/// `[0.2] K1ABC-9>APRS,WIDE1-1:!4230.00N/07100.00W>on the way`
pub fn read(line: &str) -> Option<Reply> {
    let (_, packet) = line.strip_prefix('[')?.split_once("] ")?;
    let (header, body) = packet.split_once(':')?;
    let (from, path) = header.split_once('>')?;
    let to = path.split(',').next()?;
    let station = |s: &str| (3..=9).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !station(from) {
        return None;
    }
    let body = body.trim_end_matches("<0x0d>").trim_end();
    let found = position(to, body);
    let says = found.as_ref().map_or(body, |(_, rest)| rest.as_str());
    let says: String = tidy(says).chars().take(200).collect();
    let text = if says.is_empty() { from.to_owned() } else { format!("{from}: {says}") };
    Some(super::message(text, Some(from.into()), None, found.map(|(p, _)| p)))
}

/// Dire Wolf writes what can't be printed as `<0x1c>`.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("<0x") {
        out += &rest[..i];
        rest = rest[i..].split_once('>').map_or("", |(_, after)| after);
    }
    (out + rest).trim().to_owned()
}

/// The place and the words after it.
pub fn position(to: &str, body: &str) -> Option<(Position, String)> {
    if !body.is_ascii() {
        return None;
    }
    let after = match body.as_bytes().first()? {
        b'!' | b'=' => &body[1..],
        b'/' | b'@' => body.get(8..)?,
        b'`' | b'\'' => return mic_e(to, &unescape(&body[1..])),
        _ => return None,
    };
    let (lat, lon, rest) = match after.as_bytes().first()? {
        b'0'..=b'9' => plain(after)?,
        // The table its symbol is from. Anything else is no place, such as `!!` of a weather station.
        b'/' | b'\\' | b'A'..=b'Z' | b'a'..=b'j' => packed(after)?,
        _ => return None,
    };
    let altitude_ft = rest.split_once("/A=").and_then(|(_, a)| a.get(..6)?.parse().ok());
    Some((point(lat, lon, altitude_ft)?, rest.to_owned()))
}

fn point(lat: f64, lon: f64, altitude_ft: Option<i32>) -> Option<Position> {
    let real = lat.abs() <= 90.0 && lon.abs() <= 180.0 && (lat != 0.0 || lon != 0.0);
    real.then_some(Position { lat, lon, radius_km: 0.0, altitude_ft })
}

/// `4230.00N/07100.00W>`, where blanks hide the exact place.
fn plain(s: &str) -> Option<(f64, f64, &str)> {
    let (lat, lon) = (s.get(..8)?, s.get(9..18)?);
    let degrees = |s: &str, digits: usize| {
        let number = s[..s.len() - 1].replace(' ', "5");
        let value = number[..digits].parse::<f64>().ok()? + number[digits..].parse::<f64>().ok()? / 60.0;
        match s.as_bytes()[s.len() - 1] {
            b'N' | b'E' => Some(value),
            b'S' | b'W' => Some(-value),
            _ => None,
        }
    };
    Some((degrees(lat, 2)?, degrees(lon, 3)?, s.get(19..)?))
}

/// `/5L!!<*e7>7P[`: four base-91 digits each.
fn packed(s: &str) -> Option<(f64, f64, &str)> {
    let number =
        |s: &str| s.bytes().try_fold(0.0, |n, b| (33..=124).contains(&b).then(|| n * 91.0 + f64::from(b - 33)));
    let (lat, lon) = (number(s.get(1..5)?)?, number(s.get(5..9)?)?);
    Some((90.0 - lat / 380_926.0, -180.0 + lon / 190_463.0, s.get(13..)?))
}

fn unescape(s: &str) -> Vec<u8> {
    let (mut out, mut rest) = (Vec::new(), s);
    while let Some(c) = rest.bytes().next() {
        let code = rest.strip_prefix("<0x").and_then(|r| r.split_once('>')).filter(|(hex, _)| hex.len() == 2);
        if let Some((hex, after)) = code
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            rest = after;
        } else {
            out.push(c);
            rest = &rest[1..];
        }
    }
    out
}

/// Mic-E hides the latitude in the address a packet is sent to.
fn mic_e(to: &str, body: &[u8]) -> Option<(Position, String)> {
    let to: &[u8; 6] = to.as_bytes().get(..6)?.try_into().ok()?;
    let mut digits = [0.0; 6];
    for (d, c) in digits.iter_mut().zip(to) {
        *d = f64::from(match c {
            b'0'..=b'9' => c - b'0',
            b'A'..=b'J' => c - b'A',
            b'P'..=b'Y' => c - b'P',
            // Left blank on purpose; the middle is as good as any.
            b'K' | b'L' | b'Z' => 5,
            _ => return None,
        });
    }
    let high = |i: usize| to[i] >= b'P';
    let lat =
        digits[0] * 10.0 + digits[1] + (digits[2] * 10.0 + digits[3] + digits[4] / 10.0 + digits[5] / 100.0) / 60.0;
    let take = |i: usize| body.get(i).and_then(|b| b.checked_sub(28)).map(f64::from);
    let mut degrees = take(0)? + if high(4) { 100.0 } else { 0.0 };
    if (180.0..190.0).contains(&degrees) {
        degrees -= 80.0;
    } else if (190.0..200.0).contains(&degrees) {
        degrees -= 190.0;
    }
    let minutes = take(1)?;
    let minutes = if minutes >= 60.0 { minutes - 60.0 } else { minutes };
    let lon = degrees + (minutes + take(2)? / 100.0) / 60.0;
    let place = point(if high(3) { lat } else { -lat }, if high(5) { -lon } else { lon }, None)?;
    // Behind the symbol there may be a mark for the kind of radio and a height.
    let words = String::from_utf8_lossy(body.get(8..)?).into_owned();
    let words = words.trim_start_matches(['`', '\'', '>', ']', '[', '"']);
    let words = match words.find('}') {
        Some(3) => &words[4..],
        _ => words,
    };
    Some((place, words.chars().filter(|c| !c.is_control()).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::Payload;

    fn parts(line: &str) -> (String, Option<(f64, f64)>) {
        let Some(Reply { payload: Payload::Message { text, position, .. }, .. }) = read(line) else {
            panic!("not read: {line}")
        };
        (text, position.map(|p| ((p.lat * 1000.0).round() / 1000.0, (p.lon * 1000.0).round() / 1000.0)))
    }

    // Positions from the examples in the APRS specification.
    #[test]
    fn reads_every_way_to_give_a_place() {
        let at = Some((49.058, -72.029));
        assert_eq!(
            parts("[0.2] K1ABC>APRS,WIDE1-1:!4903.50N/07201.75W-Test /A=001234"),
            ("K1ABC: Test /A=001234".into(), at)
        );
        assert_eq!(parts("[0] K1ABC-9>APRS:@092345z4903.50N/07201.75W>Test1234"), ("K1ABC-9: Test1234".into(), at));
        assert_eq!(parts("[0] K1ABC>APRS:=/5L!!<*e7>7P[ok"), ("K1ABC: ok".into(), Some((49.5, -72.75))));
        let (text, place) = parts("[0] K1ABC-1>S32U6T,WIDE1-1:`(_fn\"Oj/]Hello=");
        assert_eq!((text.as_str(), place), ("K1ABC-1: Hello=", Some((33.427, -12.129))));
    }

    #[test]
    fn raw_weather_is_no_place() {
        let raw = "!!006B00C8026F00000032280102D7----03E9000A00320000";
        assert_eq!(parts(&format!("[0] K1ABC>APRS:{raw}")), (format!("K1ABC: {raw}"), None));
        for table in ['/', '\\', 'A', 'j'] {
            assert_eq!(parts(&format!("[0] K1ABC>APRS:!{table}5L!!<*e7>7P[ok")).1, Some((49.5, -72.75)), "{table}");
        }
    }

    #[test]
    fn everything_else_is_words_or_nothing() {
        assert_eq!(parts("[0] K1ABC>APRS:>Monitoring<0x0d>"), ("K1ABC: >Monitoring".into(), None));
        assert_eq!(parts("[0] K1ABC>APRS:!49é3.50N/07201.75W-"), ("K1ABC: !49é3.50N/07201.75W-".into(), None));
        for line in ["", "Dire Wolf version 1.6", "[0] hello", "[0] no spaces here>X:hm", "[0] K1ABC>APRS:"] {
            let _ = read(line);
        }
        assert!(read("Dire Wolf: version 1.6").is_none());
        // Cut off in every possible place, nothing may go wrong.
        for whole in [
            "[0] K1ABC>S32U6T:`(_fn\"Oj/]Hello",
            "[0] K1ABC>APRS:@092345z4903.50N/07201.75W>x",
            "[0] K1ABC>A:=/5L!!<*e7>7P[",
        ] {
            for end in 0..whole.len() {
                let _ = read(&whole[..end]);
            }
        }
    }
}
