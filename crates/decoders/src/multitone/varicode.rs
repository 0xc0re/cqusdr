//! The two alphabets, as published: bits by Nino Porcino IZ8BLY for MFSK16, which
//! THOR also uses, and groups of four bits by Murray Greenman ZL1BPU for DominoEX.
//! Only ASCII is shown; what is beyond it is skipped.

/// Every ASCII character in bits, without the two zeros that end each.
const BITS: [u16; 128] = [
    0b111010111,
    0b111011000,
    0b111011010,
    0b111011011,
    0b111011100,
    0b111011101,
    0b111011110,
    0b111011111,
    0b101010,
    0b111100000,
    0b111101000,
    0b111101010,
    0b111101011,
    0b101011,
    0b111101100,
    0b111101101,
    0b111101110,
    0b111101111,
    0b111110000,
    0b111110100,
    0b111110101,
    0b111110110,
    0b111110111,
    0b111111000,
    0b111111010,
    0b111111011,
    0b111111100,
    0b111111101,
    0b111111110,
    0b111111111,
    0b1000000000,
    0b1010000000,
    0b1,
    0b1110000,
    0b1111111,
    0b10110110,
    0b10101010,
    0b10101000,
    0b10000000,
    0b1101111,
    0b1111101,
    0b1111100,
    0b10101101,
    0b1111000,
    0b101000,
    0b1110110,
    0b1110101,
    0b1111010,
    0b111000,
    0b111100,
    0b1010000,
    0b1010101,
    0b1011101,
    0b1011000,
    0b1011011,
    0b1101000,
    0b1100000,
    0b1101011,
    0b1111011,
    0b1111110,
    0b10110000,
    0b1110111,
    0b10101111,
    0b1110100,
    0b10100000,
    0b101111,
    0b1000000,
    0b110101,
    0b110111,
    0b101110,
    0b111110,
    0b1010100,
    0b1010110,
    0b110000,
    0b1101101,
    0b1011111,
    0b111101,
    0b111010,
    0b111111,
    0b110100,
    0b111011,
    0b1101100,
    0b110110,
    0b101101,
    0b101100,
    0b1010111,
    0b1101010,
    0b1011010,
    0b1011100,
    0b1011110,
    0b1101110,
    0b10111010,
    0b10110100,
    0b10111011,
    0b10110101,
    0b10101100,
    0b10101011,
    0b101,
    0b11000,
    0b1110,
    0b1101,
    0b10,
    0b10100,
    0b10110,
    0b1100,
    0b110,
    0b100000,
    0b11100,
    0b1011,
    0b10000,
    0b111,
    0b100,
    0b10101,
    0b11110,
    0b1000,
    0b1010,
    0b11,
    0b1111,
    0b11011,
    0b11010,
    0b11101,
    0b10111,
    0b11111,
    0b10110111,
    0b10101110,
    0b10111000,
    0b10111100,
    0b1010100000,
];

/// Every ASCII character in one to three groups, one hexadecimal digit each. The
/// published table gives `<` the code of `:`; the gap in its order is 0, 10, 8.
const GROUPS: [u16; 128] = [
    0x1F9, 0x1FA, 0x1FB, 0x1FC, 0x1FD, 0x1FE, 0x1FF, 0x288, 0x2C, 0x289, 0x28A, 0x28B, 0x28C, 0x2D, 0x28D, 0x28E,
    0x28F, 0x298, 0x299, 0x29A, 0x29B, 0x29C, 0x29D, 0x29E, 0x29F, 0x2A8, 0x2A9, 0x2AA, 0x2AB, 0x2AC, 0x2AD, 0x2AE,
    0x0, 0x7B, 0x08E, 0x0AB, 0x09A, 0x099, 0x08F, 0x7A, 0x08C, 0x08B, 0x09D, 0x088, 0x2B, 0x7E, 0x7D, 0x089, 0x3F,
    0x4A, 0x4F, 0x59, 0x68, 0x5C, 0x5E, 0x6C, 0x6B, 0x6E, 0x08A, 0x08D, 0x0A8, 0x7F, 0x09F, 0x7C, 0x098, 0x39, 0x4E,
    0x3C, 0x3E, 0x38, 0x4C, 0x58, 0x5A, 0x3A, 0x78, 0x6A, 0x4B, 0x48, 0x4D, 0x3B, 0x49, 0x6F, 0x3D, 0x2F, 0x2E, 0x5B,
    0x6D, 0x5D, 0x5F, 0x69, 0x79, 0x0AE, 0x0A9, 0x0AF, 0x0AA, 0x09C, 0x09B, 0x4, 0x1B, 0x0C, 0x0B, 0x1, 0x0F, 0x19,
    0x0A, 0x5, 0x2A, 0x1E, 0x09, 0x0E, 0x6, 0x3, 0x18, 0x28, 0x7, 0x08, 0x2, 0x0D, 0x1D, 0x1C, 0x1F, 0x1A, 0x29, 0x0AC,
    0x09E, 0x0AD, 0x0B8, 0x2AF,
];

fn shown(code: usize) -> Option<char> {
    let c = char::from(u8::try_from(code).ok()?);
    match c {
        '\r' => Some('\n'),
        c => (!c.is_control() || c == '\n').then_some(c),
    }
}

/// Finds characters in a stream of bits: each begins with 1 and ends with 00,
/// so 001 is always the seam between two.
#[derive(Debug, Clone, Default)]
pub struct Bits {
    code: u32,
    /// Whether a seam was seen; before it a character may be half over.
    synced: bool,
    began: f64,
}

impl Bits {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The character that ended before this bit, if any, and where it began.
    pub fn push(&mut self, bit: bool, pos: f64) -> Option<(char, f64)> {
        self.code = self.code << 1 | u32::from(bit);
        if self.code & 7 != 1 {
            return None;
        }
        let code = std::mem::replace(&mut self.code, 1) >> 3;
        let began = std::mem::replace(&mut self.began, pos);
        let known = std::mem::replace(&mut self.synced, true);
        let letter = BITS.iter().position(|b| u32::from(*b) == code).filter(|_| known)?;
        shown(letter).map(|c| (c, began))
    }
}

/// What was received is no character of either alphabet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoSuchCode;

/// Finds characters in groups of four bits: the first of each is below 8 and the
/// others are not.
#[derive(Debug, Clone, Default)]
pub struct Groups {
    code: Option<u16>,
    began: f64,
}

impl Groups {
    pub fn reset(&mut self) {
        self.code = None;
    }

    /// The character that ended before this group, if any, and where it began.
    pub fn push(&mut self, group: u8, pos: f64) -> Result<Option<(char, f64)>, NoSuchCode> {
        if group >= 8 {
            let Some(code) = self.code else { return Ok(None) };
            self.code = (code < 0x100).then_some(code << 4 | u16::from(group));
            return self.code.map(|_| None).ok_or(NoSuchCode);
        }
        let code = self.code.replace(u16::from(group));
        let began = std::mem::replace(&mut self.began, pos);
        let Some(code) = code else { return Ok(None) };
        if let Some(letter) = GROUPS.iter().position(|g| *g == code) {
            return Ok(shown(letter).map(|c| (c, began)));
        }
        // What a station sends while nobody types has codes of its own: 3, 8 and one
        // more for the most usual letters, then 4 and any two, and 5 for the rarest.
        match code {
            0x388..=0x38F | 0x400..=0x4FF | 0x588..=0x5AF | 0x5B8 => Ok(None),
            _ => Err(NoSuchCode),
        }
    }
}

#[cfg(test)]
pub fn bits(c: char) -> Vec<bool> {
    let code = u32::from(BITS[c as usize]) << 2;
    (0..code.ilog2() + 1).rev().map(|i| code >> i & 1 == 1).collect()
}

#[cfg(test)]
pub fn groups(c: char) -> Vec<u8> {
    let code = GROUPS[c as usize];
    let digits =
        if code < 8 { 1 } else { (code.ilog2() / 4 + 1 + u32::from(code >> (code.ilog2() / 4 * 4) > 7)) as i32 };
    (0..digits).rev().map(|i| (code >> (4 * i) & 15) as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_character_it_can_write() {
        let all: String = (' '..='~').collect();
        let (mut by_bits, mut by_groups) = (Bits::default(), Groups::default());
        let (mut one, mut other) = (String::new(), String::new());
        for c in format!("  {all}  ").chars() {
            one.extend(bits(c).into_iter().filter_map(|b| by_bits.push(b, 0.0)).map(|(c, _)| c));
            other.extend(
                groups(c).into_iter().filter_map(|g| by_groups.push(g, 0.0).expect("a character")).map(|(c, _)| c),
            );
        }
        assert_eq!(one.trim(), all.trim());
        assert_eq!(other.trim(), all.trim());
    }

    #[test]
    fn no_two_characters_share_a_code() {
        for table in [BITS, GROUPS] {
            assert_eq!(table.iter().collect::<std::collections::HashSet<_>>().len(), 128);
        }
        assert!(BITS.iter().all(|b| !format!("{b:b}").contains("001")));
    }
}
