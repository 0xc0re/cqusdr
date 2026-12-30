//! Letters that are held back until those around them show that there is a signal.
//!
//! For modes that decode something from noise too, only with less certainty.
//! There is a row of letters for each way to read the signal.

use std::collections::VecDeque;

/// Letters judged on each side of the one that is read.
const SIDE: usize = 6;
const JUDGED: usize = 2 * SIDE + 1;
/// How much the letters before still count with each new one, in the choice of a row.
const KEPT: f32 = 0.93;

#[derive(Debug, Clone)]
pub struct Row {
    letters: VecDeque<(f32, u8)>,
    fit: f32,
}

impl Row {
    pub const LEN: usize = JUDGED;

    pub fn new() -> Self {
        Self { letters: VecDeque::from(vec![(0.0, 0); JUDGED]), fit: 0.0 }
    }

    /// How sure a letter is, and how much it speaks for this way to read.
    pub fn push(&mut self, sure: f32, fit: f32, code: u8) {
        self.fit = self.fit * KEPT + fit;
        self.letters.pop_front();
        self.letters.push_back((sure, code));
    }

    pub fn fit(&self) -> f32 {
        self.fit
    }

    pub fn sure(&self) -> f32 {
        self.letters.iter().map(|l| l.0).sum::<f32>() / JUDGED as f32
    }

    /// The letter so many before the newest, if there is a signal on one side of
    /// it and it is part of that, or on both sides.
    fn letter(&self, back: usize, enough: f32) -> Option<u8> {
        let at = JUDGED - 1 - back;
        let mean =
            |from: usize, to: usize| self.letters.range(from..to).map(|l| l.0).sum::<f32>() / (to - from).max(1) as f32;
        let (before, after) = (mean(at.saturating_sub(SIDE), at), mean(at + 1, JUDGED));
        let (sure, code) = self.letters[at];
        let best = before.max(after);
        let belongs = sure > 0.5 * best || before.min(after) > enough.max(0.4 * best);
        if best <= enough || !belongs {
            return None;
        }
        let heard = |l: &&(f32, u8)| l.0 > 0.5 * best;
        // A plain carrier is always the same letter.
        let mut kinds: Vec<u8> = self.letters.iter().filter(heard).map(|l| l.1).collect();
        kinds.sort_unstable();
        kinds.dedup();
        // The same several times where the signal begins or ends means that
        // nobody types yet. Mistuned, that looks like a letter.
        let same = |l: &&(f32, u8)| heard(l) && l.1 == code;
        let later = self.letters.range(at + 1..).take_while(same).count();
        let earlier = self.letters.range(..at).rev().take_while(same).count();
        let begins = at.checked_sub(earlier + 1).is_some_and(|n| !heard(&&self.letters[n]));
        let ends = self.letters.get(at + later + 1).is_some_and(|l| !heard(&l));
        let idle = earlier + later >= 2 && (begins || ends);
        (kinds.len() >= 3 && !idle).then_some(code)
    }
}

/// Takes letters from the best row, each once.
#[derive(Debug, Clone, Default)]
pub struct Taker {
    /// Where the last one began, taken or not.
    last: Option<f64>,
    /// Where the last one began that was taken.
    taken: Option<f64>,
}

impl Taker {
    /// The rows were read anew. What was not taken before may be there now.
    pub fn look_again(&mut self) {
        self.last = self.taken;
    }

    /// What is ready in a row whose newest letter begins at `newest`, with one
    /// every `period`, where the signal beside it is sure `enough`.
    pub fn take(&mut self, row: &Row, newest: f64, period: f64, enough: f32) -> Vec<(u8, f64)> {
        let mut ready = Vec::new();
        for back in (SIDE..JUDGED).rev() {
            let pos = newest - back as f64 * period;
            if self.last.is_none_or(|last| pos > last + period / 2.0) {
                self.last = Some(pos);
                if let Some(code) = row.letter(back, enough) {
                    self.taken = Some(pos);
                    ready.push((code, pos));
                }
            }
        }
        ready
    }
}
