//! Olivia and Contestia: text spread over many tones and a long block, so that
//! it can be read below the noise.
//!
//! From the published description of Olivia by its author Pawel Jalocha. A
//! character is one of 64 (Contestia: 32) Walsh functions, upright or inverted.
//! A block carries as many characters as a tone carries bits; each symbol holds
//! one bit of each of them. Nothing marks where a block begins and the tuning
//! may be off, so every start and every offset is tried all the time, and the
//! one where the functions fit best wins. How well noise can fit is known, and
//! what fits no better is not printed.

use crate::text::{Char, Engine};
use cq_proto::Iq;
use rustfft::{Fft, FftPlanner};
use std::{collections::VecDeque, f32::consts::PI, sync::Arc};

/// Looks per symbol, and steps per distance between two tones.
const FINE: usize = 4;
/// How far the tuning may be off, in hertz.
pub const REACH_HZ: f32 = 55.0;
/// What one block passes on to the next in the choice of where blocks begin.
const CARRY: f32 = 0.5;
const MOST_CARRIED: f32 = 0.25;
const LONGEST: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Olivia,
    Contestia,
}

impl Kind {
    /// Symbols in a block.
    const fn len(self) -> usize {
        match self {
            Self::Olivia => 64,
            Self::Contestia => 32,
        }
    }

    /// The bit that is mixed into a symbol, for each character of the block.
    const fn scramble(self, character: usize, symbol: usize) -> bool {
        let (code, turn) = match self {
            Self::Olivia => (0xE257_E6D0_2915_74EC_u64, 13),
            Self::Contestia => (0xEDB8_8320, 5),
        };
        code >> ((symbol + turn * character) % self.len()) & 1 == 1
    }

    fn letter(self, code: usize) -> Option<char> {
        let byte = u8::try_from(code).ok()?;
        match (self, byte) {
            (Self::Olivia, b'\r') | (Self::Contestia, 60) => Some('\n'),
            (Self::Olivia, b' '..=b'~') => Some(byte.into()),
            (Self::Contestia, 59) => Some(' '),
            (Self::Contestia, 1..=58) => Some((byte + 32).into()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub kind: Kind,
    pub tones: usize,
    pub width_hz: f32,
}

impl Settings {
    /// Between two tones, and symbols per second.
    fn spacing(self) -> f32 {
        self.width_hz / self.tones as f32
    }

    /// Samples per second the engine needs.
    pub fn rate(self) -> f32 {
        if self.width_hz > 500.0 { 2000.0 } else { 1000.0 }
    }
}

/// How well blocks must fit before they are printed.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// One alone.
    alone: f32,
    /// Two in a row, on average.
    pair: f32,
    /// Each of the two.
    least: f32,
}

/// Where in time and frequency a block was found.
#[derive(Debug, Clone, Copy, Default)]
struct Look {
    offset: usize,
    fit: f32,
    /// With what the blocks before it had.
    total: f32,
}

struct Block {
    frame: usize,
    offset: usize,
    fit: f32,
    chars: Vec<Char>,
    printed: bool,
}

pub struct Olivia {
    settings: Settings,
    limits: Limits,
    /// Bits per symbol and characters per block.
    bits: usize,
    /// Samples per symbol.
    per_symbol: usize,
    /// Offsets tried to each side.
    reach: usize,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    work: Vec<Iq>,
    scratch: Vec<Iq>,
    waiting: Vec<Iq>,
    /// Looks taken so far. The next tables are rings with a row for each.
    frame: usize,
    rows: usize,
    power: Vec<f32>,
    /// How sure each bit is a one (1) or a zero (-1), for each offset.
    soft: Vec<f32>,
    totals: Vec<f32>,
    looks: VecDeque<Look>,
    last: Option<Block>,
}

/// The pulse of one tone, two symbols long, as the description gives it.
fn pulse(x: f32) -> f32 {
    1.0 + 1.191_378_6 * x.cos()
        - 0.079_301_86 * (2.0 * x).cos()
        - 0.217_144_2 * (3.0 * x).cos()
        - 0.001_452_607_6 * (4.0 * x).cos()
}

fn walsh(values: &mut [f32]) {
    let mut half = 1;
    while half < values.len() {
        for pair in values.chunks_exact_mut(2 * half) {
            let (a, b) = pair.split_at_mut(half);
            for (a, b) in a.iter_mut().zip(b) {
                (*a, *b) = (*a + *b, *a - *b);
            }
        }
        half *= 2;
    }
}

impl Olivia {
    pub fn new(settings: Settings) -> Self {
        let bits = settings.tones.ilog2() as usize;
        let per_symbol = (settings.rate() / settings.spacing()) as usize;
        let reach = (REACH_HZ / settings.spacing() * FINE as f32).ceil() as usize;
        let len = settings.kind.len();
        // The block, the half of the next in which a better one may show up, and a rest.
        let rows = FINE * len * 2;
        let window =
            (0..2 * per_symbol).map(|n| pulse((n as f32 + 0.5) / per_symbol as f32 * PI - PI)).collect::<Vec<_>>();
        let fft = FftPlanner::new().plan_fft_forward(FINE * per_symbol);
        // In noise the fit is spread evenly around this, less so with more characters.
        let (middle, spread) = match settings.kind {
            Kind::Olivia => (0.118, 0.034),
            Kind::Contestia => (0.2, 0.06),
        };
        let above = |times: f32| middle + times * spread / (bits as f32).sqrt();
        Self {
            settings,
            limits: Limits { alone: above(12.0), pair: above(6.5), least: above(4.5) },
            bits,
            per_symbol,
            reach,
            work: vec![Iq::default(); FINE * per_symbol],
            scratch: vec![Iq::default(); fft.get_inplace_scratch_len()],
            fft,
            window,
            waiting: Vec::new(),
            frame: 0,
            rows,
            power: vec![0.0; rows * FINE * per_symbol],
            soft: vec![0.0; rows * (2 * reach + 1) * bits],
            totals: vec![0.0; rows * (2 * reach + 1)],
            looks: VecDeque::new(),
            last: None,
        }
    }

    fn offsets(&self) -> usize {
        2 * self.reach + 1
    }

    /// Looks from one block to the next.
    fn block(&self) -> usize {
        FINE * self.settings.kind.len()
    }

    /// Where the strength of a tone is in a row of `power`.
    fn bin(&self, tone: usize, offset: usize) -> usize {
        let size = FINE * self.per_symbol;
        let up = FINE * tone + FINE / 2 + offset + size;
        (up - FINE * self.settings.tones / 2 - self.reach) % size
    }

    fn look(&mut self, out: &mut Vec<Char>) {
        let size = FINE * self.per_symbol;
        self.work.fill(Iq::default());
        for ((w, z), p) in self.work.iter_mut().zip(&self.waiting).zip(&self.window) {
            *w = z * p;
        }
        self.fft.process_with_scratch(&mut self.work, &mut self.scratch);
        let row = self.frame % self.rows;
        for (p, z) in self.power[row * size..].iter_mut().zip(&self.work) {
            *p = z.norm_sqr();
        }
        for offset in 0..self.offsets() {
            let (mut all, mut ones) = (0.0, [0.0; 8]);
            for tone in 0..self.settings.tones {
                let power = self.power[row * size + self.bin(tone, offset)];
                let symbol = gray(tone);
                all += power;
                for (bit, one) in ones[..self.bits].iter_mut().enumerate() {
                    *one += if symbol >> bit & 1 == 1 { power } else { 0.0 };
                }
            }
            let at = (row * self.offsets() + offset) * self.bits;
            for (soft, one) in self.soft[at..at + self.bits].iter_mut().zip(ones) {
                *soft = if all > 0.0 { 2.0 * one / all - 1.0 } else { 0.0 };
            }
        }
        self.weigh();
        self.frame += 1;
        self.choose(out);
    }

    /// How well a block that ends with this look fits, at each offset.
    fn weigh(&mut self) {
        let (offsets, block) = (self.offsets(), self.block());
        let mut best = Look::default();
        for offset in 0..offsets {
            let mut total = 0.0;
            if self.frame + FINE >= block {
                let fit = self.fit(self.frame, offset);
                let near = offset.saturating_sub(1)..=(offset + 1).min(offsets - 1);
                let mut before = 0.0f32;
                if self.frame > block {
                    for frame in self.frame - block - 1..=self.frame - block + 1 {
                        let at = frame % self.rows * offsets;
                        before =
                            self.totals[at + near.start()..=at + near.end()].iter().copied().fold(before, f32::max);
                    }
                }
                total = fit + (CARRY * before).min(MOST_CARRIED);
                if total > best.total {
                    best = Look { offset, fit, total };
                }
            }
            self.totals[self.frame % self.rows * offsets + offset] = total;
        }
        self.looks.push_back(best);
        if self.looks.len() > block + 1 {
            self.looks.pop_front();
        }
    }

    /// The strengths of all functions for one character of the block that ends with `frame`.
    fn functions(&self, frame: usize, offset: usize, character: usize, into: &mut [f32]) -> f32 {
        let len = self.settings.kind.len();
        let first = frame + FINE - self.block();
        let mut all = 0.0;
        for (symbol, value) in into.iter_mut().enumerate().take(len) {
            let row = (first + FINE * symbol) % self.rows;
            let bit = (character + symbol) % self.bits;
            let soft = self.soft[(row * self.offsets() + offset) * self.bits + bit];
            all += soft * soft;
            *value = if self.settings.kind.scramble(character, symbol) { soft } else { -soft };
        }
        walsh(into);
        all * len as f32
    }

    /// 1 for a perfect block; noise has a little by chance.
    fn fit(&self, frame: usize, offset: usize) -> f32 {
        let mut work = [0.0; LONGEST];
        let values = &mut work[..self.settings.kind.len()];
        let mut sum = 0.0;
        for character in 0..self.bits {
            let all = self.functions(frame, offset, character, values);
            let most = values.iter().fold(0.0f32, |m, v| m.max(v * v));
            sum += if all > 0.0 { most / all } else { 0.0 };
        }
        sum / self.bits as f32
    }

    /// Take the look half a block ago if none around it is better.
    fn choose(&mut self, out: &mut Vec<Char>) {
        let block = self.block();
        if self.looks.len() <= block {
            return;
        }
        let middle = block / 2;
        let it = self.looks[middle];
        let earlier = self.looks.range(..middle).any(|l| l.total >= it.total);
        let later = self.looks.range(middle + 1..).any(|l| l.total > it.total);
        if earlier || later || it.fit < self.limits.least {
            return;
        }
        let frame = self.frame - 1 - middle;
        let new = self.read(frame, it);
        let follows = |l: &Block| {
            let looks = frame - l.frame;
            l.offset.abs_diff(it.offset) <= 1 && looks.abs_diff(block) <= 2 && (l.fit + it.fit) / 2.0 > self.limits.pair
        };
        let before = self.last.take().filter(follows);
        let printed = before.is_some() || it.fit > self.limits.alone;
        if let Some(before) = before.filter(|b| !b.printed) {
            out.extend(before.chars);
        }
        if printed {
            out.extend(&new.chars);
        }
        self.last = Some(Block { printed, ..new });
    }

    fn read(&self, frame: usize, look: Look) -> Block {
        let len = self.settings.kind.len();
        let mut work = [0.0; LONGEST];
        let values = &mut work[..len];
        let mut codes = Vec::with_capacity(self.bits);
        let mut symbols = [0usize; LONGEST];
        for character in 0..self.bits {
            self.functions(frame, look.offset, character, values);
            let (code, value) = values
                .iter()
                .copied()
                .enumerate()
                .fold((0, 0.0f32), |best, now| if now.1.abs() > best.1.abs() { now } else { best });
            // The functions of the mode run backwards, which inverts every other one.
            let upper = (value < 0.0) != (code.count_ones() % 2 == 1);
            codes.push(if upper { code + len } else { code });
            for (n, symbol) in symbols[..len].iter_mut().enumerate() {
                let up = (value > 0.0) == ((code & n).count_ones() % 2 == 0);
                let one = up == self.settings.kind.scramble(character, n);
                *symbol |= usize::from(one) << ((character + n) % self.bits);
            }
        }
        // Compare the tones it says were sent with the strength of the others,
        // and with what lies right beside them.
        let first = frame + FINE - self.block();
        let size = FINE * self.per_symbol;
        let mut sent = [0.0; 3];
        let mut rest = Vec::with_capacity(len * self.settings.tones);
        for (n, symbol) in symbols[..len].iter().enumerate() {
            let row = (first + FINE * n) % self.rows * size;
            for tone in 0..self.settings.tones {
                let bin = self.bin(tone, look.offset);
                if gray(tone) == *symbol {
                    for (side, sum) in sent.iter_mut().enumerate() {
                        *sum += self.power[row + (bin + size + side - 1) % size] / len as f32;
                    }
                } else {
                    rest.push(self.power[row + bin]);
                }
            }
        }
        // The pulses leak a little into the other tones: on average this much of the
        // signal, but into the weakest quarter hardly any when there are many tones.
        let leaked = 0.088 / self.settings.tones as f32 * sent[1];
        let average = rest.iter().sum::<f32>() / rest.len() as f32;
        let quarter = rest.len() / 4;
        let weakest = *rest.select_nth_unstable_by(quarter, f32::total_cmp).1 / 0.2877;
        let noise = weakest.min((average - leaked).max(average / 4.0));
        let spacing = self.settings.spacing();
        let [l, m, r] = sent.map(|p| p.max(1e-30).ln());
        let bend = l - 2.0 * m + r;
        let between = if bend < 0.0 { (0.5 * (l - r) / bend).clamp(-0.7, 0.7) } else { 0.0 };
        let ratio = (m - 0.25 * (l - r) * between).exp() / noise.max(1e-30) - 1.0;
        let snr_db = 10.0 * (ratio.clamp(1e-3, 1e6) * spacing / 2500.0).log10();
        let offset_hz = (look.offset as f32 - self.reach as f32 + between) * spacing / FINE as f32;
        let step = (len * self.per_symbol) as f64 / self.bits as f64;
        // The first tone is strongest half its length after the look begins.
        let begins = ((first * self.per_symbol / FINE) + self.per_symbol / 2) as f64;
        let chars = codes
            .into_iter()
            .enumerate()
            .filter_map(|(n, code)| {
                let text = self.settings.kind.letter(code)?;
                Some(Char { pos: begins + n as f64 * step, text, offset_hz, snr_db: Some(snr_db) })
            })
            .collect();
        Block { frame, offset: look.offset, fit: look.fit, chars, printed: false }
    }
}

/// The bits that a tone stands for.
fn gray(tone: usize) -> usize {
    tone ^ tone >> 1 ^ tone >> 2 ^ tone >> 3 ^ tone >> 4
}

impl Engine for Olivia {
    fn feed(&mut self, samples: &[Iq], out: &mut Vec<Char>) {
        let step = self.per_symbol / FINE;
        for part in samples.chunks(step) {
            self.waiting.extend_from_slice(part);
            while self.waiting.len() >= self.window.len() {
                self.look(out);
                self.waiting.drain(..step);
            }
        }
    }

    fn reset(&mut self) {
        self.waiting.clear();
        self.frame = 0;
        self.looks.clear();
        self.last = None;
    }
}

#[cfg(test)]
mod tests;
