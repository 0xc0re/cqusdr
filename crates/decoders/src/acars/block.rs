//! From bits to a message: every letter has odd parity, a sum over all of them follows,
//! and with both a few damaged bits can be found again.

/// After the start: 12 letters of who and what, up to 220 of text and the marks around
/// it, two for the sum and one that ends it.
pub const LONGEST: usize = 240;
const SHORTEST: usize = 16;
const ETX: u8 = 0x83;
const ETB: u8 = 0x97;
const DEL: u8 = 0x7F;

/// A bit is only turned around if it was this unsure. A sure one is 1.
const UNSURE: f32 = 0.8;
/// How unsure all of them together may be.
const TOGETHER: f32 = 1.3;
/// Letters with wrong parity. With more, some repair would always fit the sum.
const WRONG: usize = 3;
/// Tried in each such letter.
const PER_LETTER: usize = 3;
/// Damage that parity does not show: the sum itself, or two bits in one letter.
const HIDDEN: usize = 8;

/// What stands between SOH and the sum, without parity.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub letters: Vec<u8>,
    pub repaired: usize,
}

pub struct Reader {
    /// What one wrong bit does to the sum, by the number of bits after it.
    marks: Vec<u16>,
}

fn letter(bits: &[f32]) -> u8 {
    bits.iter().enumerate().fold(0, |all, (i, bit)| all | u8::from(*bit > 0.0) << i)
}

fn sum(letters: impl Iterator<Item = u8>) -> u16 {
    letters.fold(0, |sum, b| (0..8).fold(sum ^ u16::from(b), |s, _| if s & 1 == 1 { s >> 1 ^ 0x8408 } else { s >> 1 }))
}

/// Some bits to turn around: which, what that does to the sum, and how unsure they were.
#[derive(Clone, Copy, Default)]
struct Turn {
    bits: [Option<u16>; 3],
    mark: u16,
    cost: f32,
}

impl Reader {
    pub fn new() -> Self {
        let next = |mark: &u16| Some(if mark & 1 == 1 { mark >> 1 ^ 0x8408 } else { mark >> 1 });
        Self { marks: std::iter::successors(Some(0x8408), next).take(LONGEST * 8).collect() }
    }

    /// Where messages may end, best first, for when the end was not read clearly.
    pub fn ends(&self, bits: &[f32]) -> Vec<usize> {
        let near = |at: usize, want: u8| {
            let part = &bits[at * 8..at * 8 + 8];
            (0..8).map(|i| if want >> i & 1 == 1 { part[i] } else { -part[i] }).map(|x| x.clamp(-1.0, 1.0)).sum::<f32>()
        };
        let letters = bits.len() / 8;
        let mut ends: Vec<(f32, usize)> = (SHORTEST..=letters)
            .map(|n| (near(n - 4, ETX).max(near(n - 4, ETB)) + near(n - 1, DEL), n))
            .filter(|(like, _)| *like > 7.0)
            .collect();
        ends.sort_by(|a, b| b.0.total_cmp(&a.0));
        ends.into_iter().take(3).map(|(_, n)| n).collect()
    }

    /// The message whose last letter, DEL, is the last of these bits.
    pub fn read(&self, bits: &[f32]) -> Option<Block> {
        let len = bits.len() / 8;
        if !(SHORTEST..=LONGEST).contains(&len) || (letter(&bits[len * 8 - 8..]) ^ DEL).count_ones() > 2 {
            return None;
        }
        let bits = &bits[..len * 8 - 8];
        let mut all: Vec<u8> = bits.as_chunks::<8>().0.iter().map(|bits| letter(bits)).collect();
        let last = all.len() - 3;
        if (all[last] ^ ETX).count_ones().min((all[last] ^ ETB).count_ones()) > 1 {
            return None;
        }
        let wrong: Vec<usize> = (0..=last).filter(|i| all[*i].count_ones().is_multiple_of(2)).collect();
        let left = sum(all.iter().copied());
        let mut repaired = 0;
        if left != 0 || !wrong.is_empty() {
            for bit in self.repair(bits, &wrong, left)? {
                all[usize::from(bit) / 8] ^= 1 << (bit % 8);
                repaired += 1;
            }
        }
        all.truncate(last + 1);
        ([ETX, ETB].contains(&all[last]) && (repaired == 0 || likely(&all)))
            .then(|| Block { letters: all.iter().map(|b| b & 0x7F).collect(), repaired })
    }

    fn turn(&self, bits: &[f32], which: &[usize]) -> Turn {
        let mut turn = Turn::default();
        for (place, bit) in turn.bits.iter_mut().zip(which) {
            *place = Some(*bit as u16);
            turn.mark ^= self.marks[bits.len() - 1 - bit];
            turn.cost += bits[*bit].abs();
        }
        turn
    }

    /// The likeliest bits that make both the parity and the sum right.
    fn repair(&self, bits: &[f32], wrong: &[usize], left: u16) -> Option<Vec<u16>> {
        if wrong.len() > WRONG {
            return None;
        }
        // One wrong bit is certain enough from parity and sum, however sure it seemed.
        if let [at] = wrong
            && let Some(bit) = (at * 8..at * 8 + 8).find(|bit| self.marks[bits.len() - 1 - bit] == left)
        {
            return Some(vec![bit as u16]);
        }
        let weakest = |at: usize| {
            let mut order: [usize; 8] = std::array::from_fn(|i| at * 8 + i);
            order.sort_by(|a, b| bits[*a].abs().total_cmp(&bits[*b].abs()));
            order
        };
        let mut tries = vec![(Vec::new(), left, 0.0)];
        for at in wrong {
            let weak = &weakest(*at)[..PER_LETTER];
            // One of them, or a click that hit all three.
            let weak: Vec<Turn> = weak.chunks(1).chain([weak]).map(|b| self.turn(bits, b)).collect();
            tries = with(&tries, &weak);
        }
        let end = bits.len() / 8 - 2;
        let mut hidden: Vec<Turn> = (end * 8..bits.len()).map(|b| self.turn(bits, &[b])).collect();
        for at in (0..end).filter(|at| !wrong.contains(at)) {
            let [a, b, c, ..] = weakest(at);
            hidden.extend([[a, b], [a, c], [b, c]].map(|two| self.turn(bits, &two)));
        }
        let sure = |bit: &u16| bits[usize::from(*bit)].abs() > UNSURE;
        hidden.retain(|turn| !turn.bits.iter().flatten().any(sure));
        hidden.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        hidden.truncate(HIDDEN);
        hidden.push(Turn::default());
        with(&tries, &hidden)
            .into_iter()
            .filter(|(turned, left, cost)| *left == 0 && *cost <= TOGETHER && !turned.iter().any(sure))
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(turned, ..)| turned)
    }
}

type Try = (Vec<u16>, u16, f32);

fn with(tries: &[Try], turns: &[Turn]) -> Vec<Try> {
    let one = |(bits, left, cost): &Try, turn: &Turn| {
        let bits = bits.iter().copied().chain(turn.bits.into_iter().flatten()).collect();
        (bits, left ^ turn.mark, cost + turn.cost)
    };
    tries.iter().flat_map(|t| turns.iter().map(move |turn| one(t, turn))).collect()
}

/// Whether a repaired message has the form of one.
fn likely(all: &[u8]) -> bool {
    let plain = |i: usize| all[i] & 0x7F;
    let name = |c: u8| c.is_ascii_uppercase() || c.is_ascii_digit() || b".- \0".contains(&c);
    let has_text = plain(12) == 2;
    (0x20..0x7F).contains(&plain(0))
        && (1..8).all(|i| name(plain(i)))
        && (plain(8) == 0x15 || plain(8) == 6 || plain(8).is_ascii_graphic())
        && (plain(9).is_ascii_graphic() && (plain(10).is_ascii_graphic() || plain(10) == DEL))
        && (plain(11) == 0 || plain(11).is_ascii_alphanumeric())
        && (has_text || all.len() == 13)
        && (13..all.len() - 1).all(|i| matches!(plain(i), b'\r' | b'\n' | b'\t' | 0x20..0x7F))
}
