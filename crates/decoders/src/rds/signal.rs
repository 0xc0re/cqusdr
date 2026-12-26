//! From the raw signal of a station to the bits that ride 57 kHz above it.

use super::wave::{Fitted, Followed, HALF, Levels, PER_BIT, PIECE, Top, bit};
use crate::filter::Decimator;
use cq_proto::Iq;
use std::f32::consts::TAU;

/// Samples per second that go in.
pub const RATE: u32 = 192_000;
/// How many of them become one.
pub const FACTOR: usize = 8;
/// Pieces that are looked at together, before and after the bits being read.
const BEFORE: usize = 32;
const AFTER: usize = 16;
/// Where in a bit it may begin, in samples.
const STARTS: usize = 20;
/// Steps of frequency to either side. A station and a receiver that are both off by almost
/// 100 parts in a million are ten hertz apart here.
const STEPS: usize = 80;
const STEP_HZ: f32 = 0.125;
/// How many times as strong another signal must be to be read in place of this one.
const STRONGER: f32 = 1.2;
/// A second signal is at least so far from the first, and at least so strong beside it.
const APART_HZ: f32 = 0.6;
const WEAKER: f32 = 0.35;

pub struct Subcarrier {
    last: Iq,
    turn: usize,
    /// One turn of the subcarrier takes 64/19 samples.
    down: [Iq; 64],
    thin: Decimator,
    mixed: Vec<Iq>,
    raw: Vec<Iq>,
    shape: Vec<f32>,
    /// Through the filter that fits one bit.
    fitted: Fitted,
    /// Some stations send two of these signals at once, from an encoder of their own and
    /// from that of their network, a little apart in frequency.
    followed: [Followed; 2],
}

/// For each place in a bit where it may begin, and each frequency, how well that fits.
type Fits = [[f32; 2 * STEPS + 1]; STARTS];

impl Subcarrier {
    pub fn new() -> Self {
        let bit = (0..=2 * HALF).map(|n| bit((n as f64 - HALF as f64) / PER_BIT));
        let size = bit.clone().map(|x| x * x).sum::<f64>().sqrt();
        Self {
            last: Iq::default(),
            turn: 0,
            down: std::array::from_fn(|n| Iq::from_polar(1.0, -TAU * (n * 19 % 64) as f32 / 64.0)),
            thin: Decimator::with_length(RATE as f32, FACTOR, 6000.0, 97),
            mixed: Vec::new(),
            raw: vec![Iq::default(); HALF],
            shape: bit.map(|x| (x / size) as f32).collect(),
            fitted: Fitted::new(),
            followed: [Followed::default(); 2],
        }
    }

    /// Takes any number of samples and gives what can be read by now.
    pub fn hear(&mut self, iq: &[Iq], mut read: impl FnMut(usize, Levels)) {
        self.mixed.clear();
        for z in iq {
            let z = if z.re.is_finite() && z.im.is_finite() { *z } else { Iq::default() };
            let turned = z * self.last.conj();
            self.last = z;
            // How far the phase turned is what an FM station sends.
            let sent = turned.im.atan2(turned.re);
            self.mixed.push(self.down[self.turn] * if sent.is_finite() { sent } else { 0.0 });
            self.turn = (self.turn + 1) % 64;
        }
        self.thin.push(&self.mixed, &mut self.raw);
        let ready = self.raw.len().saturating_sub(2 * HALF);
        let runs = self.raw.windows(self.shape.len());
        self.fitted.samples.extend(runs.map(|run| run.iter().zip(&self.shape).map(|(z, s)| z * s).sum::<Iq>()));
        self.raw.drain(..ready);
        while self.read(&mut read) {}
    }

    /// The next bits of the one or two signals there are, once enough has been heard after
    /// them. Tells whether it has.
    fn read(&mut self, read: &mut impl FnMut(usize, Levels)) -> bool {
        let next = self.followed[0].next;
        let from = (next - (BEFORE * PIECE) as f64 * PER_BIT).max(self.fitted.first as f64).ceil() + 2.0;
        let pieces = ((next - from).max(0.0) / PER_BIT) as usize / PIECE + AFTER;
        // The other signal may be up to a piece behind or ahead.
        let end = from + ((pieces + 1) * PIECE + 3) as f64 * PER_BIT;
        if end >= (self.fitted.first + self.fitted.samples.len() as u64) as f64 {
            return false;
        }
        let fits = self.look(from, pieces, self.followed[0].step(self.followed[0].off_hz));
        let main = choose(&fits, self.followed[0], from, |_| true);
        let other = choose(&fits, self.followed[1], from, |hz| (hz - main.off_hz).abs() > APART_HZ);
        if (self.followed[1].next - next).abs() > PIECE as f64 * PER_BIT {
            self.followed[1].next = next;
        }
        let best = main.height;
        let mut main = self.fitted.wave(self.followed[0], main, from, pieces);
        self.fitted.weigh(&mut main, None);
        if other.height > best * WEAKER * WEAKER {
            let mut other = self.fitted.wave(self.followed[1], other, from, pieces);
            self.fitted.part(&mut main, &mut other);
            self.followed[1] = other.next();
            read(1, other.read());
        }
        self.followed[0] = main.next();
        read(0, main.read());
        let keep = (self.followed[0].next - ((BEFORE + 2) * PIECE) as f64 * PER_BIT).max(0.0) as u64;
        let gone = (keep.saturating_sub(self.fitted.first) as usize).min(self.fitted.samples.len());
        self.fitted.samples.drain(..gone);
        self.fitted.first += gone as u64;
        true
    }

    /// Weighs all places and frequencies for the pieces from `from` on. Squared, both levels
    /// point the same way, so the right answer adds up.
    fn look(&self, from: f64, pieces: usize, step: f64) -> Fits {
        let place = |bit: usize| (from + bit as f64 * step) as usize - self.fitted.first as usize;
        // A piece full of noise must not outweigh the others.
        let weigh = |p: usize| {
            let run = &self.fitted.samples[place(p * PIECE)..place((p + 1) * PIECE)];
            run.iter().map(|z| z.norm_sqr()).sum::<f32>().max(1e-10).powi(-2)
        };
        let weights: Vec<f32> = (0..pieces).map(weigh).collect();
        let turns = -2.0 * STEP_HZ * PIECE as f32 / 1187.5;
        let turn: [Iq; 2 * STEPS + 1] = std::array::from_fn(|n| Iq::from_polar(1.0, TAU * turns * steps(n)));
        std::array::from_fn(|start| {
            let sum = |(p, weight): (usize, &f32)| {
                let squares = (0..PIECE).map(|k| self.fitted.samples[place(p * PIECE + k) + start]).map(|z| z * z);
                squares.sum::<Iq>() * weight
            };
            let sums: Vec<Iq> = weights.iter().enumerate().map(sum).collect();
            turn.map(|turn| sums.iter().rev().fold(Iq::default(), |all, z| all * turn + z).norm_sqr())
        })
    }
}

/// How many steps of frequency the n-th of the [`Fits`] is from the middle.
fn steps(n: usize) -> f32 {
    n as f32 - STEPS as f32
}

/// The best among the frequencies that are allowed. Two signals may be as strong as each
/// other, so it stays with the one it followed until another is clearly stronger.
fn choose(fits: &Fits, last: Followed, from: f64, allowed: impl Fn(f32) -> bool) -> Top {
    let highest = |near: &dyn Fn(usize, f32) -> bool| {
        let mut best = (0.0, 0, STEPS);
        for (start, all) in fits.iter().enumerate() {
            for (n, height) in all.iter().enumerate() {
                let hz = steps(n) * STEP_HZ;
                if *height > best.0 && allowed(hz) && near(start, hz) {
                    best = (*height, start, n);
                }
            }
        }
        best
    };
    let expected = (last.next - from).rem_euclid(last.step(last.off_hz)) as usize % STARTS;
    let quarter = STARTS / 4;
    let here = highest(&|start, hz| {
        (start + STARTS + quarter - expected) % STARTS <= 2 * quarter && (hz - last.off_hz).abs() < APART_HZ / 2.0
    });
    let anywhere = highest(&|_, _| true);
    let (height, start, n) = if anywhere.0 > here.0 * STRONGER * STRONGER { anywhere } else { here };
    // Between two places the height follows a curve; its top is what we want.
    let side = |more: usize| fits[(start + more) % STARTS][n].sqrt();
    let (a, b, c) = (side(STARTS - 1), side(0), side(1));
    let bend = a - 2.0 * b + c;
    let more = if bend < 0.0 { ((a - c) / (2.0 * bend)).clamp(-0.5, 0.5) } else { 0.0 };
    // Samples are cut down to whole ones above, half a sample on average.
    Top { start: start as f64 + f64::from(more) - 0.5, off_hz: steps(n) * STEP_HZ, height }
}
