//! Who a block is about and what it says. Long messages come in several blocks.

use crate::outside::data;
use std::collections::VecDeque;

const STX: u8 = 0x02;
const ETB: u8 = 0x17;
/// Messages of which more is to come. Few are ever on the way at once.
const OPEN: usize = 16;
/// Longer ones are told in their blocks only.
const LONGEST: usize = 1000;
/// Seconds until the rest must have come.
const DOWN_S: u64 = 660;
const UP_S: u64 = 90;

#[derive(Debug, PartialEq)]
pub struct Told {
    pub craft: Option<String>,
    pub flight: Option<String>,
    pub says: Option<String>,
}

#[derive(Default)]
pub struct Parts(VecDeque<Open>);

struct Open {
    whose: Vec<u8>,
    next: u8,
    until: u64,
    text: Vec<u8>,
}

fn words(text: &[u8]) -> Option<String> {
    Some(data::line(&String::from_utf8_lossy(text), LONGEST)).filter(|s| !s.is_empty())
}

/// The first `n` letters, and the rest.
fn cut(text: &[u8], n: usize) -> (&[u8], &[u8]) {
    text.split_at_checked(n).unwrap_or((&[], text))
}

/// Without the marks for the box on board that is meant.
fn inner(text: &[u8], down: bool) -> &[u8] {
    let rest = match text {
        [b'#', _, _, b'B', rest @ ..] if down => rest,
        [b'-', b' ', b'#', _, _, rest @ ..] if !down => rest,
        _ => return text,
    };
    if let [b'/', _, _, b' ', rest @ ..] = rest { rest } else { rest }
}

impl Parts {
    /// `letters` are those from after SOH to ETX or ETB. `now` is in seconds.
    pub fn join(&mut self, letters: &[u8], now: u64) -> Option<Told> {
        let ([_, craft @ .., _, l1, l2, number], rest) = letters.split_first_chunk::<12>()?;
        let (last, text) = rest.split_last()?;
        let text = text.strip_prefix(&[STX]).unwrap_or(text);
        // Aircraft count their blocks with digits, the ground with letters.
        let down = number.is_ascii_digit();
        let (count, text) = if down { cut(text, 4) } else { (&[][..], text) };
        let (flight, text) = if down { cut(text, 6) } else { (&[][..], text) };
        let text = if [*l1, *l2] == *b"H1" { inner(text, down) } else { text };

        let whose = [&craft[..], &[*l1, *l2], count.get(..3).unwrap_or(&[])].concat();
        let part = if down { count.last().copied().unwrap_or(0) } else { *number };
        let whole = self.add(whose, part, down, *last == ETB, text, now);
        let craft = data::registration(&String::from_utf8_lossy(craft));
        Some(Told { craft, flight: words(flight), says: words(whole.as_deref().unwrap_or(text)) })
    }

    /// The whole text, when this was the last of several blocks and none is missing.
    fn add(&mut self, whose: Vec<u8>, part: u8, down: bool, more: bool, text: &[u8], now: u64) -> Option<Vec<u8>> {
        self.0.retain(|open| open.until >= now);
        let known = self.0.iter().position(|open| open.whose == whose && open.next == part);
        let mut open = match known.and_then(|n| self.0.remove(n)) {
            Some(open) => open,
            None if !more || (down && part != b'A') => return None,
            None => {
                // The first block once more means that the message starts anew.
                self.0.retain(|open| open.whose != whose);
                Open { whose, next: part, until: 0, text: Vec::new() }
            }
        };
        open.text.extend(text);
        if !more {
            return (open.text.len() <= LONGEST).then_some(open.text);
        }
        if open.text.len() <= LONGEST {
            open.next = if part == b'Z' && !down { b'A' } else { part.wrapping_add(1) };
            open.until = now + if down { DOWN_S } else { UP_S };
            if self.0.len() == OPEN {
                self.0.pop_front();
            }
            self.0.push_back(open);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(who: &str, text: &str, more: bool) -> Vec<u8> {
        let mut out = who.as_bytes().to_vec();
        out.extend(text.bytes());
        out.push(if more { ETB } else { 0x03 });
        out
    }

    fn told(parts: &mut Parts, now: u64, who: &str, text: &str, more: bool) -> (String, String, String) {
        let t = parts.join(&block(who, text, more), now).expect("long enough");
        (t.craft.unwrap_or_default(), t.flight.unwrap_or_default(), t.says.unwrap_or_default())
    }

    fn is(craft: &str, flight: &str, says: &str) -> (String, String, String) {
        (craft.into(), flight.into(), says.into())
    }

    // Made-up aircraft throughout.
    #[test]
    fn who_and_what() {
        let mut parts = Parts::default();
        let mut one = |who: &str, text: &str| told(&mut parts, 0, who, text, false);
        assert_eq!(
            one("2.N00XX \u{15}801", "\u{2}M01AXX0001ON TIME\r\n GATE 5"),
            is("N00XX", "XX0001", "ON TIME GATE 5")
        );
        assert_eq!(one("2.N00XX \u{15}80A", "\u{2}GATE 5"), is("N00XX", "", "GATE 5"));
        assert_eq!(one("2.N00XX \u{15}H11", "\u{2}M01AXX0001#DFB/B6 HELLO"), is("N00XX", "XX0001", "HELLO"));
        assert_eq!(one("2.N00XX \u{15}H1A", "\u{2}- #MDHELLO"), is("N00XX", "", "HELLO"));
        assert_eq!(one("2.N00XX \u{15}H1A", "\u{2}#MDHELLO"), is("N00XX", "", "#MDHELLO"));
        assert_eq!(one("2.N00XX \u{15}801", "\u{2}M01AXX0001#DFBHELLO"), is("N00XX", "XX0001", "#DFBHELLO"));
        // Only says "received".
        assert_eq!(one("2.N00XX A_\u{7f}1", ""), is("N00XX", "", ""));
        assert_eq!(one("2.N00XX \u{15}801", "\u{2}M01"), is("N00XX", "", "M01"));
        assert_eq!(one("2\0\0\0\0\0\0\0\u{15}SQ\0", "\u{2}02X"), is("", "", "02X"));
        assert!(parts.join(b"short", 0).is_none() && parts.join(b"", 0).is_none());
    }

    #[test]
    fn long_messages_are_put_together() {
        let (a, b) = ("2.N00XX \u{15}H11", "2.N00YY \u{15}H11");
        let mut parts = Parts::default();
        let mut one = |now, who, text, more| told(&mut parts, now, who, text, more).2;
        assert_eq!(one(0, a, "\u{2}M01AXX0001ONE ", true), "ONE");
        assert_eq!(one(1, b, "\u{2}M01AXX0002UNO ", true), "UNO");
        assert_eq!(one(2, a, "\u{2}M01BXX0001TWO ", true), "TWO");
        // Sent once more, because nobody said it had arrived.
        assert_eq!(one(3, a, "\u{2}M01BXX0001TWO ", true), "TWO");
        assert_eq!(one(4, b, "\u{2}M01BXX0002DOS", false), "UNO DOS");
        assert_eq!(one(5, a, "\u{2}M01CXX0001THREE", false), "ONE TWO THREE");
        assert_eq!(one(6, a, "\u{2}M01CXX0001THREE", false), "THREE");
        // One is missing, or it took too long.
        assert_eq!(one(7, a, "\u{2}M02AXX0001ONE ", true), "ONE");
        assert_eq!(one(8, a, "\u{2}M02CXX0001THREE", false), "THREE");
        assert_eq!(one(9 + DOWN_S, a, "\u{2}M02BXX0001TWO", false), "TWO");
        // From the ground.
        assert_eq!(one(900, "2.N00XX \u{15}80X", "\u{2}ONE ", true), "ONE");
        assert_eq!(one(901, "2.N00XX \u{15}80Y", "\u{2}TWO ", true), "TWO");
        assert_eq!(one(902, "2.N00XX \u{15}80Z", "\u{2}THREE ", true), "THREE");
        assert_eq!(one(903, "2.N00XX \u{15}80A", "\u{2}FOUR", false), "ONE TWO THREE FOUR");
    }

    #[test]
    fn it_never_keeps_much() {
        let mut parts = Parts::default();
        for n in 0..5000u32 {
            let who = format!("2.N{:04} \u{15}H11", n % 50);
            told(
                &mut parts,
                u64::from(n / 100),
                &who,
                &format!("\u{2}M01{}XX0001{}", char::from(b'A' + (n / 50 % 20) as u8), "X".repeat(210)),
                true,
            );
            assert!(parts.0.len() <= OPEN && parts.0.iter().all(|open| open.text.len() <= LONGEST));
        }
    }
}
