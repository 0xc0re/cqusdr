//! The blocks of 26 bits: 16 that say something and 10 that check them.

/// `x^10 + x^8 + x^7 + x^5 + x^4 + x^3 + 1`
const POLYNOMIAL: u16 = 0x5B9;
const STATES: usize = 1024;
pub const BLOCK: usize = 26;

/// What is added to the check, which tells the four blocks of a group apart. The third
/// has another in groups of version B.
pub const OFFSETS: [u16; 4] = [0x0FC, 0x198, 0x168, 0x1B4];
pub const OTHER_THIRD: u16 = 0x350;

/// What each bit adds to the check.
const fn checks() -> [u16; BLOCK] {
    let mut out = [0; BLOCK];
    let mut x = 1u16;
    let mut n = BLOCK;
    while n > 0 {
        n -= 1;
        out[n] = x;
        x <<= 1;
        if x & 0x400 != 0 {
            x ^= POLYNOMIAL;
        }
    }
    out
}

pub const CHECKS: [u16; BLOCK] = checks();

/// Noise turns weak bits over. Where strong ones have to be wrong, something else is going
/// on, and the most likely block says nothing.
const TOO_MUCH: f32 = 14.0;

#[derive(Debug, Clone, Copy)]
pub struct Block {
    pub word: u16,
    /// Chance that it is wrong, if a block was sent here.
    pub doubt: f32,
}

/// Weighs all 65,536 blocks at once, by walking through the bits and keeping the best and
/// the sum of all ways to come to each check so far.
pub struct Weigher {
    best: Vec<[f32; 2]>,
    sum: Vec<[f32; 2]>,
    new_best: Vec<[f32; 2]>,
    new_sum: Vec<[f32; 2]>,
    /// For each bit, check and level: whether the level before was the other one.
    came: Vec<[bool; 2]>,
}

impl Weigher {
    pub fn new() -> Self {
        let empty = || vec![[0.0; 2]; STATES];
        Self {
            best: empty(),
            sum: empty(),
            new_best: empty(),
            new_sum: empty(),
            came: vec![[false; 2]; STATES * BLOCK],
        }
    }

    /// `levels` begin with the last one before the block, because a one is sent as a change.
    pub fn weigh(&mut self, levels: &[f32], offsets: &[u16]) -> Block {
        let nothing = Block { word: 0, doubt: 1.0 };
        if levels.len() != BLOCK + 1 {
            return nothing;
        }
        let chance = |x: f32| {
            let up = 1.0 / (1.0 + (-x).exp());
            [1.0 - up, up]
        };
        self.best.fill([0.0; 2]);
        self.sum.fill([0.0; 2]);
        self.best[0] = chance(levels[0]);
        self.sum[0] = self.best[0];
        for (n, level) in levels[1..].iter().enumerate() {
            let p = chance(*level);
            let check = usize::from(CHECKS[n]);
            let came = &mut self.came[n * STATES..(n + 1) * STATES];
            for state in 0..STATES {
                // The same level again is a zero, another a one, which changes the check.
                let (same, other) = (self.best[state], self.best[state ^ check]);
                let (sum_same, sum_other) = (self.sum[state], self.sum[state ^ check]);
                came[state] = [other[1] > same[0], other[0] > same[1]];
                self.new_best[state] = [same[0].max(other[1]) * p[0], same[1].max(other[0]) * p[1]];
                self.new_sum[state] = [(sum_same[0] + sum_other[1]) * p[0], (sum_same[1] + sum_other[0]) * p[1]];
            }
            std::mem::swap(&mut self.best, &mut self.new_best);
            std::mem::swap(&mut self.sum, &mut self.new_sum);
        }
        let weight = |offset: u16| self.sum[usize::from(offset)].iter().sum::<f32>();
        let Some(offset) = offsets.iter().copied().max_by(|a, b| weight(*a).total_cmp(&weight(*b))) else {
            return nothing;
        };
        let all: f32 = offsets.iter().map(|o| weight(*o)).sum();
        let mut state = usize::from(offset);
        let mut level = usize::from(self.best[state][1] > self.best[state][0]);
        let best = self.best[state][level];
        let mut bits = 0u32;
        // What was heard clearly and yet has to be wrong for this block to be right.
        let mut against = 0.0;
        let mut overturn = |n: usize, level: usize| {
            if (levels[n] > 0.0) != (level == 1) {
                against += levels[n].abs();
            }
        };
        for n in (0..BLOCK).rev() {
            overturn(n + 1, level);
            if self.came[n * STATES + state][level] {
                bits |= 1 << (BLOCK - 1 - n);
                state ^= usize::from(CHECKS[n]);
                level ^= 1;
            }
        }
        overturn(0, level);
        let doubt = if all > 0.0 && against < TOO_MUCH { (1.0 - best / all).max(0.0) } else { 1.0 };
        Block { word: (bits >> 10) as u16, doubt }
    }
}
