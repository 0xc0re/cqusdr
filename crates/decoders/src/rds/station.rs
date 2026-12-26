//! What a station says of itself, told once and only when it is certain. Wrong letters
//! are worse than late ones.

use super::{
    call::{call, character, kind},
    code::Block,
    text::{CLEAR, DOUBTFUL, Passing, Text},
};
use std::collections::VecDeque;

const REMEMBERED: usize = 20;

pub struct Told {
    pub text: String,
    pub call: Option<String>,
}

#[derive(Default)]
pub struct Station {
    /// Its number, once two groups gave the same.
    pi: Option<u16>,
    /// Another number, seen just now.
    maybe: Option<u16>,
    kind: (u16, u8),
    told_kind: Option<u16>,
    name: Text<2>,
    passing: Passing,
    /// Whether the words are the first or the second of two that take turns.
    turn: Option<u16>,
    words: Text<4>,
    /// The same in the smaller parts of the other kind of group.
    short: Text<2>,
}

/// Remembers what was said, because stations say it over and over.
#[derive(Default)]
pub struct Said(VecDeque<String>);

impl Said {
    /// Whether this is new.
    fn add(&mut self, text: &str) -> bool {
        let new = !self.0.iter().any(|s| s == text);
        if new {
            self.0.truncate(REMEMBERED - 1);
            self.0.push_front(text.to_owned());
        }
        new
    }
}

impl Station {
    /// Something between this group and the last one was lost.
    pub fn missed(&mut self) {
        self.name.missed();
        self.passing.missed();
        self.words.missed();
        self.short.missed();
    }

    pub fn hear(&mut self, [a, b, c, d]: &[Block; 4], said: &mut Said) -> Option<Told> {
        self.learn_number(a);
        let pi = self.pi?;
        if b.doubt > DOUBTFUL || (a.doubt < DOUBTFUL && a.word != pi) {
            self.missed();
            return None;
        }
        self.learn_kind(b);
        match b.word >> 11 {
            0 | 1 => {
                let (place, part, doubt) = (usize::from(b.word & 3), d.word.to_be_bytes(), b.doubt + d.doubt);
                let passed = self.passing.put(place, part, doubt);
                let done = self.name.put(place, part, doubt, 4, false);
                self.tell(pi, passed.or(done)?, true, said)
            }
            4 | 5 => {
                // Both the turn and the kind of group, which has other places in the text.
                let turn = b.word & 0x0810;
                if self.turn != Some(turn) {
                    if b.doubt > CLEAR {
                        self.missed();
                        return None;
                    }
                    self.turn = Some(turn);
                    self.words = Text::default();
                    self.short = Text::default();
                }
                let ([c1, c2], [d1, d2]) = (c.word.to_be_bytes(), d.word.to_be_bytes());
                let place = usize::from(b.word & 15);
                let done = if b.word & 0x0800 == 0 {
                    self.words.put(place, [c1, c2, d1, d2], b.doubt + c.doubt + d.doubt, 16, true)?
                } else {
                    self.short.put(place, [d1, d2], b.doubt + d.doubt, 16, true)?
                };
                self.tell(pi, done, false, said)
            }
            _ => None,
        }
    }

    fn learn_number(&mut self, a: &Block) {
        if a.doubt > DOUBTFUL {
            return;
        }
        if self.pi == Some(a.word) {
            self.maybe = None;
        } else if self.maybe == Some(a.word) {
            *self = Self { pi: Some(a.word), ..Self::default() };
        } else {
            self.maybe = Some(a.word);
        }
    }

    fn learn_kind(&mut self, b: &Block) {
        let now = b.word >> 5 & 31;
        self.kind = if self.kind.0 == now { (now, self.kind.1.saturating_add(1)) } else { (now, 0) };
    }

    fn tell(&mut self, pi: u16, bytes: Vec<u8>, name: bool, said: &mut Said) -> Option<Told> {
        let all: String = bytes.into_iter().map(character).collect();
        let mut text = all.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return None;
        }
        let call = call(pi);
        if name && let Some(call) = &call {
            text = format!("{call}, {text}");
        }
        if !said.add(&text) {
            return None;
        }
        let (number, times) = self.kind;
        if name && times >= 3 && self.told_kind != Some(number) {
            self.told_kind = Some(number);
            if let Some(kind) = kind(number) {
                text += &format!(" ({kind})");
            }
        }
        Some(Told { text, call })
    }
}
