//! Finds characters in a stream of soft bits: start (space), five data bits,
//! stop (mark, usually one and a half bits long).

use super::baudot::{Alphabet, Reader};
use crate::history::History;
use std::collections::VecDeque;

/// Evidence beyond this counts as certain.
const CERTAIN: f32 = 5.0;
/// Characters judged together.
const JUDGED: usize = 8;
const OPEN: f32 = 0.66;
/// One very doubtful character is left out even in good company.
const DOUBTFUL: f32 = 0.25;
/// Where a transmission begins or ends, noise is close: ask for more.
const DOUBTFUL_AT_EDGE: f32 = 0.6;

struct Read {
    pos: usize,
    /// None when no character fits here.
    code: Option<u8>,
    /// 1 when every bit was certain, negative when the frame did not fit.
    fit: f32,
}

pub struct Framer {
    per_bit: f32,
    /// Positive for mark, one value per sample, for a bit centered there.
    bits: History<f32>,
    /// Where the next start bit may begin to be looked for (its middle).
    from: usize,
    reader: Reader,
    /// Waiting to be judged with the characters around them.
    waiting: VecDeque<Read>,
    /// Fits of characters already dealt with.
    passed: VecDeque<f32>,
}

impl Framer {
    pub fn new(per_bit: f32, alphabet: Alphabet) -> Self {
        Self {
            per_bit,
            bits: History::new(),
            from: 0,
            reader: Reader::new(alphabet),
            waiting: VecDeque::new(),
            passed: VecDeque::new(),
        }
    }

    pub fn push(&mut self, bit: f32) {
        self.bits.push(bit.clamp(-CERTAIN, CERTAIN) / CERTAIN);
        // Room for the search and the whole character after it.
        if self.bits.end() > self.from + (8.5 * self.per_bit) as usize {
            self.look();
        }
    }

    fn bit(&self, start: usize, k: f32) -> f32 {
        self.bits.get(start + (k * self.per_bit).round() as usize).unwrap_or(0.0)
    }

    /// How well a character starting here fits.
    fn fit(&self, start: usize) -> f32 {
        let data: f32 = (1..=5).map(|k| self.bit(start, k as f32).abs()).sum();
        (data - self.bit(start, 0.0) + self.bit(start, 6.0)) / 7.0
    }

    fn look(&mut self) {
        let start = self.from;
        if self.bit(start, 0.0) >= 0.0 {
            self.from += 1;
            self.bits.forget_before(self.from);
            return;
        }
        // A start bit begins here; its best sampling point is a little later.
        let reach = (self.per_bit * 0.7) as usize;
        let best = (start..=start + reach).max_by(|a, b| self.fit(*a).total_cmp(&self.fit(*b))).unwrap_or(start);
        let framed = self.bit(best, 0.0) < 0.0 && self.bit(best, 6.0) > 0.0;
        if framed {
            let code = (1..=5).fold(0, |c, k| c | u8::from(self.bit(best, k as f32) > 0.0) << (k - 1));
            self.waiting.push_back(Read { pos: best, code: Some(code), fit: self.fit(best) });
            self.from = best + (6.4 * self.per_bit) as usize;
        } else {
            let (first, stop) = (-self.bit(best, 0.0), self.bit(best, 6.0));
            self.waiting.push_back(Read { pos: best, code: None, fit: first.min(stop).min(0.0) - 0.3 });
            self.from = start + self.per_bit as usize;
        }
        self.bits.forget_before(self.from);
    }

    /// How well the characters still waiting fit, to compare the two polarities.
    pub fn quality(&self) -> f32 {
        let sum: f32 = self.waiting.iter().map(|r| r.fit).sum();
        sum / self.waiting.len().max(JUDGED / 2) as f32
    }

    /// Characters that can be trusted, with the position of their first bit.
    /// Those that are not wanted (other polarity) are only used for judging.
    pub fn take(&mut self, wanted: bool) -> Vec<(usize, char)> {
        let mut out = Vec::new();
        // When sending has stopped, judge the last ones with what there is.
        let quiet = self.waiting.back().is_some_and(|r| r.pos + (25.0 * self.per_bit) as usize <= self.bits.end());
        while self.waiting.len() >= JUDGED || (quiet && !self.waiting.is_empty()) {
            let after = self.waiting.iter().take(JUDGED).map(|r| r.fit).sum::<f32>() / JUDGED as f32;
            let Some(read) = self.waiting.pop_front() else { break };
            self.passed.push_back(read.fit);
            if self.passed.len() > JUDGED {
                self.passed.pop_front();
            }
            let before = self.passed.iter().sum::<f32>() / JUDGED as f32;
            let least = if before.min(after) > OPEN * 0.75 { DOUBTFUL } else { DOUBTFUL_AT_EDGE };
            if before.max(after) <= OPEN {
                // Noise must not leave a new signal in figures.
                self.reader.reset();
            } else if let Some(text) = read.code.and_then(|code| self.reader.push(code))
                && wanted
                && read.fit > least
            {
                out.push((read.pos.saturating_sub((self.per_bit / 2.0) as usize), text));
            }
        }
        out
    }
}
