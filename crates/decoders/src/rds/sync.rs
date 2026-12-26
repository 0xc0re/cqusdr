//! Finds where the groups of four blocks begin, and reads them.

use super::{
    code::{BLOCK, Block, CHECKS, OFFSETS, OTHER_THIRD, Weigher},
    wave::{HOP, Levels},
};

/// Input samples for each bit.
const PER_BIT: f64 = super::RATE as f64 / 1187.5;
/// Bits in a group.
const GROUP: usize = 4 * BLOCK;
/// As many bits are kept, so that what came before the beginning was found can still be read.
const KEPT: usize = 40 * GROUP;
/// How much of the evidence is left after a group.
const FADE: f32 = 0.93;
/// Blocks without an error that must agree on a beginning, and by how many more than on any other.
const ENOUGH: f32 = 2.7;
const AHEAD: f32 = 1.5;

/// Four blocks and the input sample at the end.
pub struct Group {
    pub blocks: [Block; 4],
    pub at: f64,
    /// It does not follow directly on the one before.
    pub after_gap: bool,
}

pub struct Groups {
    levels: Vec<f32>,
    /// The number of the first of these.
    first: u64,
    /// Where each run of bits began: its number and input sample.
    places: Vec<(u64, f64)>,
    /// The last bits as they look, without weighing.
    bits: u32,
    evidence: [f32; GROUP],
    /// Which bits begin a group, once known.
    begin: Option<usize>,
    /// The first bit not yet read.
    done: u64,
    weigher: Weigher,
}

impl Groups {
    pub fn new() -> Self {
        Self {
            levels: Vec::new(),
            first: 0,
            places: Vec::new(),
            bits: 0,
            evidence: [0.0; GROUP],
            begin: None,
            done: 0,
            weigher: Weigher::new(),
        }
    }

    pub fn hear(&mut self, Levels { levels, at }: &Levels, mut found: impl FnMut(Group)) {
        let expected = self.places.last().map_or(*at, |(_, at)| at + HOP as f64 * PER_BIT);
        if (at - expected).abs() > 2.0 * PER_BIT {
            // A second signal comes and goes.
            *self = Self::new();
        }
        self.places.push((self.end(), *at));
        for level in levels {
            let before = self.levels.last().copied().unwrap_or_default();
            self.levels.push(*level);
            self.bits = self.bits << 1 | u32::from((before > 0.0) != (*level > 0.0));
            self.weigh_beginning();
        }
        self.evidence.iter_mut().for_each(|e| *e *= FADE);
        self.choose();
        while let Some(group) = self.read() {
            found(group);
        }
        let gone = self.levels.len().saturating_sub(KEPT);
        self.levels.drain(..gone);
        self.first += gone as u64;
        let first = self.first;
        self.places.retain(|(n, _)| n + HOP as u64 > first);
    }

    fn end(&self) -> u64 {
        self.first + self.levels.len() as u64
    }

    fn weigh_beginning(&mut self) {
        let check = CHECKS.iter().rev().enumerate().filter(|(n, _)| self.bits >> n & 1 == 1).fold(0, |s, (_, c)| s ^ c);
        let which = OFFSETS.iter().position(|o| *o == check).or((check == OTHER_THIRD).then_some(2));
        if let Some(which) = which {
            let end = (self.end() % GROUP as u64) as usize;
            self.evidence[(end + GROUP - (which + 1) * BLOCK % GROUP) % GROUP] += 1.0;
        }
    }

    fn choose(&mut self) {
        let Some((best, most)) = self.evidence.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            return;
        };
        let near = |n: usize| n.abs_diff(best);
        let next = self.evidence.iter().enumerate().filter(|(n, _)| near(*n) > 0).map(|(_, e)| *e).fold(0.0, f32::max);
        if most >= ENOUGH && most >= next + AHEAD {
            self.begin = Some(best);
        } else if self.begin.is_some_and(|b| self.evidence[b] < 0.1) {
            self.begin = None;
        }
    }

    fn read(&mut self) -> Option<Group> {
        let group = GROUP as u64;
        // One bit more, because each is told by the change from the one before.
        let from = self.done.max(self.first + 1);
        let start = from + (self.begin? as u64 + group - from % group) % group;
        if start + group > self.end() {
            return None;
        }
        let after_gap = start != self.done;
        self.done = start + group;
        let place = (start - self.first) as usize;
        let mut read = |n: usize, offsets: &[u16]| {
            self.weigher.weigh(&self.levels[place + n * BLOCK - 1..place + (n + 1) * BLOCK], offsets)
        };
        let (a, b, d) = (read(0, &OFFSETS[..1]), read(1, &OFFSETS[1..2]), read(3, &OFFSETS[3..]));
        let thirds = [OFFSETS[2], OTHER_THIRD];
        let c = match (b.doubt < 0.01, b.word >> 11 & 1) {
            (true, 0) => read(2, &thirds[..1]),
            (true, _) => read(2, &thirds[1..]),
            _ => read(2, &thirds),
        };
        let end = self.done;
        let at =
            self.places.iter().rev().find(|(n, _)| *n <= end).map_or(0.0, |(n, at)| at + (end - n) as f64 * PER_BIT);
        Some(Group { blocks: [a, b, c, d], at, after_gap })
    }
}
