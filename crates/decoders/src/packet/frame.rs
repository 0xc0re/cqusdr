//! From levels on the air to packets, after the AX.25 specification, version 2.2.

/// The shortest packet has two addresses, a kind and a checksum; the longest eight
/// more addresses and 256 bytes.
const SHORTEST: usize = 7 + 7 + 1 + 2;
const LONGEST: usize = SHORTEST + 8 * 7 + 1 + 256;
/// With the most zeros that can be stuffed in.
const MOST_LEVELS: usize = LONGEST * 8 * 6 / 5 + 16;
/// The mark at both ends of a packet, as levels rather than bits.
const FLAG: u8 = 0x7E;
/// How many of the least certain levels are tried the other way around.
const DOUBTS: usize = 8;

/// Collects what comes between two flags.
#[derive(Default)]
pub struct Deframer {
    last: bool,
    seen: u8,
    /// Positive for one tone, negative for the other, and larger the more certain.
    levels: Vec<f32>,
}

impl Deframer {
    /// The next level. Returns a packet without its checksum when one is complete.
    pub fn hear(&mut self, level: f32) -> Option<Vec<u8>> {
        let now = level > 0.0;
        self.seen = self.seen >> 1 | u8::from(now == self.last) << 7;
        self.last = now;
        self.levels.push(level);
        if self.seen != FLAG {
            if self.levels.len() > MOST_LEVELS {
                // Nothing that long is a packet, but the next flag may be near.
                self.levels.drain(..MOST_LEVELS / 2);
            }
            return None;
        }
        // The level before the packet stays, because a bit is a change or none.
        let found = self.levels.len().checked_sub(8).and_then(|end| read(&mut self.levels[..end]));
        self.levels.clear();
        self.levels.push(level);
        found
    }
}

fn read(levels: &mut [f32]) -> Option<Vec<u8>> {
    if levels.len() <= SHORTEST * 8 {
        return None;
    }
    let mut bytes = Vec::with_capacity(levels.len() / 8);
    if good(levels, &mut bytes) {
        return Some(bytes);
    }
    let mut doubts: Vec<usize> = (0..levels.len()).collect();
    doubts.select_nth_unstable_by(DOUBTS, |a, b| levels[*a].abs().total_cmp(&levels[*b].abs()));
    doubts.truncate(DOUBTS);
    for (n, &one) in doubts.iter().enumerate() {
        levels[one] = -levels[one];
        if good(levels, &mut bytes) {
            return Some(bytes);
        }
        for &two in &doubts[..n] {
            levels[two] = -levels[two];
            let found = good(levels, &mut bytes);
            levels[two] = -levels[two];
            if found {
                return Some(bytes);
            }
        }
        levels[one] = -levels[one];
    }
    None
}

/// Whether these levels are a whole packet, which is then in `bytes`.
fn good(levels: &[f32], bytes: &mut Vec<u8>) -> bool {
    bytes.clear();
    let (mut ones, mut byte, mut count, mut sum) = (0, 0u8, 0, 0xFFFFu16);
    for pair in levels.windows(2) {
        let bit = (pair[0] > 0.0) == (pair[1] > 0.0);
        if ones == 5 {
            // A zero that was only put in to tell the packet from a flag.
            if bit {
                return false;
            }
            ones = 0;
            continue;
        }
        ones = if bit { ones + 1 } else { 0 };
        byte = byte >> 1 | u8::from(bit) << 7;
        sum = if (sum & 1 == 1) == bit { sum >> 1 } else { sum >> 1 ^ 0x8408 };
        count += 1;
        if count == 8 {
            bytes.push(byte);
            count = 0;
        }
    }
    if count != 0 || !(SHORTEST..=LONGEST).contains(&bytes.len()) || sum != 0xF0B8 {
        return false;
    }
    bytes.truncate(bytes.len() - 2);
    // One wrong packet in 65,536 has the right sum, and many are tried.
    addresses(bytes).is_some()
}

/// Where the addresses end, if all of them could be real.
fn addresses(packet: &[u8]) -> Option<usize> {
    let (fields, _) = packet.as_chunks::<7>();
    let last = fields.iter().take(10).position(|f| f[6] & 1 == 1).filter(|n| *n >= 1)?;
    let real = |field: &[u8; 7]| {
        let mut ended = false;
        field[0] != b' ' << 1
            && field[..6].iter().all(|b| {
                let c = b >> 1;
                let fits = b & 1 == 0
                    && if ended { c == b' ' } else { c == b' ' || c.is_ascii_uppercase() || c.is_ascii_digit() };
                ended |= c == b' ';
                fits
            })
    };
    fields[..=last].iter().all(real).then_some((last + 1) * 7)
}

/// Whether it is meant for everyone and of the kind APRS sends. Anything else may be
/// part of a conversation and must not be passed on.
pub fn is_aprs(packet: &[u8]) -> bool {
    addresses(packet)
        .and_then(|end| packet.get(end..end + 2))
        .is_some_and(|kind| kind[0] & 0xEF == 0x03 && kind[1] == 0xF0)
}

/// `FROM>TO,PATH*:words`, with bytes that can't be printed as `<0x1c>`. None for
/// what only keeps a connection going.
pub fn line(packet: &[u8]) -> Option<Vec<u8>> {
    let end = addresses(packet)?;
    let kind = packet.get(end)?;
    // On its own, or numbered within a connection.
    let words = if kind & 0xEF == 0x03 || kind & 1 == 0 { packet.get(end + 2..)? } else { return None };
    let mut out = Vec::with_capacity(packet.len() * 2);
    let name = |field: &[u8], out: &mut Vec<u8>| {
        out.extend(field[..6].iter().map(|b| b >> 1).filter(|c| *c != b' '));
        let number = field[6] >> 1 & 15;
        if number != 0 {
            out.extend(format!("-{number}").bytes());
        }
    };
    name(&packet[7..14], &mut out);
    out.push(b'>');
    name(&packet[..7], &mut out);
    let relays = packet[14..end].as_chunks::<7>().0;
    let sent_on = relays.iter().rposition(|r| r[6] & 0x80 != 0);
    for (n, relay) in relays.iter().enumerate() {
        out.push(b',');
        name(relay, &mut out);
        if sent_on == Some(n) {
            out.push(b'*');
        }
    }
    out.push(b':');
    for b in words {
        if *b < b' ' || *b == 0x7F {
            out.extend(format!("<0x{b:02x}>").bytes());
        } else {
            out.push(*b);
        }
    }
    Some(out)
}
