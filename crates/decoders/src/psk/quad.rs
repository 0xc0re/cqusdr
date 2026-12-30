//! What QPSK adds to PSK31, as Peter Martinez G3PLX described it: the same bits
//! at the same speed, but each goes out twice within the last five as one of
//! four turns of the phase. The likeliest text is found with Viterbi's method.
//!
//! The fine tuning can be off by a quarter of the speed, which adds a quarter
//! turn to every step. So all four cases are read. Those half the speed apart
//! agree with the code alike, but one has every bit the wrong way around, and
//! gives itself away by characters that don't exist.

use super::varicode;
use cq_proto::Iq;
use std::collections::VecDeque;

const TAPS: [u32; 2] = [0b1_0111, 0b1_1001];
const STATES: usize = 16;
/// Bits after which a decision is final.
const DEPTH: usize = 32;
/// Bits over which it is judged how well they agree with the code, half of them after the one that is read.
const JUDGED: usize = 40;
/// Share of the received turns that must agree.
const AGREED: f32 = 0.8;

/// The turn for the last five bits, the newest lowest.
const TURNS: [Iq; 2 * STATES] = {
    let mut turns = [Iq::new(0.0, 0.0); 2 * STATES];
    let mut bits = 0;
    while bits < turns.len() {
        let coded = [(bits as u32 & TAPS[0]).count_ones() % 2 == 1, (bits as u32 & TAPS[1]).count_ones() % 2 == 1];
        turns[bits] = match coded {
            [false, false] => Iq::new(-1.0, 0.0),
            [false, true] => Iq::new(1.0, 0.0),
            [true, false] => Iq::new(0.0, -1.0),
            [true, true] => Iq::new(0.0, 1.0),
        };
        bits += 1;
    }
    turns
};

pub struct Letter {
    pub pos: f64,
    pub text: char,
}

#[derive(Clone, Copy)]
struct Bit {
    pos: f64,
    one: bool,
    agreed: f32,
}

struct Reading {
    score: [f32; STATES],
    from: VecDeque<u16>,
    heard: VecDeque<(Iq, f64)>,
    judged: VecDeque<Bit>,
    reader: varicode::Reader,
    char_at: Option<f64>,
    /// Bits of the newest character so far, and how many of late did not exist.
    code: usize,
    strange: f32,
}

impl Reading {
    fn new() -> Self {
        Self {
            score: [0.0; STATES],
            from: VecDeque::new(),
            heard: VecDeque::new(),
            judged: VecDeque::new(),
            reader: varicode::Reader::new(),
            char_at: None,
            code: 0,
            strange: 0.0,
        }
    }

    fn credible(&self) -> f32 {
        self.agreed() - 0.1 * self.strange
    }

    fn check(&mut self, one: bool) {
        self.code = self.code << 1 | usize::from(one);
        let ended = self.code & 3 == 0;
        if self.code >= 1 << 12 || ended && self.code > 0 {
            self.strange = self.strange * 0.8 + if ended && self.reader.knows(self.code >> 2) { 0.0 } else { 1.0 };
            self.code = 0;
        }
    }

    fn agreed(&self) -> f32 {
        self.judged.iter().map(|b| b.agreed).sum::<f32>() / JUDGED as f32
    }

    fn decide(&mut self, turn: Iq, pos: f64) -> Option<Bit> {
        let mut from = 0u16;
        let mut next = [0.0; STATES];
        for (state, score) in next.iter_mut().enumerate() {
            let old = state >> 1;
            let worth = |bits: usize| (turn * TURNS[bits].conj()).re;
            let a = self.score[old] + worth(state);
            let b = self.score[old | (STATES / 2)] + worth(state | STATES);
            *score = a.max(b);
            from |= u16::from(b > a) << state;
        }
        let best = (0..STATES).max_by(|a, b| next[*a].total_cmp(&next[*b])).unwrap_or(0);
        let top = next[best];
        self.score = next.map(|s| s - top);
        self.from.push_back(from);
        self.heard.push_back((turn, pos));
        if self.from.len() <= DEPTH {
            return None;
        }
        let state = self.from.iter().skip(1).rev().fold(best, |s, from| s >> 1 | ((from >> s & 1) as usize) << 3);
        let from = self.from.pop_front()?;
        let (turn, pos) = self.heard.pop_front()?;
        let sent = TURNS[state | ((from >> state & 1) as usize) << 4];
        Some(Bit { pos, one: state & 1 == 1, agreed: (turn * sent.conj()).re })
    }

    fn push(&mut self, turn: Iq, pos: f64) -> Option<Letter> {
        let bit = self.decide(turn, pos)?;
        self.check(bit.one);
        self.judged.push_back(bit);
        if self.judged.len() < JUDGED {
            return None;
        }
        let near = |bits: std::ops::Range<usize>| {
            let count = bits.len() as f32;
            self.judged.range(bits).map(|b| b.agreed).sum::<f32>() / count
        };
        let half = JUDGED / 2;
        let good = self.agreed() > AGREED && near(half - 8..half + 1).max(near(half..half + 9)) > AGREED;
        let bit = self.judged[half];
        self.judged.pop_front();
        if !good {
            self.reader.reset();
            self.char_at = None;
            return None;
        }
        if bit.one && self.char_at.is_none() {
            self.char_at = Some(bit.pos);
        }
        let letter = self.reader.push(bit.one).map(|text| Letter { pos: self.char_at.unwrap_or(bit.pos), text });
        if !bit.one && self.reader.at_gap() {
            self.char_at = None;
        }
        letter
    }
}

pub struct Quad {
    readings: [Reading; 4],
}

impl Quad {
    pub fn new() -> Self {
        Self { readings: std::array::from_fn(|_| Reading::new()) }
    }

    /// One turn of the phase, of length 1. The letter it completes, and by how
    /// many quarters of the speed the tuning is off.
    pub fn push(&mut self, turn: Iq, pos: f64) -> Option<(Letter, i8)> {
        let quarters = [Iq::new(1.0, 0.0), Iq::new(0.0, -1.0), Iq::new(-1.0, 0.0), Iq::new(0.0, 1.0)];
        let letters: Vec<_> =
            self.readings.iter_mut().zip(quarters).map(|(r, quarter)| r.push(turn * quarter, pos)).collect();
        let sure = |n: &usize| self.readings[*n].credible();
        let best = (0..4).max_by(|a, b| sure(a).total_cmp(&sure(b)))?;
        let letter = letters.into_iter().nth(best)??;
        Some((letter, [0, 1, 2, -1][best]))
    }
}

#[cfg(test)]
pub fn turns(bits: &[bool]) -> Vec<Iq> {
    let mut register = 0;
    let push = |bit: &bool| {
        register = (register << 1 | usize::from(*bit)) & 31;
        TURNS[register]
    };
    bits.iter().map(push).collect()
}

#[test]
fn reads_its_own() {
    use super::varicode::encode;
    let mut bits = vec![false; 60];
    for c in "the quick brown fox".chars() {
        bits.extend(encode(c).expect("ascii").bytes().map(|b| b == b'1'));
        bits.extend([false, false]);
    }
    bits.extend([false; 120]);
    for (quarter, turned) in [(0, Iq::new(1.0, 0.0)), (1, Iq::new(0.0, 1.0)), (-1, Iq::new(0.0, -1.0))] {
        let mut quad = Quad::new();
        let read: Vec<_> =
            turns(&bits).iter().enumerate().filter_map(|(n, t)| quad.push(t * turned, n as f64)).collect();
        assert_eq!(read.iter().map(|(l, _)| l.text).collect::<String>(), "the quick brown fox");
        assert!(read.iter().all(|(_, q)| *q == quarter));
    }
}
