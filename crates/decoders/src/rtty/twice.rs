//! Teletype of the maritime service: no start and stop bits, but a check in
//! every character, and everything is sent twice, the second time four
//! characters after the first. SITOR-B carries letters, NAVTEX among them, and
//! digital selective calling (DSC) numbers.

use crate::history::History;
use std::collections::VecDeque;

/// Evidence beyond this counts as certain.
const CERTAIN: f32 = 5.0;
/// From a character to its copy, in characters.
const APART: usize = 5;
/// A character is judged by so many before it and after it.
const JUDGED: usize = 8;
/// How well characters fit when there really are some. Noise reaches 0.6 on average.
const GOOD: f32 = 0.89;
/// Calls are short and end with a check of their own, so less will do.
const GOOD_FOR_CALLS: f32 = 0.72;
/// But of the many places that are not believed, one may pass the check by accident.
const GOOD_ANYWHERE: f32 = 0.93;
/// One that fits worse is left out even in good company.
const DOUBTFUL: f32 = 0.55;
/// Change over to another way to read only for a clear reason.
const BETTER: f32 = 0.02;

/// What the characters mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meaning {
    Letters,
    Calls,
}

pub struct Framer {
    meaning: Meaning,
    per_bit: usize,
    /// Bits in a character.
    len: usize,
    /// Every character there is, as its bits (first bit lowest) and its number.
    codes: Vec<(u16, u8)>,
    soft: History<f32>,
    /// For each way to divide the samples into bits, what is read at each place
    /// a character may begin within two characters.
    ways: Vec<Way>,
    /// The way and place that are believed.
    best: (usize, usize),
    /// Characters to pass on, by where they begin.
    out: VecDeque<(usize, Option<u8>)>,
    /// Where the last of them began.
    last: usize,
    letters: Letters,
    /// The latest numbers, by where they begin.
    numbers: VecDeque<(usize, u8)>,
    /// Whole calls to pass on, by where they begin, and the last one passed on.
    calls: Vec<(usize, String)>,
    told: Option<(usize, String)>,
}

#[derive(Clone, Default)]
struct Way {
    bits: VecDeque<f32>,
    count: usize,
    places: Vec<Place>,
}

#[derive(Clone, Default)]
struct Place {
    /// Position, number and fit of the latest characters.
    read: VecDeque<(usize, u8, f32)>,
    /// How well they fit on average.
    fit: f32,
}

impl Framer {
    pub fn new(per_bit: f32, meaning: Meaning) -> Self {
        let per_bit = per_bit.round() as usize;
        let (len, codes) = match meaning {
            Meaning::Letters => (7, LETTERS.iter().map(|(code, ..)| (u16::from(*code), *code)).collect()),
            Meaning::Calls => (10, (0..128).map(|n| (call_code(n), n)).collect()),
        };
        Self {
            meaning,
            per_bit,
            len,
            codes,
            soft: History::new(),
            ways: vec![Way { places: vec![Place::default(); 2 * len], ..Way::default() }; per_bit],
            best: (0, 0),
            out: VecDeque::new(),
            last: 0,
            letters: Letters::default(),
            numbers: VecDeque::new(),
            calls: Vec::new(),
            told: None,
        }
    }

    pub fn push(&mut self, bit: f32) {
        self.soft.push(bit.clamp(-CERTAIN, CERTAIN) / CERTAIN);
        let end = self.soft.end();
        if end < self.per_bit {
            return;
        }
        let sum = self.soft.slice(end - self.per_bit, end).iter().sum::<f32>() / self.per_bit as f32;
        self.soft.forget_before(end - self.per_bit);
        let phase = end % self.per_bit;
        self.bit(phase, sum, end);
    }

    fn bit(&mut self, phase: usize, bit: f32, end: usize) {
        let (len, whole) = (self.len, (APART + 1) * self.len);
        let way = &mut self.ways[phase];
        way.bits.push_back(bit);
        way.count += 1;
        if way.bits.len() > whole {
            way.bits.pop_front();
        }
        if way.bits.len() < whole {
            return;
        }
        // The first and the second time together.
        let pair = |i: usize| (way.bits[i], way.bits[whole - len + i]);
        let both: Vec<f32> = (0..len).map(|i| pair(i).0 + pair(i).1).collect();
        // Where the two disagree they cancel out, which noise does half the time.
        let most = (0..len).map(|i| pair(i).0.abs() + pair(i).1.abs()).sum::<f32>().max(1e-6);
        let fit = |code: u16| -> f32 {
            both.iter().enumerate().map(|(i, b)| if code >> i & 1 == 1 { *b } else { -*b }).sum::<f32>() / most
        };
        let all = self.codes.iter().map(|(code, number)| (fit(*code), *number));
        let (fit, number) = all.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default();
        let n = way.count % (2 * len);
        let place = &mut way.places[n];
        place.read.push_back((end.saturating_sub(whole * self.per_bit), number, fit));
        let kept = if self.meaning == Meaning::Calls { LONGEST_CALL } else { 2 * JUDGED };
        if place.read.len() > kept {
            place.read.pop_front();
        }
        place.fit = place.read.iter().rev().take(2 * JUDGED).map(|r| r.2).sum::<f32>() / (2 * JUDGED) as f32;
        // A call is short, and what comes before it fits many places alike, so
        // it may be over before the right place is believed.
        let call = if self.meaning == Meaning::Calls { place.call() } else { None };
        if place.fit > self.believed().fit + BETTER {
            self.best = (phase, n);
        }
        if (phase, n) == self.best {
            self.pass_on();
        }
        if let Some((pos, text)) = call {
            self.call(pos, text);
        }
    }

    /// The places beside the right one read the same call.
    fn call(&mut self, pos: usize, text: String) {
        if self.told.as_ref().is_none_or(|(p, t)| *t != text || pos.abs_diff(*p) > 4 * self.len * self.per_bit) {
            self.told = Some((pos, text.clone()));
            self.calls.push((pos, text));
        }
    }

    fn believed(&self) -> &Place {
        &self.ways[self.best.0].places[self.best.1]
    }

    /// Everything read this way whose neighbors on both sides are known.
    fn pass_on(&mut self) {
        let read = &self.ways[self.best.0].places[self.best.1].read;
        let Some(older) = read.len().checked_sub(2 * JUDGED) else { return };
        let read = || read.iter().skip(older);
        let (good, doubtful) = match self.meaning {
            Meaning::Letters => (GOOD, DOUBTFUL),
            Meaning::Calls => (GOOD_FOR_CALLS, 0.0),
        };
        let mean = |from: usize| read().skip(from).take(JUDGED).map(|r| r.2).sum::<f32>() / JUDGED as f32;
        // Just after changing over, some that were missed before are still here.
        for (i, (pos, number, fit)) in read().enumerate().take(JUDGED) {
            if *pos < self.last + self.len * self.per_bit && self.last > 0 {
                continue;
            }
            let fits = mean(i).max(mean(i.saturating_sub(JUDGED - 1))) >= good;
            self.last = *pos;
            self.out.push_back((*pos, (fits && *fit > doubtful).then_some(*number)));
        }
    }

    pub fn quality(&self) -> f32 {
        // Noise is 0, all well is 1, as for the other kind of teletype.
        ((self.believed().fit - 0.55) / 0.45).clamp(0.0, 1.0)
    }

    pub fn take(&mut self, wanted: bool) -> Vec<(usize, char)> {
        // Upside down every number is still a number, so only a complete call
        // tells which way is right.
        if self.meaning == Meaning::Calls {
            for (pos, number) in std::mem::take(&mut self.out) {
                let Some(number) = number else {
                    self.numbers.clear();
                    continue;
                };
                self.numbers.push_back((pos, number));
                if self.numbers.len() > LONGEST_CALL {
                    self.numbers.pop_front();
                }
                let all: Vec<u8> = self.numbers.iter().map(|n| n.1).collect();
                if let Some((first, text)) = call(&all) {
                    self.call(self.numbers[first].0, text);
                }
            }
            let calls = self.calls.drain(..);
            return calls.flat_map(|(pos, call)| call.chars().map(|c| (pos, c)).collect::<Vec<_>>()).collect();
        }
        let mut text = Vec::new();
        for (pos, number) in self.out.drain(..) {
            let Some(number) = number else {
                self.letters = Letters::default();
                continue;
            };
            text.extend(self.letters.read(number).map(|c| (pos, c)));
        }
        if wanted { text } else { Vec::new() }
    }
}

/// The bits first, then the letter and the figure they stand for. Four of the seven are always set.
const LETTERS: [(u8, char, char); 35] = [
    (0x47, 'A', '-'),
    (0x72, 'B', '?'),
    (0x1D, 'C', ':'),
    (0x53, 'D', '$'),
    (0x56, 'E', '3'),
    (0x1B, 'F', '!'),
    (0x35, 'G', '&'),
    (0x69, 'H', '#'),
    (0x4D, 'I', '8'),
    (0x17, 'J', '\''),
    (0x1E, 'K', '('),
    (0x65, 'L', ')'),
    (0x39, 'M', '.'),
    (0x59, 'N', ','),
    (0x71, 'O', '9'),
    (0x2D, 'P', '0'),
    (0x2E, 'Q', '1'),
    (0x55, 'R', '4'),
    (0x4B, 'S', '\''),
    (0x74, 'T', '5'),
    (0x4E, 'U', '7'),
    (0x3C, 'V', '='),
    (0x27, 'W', '2'),
    (0x3A, 'X', '/'),
    (0x2B, 'Y', '6'),
    (0x63, 'Z', '+'),
    (0x5C, ' ', ' '),
    (0x6C, '\n', '\n'),
    // No sign: carriage return, to letters, to figures, blank, and three to keep in step.
    (0x78, '\0', '\0'),
    (0x5A, '\0', '\0'),
    (0x36, '\0', '\0'),
    (0x6A, '\0', '\0'),
    (0x0F, '\0', '\0'),
    (0x33, '\0', '\0'),
    (0x66, '\0', '\0'),
];
const TO_LETTERS: u8 = 0x5A;
const TO_FIGURES: u8 = 0x36;

#[derive(Default)]
struct Letters {
    figures: bool,
}

impl Letters {
    fn read(&mut self, code: u8) -> Option<char> {
        match code {
            TO_LETTERS => self.figures = false,
            TO_FIGURES => self.figures = true,
            _ => {}
        }
        let (_, letter, figure) = LETTERS.iter().find(|(c, ..)| *c == code)?;
        Some(if self.figures { *figure } else { *letter }).filter(|c| *c != '\0')
    }
}

/// Seven bits of a number, then how many of them are zero, highest bit first.
fn call_code(n: u8) -> u16 {
    let zeros = 7 - n.count_ones() as u16;
    let check = (zeros >> 2 & 1) | (zeros >> 1 & 1) << 1 | (zeros & 1) << 2;
    u16::from(n) | check << 7
}

/// The longest call that makes sense, in numbers.
const LONGEST_CALL: usize = 42;

impl Place {
    /// The call that ends with the latest number, and where it begins.
    fn call(&self) -> Option<(usize, String)> {
        let numbers: Vec<u8> = self.read.iter().map(|r| r.1).collect();
        let (first, text) = call(&numbers)?;
        let fit = self.read.iter().skip(first).map(|r| r.2).sum::<f32>() / (self.read.len() - first) as f32;
        (fit > GOOD_ANYWHERE).then(|| (self.read[first].0, text))
    }
}

/// Finds a call at the end of these: its kind twice, whom, why, by whom, more,
/// an end sign and a check.
fn call(numbers: &[u8]) -> Option<(usize, String)> {
    let (check, call) = numbers.split_last()?;
    if !matches!(call.last()?, 117 | 122 | 127) {
        return None;
    }
    // What comes before a call may look like the beginning of one, so the check decides.
    (0..call.len().saturating_sub(4)).rev().find_map(|first| {
        let call = &call[first..];
        let begins = call[0] == call[1] && kind(call[0]).is_some();
        let right = begins && call[1..].iter().fold(0, |all, n| all ^ n) == *check;
        if right { told(&call[1..call.len() - 1]).map(|text| (first, text)) } else { None }
    })
}

fn kind(n: u8) -> Option<&'static str> {
    Some(match n {
        102 => "Call to an area",
        112 => "Distress call",
        114 => "Call to a group",
        116 => "Call to all ships",
        120 => "Call",
        123 => "Telephone call",
        _ => return None,
    })
}

/// In words, or None when it names nobody.
fn told(call: &[u8]) -> Option<String> {
    let what = kind(call[0]).unwrap_or("Call");
    let station = |digits: &[u8]| digits.iter().map(|n| format!("{n:02}")).collect::<String>()[..9].to_owned();
    let why = |n: u8| {
        Some(match n {
            100 => ", routine",
            106 => "",
            108 => ", safety",
            110 => ", urgent",
            112 => ", distress",
            _ => return None,
        })
    };
    let pairs = |from: usize| call.get(from..from + 5).filter(|d| d.iter().all(|n| *n < 100)).map(station);
    let text = match call[0] {
        112 => format!("{what} from {}", pairs(1)?),
        116 => format!("{what} from {}{}", pairs(2)?, why(call[1])?),
        102 => format!("{what} from {}{}", pairs(7)?, why(call[6])?),
        _ => format!("{what} from {} to {}{}", pairs(7)?, pairs(1)?, why(call[6])?),
    };
    Some(text + "\n")
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// The bits of a stretch of characters, each sent twice.
    fn twice(numbers: &[u8], lead: [u8; 2], tail: u8, code: impl Fn(u8) -> u16, len: usize) -> Vec<bool> {
        // The copies fill every second place, five places behind.
        let mut places = Vec::new();
        for i in 0..numbers.len() + 6 {
            places.push(numbers.get(i).copied().unwrap_or(tail));
            places.push(i.checked_sub(2).map_or(lead[1], |k| numbers.get(k).copied().unwrap_or(tail)));
        }
        places.iter().flat_map(|n| (0..len).map(|k| code(*n) >> k & 1 == 1).collect::<Vec<_>>()).collect()
    }

    pub fn letters(text: &str) -> Vec<bool> {
        let mut codes = [0x0F; 12].to_vec();
        let mut figures = false;
        for c in text.chars() {
            let (code, letter, _) =
                LETTERS.iter().find(|(_, l, f)| *l == c || *f == c && c != '\'').expect("can be sent");
            let plain = c == ' ' || c == '\n';
            if !plain && figures == (*letter == c) {
                figures = !figures;
                codes.push(if figures { TO_FIGURES } else { TO_LETTERS });
            }
            codes.push(*code);
        }
        twice(&codes, [0x0F, 0x66], 0x0F, u16::from, 7)
    }

    pub fn call(numbers: &[u8]) -> Vec<bool> {
        let mut all = [125; 6].to_vec();
        all.push(numbers[0]);
        all.extend(numbers);
        all.push(numbers.iter().fold(0, |x, n| x ^ n));
        twice(&all, [125, 111], 127, call_code, 10)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codes_check_themselves() {
        assert!(LETTERS.iter().all(|(code, ..)| code.count_ones() == 4));
        let mut codes: Vec<u8> = LETTERS.iter().map(|l| l.0).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 35, "all there are with four of seven");
        // From the recommendation: 0 has seven zeros, 127 none.
        assert_eq!((call_code(0) >> 7, call_code(127) >> 7), (0b111, 0));
    }

    #[test]
    fn calls_are_told_in_words() {
        let ship = [36, 61, 23, 45, 60];
        let coast = [0, 36, 69, 99, 10];
        let mut call = vec![120];
        call.extend(ship);
        call.push(108);
        call.extend(coast);
        call.extend([118, 126, 126, 126, 126, 126, 126, 126, 117]);
        let check = call.iter().fold(0, |x, n| x ^ n);
        // As noise that looks like the beginning of another call, and then the call.
        let mut all = vec![123, 123, 112, 120];
        all.extend(&call);
        all.push(check);
        assert_eq!(super::call(&all), Some((3, "Call from 003669991 to 366123456, safety\n".into())));
        *all.last_mut().expect("a check") ^= 1;
        assert_eq!(super::call(&all), None, "damaged");
    }
}
