//! IL2P, a newer way to send the same packets, in which wrong bits can be put right.
//! After the draft specification, version 0.6, by Nino Carrillo, KK4HEJ:
//! <https://tarpn.net/t/il2p/il2p-specification_draft_v0-6.pdf>

mod repair;

use super::frame::addresses;
use repair::repair;

const START: u32 = 0xF1_5E48;
const HEADER: usize = 13;
const HEADER_ADDED: usize = 2;
/// The longest a block may be, and what is added to each.
const BLOCK: usize = 239;
const ADDED: usize = 16;
/// The checksum that may follow, four bits in each byte.
const TAIL: usize = 4;
/// Starts followed at the same time. What looks like one is seldom one.
const MOST_AT_ONCE: usize = 4;

/// Listens to the bits of one receiver.
#[derive(Default)]
pub struct Il2p {
    seen: u32,
    begun: Vec<Begun>,
}

/// What follows something that looked like a start.
struct Begun {
    /// Some radios swap the two levels.
    swapped: bool,
    byte: u8,
    bits: u8,
    /// The block that is being received.
    block: Vec<u8>,
    needs: usize,
    /// The header has been read.
    begins: bool,
    /// It names the stations, and they don't follow.
    from_header: bool,
    packet: Vec<u8>,
    /// Bytes still to come in blocks.
    left: usize,
    blocks: usize,
    /// More than a single bit of the header was put right.
    header_unsure: bool,
}

enum Next {
    More,
    Packet(Vec<u8>),
    Nothing,
}

impl Il2p {
    /// The next bit. Returns a packet as AX.25 has it, without a checksum.
    pub fn hear(&mut self, bit: bool) -> Option<Vec<u8>> {
        let mut found = None;
        if !self.begun.is_empty() {
            self.begun.retain_mut(|b| match b.hear(bit) {
                Next::More => true,
                Next::Packet(packet) => {
                    found = Some(packet);
                    false
                }
                Next::Nothing => false,
            });
        }
        self.seen = (self.seen << 1 | u32::from(bit)) & 0xFF_FFFF;
        // One of its bits may be wrong.
        let off = (self.seen ^ START).count_ones();
        if (off <= 1 || off >= 23) && self.begun.len() < MOST_AT_ONCE {
            self.begun.push(Begun::new(off >= 23));
        }
        found
    }
}

impl Begun {
    fn new(swapped: bool) -> Self {
        let needs = HEADER + HEADER_ADDED;
        Self {
            swapped,
            byte: 0,
            bits: 0,
            block: Vec::with_capacity(needs),
            needs,
            begins: false,
            from_header: false,
            packet: Vec::new(),
            left: 0,
            blocks: 0,
            header_unsure: false,
        }
    }

    fn hear(&mut self, bit: bool) -> Next {
        self.byte = self.byte << 1 | u8::from(bit != self.swapped);
        self.bits += 1;
        if self.bits < 8 {
            return Next::More;
        }
        self.bits = 0;
        self.block.push(self.byte);
        if self.block.len() < self.needs { Next::More } else { self.block_is_full().unwrap_or(Next::Nothing) }
    }

    /// None when it can't be a packet.
    fn block_is_full(&mut self) -> Option<Next> {
        if !self.begins {
            let before = self.block.clone();
            repair(&mut self.block, HEADER_ADDED)?;
            self.header_unsure = self.block.iter().zip(before).map(|(a, b)| (a ^ b).count_ones()).sum::<u32>() > 1;
            let plain = unscrambled(&self.block[..HEADER]);
            (self.packet, self.left) = header(plain.first_chunk()?)?;
            self.from_header = !self.packet.is_empty();
            self.blocks = self.left.div_ceil(BLOCK);
            self.begins = true;
        } else if self.blocks > 0 {
            repair(&mut self.block, ADDED)?;
            let plain = unscrambled(&self.block[..self.block.len() - ADDED]);
            self.left -= plain.len();
            self.blocks -= 1;
            self.packet.extend(plain);
        } else {
            return self.finish();
        }
        self.block.clear();
        // Longer blocks come first.
        self.needs = if self.blocks > 0 { self.left.div_ceil(self.blocks) + ADDED } else { TAIL };
        Some(Next::More)
    }

    fn finish(&mut self) -> Option<Next> {
        addresses(&self.packet)?;
        let tail = self.block.iter().fold(0, |sum, b| sum << 4 | u16::from(nibble(*b)));
        if tail != checksum(&self.packet) {
            // Not everyone sends a checksum. Without one, a header with two wrong bytes can
            // look like one with a single, other one wrong, and would name a station that
            // isn't there. Then it seems to have many wrong bits.
            if self.from_header && self.header_unsure || is_checksum(&self.block) {
                return None;
            }
        }
        Some(Next::Packet(std::mem::take(&mut self.packet)))
    }
}

/// The beginning of the AX.25 packet, which is empty if all of it follows, and how many
/// bytes do.
fn header(bytes: &[u8; HEADER]) -> Option<(Vec<u8>, usize)> {
    // Two bits of each byte are fields of their own, going across.
    let across =
        |bit: u8, from: usize, to: usize| bytes[from..to].iter().fold(0, |sum, b| sum << 1 | usize::from(b >> bit & 1));
    let count = across(7, 2, 12);
    if across(7, 1, 2) == 0 {
        // Nothing but the count is in it, and one bit that is kept for later.
        let empty = bytes[12] == 0 && bytes[..12].iter().all(|b| b & 0x7F == 0);
        return (empty && count > 0).then_some((Vec::new(), count));
    }
    let control = across(6, 5, 12) as u8;
    let pid = match across(6, 1, 5) {
        0 | 1 => None,
        // Which of several it was is not sent.
        2 => Some(0x10),
        3 => Some(0x01),
        n @ 4..=6 => Some(n as u8 + 2),
        n @ 11..=14 => Some(n as u8 + 0xC1),
        15 => Some(0xF0),
        _ => return None,
    };
    let [turn, receives] = [control >> 6, control >> 3 & 7];
    let (kind, command) = match (across(6, 0, 1) == 1, across(6, 1, 5)) {
        (false, 0) => (receives << 5 | turn << 4 | (control & 3) << 2 | 1, control >> 2 & 1),
        (false, 2..) => (receives << 5 | turn << 4 | (control & 7) << 1, 1),
        (alone, n) => {
            let code = [0x2F, 0x43, 0x0F, 0x63, 0x87, 0x03, 0xAF, 0xE3][usize::from(receives)];
            if alone != (code == 0x03) || alone != (n >= 2) {
                return None;
            }
            (code | turn << 4, control >> 2 & 1)
        }
    };
    let mut front = Vec::with_capacity(16 + count);
    for (name, number, first) in [(&bytes[..6], bytes[12] >> 4, true), (&bytes[6..12], bytes[12] & 15, false)] {
        front.extend(name.iter().map(|b| ((b & 0x3F) + b' ') << 1));
        front.push(0x60 | number << 1 | (command ^ u8::from(!first)) << 7 | u8::from(!first));
    }
    addresses(&front)?;
    front.push(kind);
    front.extend(pid);
    Some((front, count))
}

/// Every bit also holds those four and nine before it.
fn unscrambled(bytes: &[u8]) -> Vec<u8> {
    let mut before = 0x1FFu32;
    let plain = |byte: &u8| {
        before = before << 8 | u32::from(*byte);
        (before ^ before >> 4 ^ before >> 9) as u8
    };
    bytes.iter().map(plain).collect()
}

/// Four bits, one of the other three put right.
fn nibble(byte: u8) -> u8 {
    (0..16).min_by_key(|n| (with_parity(*n) ^ byte & 0x7F).count_ones()).unwrap_or(0)
}

/// Whether this is somebody's checksum and not what happens to follow a packet without
/// one. That is silence or noise, and one noise in 150 passes for a checksum.
fn is_checksum(tail: &[u8]) -> bool {
    let silent = tail.iter().map(|b| b.count_ones()).sum::<u32>() <= 2;
    !silent && tail.iter().map(|b| (with_parity(nibble(*b)) ^ b).count_ones()).sum::<u32>() <= 2
}

fn with_parity(n: u8) -> u8 {
    let bit = |i: u8| n >> i & 1;
    n | (bit(0) ^ bit(2) ^ bit(3)) << 4 | (bit(0) ^ bit(1) ^ bit(3)) << 5 | (bit(0) ^ bit(1) ^ bit(2)) << 6
}

/// As AX.25 has it.
fn checksum(packet: &[u8]) -> u16 {
    !packet.iter().fold(0xFFFF, |sum, b| {
        (0..8).fold(sum ^ u16::from(*b), |s: u16, _| if s & 1 == 1 { s >> 1 ^ 0x8408 } else { s >> 1 })
    })
}

#[cfg(test)]
pub mod tests;
