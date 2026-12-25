//! Understands the short messages of FT8, FT4 and WSPR: who, to whom, where.

use cq_proto::decoder::{Payload, Position};

/// Longest message that can really be sent; anything longer is not one.
const LONGEST: usize = 60;

/// A finished message with what can be read from it. Nothing is guessed: free
/// text gives neither names nor a place.
pub fn payload(text: &str) -> Option<Payload> {
    let text = text.trim();
    if text.is_empty() || text.len() > LONGEST || text.chars().any(char::is_control) {
        return None;
    }
    // Any 71 bits are such a message, so it is nearly always noise that passed the check.
    if text.len() > 14 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let (from, to, grid) = read(text);
    let position = if from.is_some() { grid.and_then(place) } else { None };
    Some(Payload::Message { text: text.to_owned(), from, to, position })
}

fn read(text: &str) -> (Option<String>, Option<String>, Option<&str>) {
    let words: Vec<&str> = text.split_whitespace().collect();
    // "K1ABC RR73; W9XYZ <DX1A> -08": one station answering two at once.
    if let [first, "RR73;", _, from, _] = words[..] {
        return (call(from), call(first), None);
    }
    let last = words.last().copied().filter(|w| is_grid(w));
    if words[0] == "CQ" {
        // The word after CQ may say who is wanted: DX, POTA, 040, EU.
        let from = words[1..].iter().take(2).position(|w| call(w).is_some());
        return match from {
            Some(i) if words.len() <= i + 3 => (call(words[i + 1]), None, last.filter(|_| words.len() == i + 3)),
            _ => (None, None, None),
        };
    }
    if words.len() < 2 || !is_station(words[0]) || !is_station(words[1]) {
        return (None, None, None);
    }
    (call(words[1]), call(words[0]), last.filter(|_| words.len() > 2))
}

/// Also accepts a call sign that was sent shortened and not recognized: `<...>`.
fn is_station(word: &str) -> bool {
    word == "<...>" || call(word).is_some()
}

/// The call sign in a word, if it is one, without the brackets of a shortened one.
pub fn call(word: &str) -> Option<String> {
    let word = word.strip_prefix('<').and_then(|w| w.strip_suffix('>')).unwrap_or(word);
    let known = (3..=13).contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'/')
        && word.split('/').any(is_plain_call);
    known.then(|| word.to_owned())
}

/// Prefix with a letter, a digit, then one to four letters.
fn is_plain_call(word: &str) -> bool {
    let Some(digit) = word.rfind(|c: char| c.is_ascii_digit()) else { return false };
    let (prefix, suffix) = (&word[..digit], &word[digit + 1..]);
    (1..=3).contains(&prefix.len()) && prefix.bytes().any(|b| b.is_ascii_uppercase()) && (1..=4).contains(&suffix.len())
}

fn is_grid(word: &str) -> bool {
    let b = word.as_bytes();
    let pair = |i: usize, low: u8, high: u8| b[i..i + 2].iter().all(|x| (low..=high).contains(&x.to_ascii_uppercase()));
    // RR73 has the form of a square but always means "received, goodbye".
    word != "RR73"
        && matches!(b.len(), 4 | 6)
        && pair(0, b'A', b'R')
        && pair(2, b'0', b'9')
        && (b.len() == 4 || pair(4, b'A', b'X'))
}

/// Middle of a Maidenhead grid square and the distance to its corners.
fn place(grid: &str) -> Option<Position> {
    if !is_grid(grid) {
        return None;
    }
    let grid = grid.to_ascii_uppercase();
    let b = grid.as_bytes();
    let n = |i: usize, base: u8| f64::from(b[i] - base);
    let mut lon = n(0, b'A') * 20.0 + n(2, b'0') * 2.0 - 180.0;
    let mut lat = n(1, b'A') * 10.0 + n(3, b'0') - 90.0;
    let (mut wide, mut high) = (2.0, 1.0);
    if b.len() == 6 {
        (wide, high) = (wide / 24.0, high / 24.0);
        lon += n(4, b'A') * wide;
        lat += n(5, b'A') * high;
    }
    lon += wide / 2.0;
    lat += high / 2.0;
    const KM_PER_DEGREE: f64 = 111.2;
    let radius = (wide / 2.0 * lat.to_radians().cos()).hypot(high / 2.0) * KM_PER_DEGREE;
    Some(Position { lat, lon, radius_km: radius as f32, altitude_ft: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    type Parts = (Option<String>, Option<String>, Option<(f64, f64)>);

    fn parts(text: &str) -> Parts {
        match payload(text) {
            Some(Payload::Message { from, to, position, .. }) => (from, to, position.map(|p| (p.lat, p.lon))),
            other => panic!("{other:?}"),
        }
    }

    fn expect(from: &str, to: &str, at: Option<(f64, f64)>) -> Parts {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        (some(from), some(to), at)
    }

    // Example call signs from the WSJT-X manual, which belong to nobody.
    #[test]
    fn reads_the_usual_messages() {
        let fn42 = Some((42.5, -71.0));
        assert_eq!(parts("CQ K1ABC FN42"), expect("K1ABC", "", fn42));
        assert_eq!(parts("CQ DX K1ABC FN42"), expect("K1ABC", "", fn42));
        assert_eq!(parts("CQ 040 K1ABC FN42"), expect("K1ABC", "", fn42));
        assert_eq!(parts("CQ PJ4/K1ABC"), expect("PJ4/K1ABC", "", None));
        assert_eq!(parts("K1ABC W9XYZ EN37"), expect("W9XYZ", "K1ABC", Some((47.5, -93.0))));
        assert_eq!(parts("K1ABC W9XYZ R FN42"), expect("W9XYZ", "K1ABC", fn42));
        assert_eq!(parts("K1ABC W9XYZ -11"), expect("W9XYZ", "K1ABC", None));
        assert_eq!(parts("W9XYZ K1ABC RR73"), expect("K1ABC", "W9XYZ", None));
        assert_eq!(parts("<...> K1ABC RR73"), expect("K1ABC", "", None));
        assert_eq!(parts("<PJ4/K1ABC> W9XYZ"), expect("W9XYZ", "PJ4/K1ABC", None));
        assert_eq!(parts("K1ABC RR73; W9XYZ <KH1/KH7Z> -08"), expect("KH1/KH7Z", "K1ABC", None));
    }

    #[test]
    fn free_text_names_nobody() {
        for text in ["TNX BOB 73 GL", "HELLO WORLD", "CQ", "CQ CQ", "<...> <...> FN42", "73"] {
            assert_eq!(parts(text), expect("", "", None), "{text}");
        }
        assert_eq!(payload("  "), None);
        assert_eq!(payload("0123456789ABCDEF01"), None);
        assert_eq!(payload(&"A".repeat(100)), None);
        assert_eq!(payload("bad\u{1b}[31m"), None);
    }

    #[test]
    fn places_grid_squares() {
        let p = place("FN42").expect("valid");
        assert!((98.0..100.0).contains(&p.radius_km));
        let p = place("FN42ll").expect("valid");
        assert!((p.lat - 42.479).abs() < 0.001 && (p.lon + 71.042).abs() < 0.001);
        assert!(p.radius_km < 5.0);
        assert!(place("ZZ99").is_none() && place("RR73").is_none());
    }
}
