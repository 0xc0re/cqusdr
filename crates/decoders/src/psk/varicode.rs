//! The PSK31 alphabet, as published by Peter Martinez G3PLX. Common letters
//! are short; two zeros in a row end a character and never occur inside one.

#[rustfmt::skip]
const CODES: [&str; 128] = [
    "1010101011", "1011011011", "1011101101", "1101110111", "1011101011", "1101011111", "1011101111", "1011111101",
    "1011111111", "11101111", "11101", "1101101111", "1011011101", "11111", "1101110101", "1110101011",
    "1011110111", "1011110101", "1110101101", "1110101111", "1101011011", "1101101011", "1101101101", "1101010111",
    "1101111011", "1101111101", "1110110111", "1101010101", "1101011101", "1110111011", "1011111011", "1101111111",
    // space ! " # $ % & '
    "1", "111111111", "101011111", "111110101", "111011011", "1011010101", "1010111011", "101111111",
    // ( ) * + , - . /
    "11111011", "11110111", "101101111", "111011111", "1110101", "110101", "1010111", "110101111",
    // 0 to 9
    "10110111", "10111101", "11101101", "11111111", "101110111", "101011011", "101101011", "110101101",
    "110101011", "110110111",
    // : ; < = > ? @
    "11110101", "110111101", "111101101", "1010101", "111010111", "1010101111", "1010111101",
    // A to Z
    "1111101", "11101011", "10101101", "10110101", "1110111", "11011011", "11111101", "101010101", "1111111",
    "111111101", "101111101", "11010111", "10111011", "11011101", "10101011", "11010101", "111011101", "10101111",
    "1101111", "1101101", "101010111", "110110101", "101011101", "101110101", "101111011", "1010101101",
    // [ \ ] ^ _ `
    "111110111", "111101111", "111111011", "1010111111", "101101101", "1011011111",
    // a to z
    "1011", "1011111", "101111", "101101", "11", "111101", "1011011", "101011", "1101", "111101011", "10111111",
    "11011", "111011", "1111", "111", "111111", "110111111", "10101", "10111", "101", "110111", "1111011",
    "1101011", "11011111", "1011101", "111010101",
    // { | } ~ delete
    "1010110111", "110111011", "1010110101", "1011010111", "1110110101",
];

/// The code of a character, without the two zeros that follow it.
#[cfg(test)]
pub fn encode(c: char) -> Option<&'static str> {
    CODES.get(c as usize).copied()
}

/// Collects bits into characters.
pub struct Reader {
    letters: Vec<Option<char>>,
    code: usize,
    /// Set once a gap was seen, so that half a character is never printed.
    synced: bool,
}

impl Reader {
    pub fn new() -> Self {
        let mut letters = vec![None; 1024];
        for (i, code) in CODES.iter().enumerate() {
            let value = code.bytes().fold(0, |v, b| v * 2 + usize::from(b == b'1'));
            letters[value] = char::from_u32(i as u32);
        }
        Self { letters, code: 0, synced: false }
    }

    /// Whether there is a character with this code.
    pub fn knows(&self, code: usize) -> bool {
        self.letters.get(code).is_some_and(Option::is_some)
    }

    pub fn reset(&mut self) {
        self.code = 0;
        self.synced = false;
    }

    /// Whether the last bit ended a character.
    pub fn at_gap(&self) -> bool {
        self.code == 0
    }

    /// The character this bit completes, if any.
    pub fn push(&mut self, bit: bool) -> Option<char> {
        self.code = self.code << 1 | usize::from(bit);
        if self.code & 3 != 0 {
            if self.code >= 1 << 12 {
                self.reset();
            }
            return None;
        }
        let code = std::mem::take(&mut self.code) >> 2;
        let was_synced = std::mem::replace(&mut self.synced, true);
        if !was_synced || code == 0 {
            return None;
        }
        self.letters.get(code).copied().flatten().filter(|c| !c.is_control() || *c == '\n')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_table_is_complete_and_unambiguous() {
        let codes: HashSet<_> = CODES.iter().collect();
        assert_eq!(codes.len(), 128);
        for c in CODES {
            assert!(c.starts_with('1') && c.ends_with('1') && !c.contains("00"), "{c}");
        }
        // Every possible code of up to nine bits is used: 1+1+2+3+5+8+13+21+34.
        assert_eq!(CODES.iter().filter(|c| c.len() <= 9).count(), 88);
    }

    #[test]
    fn reads_what_was_written() {
        let mut r = Reader::new();
        let mut text = String::new();
        let bits: String = "Test 123, de {x}?".chars().map(|c| format!("{}00", encode(c).expect("ascii"))).collect();
        for b in format!("0000{bits}").bytes() {
            text.extend(r.push(b == b'1'));
        }
        assert_eq!(text, "Test 123, de {x}?");
    }
}
