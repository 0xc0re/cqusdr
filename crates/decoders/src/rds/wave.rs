//! One signal at a time, or two that lie on top of each other: when its bits come, how
//! strong it is, and what they are.

use super::signal::{FACTOR, RATE};
use cq_proto::Iq;
use std::{
    f32::consts::{PI, TAU},
    f64::consts::{FRAC_PI_4, TAU as TAU64},
};

/// Samples for each bit.
pub const PER_BIT: f64 = RATE as f64 / FACTOR as f64 / 1187.5;
const CARRIER_HZ: f64 = 57_000.0;
/// Bits read at a time: as many as a group has.
pub const HOP: usize = 104;
/// Bits that are added up before any turning of the phase shows.
pub const PIECE: usize = 26;
/// Bits before and after those being read that also tell how strong the signal is.
const AROUND: usize = 26;
const BITS: usize = HOP + 2 * AROUND;
/// Samples on either side of the middle of a bit in its filter.
pub const HALF: usize = 38;
/// So many bits away nothing is left of a bit, and in how many steps for each that is known.
const ECHO: usize = 4;
const FINE: usize = 64;
/// A bit that is off by so many times more than the noise is weighed by itself.
const WORSE: f32 = 6.0;
/// Two signals are told apart in so many rounds.
const ROUNDS: usize = 4;
/// Samples to either side where the height is compared.
const ASIDE: f64 = 2.0;
/// Over how many looks the clock of a station is averaged, and for one that was seen alone.
const STEADY: u16 = 10;
const SETTLED: u16 = 200;
/// The most that bits may be longer or shorter than they should be.
const SLOWEST: f64 = 5e-4;

/// Bits read from the signal. Each says by its sign what the level was, and by its size
/// how sure that is, as the logarithm of the odds.
#[derive(Clone, Copy)]
pub struct Levels {
    pub levels: [f32; HOP],
    /// The input sample in the middle of the first.
    pub at: f64,
}

/// One signal among those there may be.
#[derive(Clone, Copy, Default)]
pub struct Followed {
    /// Where the middle of the next bit is.
    pub next: f64,
    /// Phase at the last bit read, to tell one half turn from the other.
    phase: f32,
    pub off_hz: f32,
    /// How often it was seen where it was expected.
    times: u16,
    /// How much longer its bits are than its frequency says, as a part of one. The standard
    /// ties the two together, but not every transmitter does.
    slower: f64,
}

impl Followed {
    /// Samples for each bit.
    pub fn step(&self, off_hz: f32) -> f64 {
        PER_BIT / (1.0 + f64::from(off_hz) / CARRIER_HZ) * (1.0 + self.slower)
    }
}

/// The best place and frequency.
#[derive(Clone, Copy)]
pub struct Top {
    /// Samples after the beginning.
    pub start: f64,
    pub off_hz: f32,
    pub height: f32,
}

/// The signal through the filter that fits one bit.
pub struct Fitted {
    pub samples: Vec<Iq>,
    /// The number of the first of these since the start.
    pub first: u64,
    /// What one bit leaves in there, by the distance from its middle.
    echo: Vec<f32>,
}

impl Fitted {
    pub fn new() -> Self {
        let echo = (0..=ECHO * FINE).map(|n| (echo(n as f64 / FINE as f64) / echo(0.0)) as f32).collect();
        Self { samples: Vec::new(), first: 0, echo }
    }

    /// Finds the bits of a signal and its phase.
    pub fn wave(&self, last: Followed, top: Top, from: f64, pieces: usize) -> Wave {
        let step = last.step(top.off_hz);
        let t = from + top.start + ((last.next - from - top.start) / step).round() * step;
        // The clock of a station is steadier than what noise lets us see of it.
        let late = t - last.next;
        let (t, times, slower) = if late.abs() < PER_BIT / 4.0 {
            let part = 1.0 / f64::from(last.times + 1);
            let slower = last.slower + late * part.min(0.2).powi(2) / 4.0 / (HOP as f64 * PER_BIT);
            (last.next + late * part, (last.times + 1).min(STEADY), slower.clamp(-SLOWEST, SLOWEST))
        } else {
            (t, 1, 0.0)
        };
        let mut wave =
            Wave { times, slower, t, step, off_hz: top.off_hz, phase: 0.0, height: 0.0, levels: [0.0; BITS] };
        let mut whole = (0..pieces * PIECE)
            .map(|k| from + (t - from).rem_euclid(step) + k as f64 * step)
            .map(|t| self.at(t) * wave.back(t));
        let mut square = Iq::default();
        for _ in 0..pieces {
            let run = whole.by_ref().take(PIECE);
            let (sum, power) = run.fold((Iq::default(), 0.0), |(s, p), z| (s + z * z, p + z.norm_sqr()));
            square += sum / (power * power).max(1e-20);
        }
        drop(whole);
        let phase = square.arg() / 2.0;
        // Half a turn more or less looks the same, so stay with the one before.
        let turned = (wave.turns(t) + phase - last.phase).cos() < 0.0;
        wave.phase = if turned { phase + PI } else { phase };
        wave
    }

    /// Works out what each bit is likely to be, and how strong the signal is.
    pub fn weigh(&self, wave: &mut Wave, other: Option<&Wave>) {
        let bits: [Iq; BITS] = std::array::from_fn(|n| {
            let t = wave.time(n);
            let others = other.map_or(Iq::default(), |o| o.at(t, &self.echo));
            (self.at(t) - others) * wave.back(t)
        });
        let mean = |f: fn(&Iq) -> f32| bits.iter().map(f).sum::<f32>() / BITS as f32;
        let (size, along, across) = (mean(|z| z.re.abs()), mean(|z| z.re * z.re), mean(|z| z.im * z.im));
        // Noise shows across the signal, and what does not belong to it also along.
        let noise = across.max(along - size * size).max(1e-12);
        wave.height = (along - noise).max(0.0).sqrt();
        // Fades and clicks spoil single bits, and those are no surer for being loud.
        let height = wave.height;
        wave.levels = bits.map(|z| {
            let stray = (z.im * z.im + (z.re.abs() - height).powi(2)) / 2.0;
            let odds = 2.0 * height / if stray > noise * WORSE { stray } else { noise };
            let most = (odds * height * 1.5).min(30.0);
            (z.re * odds).clamp(-most, most)
        });
    }

    /// Takes two signals apart. Each is noise to the other, until it is known and can be
    /// taken away.
    pub fn part(&self, main: &mut Wave, other: &mut Wave) {
        for round in 0..ROUNDS {
            if round < 2 {
                self.find(other, main);
            }
            self.weigh(other, Some(main));
            self.settle(other, main);
            self.weigh(main, Some(other));
            self.settle(main, other);
        }
        for wave in [main, other] {
            // Apart they show their clocks far better than together.
            wave.times = if wave.clear() { SETTLED } else { wave.times / 2 };
        }
    }

    /// Looks through a whole bit for the place where a signal is, because the one a network
    /// sends may jump.
    fn find(&self, wave: &mut Wave, other: &Wave) {
        let height = |late: f64| {
            let at = |n: usize| {
                let t = wave.time(n) + late;
                (self.at(t) - other.at(t, &self.echo)) * wave.back(t)
            };
            (0..BITS).step_by(2).map(at).map(|z| (z * z).re).sum::<f32>()
        };
        let half = (PER_BIT / 2.0) as i32;
        let places = (-half..=half).map(f64::from).map(|late| (height(late), late));
        let best = places.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default();
        if best.0 > height(0.0) * 1.2 {
            wave.t += best.1;
        }
    }

    /// Corrects time and phase of a signal by the bits it seems to have, now that most of
    /// the other is gone.
    fn settle(&self, wave: &mut Wave, other: &Wave) {
        let (mut early, mut middle, mut late) = (Iq::default(), Iq::default(), Iq::default());
        for n in 0..BITS {
            let sure = (wave.levels[n] / 2.0).tanh();
            for (sum, away) in [(&mut early, -ASIDE), (&mut middle, 0.0), (&mut late, ASIDE)] {
                let t = wave.time(n) + away;
                *sum += (self.at(t) - other.at(t, &self.echo)) * wave.back(t) * sure;
            }
        }
        let (a, b, c) = (early.re, middle.re, late.re);
        let bend = a - 2.0 * b + c;
        if b > 0.0 && bend < 0.0 {
            wave.t += (f64::from((a - c) / (2.0 * bend)) * ASIDE).clamp(-1.0, 1.0);
            wave.phase += middle.arg().clamp(-0.3, 0.3);
        }
    }

    fn at(&self, t: f64) -> Iq {
        between(&self.samples, t - self.first as f64)
    }
}

/// One signal for as long as a group and a little on either side.
pub struct Wave {
    /// As in [`Followed`].
    times: u16,
    slower: f64,
    /// The middle of the first bit to be read.
    t: f64,
    step: f64,
    off_hz: f32,
    phase: f32,
    height: f32,
    levels: [f32; BITS],
}

impl Wave {
    /// Whether nearly all bits are beyond doubt.
    fn clear(&self) -> bool {
        self.levels.iter().filter(|l| l.abs() > 5.0).count() > BITS * 9 / 10
    }

    fn time(&self, bit: usize) -> f64 {
        self.t + (bit as f64 - AROUND as f64) * self.step
    }

    fn turns(&self, t: f64) -> f32 {
        (f64::from(self.off_hz) * t * FACTOR as f64 / f64::from(RATE)).rem_euclid(1.0) as f32 * TAU
    }

    /// Turns the signal so that it lies along the real axis.
    fn back(&self, t: f64) -> Iq {
        Iq::from_polar(1.0, -self.turns(t) - self.phase)
    }

    /// What this signal adds at a time, as far as its bits are known. `echo` is what one bit
    /// leaves around it.
    fn at(&self, t: f64, echo: &[f32]) -> Iq {
        let place = (t - self.time(0)) / self.step;
        let near =
            (place.ceil() - ECHO as f64).max(0.0) as usize..((place + ECHO as f64).max(0.0) as usize + 1).min(BITS);
        let sum = near.map(|n| {
            let far = (place - n as f64).abs() * FINE as f64;
            let left = echo.get(far.round() as usize).copied().unwrap_or_default();
            (self.levels[n] / 2.0).tanh() * left
        });
        self.back(t).conj() * sum.sum::<f32>() * self.height
    }

    pub fn next(&self) -> Followed {
        let next = self.t + HOP as f64 * self.step;
        Followed {
            times: self.times,
            slower: self.slower,
            next,
            phase: self.turns(next) + self.phase,
            off_hz: self.off_hz,
        }
    }

    pub fn read(&self) -> Levels {
        let levels = std::array::from_fn(|n| self.levels[n + AROUND]);
        Levels { levels, at: self.t * FACTOR as f64 }
    }
}

/// The value between samples, by a curve through the four around it.
fn between(samples: &[Iq], t: f64) -> Iq {
    let n = t.floor();
    let x = (t - n) as f32;
    let get = |k: i64| usize::try_from(n as i64 + k).ok().and_then(|n| samples.get(n)).copied().unwrap_or_default();
    let (a, b, c, d) = (get(-1), get(0), get(1), get(2));
    a * (-x * (x - 1.0) * (x - 2.0) / 6.0)
        + b * ((x + 1.0) * (x - 1.0) * (x - 2.0) / 2.0)
        + c * (-(x + 1.0) * x * (x - 2.0) / 2.0)
        + d * ((x + 1.0) * x * (x - 1.0) / 6.0)
}

/// Adds up what `part` gives for frequencies up to two for each bit.
fn spectrum(part: impl Fn(f64) -> f64) -> f64 {
    (0..200).map(|n| part((f64::from(n) + 0.5) / 100.0)).sum()
}

/// One bit as it is sent, `t` bits from its middle: a pulse up and half a bit later one
/// down, each through the filter of the specification, the cosine of a quarter turn up to
/// 2375 Hz.
pub fn bit(t: f64) -> f64 {
    spectrum(|f| (FRAC_PI_4 * f).cos() * (TAU64 * f * 0.25).sin() * (TAU64 * f * t).sin())
}

/// What that filter makes of one bit, `t` bits from its middle.
fn echo(t: f64) -> f64 {
    spectrum(|f| ((FRAC_PI_4 * f).cos() * (TAU64 * f * 0.25).sin()).powi(2) * (TAU64 * f * t).cos())
}
