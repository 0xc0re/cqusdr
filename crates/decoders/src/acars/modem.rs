//! Two tones on the sound of an AM receiver: 2400 Hz where a bit is the same as the one
//! before, 1200 Hz where it is not. Around 1800 Hz that is minimum shift keying, and each
//! bit can be read from the phase, which takes half the strength that telling the tones
//! apart would.

use super::block::{Block, LONGEST, Reader};
use num_complex::Complex32;
use std::f32::consts::{FRAC_1_PI, PI, TAU};

const BAUD: f32 = 2400.0;
const MIDDLE_HZ: f32 = 1800.0;
/// The end of the tone every message begins with, then `+`, `*`, SYN twice and SOH.
const START: [u8; 6] = [0xFF, 0xAB, 0x2A, 0x16, 0x16, 0x01];
const START_BITS: usize = START.len() * 8;
/// How much of the sound must be the start of a message.
const LIKE: f32 = 0.35;
/// How far one bit makes the next ones follow the phase, the moment and the strength.
const FOLLOW: f32 = 0.06;
/// What each neighbor adds to a bit, a quarter turn away from it.
const SPILL: f32 = FRAC_1_PI;
/// A stronger message may begin while a weaker one is being read.
const AT_ONCE: usize = 3;
/// A bit this much stronger than the others was hit by a click and says little.
const HIT: f32 = 2.0;
/// What such a bit counts for.
const DOUBT: f32 = 0.1;
const BESIDE: f32 = 0.5;
/// Loudest sample; whatever is louder is a fault.
const LOUDEST: f32 = 1e4;

pub struct Modem {
    per_bit: f32,
    shift: Complex32,
    now: Complex32,
    shape: Vec<f32>,
    start: [Complex32; START_BITS],
    raw: Line,
    line: Line,
    best: Option<Start>,
    before: [f32; 2],
    reading: Vec<Track>,
    reader: Reader,
}

/// The last samples, by their number since the beginning.
struct Line {
    kept: Vec<Complex32>,
    count: u64,
}

impl Line {
    fn new(len: usize) -> Self {
        Self { kept: vec![Complex32::default(); len.next_power_of_two()], count: 0 }
    }

    fn put(&mut self, z: Complex32) {
        let at = self.count as usize & (self.kept.len() - 1);
        self.kept[at] = z;
        self.count += 1;
    }

    fn get(&self, n: u64) -> Complex32 {
        self.kept[n as usize & (self.kept.len() - 1)]
    }

    /// Between two samples, by a curve through the four around it.
    fn between(&self, at: f64) -> Complex32 {
        let n = at as u64;
        let t = (at - n as f64) as f32;
        let [a, b, c, d] = [n.wrapping_sub(1), n, n + 1, n + 2].map(|n| self.get(n));
        b + (c - a + (a * 2.0 - b * 5.0 + c * 4.0 - d + (b * 3.0 - a - c * 3.0 + d) * t) * t) * (t * 0.5)
    }
}

#[derive(Clone, Copy)]
struct Start {
    like: f32,
    /// Where its last bit is.
    at: f64,
    /// Its phase and strength.
    size: Complex32,
}

/// A message being read, bit by bit.
struct Track {
    at: f64,
    phase: Complex32,
    size: f32,
    /// Sure ones are near 1 or -1.
    bits: Vec<f32>,
    /// Where each bit was, and its phase.
    places: Vec<(f64, Complex32)>,
    /// The last bit and the one before, whose neighbors were not yet known.
    last: Complex32,
    signs: [f32; 2],
}

/// A quarter turn back for each bit.
fn quarter(n: usize) -> Complex32 {
    [Complex32::new(1.0, 0.0), Complex32::new(0.0, -1.0), Complex32::new(-1.0, 0.0), Complex32::new(0.0, 1.0)][n % 4]
}

fn unit(z: Complex32) -> Complex32 {
    let size = z.norm();
    if size > 0.0 { z / size } else { Complex32::new(1.0, 0.0) }
}

impl Modem {
    pub fn new(rate: f32) -> Self {
        let per_bit = rate / BAUD;
        let half = per_bit.ceil() as i32 - 1;
        let mut shape: Vec<f32> = (-half..=half).map(|n| (PI / 2.0 * n as f32 / per_bit).cos()).collect();
        let sum: f32 = shape.iter().map(|w| w * w).sum();
        shape.iter_mut().for_each(|w| *w /= sum);
        let sign = |n: usize| if START[n / 8] >> (n % 8) & 1 == 1 { 1.0f32 } else { -1.0 };
        let start = std::array::from_fn(|n| {
            let before = sign(n.saturating_sub(1));
            // The first letter of every message is not known, so nothing is taken for it.
            let after = if n + 1 < START_BITS { sign(n + 1) } else { before };
            Complex32::new(sign(n), SPILL * (after - before)) * quarter(n).conj()
        });
        let keep = ((LONGEST * 8 + START_BITS + 40) as f32 * per_bit) as usize;
        Self {
            per_bit,
            shift: Complex32::from_polar(1.0, -TAU * MIDDLE_HZ / rate),
            now: Complex32::new(1.0, 0.0),
            shape,
            start,
            raw: Line::new(64),
            line: Line::new(keep),
            best: None,
            before: [0.0; 2],
            reading: Vec::new(),
            reader: Reader::new(),
        }
    }

    /// Gives every message found to `found`, with the number of samples since its start.
    pub fn hear(&mut self, x: f32, mut found: impl FnMut(Block, u64)) {
        let x = if x.is_finite() { x.clamp(-LOUDEST, LOUDEST) } else { 0.0 };
        self.now *= self.shift;
        if self.raw.count.is_multiple_of(1024) {
            // Rounding would add up over the hours.
            self.now = unit(self.now);
        }
        self.raw.put(self.now * x);
        let end = self.raw.count;
        let len = self.shape.len() as u64;
        if end < len {
            return;
        }
        self.line.put(self.shape.iter().zip(end - len..).map(|(w, n)| self.raw.get(n) * w).sum());
        self.look();
        let mut n = 0;
        while n < self.reading.len() {
            let track = &mut self.reading[n];
            let done = track.follow(&self.line, self.per_bit, &self.reader);
            if let Some(done) = done {
                let track = self.reading.swap_remove(n);
                if let Some(block) = done.or_else(|| track.again(&self.line, self.per_bit, &self.reader)) {
                    let bits = (track.bits.len() + 128 + START_BITS) as f32;
                    found(block, (bits * self.per_bit) as u64);
                }
            } else {
                n += 1;
            }
        }
    }

    /// Looks for the start of a message that ends just now.
    fn look(&mut self) {
        let newest = self.line.count - 1;
        let (mut size, mut power, mut all) = (Complex32::default(), 0.0, 0.0);
        for (n, want) in self.start.iter().enumerate() {
            let back = ((START_BITS - 1 - n) as f32 * self.per_bit).round() as u64;
            let Some(at) = newest.checked_sub(back) else { return };
            let z = self.line.get(at);
            size += z * want.conj();
            power += z.norm_sqr();
            all += want.norm_sqr();
        }
        let like = size.norm_sqr() / (power * all + 1e-20);
        let [older, old] = self.before;
        self.before = [old, like];
        if let Some(best) = &mut self.best {
            // The top of the hill may lie between two samples.
            if best.at == (newest - 1) as f64 && best.like == old {
                let bend = older - 2.0 * old + like;
                if bend < 0.0 {
                    best.at += f64::from(((older - like) * 0.5 / bend).clamp(-0.5, 0.5));
                }
            }
        }
        if like > self.best.map_or(LIKE, |b| b.like) {
            self.best = Some(Start { like, at: newest as f64, size: size / all });
        } else if let Some(best) = self.best.filter(|b| newest as f64 - b.at > f64::from(2.0 * self.per_bit)) {
            self.best = None;
            if self.reading.len() == AT_ONCE {
                self.reading.remove(0);
            }
            self.reading.push(Track::new(best));
        }
    }
}

impl Track {
    fn new(start: Start) -> Self {
        Self {
            at: start.at,
            phase: unit(start.size),
            size: start.size.norm(),
            bits: Vec::with_capacity(LONGEST * 8),
            places: Vec::with_capacity(LONGEST * 8),
            last: Complex32::default(),
            signs: [0.0; 2],
        }
    }

    /// Reads the bits that have arrived. Something once it is over: a message, or not.
    fn follow(&mut self, line: &Line, per_bit: f32, reader: &Reader) -> Option<Option<Block>> {
        while self.at + f64::from(per_bit) + 4.0 < line.count as f64 {
            self.at += f64::from(per_bit);
            let turn = quarter(START_BITS + self.bits.len()) * self.phase.conj();
            let z = line.between(self.at) * turn;
            let sign = z.re.signum();
            self.size += (z.re.abs().min(self.size * HIT) - self.size) * FOLLOW;
            let size = self.size.max(1e-20);
            self.bits.push(z.re / size);
            soften(&mut self.bits, z.norm() / size);
            self.places.push((self.at, self.phase));

            let [before, last] = self.signs;
            if before != 0.0 {
                // What is left of the last bit beside its own direction, once its neighbors are taken away.
                let off = (self.last.im / size - SPILL * (sign - before)) * last;
                self.phase = unit(self.phase * Complex32::new(1.0, FOLLOW * off.clamp(-0.7, 0.7)));
            }
            self.last = z;
            self.signs = [last, sign];
            let slope = (line.between(self.at + 1.0) - line.between(self.at - 1.0)) * turn;
            let early = slope.re * sign / size;
            self.at += f64::from(FOLLOW * per_bit * early.clamp(-0.5, 0.5));

            if self.bits.len().is_multiple_of(8) {
                if let Some(block) = reader.read(&self.bits) {
                    return Some(Some(block));
                }
                if self.bits.len() == LONGEST * 8 {
                    return Some(None);
                }
            }
        }
        None
    }

    /// Reads it all once more, now that it is known how the radios bent it.
    fn again(&self, line: &Line, per_bit: f32, reader: &Reader) -> Option<Block> {
        reader.ends(&self.bits).into_iter().find_map(|end| {
            let mut bits = self.bits[..end * 8].to_vec();
            for _ in 0..2 {
                bits = self.straighten(line, per_bit, &bits)?;
                if let Some(block) = reader.read(&bits) {
                    return Some(block);
                }
            }
            None
        })
    }

    /// The bits, read with the filter that would have fitted them best.
    fn straighten(&self, line: &Line, per_bit: f32, bits: &[f32]) -> Option<Vec<f32>> {
        const TAPS: usize = 5;
        const ALL: usize = TAPS * 2;
        let step = f64::from(per_bit) / 2.0;
        let parts = |n: usize| -> [f64; ALL] {
            let (at, phase) = self.places[n];
            let turn = quarter(START_BITS + n) * phase.conj();
            let size = self.size.max(1e-20);
            let mut out = [0.0; ALL];
            for (tap, two) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let z = line.between(at + (tap as f64 - (TAPS / 2) as f64) * step) * turn / size;
                *two = [z.re.into(), z.im.into()];
            }
            out
        };
        let mut sums = [[0.0f64; ALL + 1]; ALL];
        for (n, bit) in bits.iter().enumerate().filter(|(_, bit)| bit.abs() > DOUBT) {
            let x = parts(n);
            for (row, a) in sums.iter_mut().zip(&x) {
                row.iter_mut().zip(&x).for_each(|(s, b)| *s += a * b);
                row[ALL] += a * f64::from(bit.signum());
            }
        }
        let extra = sums.iter().enumerate().map(|(i, row)| row[i]).sum::<f64>() * 0.002;
        sums.iter_mut().enumerate().for_each(|(i, row)| row[i] += extra);
        let taps = solve(sums)?;
        let mut out = Vec::with_capacity(bits.len());
        for n in 0..bits.len() {
            let bit = parts(n).iter().zip(&taps).map(|(x, w)| x * w).sum::<f64>() as f32;
            out.push(bit);
            soften(&mut out, bit.abs());
        }
        Some(out)
    }
}

/// A click takes its toll on the bits beside the one it hit as well.
fn soften(bits: &mut [f32], loud: f32) {
    if let [.., before, bit] = bits {
        let was_hit = before.abs() == DOUBT;
        if loud > HIT {
            *bit = bit.signum() * DOUBT;
            if !was_hit {
                *before *= BESIDE;
            }
        } else if was_hit {
            *bit *= BESIDE;
        }
    }
}

fn solve<const N: usize, const M: usize>(mut rows: [[f64; M]; N]) -> Option<[f64; N]> {
    for i in 0..N {
        let top = rows[i];
        if top[i].is_nan() || top[i] <= 1e-12 {
            return None;
        }
        for row in &mut rows[i + 1..] {
            let times = row[i] / top[i];
            row.iter_mut().zip(&top).for_each(|(a, b)| *a -= times * b);
        }
    }
    let mut out = [0.0; N];
    for i in (0..N).rev() {
        let known: f64 = (i + 1..N).map(|j| rows[i][j] * out[j]).sum();
        out[i] = (rows[i][M - 1] - known) / rows[i][i];
    }
    Some(out)
}
