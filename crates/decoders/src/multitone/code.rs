//! Undoes what protects the text of MFSK16 and THOR: IZ8BLY's diagonal interleaver,
//! which spreads the four bits of a tone over 30 others, and the usual code of rate
//! one half with seven bits of memory (Viterbi's method).

use std::collections::VecDeque;

/// Tones by which each of the four bits is later than the one before it.
pub const STAGE: usize = 10;
/// Tones from the first bit of a group of four to its last.
pub const SPREAD: usize = 3 * STAGE;

/// Which of the last seven bits, the newest lowest, make up each coded bit.
pub const TAPS: [u32; 2] = [0b110_1101, 0b100_1111];
const STATES: usize = 64;
/// Bits after which a decision is final.
pub const DEPTH: usize = 45;

/// Puts the four bits of each tone back beside those they were coded with. A bit is
/// a number: above zero for 1, and larger the surer it is.
#[derive(Debug, Clone)]
pub struct Unspread {
    past: VecDeque<[f32; 4]>,
}

impl Unspread {
    pub fn new() -> Self {
        Self { past: VecDeque::from(vec![[0.0; 4]; SPREAD + 1]) }
    }

    pub fn push(&mut self, tone: [f32; 4]) -> [f32; 4] {
        self.past.pop_front();
        self.past.push_back(tone);
        std::array::from_fn(|i| self.past[i * STAGE][i])
    }
}

/// One decided bit, and how well what was received agrees with it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bit {
    pub one: bool,
    pub agreed: f32,
    /// What `agreed` would be had nothing been misread.
    pub most: f32,
}

#[derive(Debug, Clone)]
pub struct Viterbi {
    score: [f32; STATES],
    /// For each bit time, which of its two forerunners each state came from.
    from: VecDeque<u64>,
    heard: VecDeque<[f32; 2]>,
}

const fn coded(register: usize, taps: u32) -> f32 {
    if (register as u32 & taps).count_ones() % 2 == 1 { 1.0 } else { -1.0 }
}

const SIGNS: [[f32; 2]; 2 * STATES] = {
    let mut signs = [[0.0; 2]; 2 * STATES];
    let mut i = 0;
    while i < signs.len() {
        signs[i] = [coded(i, TAPS[0]), coded(i, TAPS[1])];
        i += 1;
    }
    signs
};

impl Viterbi {
    pub fn new() -> Self {
        Self { score: [0.0; STATES], from: VecDeque::new(), heard: VecDeque::new() }
    }

    /// The bit sent [`DEPTH`] before this pair of coded bits.
    pub fn push(&mut self, pair: [f32; 2]) -> Option<Bit> {
        let worth = |register: usize| SIGNS[register][0] * pair[0] + SIGNS[register][1] * pair[1];
        let mut from = 0u64;
        let mut next = [0.0; STATES];
        for (state, score) in next.iter_mut().enumerate() {
            let old = state >> 1;
            let a = self.score[old] + worth(state);
            let b = self.score[old | (STATES / 2)] + worth(state | STATES);
            *score = a.max(b);
            from |= u64::from(b > a) << state;
        }
        let best = (0..STATES).max_by(|a, b| next[*a].total_cmp(&next[*b])).unwrap_or(0);
        let top = next[best];
        self.score = next.map(|s| s - top);
        self.from.push_back(from);
        self.heard.push_back(pair);
        if self.from.len() <= DEPTH {
            return None;
        }
        let state = self.from.iter().skip(1).rev().fold(best, |s, from| s >> 1 | ((from >> s & 1) as usize) << 5);
        let from = self.from.pop_front()?;
        let heard = self.heard.pop_front()?;
        let signs = SIGNS[state | ((from >> state & 1) as usize) << 6];
        Some(Bit {
            one: state & 1 == 1,
            agreed: signs[0] * heard[0] + signs[1] * heard[1],
            most: heard[0].abs() + heard[1].abs(),
        })
    }
}
