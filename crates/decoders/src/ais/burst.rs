//! From samples to messages. Every burst begins with a run of alternating bits and a flag.
//! Where that is found, frequency, phase and timing are known, and the bits that follow
//! are read against them. That works in much more noise than listening to the frequency
//! alone, which is only the second try, for senders that swing too far or too little.

use crate::{
    filter::Decimator,
    packet::frame::{Deframer, Rule},
};
use cq_proto::Iq;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Samples per second.
pub const RATE: u32 = 48_000;
const PER_BIT: usize = 5;
/// The last of the alternating bits, and the flag.
const START_BITS: usize = 24;
const START: usize = START_BITS * PER_BIT;
/// Half the length of the filters for one bit.
const REACH: usize = 9;
/// Samples needed around what is looked at.
const MARGIN: usize = REACH + PER_BIT + 2;
/// Samples looked at in one go.
const STEP: usize = RATE as usize / 10;
/// Senders up to 1.5 kHz beside their channel still fit.
const CUTOFF_HZ: f32 = 7500.0;
/// How much of a start there must be before it is tried, 0 to 1.
const ALIKE: f32 = 0.16;
const SURE: f32 = 0.36;
/// How fast phase and frequency follow.
const FOLLOW: f32 = 0.1;
const FOLLOW_TURN: f32 = 0.005;
/// What a bit shows of its neighbors.
const ASIDE: f32 = 0.4;
/// Noise that passes for a message by chance is above and below these.
const MOST_ASIDE: f32 = 0.35;
const LEAST_STEADY: f32 = 0.87;
/// Bits read in one go at most, over and over where much looks like a start. Real
/// traffic takes 80,000, but a steady warble would keep the machine busy for nothing.
const MOST_READ: usize = 120_000;
/// Surer than anything heard, but still a number to compare.
const KNOWN: f32 = 1e30;

/// Up to five slots.
const BY_PHASE: Rule = Rule { shortest: 5 + 2, longest: 1064 / 8 + 2, lag: 2, two_wrong: true, fits };
/// With two put right, one in twenty was wrong.
const BY_FREQUENCY: Rule = Rule { lag: 1, two_wrong: false, ..BY_PHASE };

type Filter<T> = [T; REACH * 2 + 1];

/// How a burst begins.
struct Start {
    /// What the phase does within the time of one bit, less its average, once for each bit.
    along: [f32; START_BITS],
    across: [f32; START_BITS],
    levels: [f32; START_BITS],
}

/// How much a place looks like a start.
#[derive(Clone, Copy)]
struct Likeness {
    score: f32,
    /// Its angle is how far the phase turns in one bit because the sender is off.
    turn: Iq,
    start: usize,
    /// With the two levels the other way around.
    swapped: bool,
}

pub struct Bursts {
    middle: Decimator,
    line: Vec<Iq>,
    /// How many samples were dropped from the front of `line`.
    gone: u64,
    /// Everything in `line` before this has been read.
    free: usize,
    starts: [Start; 2],
    /// The most a likeness can be.
    full: f32,
    half_wave: Filter<f32>,
    bell: Filter<f32>,
}

/// Something about a place in `line` where a burst may begin.
struct Place<'a> {
    /// Where its first bit ends.
    at: usize,
    /// How far the phase turns in a sample.
    turn: f32,
    levels: [f32; START_BITS],
    line: &'a [Iq],
}

fn bell(t: f32, width: f32) -> f32 {
    (-(t / width).powi(2) / 2.0).exp()
}

fn filter(shape: impl Fn(f32) -> f32) -> Filter<f32> {
    let taps: Filter<f32> = std::array::from_fn(|i| shape(i as f32 - REACH as f32));
    let sum: f32 = taps.iter().sum();
    taps.map(|t| t / sum)
}

impl Start {
    /// Senders differ in which bit is the last before the flag.
    fn new(last: bool) -> Self {
        let mut level = 1.0;
        let levels = std::array::from_fn(|n| {
            let flag = n as i32 - (START_BITS as i32 - 8);
            let bit = if flag < 0 { (flag % 2 != 0) == last } else { (1..7).contains(&flag) };
            if !bit {
                level = -level;
            }
            level
        });
        let sent = |i: i32| levels.get(i.max(0) as usize / PER_BIT).copied().unwrap_or(0.0);
        // The filter of the sender: the specification's, half as wide as the bit rate at most.
        let soft = filter(|t| bell(t, 2.0));
        let swing = |i: i32| (-(REACH as i32)..).zip(&soft).map(|(k, w)| sent(i + k) * w).sum::<f32>();
        let turned = |i: i32| (0..PER_BIT as i32).map(|k| swing(i - k)).sum::<f32>() * FRAC_PI_2 / PER_BIT as f32;
        let shape = |part: fn(f32) -> f32| {
            let mut bits: [f32; START_BITS] = std::array::from_fn(|n| {
                let first = (n * PER_BIT) as i32;
                (first..first + PER_BIT as i32).map(|i| part(turned(i))).sum::<f32>() / PER_BIT as f32
            });
            // A steady tone is then not alike at all.
            let average = bits.iter().sum::<f32>() / START_BITS as f32;
            bits.iter_mut().for_each(|b| *b -= average);
            bits
        };
        Self { along: shape(f32::cos), across: shape(f32::sin), levels }
    }
}

impl Bursts {
    pub fn new() -> Self {
        let starts = [false, true].map(Start::new);
        let full = starts[0].along.iter().chain(&starts[0].across).map(|x| x * x).sum::<f32>() * PER_BIT as f32;
        let half = |t: f32| if t.abs() < PER_BIT as f32 { (PI * t / (2 * PER_BIT) as f32).cos() } else { 0.0 };
        let quarters = |t: f32| (-16..=16).map(move |k| k as f32 / 4.0).map(move |k| half(t + k) * bell(k, 1.0)).sum();
        Self {
            middle: Decimator::with_length(RATE as f32, 1, CUTOFF_HZ, 31),
            line: vec![Iq::default(); MARGIN],
            gone: 0,
            free: 0,
            starts,
            full,
            half_wave: filter(quarters),
            bell: filter(|t| bell(t, 1.2)),
        }
    }

    /// Gives every message to `found`, with the sample it began at.
    pub fn hear(&mut self, iq: &[Iq], mut found: impl FnMut(u64, Vec<u8>)) {
        // Nothing real is that strong, and one such sample would spoil its neighbors.
        let clean: Vec<Iq> = iq.iter().map(|z| if z.norm_sqr() < 1e6 { *z } else { Iq::default() }).collect();
        self.middle.push(&clean, &mut self.line);
        let ahead = MARGIN + START + BY_PHASE.most_levels() * PER_BIT;
        while self.line.len() >= MARGIN + STEP + ahead {
            self.look(&mut found);
            self.line.drain(..STEP);
            self.free = self.free.saturating_sub(STEP);
            self.gone += STEP as u64;
        }
    }

    /// Returns how many bits it read.
    fn look(&mut self, found: &mut impl FnMut(u64, Vec<u8>)) -> usize {
        let alike = self.likenesses();
        let mut left = MOST_READ;
        for n in PER_BIT..PER_BIT + STEP {
            let here = alike[n];
            let at = MARGIN + n - PER_BIT;
            let best = alike[n - PER_BIT..=n + PER_BIT].iter().all(|a| a.score <= here.score);
            if here.score < ALIKE * self.full || !best || at < self.free {
                continue;
            }
            let levels = self.starts[here.start].levels.map(|l| if here.swapped { -l } else { l });
            let turn = here.turn.arg() / PER_BIT as f32;
            let place = Place { at: at + PER_BIT - 1, turn, levels, line: &self.line };
            let read = place.by_phase(&self.half_wave, &mut left).or_else(|| place.by_frequency(&self.bell, &mut left));
            if let Some((message, end)) = read {
                found(self.gone + (at - MARGIN) as u64, message);
                self.free = end;
            }
        }
        MOST_READ - left
    }

    /// For every place from one bit before to one bit after what is looked at.
    fn likenesses(&self) -> Vec<Likeness> {
        // How the phase moves in the time of a bit does not depend on where it is, and
        // shows a wrong frequency as nothing but a turn.
        let moves: Vec<Iq> = (MARGIN - PER_BIT..MARGIN + STEP + START + PER_BIT)
            .map(|n| self.line[n] * self.line[n - PER_BIT].conj())
            .collect();
        let moves: Vec<(Iq, f32)> =
            moves.windows(PER_BIT).map(|m| (m.iter().sum(), m.iter().map(|m| m.norm_sqr()).sum())).collect();
        let one = |moves: &[(Iq, f32)]| {
            let mut sums = [(Iq::default(), Iq::default()); 2];
            let mut power = 1e-30;
            for (n, (m, p)) in moves.iter().step_by(PER_BIT).enumerate() {
                for ((along, across), start) in sums.iter_mut().zip(&self.starts) {
                    *along += m * start.along[n];
                    *across += m * start.across[n];
                }
                power += p;
            }
            let mut best = Likeness { score: 0.0, turn: Iq::default(), start: 0, swapped: false };
            for (start, (along, across)) in sums.into_iter().enumerate() {
                let across = Iq::new(across.im, -across.re);
                for (turn, swapped) in [(along + across, false), (along - across, true)] {
                    let score = turn.norm_sqr() / power;
                    if score > best.score {
                        best = Likeness { score, turn, start, swapped };
                    }
                }
            }
            best
        };
        moves.windows(START - PER_BIT + 1).map(one).collect()
    }
}

impl Place<'_> {
    /// The filter for a sender that is off by so much.
    fn tuned(&self, taps: &Filter<f32>) -> Filter<Iq> {
        std::array::from_fn(|i| Iq::from_polar(taps[i], -self.turn * (i as f32 - REACH as f32)))
    }

    fn heard(&self, at: usize, taps: &Filter<Iq>) -> Iq {
        self.line[at - REACH..=at + REACH].iter().zip(taps).map(|(z, t)| z * t).sum()
    }

    /// Each bit turns the phase by a quarter, one way or the other. With a quarter taken
    /// away for each, one of two opposite values is left. A bit was a one when its value
    /// is that of two bits before.
    fn by_phase(&self, taps: &Filter<f32>, left: &mut usize) -> Option<(Vec<u8>, usize)> {
        const FINE: f32 = 0.03;
        let taps = self.tuned(taps);
        let quarter = Iq::from_polar(1.0, -self.turn * PER_BIT as f32 - FRAC_PI_2);
        let mut sign = 1.0;
        let signs = self.levels.map(|level| {
            sign *= level;
            sign
        });

        let (mut share, mut at, mut turn, mut sum) = (0.0, self.at, 0.0, Iq::default());
        for near in self.at - 2..=self.at + 2 {
            let mut spin = Iq::new(1.0, 0.0);
            let bits: [Iq; START_BITS] = std::array::from_fn(|n| {
                let bit = self.heard(near + n * PER_BIT, &taps) * spin * signs[n];
                spin *= quarter;
                bit
            });
            let power = bits.iter().map(|b| b.norm_sqr()).sum::<f32>() * START_BITS as f32 + 1e-30;
            let added = |turn: f32| -> Iq {
                bits.iter().zip(0u8..).map(|(b, n)| b * Iq::from_polar(1.0, -turn * f32::from(n))).sum()
            };
            for step in -9i8..=9 {
                let here = f32::from(step) * FINE;
                let size = added(here).norm();
                if size * size / power > share {
                    // The top is between three of them.
                    let (before, after) = (added(here - FINE).norm(), added(here + FINE).norm());
                    let aside = 0.5 * (before - after) / (before - 2.0 * size + after - 1e-30);
                    let top = here + aside.clamp(-1.0, 1.0) * FINE;
                    (share, at, turn, sum) = (size * size / power, near, top, added(top));
                }
            }
        }
        if share < SURE {
            return None;
        }

        let mut frames = Deframer::new(&BY_PHASE);
        for sign in signs {
            frames.hear(sign * KNOWN);
        }
        let mut size = sum.norm() / START_BITS as f32;
        let mut phase = sum.arg() + turn * START_BITS as f32;
        let mut spin = quarter.powu(START_BITS as u32);
        // The last two bits. The flag ends with a change, so its last shows nothing aside.
        let mut last = [signs[START_BITS - 2], signs[START_BITS - 1]].map(|s| Iq::new(s * size, 0.0));
        let (mut aside, mut along) = (0.0, 0.0);
        for n in START_BITS..START_BITS + BY_PHASE.most_levels() {
            *left = left.checked_sub(1)?;
            let end = at + n * PER_BIT;
            let bit = self.heard(end, &taps) * spin * Iq::from_polar(1.0, -phase);
            spin *= quarter;
            size += (bit.re.abs() - size) * 0.05;
            let neighbors = ASIDE * size * (bit.re.signum() - last[0].re.signum());
            let off = if n == START_BITS { 0.0 } else { last[1].im - neighbors };
            let pull = (off * last[1].re.signum() / (size + 1e-30)).clamp(-1.0, 1.0);
            turn += pull * FOLLOW_TURN;
            phase = (phase + turn + pull * FOLLOW) % TAU;
            last = [last[1], bit];
            aside += off * off;
            along += bit.re * bit.re;
            if let Some(message) = frames.hear(bit.re) {
                return (aside < along * MOST_ASIDE).then_some((message, end));
            }
            if frames.at_flag() {
                return None;
            }
        }
        None
    }

    /// Whether the phase turned one way or the other since the last bit.
    fn by_frequency(&self, taps: &Filter<f32>, left: &mut usize) -> Option<(Vec<u8>, usize)> {
        let taps = self.tuned(taps);
        let back = Iq::from_polar(1.0, -self.turn * PER_BIT as f32);
        let mut one = |mut at: usize| {
            let mut frames = Deframer::new(&BY_FREQUENCY);
            let mut last = self.heard(at - PER_BIT, &taps);
            let turned = self.levels.map(|level| {
                frames.hear(level * KNOWN);
                let now = self.heard(at, &taps);
                let turned = (now * last.conj() * back).arg();
                (at, last) = (at + PER_BIT, now);
                turned
            });
            // The bits known already show how far off the sender still is.
            let average = |v: [f32; START_BITS]| v.iter().sum::<f32>() / START_BITS as f32;
            let (level, middle) = (average(self.levels), average(turned));
            let both: f32 = turned.iter().zip(&self.levels).map(|(t, l)| (t - middle) * (l - level)).sum();
            let swing = both / (START_BITS as f32 * (1.0 - level * level));
            let mut off = middle - swing * level;
            let (mut sum, mut power) = (0.0, 0.0);
            for n in 0..BY_FREQUENCY.most_levels() {
                *left = left.checked_sub(1)?;
                let end = at + n * PER_BIT;
                let now = self.heard(end, &taps);
                let turned = (now * last.conj() * back).arg() - off;
                last = now;
                // More than the longest runs show is the sender's wrong frequency.
                off += (turned - turned.clamp(-1.4, 1.4)) * 0.05;
                sum += now.norm();
                power += now.norm_sqr();
                if let Some(message) = frames.hear(turned) {
                    let steady = sum * sum / ((n + 1) as f32 * power);
                    return (steady > LEAST_STEADY).then_some((message, end));
                }
                if frames.at_flag() {
                    return None;
                }
            }
            None
        };
        (self.at - 2..=self.at + 2).find_map(&mut one)
    }
}

/// Whether a message has a length its kind can have, and a sender.
fn fits(message: &[u8]) -> bool {
    let &[kind, a, b, c, d, ..] = message else { return false };
    let sender = u32::from_be_bytes([a, b, c, d]) >> 2;
    let lengths = match kind >> 2 {
        1..=4 | 9 | 11 | 18 | 22 => 168..=168,
        5 => 424..=424,
        6 | 8 | 12 | 14 | 17 | 26 => 40..=1064,
        7 | 13 | 20 => 72..=168,
        10 => 72..=72,
        15 => 88..=168,
        16 | 25 => 40..=168,
        19 => 312..=312,
        21 => 272..=360,
        23 => 160..=160,
        24 => 160..=168,
        27 => 96..=96,
        _ => return false,
    };
    lengths.contains(&(message.len() * 8)) && (1..1_000_000_000).contains(&sender)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two tones taking turns without end look like the start of a burst all the time.
    #[test]
    fn an_endless_start_is_not_read_for_ever() {
        let mut phase = 0.0;
        let warble = (0..STEP * 6).map(|n| {
            let level = if (n / (2 * PER_BIT)).is_multiple_of(2) { 1.0 } else { -1.0 };
            phase = (phase + level * FRAC_PI_2 / PER_BIT as f32) % TAU;
            Iq::from_polar(0.3, phase)
        });
        let mut bursts = Bursts::new();
        bursts.line.extend(warble);
        let read = bursts.look(&mut |_, message| panic!("{message:?}"));
        assert!((MOST_READ / 2..=MOST_READ).contains(&read), "{read}");
    }

    /// Correcting is guessing, and the second way of reading is given one guess less.
    #[test]
    fn two_wrong_bits_are_only_put_right_by_phase() {
        let mut message = vec![1 << 2];
        message.extend((211_000_001u32 << 2).to_be_bytes());
        message.resize(21, 0x55);
        let sum = message.iter().fold(0xFFFFu16, |sum, b| {
            (0..8).fold(sum ^ u16::from(*b), |s, _| if s & 1 == 1 { s >> 1 ^ 0x8408 } else { s >> 1 })
        });
        let flag = [false, true, true, true, true, true, true, false];
        let mut bits = flag.to_vec();
        let mut ones = 0;
        for bit in
            message.iter().copied().chain((!sum).to_le_bytes()).flat_map(|b| (0..8).map(move |i| b >> i & 1 == 1))
        {
            bits.push(bit);
            ones = if bit { ones + 1 } else { 0 };
            if ones == 5 {
                bits.push(false);
                ones = 0;
            }
        }
        bits.extend(flag);
        for (rule, most) in [(&BY_PHASE, 2), (&BY_FREQUENCY, 1)] {
            for wrong in 0..=3 {
                let mut levels = vec![-1.0f32; rule.lag];
                for bit in &bits {
                    let before = levels[levels.len() - rule.lag];
                    levels.push(if *bit { before } else { -before });
                }
                for n in 0..wrong {
                    levels[60 + 31 * n] *= -0.1;
                }
                let mut frames = Deframer::new(rule);
                let read = levels[rule.lag..].iter().find_map(|level| frames.hear(*level));
                assert_eq!(read, (wrong <= most).then(|| message.clone()), "{wrong} of {most}");
            }
        }
    }
}
