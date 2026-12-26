//! Which of the bursts are real: the checksum, mending, and who is known.

use super::signal::{Burst, LONGEST};
use std::{collections::HashMap, sync::LazyLock};

/// How clear the bits of a burst must be on average, from an aircraft already known and
/// from a new one. Noise gives 0.29, and hardly ever as much as the second.
const KNOWN: f32 = 0.33;
const NEW: f32 = 0.38;
/// The kinds that are read, one bit for each.
const WORTH: u32 = 1 | 1 << 4 | 1 << 5 | 1 << 11 | 1 << 16 | 1 << 17 | 1 << 18 | 1 << 20 | 1 << 21;
/// A bit less clear than this may be mended.
const DOUBTFUL: f32 = 0.35;
const SHORT: usize = 56;
/// Seconds after which an aircraft is no longer known.
const FORGET_S: f64 = 60.0;
const MOST: usize = 2000;

pub struct Frame {
    pub bytes: Vec<u8>,
    pub mended: bool,
    pub clear: f32,
}

/// The aircraft heard lately, by their addresses.
#[derive(Default)]
pub struct Known(HashMap<u32, f64>);

impl Known {
    fn has(&self, address: u32, now: f64) -> bool {
        self.0.get(&address).is_some_and(|t| now - t < FORGET_S)
    }

    fn add(&mut self, address: u32, now: f64) {
        if self.0.len() >= MOST {
            self.0.retain(|_, t| now - *t < FORGET_S);
            if self.0.len() >= MOST {
                self.0.clear();
            }
        }
        self.0.insert(address, now);
    }
}

/// What is left of the checksum: zero when it covers the message alone, and the
/// address when that is hidden in it.
pub fn leftover(bytes: &[u8]) -> u32 {
    let (words, check) = bytes.split_at(bytes.len().saturating_sub(3));
    let sum =
        words.iter().fold(0_u32, |sum, b| (sum << 8 ^ TABLE[(sum >> 16) as usize & 255 ^ *b as usize]) & 0xFF_FFFF);
    check.iter().fold(0, |all, b| all << 8 | u32::from(*b)) ^ sum
}

const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut n = 0;
    while n < 256 {
        let mut sum = (n as u32) << 16;
        let mut bit = 0;
        while bit < 8 {
            sum = sum << 1 ^ if sum & 0x80_0000 != 0 { 0x1FF_F409 } else { 0 };
            bit += 1;
        }
        table[n] = sum;
        n += 1;
    }
    table
};

/// The leftover that each single wrong bit of a long message makes, in order, with the
/// number of that bit counted from the end.
static FAULTS: LazyLock<[(u32, usize); LONGEST]> = LazyLock::new(|| {
    let mut faults = std::array::from_fn(|n| {
        let mut bytes = [0; LONGEST / 8];
        bytes[LONGEST / 8 - 1 - n / 8] = 1 << (n % 8);
        (leftover(&bytes), n)
    });
    faults.sort_unstable();
    faults
});

/// The bits heard so far.
#[derive(Default)]
struct Heard {
    bytes: [u8; LONGEST / 8],
    bits: usize,
    lean: f32,
    loud: f32,
}

impl Heard {
    fn up_to(&mut self, bits: usize, burst: &Burst) {
        for n in self.bits / 8..bits / 8 {
            let bits = burst.byte(n);
            self.bytes[n] = bits.iter().fold(0, |byte, (lean, _)| byte << 1 | u8::from(*lean > 0.0));
            self.lean += bits.iter().map(|(lean, _)| lean.abs()).sum::<f32>();
            self.loud += bits.iter().map(|(_, loud)| loud).sum::<f32>();
        }
        self.bits = bits;
    }

    fn clear(&self) -> f32 {
        self.lean / (self.loud + f32::MIN_POSITIVE)
    }
}

fn kind(bytes: &[u8]) -> u8 {
    bytes[0] >> 3
}

fn address(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([0, bytes[1], bytes[2], bytes[3]])
}

/// The message in a burst, when it is sound.
pub fn check(burst: &Burst, known: &Known, now: f64) -> Option<Frame> {
    let mut heard = Heard::default();
    heard.up_to(8, burst);
    if WORTH >> kind(&heard.bytes) & 1 == 0 {
        return None;
    }
    heard.up_to(SHORT, burst);
    if heard.clear() < KNOWN {
        return None;
    }
    let short = matches!(kind(&heard.bytes), 0 | 4 | 5 | 11);
    if !short {
        heard.up_to(LONGEST, burst);
        if heard.clear() < KNOWN {
            return None;
        }
    }
    let clear = heard.clear();
    let bytes = &mut heard.bytes[..heard.bits / 8];
    let left = leftover(bytes);
    let doubtful = |n: usize| {
        let (lean, loud) = burst.byte(n / 8)[n % 8];
        lean.abs() < DOUBTFUL * loud
    };
    let mut mended = false;
    let sound = match kind(bytes) {
        11 | 17 | 18 if left == 0 => clear > NEW || known.has(address(bytes), now),
        // The lowest bits of the checksum may say which ground station asked.
        11 if left < 128 && known.has(address(bytes), now) => {
            (SHORT - 7..SHORT).all(|n| left >> (SHORT - 1 - n) & 1 == 0 || !doubtful(n))
        }
        0 | 4 | 5 | 16 | 20 | 21 => known.has(left, now),
        _ => false,
    };
    if !sound {
        let wrong = FAULTS.binary_search_by_key(&left, |(left, _)| *left).ok()?;
        let wrong = heard.bits.checked_sub(FAULTS[wrong].1 + 1)?;
        bytes[wrong / 8] ^= 0x80 >> (wrong % 8);
        mended = true;
        let known = known.has(address(bytes), now);
        let safe = match kind(bytes) {
            11 => short && known,
            17 | 18 => !short && (known || clear > NEW && doubtful(wrong)),
            _ => false,
        };
        if !safe {
            return None;
        }
    }
    Some(Frame { bytes: bytes.to_vec(), mended, clear })
}

impl Frame {
    /// Only an undamaged message that is checked as a whole introduces an aircraft.
    pub fn introduce(&self, known: &mut Known, now: f64) {
        let whole = matches!(kind(&self.bytes), 11 | 17 | 18) && !self.mended;
        if whole {
            known.add(address(&self.bytes), now);
        }
    }

    pub fn better_than(&self, other: &Self) -> bool {
        (other.mended, self.clear) > (self.mended, other.clear)
    }
}
