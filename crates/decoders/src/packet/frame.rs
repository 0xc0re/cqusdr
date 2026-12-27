//! From levels on the air to packets, after the AX.25 specification, version 2.2.

/// The shortest packet has two addresses, a kind and a checksum; the longest eight
/// more addresses and 256 bytes.
const SHORTEST: usize = 7 + 7 + 1 + 2;
const LONGEST: usize = SHORTEST + 8 * 7 + 1 + 256;
/// The mark at both ends of a packet, as bits.
const FLAG: u8 = 0x7E;
/// How many of the least certain levels are tried the other way around.
const DOUBTS: usize = 8;

/// What tells one kind of packet from noise.
pub struct Rule {
    /// In bytes, with the checksum.
    pub shortest: usize,
    pub longest: usize,
    /// A bit is a one when a level equals the one so many places before.
    pub lag: usize,
    /// Whether two wrong levels may be put right, and not only one. That is far more
    /// tries, and each could make a wrong packet look right.
    pub two_wrong: bool,
    /// Whether a packet with the right checksum could be real. One wrong one in 65,536
    /// has it, and many are tried.
    pub fits: fn(&[u8]) -> bool,
}

pub const AX25: Rule =
    Rule { shortest: SHORTEST, longest: LONGEST, lag: 1, two_wrong: true, fits: |packet| addresses(packet).is_some() };

/// Collects what comes between two flags.
pub struct Deframer {
    rule: &'static Rule,
    seen: u8,
    /// Positive for one tone, negative for the other, and larger the more certain.
    levels: Vec<f32>,
}

impl Deframer {
    pub fn new(rule: &'static Rule) -> Self {
        Self { rule, seen: 0, levels: vec![0.0; rule.lag] }
    }

    /// The next level. Returns a packet without its checksum when one is complete.
    pub fn hear(&mut self, level: f32) -> Option<Vec<u8>> {
        let lag = self.rule.lag;
        let before = self.levels[self.levels.len() - lag];
        self.seen = self.seen >> 1 | u8::from((level > 0.0) == (before > 0.0)) << 7;
        self.levels.push(level);
        if self.seen != FLAG {
            let most = self.rule.most_levels();
            if self.levels.len() > most {
                // Nothing that long is a packet, but the next flag may be near.
                self.levels.drain(..most / 2);
            }
            return None;
        }
        // The levels before the packet stay, because a bit is a change or none.
        let found = self.levels.len().checked_sub(8).and_then(|end| read(&mut self.levels[..end], self.rule));
        self.levels.drain(..self.levels.len() - lag);
        found
    }

    /// Whether the last level was the end of a flag.
    pub fn at_flag(&self) -> bool {
        self.seen == FLAG
    }
}

impl Rule {
    /// With the most zeros that can be stuffed in.
    pub fn most_levels(&self) -> usize {
        self.longest * 8 * 6 / 5 + 16
    }
}

fn read(levels: &mut [f32], rule: &Rule) -> Option<Vec<u8>> {
    if levels.len() < rule.shortest * 8 + rule.lag {
        return None;
    }
    let mut bytes = Vec::with_capacity(levels.len() / 8);
    if good(levels, rule, &mut bytes) {
        return Some(bytes);
    }
    let mut doubts: Vec<usize> = (0..levels.len()).collect();
    doubts.select_nth_unstable_by(DOUBTS, |a, b| levels[*a].abs().total_cmp(&levels[*b].abs()));
    doubts.truncate(DOUBTS);
    for (n, &one) in doubts.iter().enumerate() {
        levels[one] = -levels[one];
        if good(levels, rule, &mut bytes) {
            return Some(bytes);
        }
        for &two in &doubts[..if rule.two_wrong { n } else { 0 }] {
            levels[two] = -levels[two];
            let found = good(levels, rule, &mut bytes);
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
fn good(levels: &[f32], rule: &Rule, bytes: &mut Vec<u8>) -> bool {
    bytes.clear();
    let (mut ones, mut byte, mut count, mut sum) = (0, 0u8, 0, 0xFFFFu16);
    for (before, level) in levels.iter().zip(&levels[rule.lag..]) {
        let bit = (*before > 0.0) == (*level > 0.0);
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
    if count != 0 || !(rule.shortest..=rule.longest).contains(&bytes.len()) || sum != 0xF0B8 {
        return false;
    }
    bytes.truncate(bytes.len() - 2);
    (rule.fits)(bytes)
}

/// Where the addresses end, if all of them could be real.
pub(super) fn addresses(packet: &[u8]) -> Option<usize> {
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
