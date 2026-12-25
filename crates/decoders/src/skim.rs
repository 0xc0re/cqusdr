//! Reads every Morse or teletype signal within 20 kHz, side by side.
//!
//! 1. Average the spectrum over some seconds and look for what stands out: one
//!    narrow tone for Morse, two the right distance apart for teletype.
//! 2. Give each a channel with the same engine that reads a single signal. It
//!    first hears the last seconds again, so the beginning isn't lost.
//! 3. The engines print nothing for noise. A channel that stays silent is no
//!    such signal, and its place goes to another for a while.

use crate::{
    clock::Clock,
    filter::Decimator,
    history::History,
    text::{Char, Engine},
};
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Iq, Payload, Samples};
use rustfft::{Fft, FftPlanner};
use std::{collections::VecDeque, f32::consts::PI, f64::consts::TAU, sync::Arc};

pub const RATE: u32 = 48_000;
/// About 12 Hz per bin.
const FFT: usize = 4096;
const HOP: usize = FFT / 2;
/// The spectrum is an average over about so many hops, two seconds and a half.
const AVERAGED: f32 = 60.0;
/// Hops between two looks at it.
const LOOK_EVERY: usize = 12;
/// How far to each side signals are looked for.
const REACH_HZ: f32 = 10_000.0;
/// The noise is measured this far around each signal.
const AROUND_HZ: f32 = 500.0;
/// A signal is this many times as strong as the noise in its bin. After the
/// averaging, noise alone stays below 2.
const CLEAR: f32 = 4.0;
/// A new channel hears so much of the past, in samples.
const PAST: usize = 5 * RATE as usize;
/// Each costs about one percent of a processor core.
const CHANNELS: usize = 16;
/// A channel that has printed nothing for so long is closed, in samples.
const PATIENCE: usize = 25 * RATE as usize;
/// And its frequency is left alone for so long.
const REST: usize = 60 * RATE as usize;
/// The first letters wait until there are so many. Fewer are chance.
const LEAST: usize = 6;
/// Then they go out in pieces of about this length, or after so many samples.
const PIECE: usize = 12;
const LONGEST_WAIT: usize = 4 * RATE as usize;
const FACTOR: usize = 48;

/// Two tones that take turns give -0.5 or less, two that have nothing to do
/// with each other about 0.
const TURNS: f32 = -0.3;

/// What to look for and how to read it.
pub struct Kind {
    pub engine: fn() -> Box<dyn Engine>,
    /// From the middle to each of two tones, or 0 for a single one.
    pub half_shift_hz: f32,
    /// Half the width of a channel.
    pub cutoff_hz: f32,
    /// What is further off belongs to the neighbor.
    pub own_hz: f32,
}

pub struct Skimmer {
    info: &'static DecoderInfo,
    freq_hz: f64,
    kind: Kind,
    clock: Clock,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    signal: History<Iq>,
    /// First sample of the next spectrum.
    next: usize,
    hops: usize,
    /// Average power, lowest frequency first.
    power: Vec<f32>,
    channels: Vec<Channel>,
    /// Frequencies that turned out to be something else, and until when.
    resting: VecDeque<(f32, usize)>,
}

struct Channel {
    hz: f32,
    engine: Box<dyn Engine>,
    decimator: Decimator,
    turns: Option<Turns>,
    /// First sample it heard.
    start: usize,
    /// First sample it has not heard yet.
    heard: usize,
    /// When it last printed something.
    active: usize,
    waiting: Vec<Char>,
    proven: bool,
}

impl Skimmer {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>, kind: Kind) -> Self {
        Self {
            info,
            freq_hz,
            kind,
            clock: Clock::new(RATE, raw_rate),
            fft: FftPlanner::new().plan_fft_forward(FFT),
            window: (0..FFT).map(|i| (PI * (i as f32 + 0.5) / FFT as f32).sin().powi(2)).collect(),
            signal: History::new(),
            next: 0,
            hops: 0,
            power: vec![0.0; FFT],
            channels: Vec::new(),
            resting: VecDeque::new(),
        }
    }

    fn restart(&mut self) {
        self.signal.clear();
        (self.next, self.hops) = (0, 0);
        self.power.fill(0.0);
        self.channels.clear();
        self.resting.clear();
    }

    fn hop(&mut self) {
        let run = self.signal.slice(self.next, self.next + FFT);
        let mut buf: Vec<Iq> = run.iter().zip(&self.window).map(|(z, w)| z * w).collect();
        self.fft.process(&mut buf);
        self.hops += 1;
        self.next += HOP;
        let share = (1.0 / self.hops as f32).max(1.0 / AVERAGED);
        for (i, z) in buf.iter().enumerate() {
            let now = z.norm_sqr();
            let old = &mut self.power[(i + FFT / 2) % FFT];
            *old += (if now.is_finite() { now } else { 0.0 } - *old) * share;
        }
        if self.hops.is_multiple_of(LOOK_EVERY) && self.hops as f32 >= AVERAGED / 2.0 {
            self.look();
        }
    }

    /// Open channels for new signals and close those that lead to nothing.
    fn look(&mut self) {
        let now = self.signal.end();
        self.resting.retain(|(_, until)| *until > now);
        for c in self.channels.extract_if(.., |c| now > c.active + PATIENCE) {
            // A signal that was real is welcome back at any time.
            if !c.proven {
                self.resting.push_back((c.hz, now + REST));
            }
        }
        for hz in self.found() {
            if self.channels.len() == CHANNELS {
                break;
            }
            let apart = 2.0 * self.kind.own_hz;
            let known = self.channels.iter().map(|c| c.hz).chain(self.resting.iter().map(|r| r.0));
            if known.into_iter().any(|f| (f - hz).abs() < apart) {
                continue;
            }
            let start = self.signal.first().max(now.saturating_sub(PAST));
            self.channels.push(Channel {
                hz,
                engine: (self.kind.engine)(),
                decimator: Decimator::new(RATE as f32, FACTOR, self.kind.cutoff_hz),
                turns: (self.kind.half_shift_hz > 0.0).then(|| Turns::new(self.kind.half_shift_hz)),
                start,
                heard: start,
                active: now,
                waiting: Vec::new(),
                proven: false,
            });
        }
    }

    /// Frequencies where something stands out, the strongest first.
    fn found(&self) -> Vec<f32> {
        let bin_hz = RATE as f32 / FFT as f32;
        let (reach, around) = ((REACH_HZ / bin_hz) as usize, (AROUND_HZ / bin_hz) as usize);
        let half = (self.kind.half_shift_hz / bin_hz).round() as usize;
        let middle = FFT / 2;
        // Teletype is spread out around each of its tones, and both are there.
        let near = |k: usize| self.power[k - 2..=k + 2].iter().sum::<f32>() / 5.0;
        let strength = |k: usize| if half == 0 { self.power[k] } else { near(k - half).min(near(k + half)) };
        let all: Vec<f32> = (middle - reach - 8..=middle + reach + 8).map(strength).collect();
        let mut found = Vec::new();
        for i in 8..all.len() - 8 {
            if all[i - 8..=i + 8].iter().any(|x| *x > all[i]) {
                continue;
            }
            let k = middle - reach - 8 + i;
            let mut noise = self.power[k - around..=k + around].to_vec();
            let noise = *noise.select_nth_unstable_by(around, f32::total_cmp).1;
            if all[i] > CLEAR * noise && noise > 0.0 {
                found.push((all[i] / noise, (k as f32 - middle as f32) * bin_hz));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().map(|(_, hz)| hz).collect()
    }

    fn read(&mut self, out: &mut Vec<Decoded>) {
        let end = self.signal.end();
        for c in &mut self.channels {
            let turn = -TAU * f64::from(c.hz) / f64::from(RATE);
            let new = self.signal.slice(c.heard, end);
            let moved: Vec<Iq> =
                (c.heard..).zip(new).map(|(n, z)| z * Iq::from_polar(1.0, (turn * n as f64 % TAU) as f32)).collect();
            c.heard = end;
            let (mut slow, mut chars) = (Vec::new(), Vec::new());
            c.decimator.push(&moved, &mut slow);
            c.engine.feed(&slow, &mut chars);
            if let Some(turns) = &mut c.turns {
                turns.hear(&slow);
                chars.retain(|x| turns.at(x.pos) < TURNS);
            }
            chars.retain(|x| x.offset_hz.abs() < self.kind.own_hz);
            if !chars.is_empty() {
                c.active = end;
            }
            c.waiting.extend(chars);
            let (Some(first), Some(last)) = (c.waiting.first(), c.waiting.last()) else { continue };
            let at = |x: &Char| c.start + (x.pos.max(0.0) * FACTOR as f64) as usize;
            let letters = c.waiting.iter().filter(|x| !x.text.is_whitespace()).count();
            let old = end > at(first) + PATIENCE;
            if !c.proven && letters < LEAST {
                if old {
                    c.waiting.clear();
                }
                continue;
            }
            c.proven = true;
            let whole = last.text.is_whitespace() || end > at(last) + LONGEST_WAIT;
            if (c.waiting.len() < PIECE || !whole) && end < at(first) + 2 * LONGEST_WAIT {
                continue;
            }
            out.push(Decoded {
                decoder: self.info.id.into(),
                at: self.clock.at(at(first) as f64),
                // The same for all of it, so that it stays together in a list.
                freq_hz: self.freq_hz + f64::from((c.hz / 10.0).round() * 10.0),
                snr_db: first.snr_db,
                drift: None,
                topic: self.info.topic,
                payload: Payload::Stream { text: c.waiting.iter().map(|x| x.text).collect() },
            });
            c.waiting.clear();
        }
    }
}

/// Whether two tones take turns, as in teletype. Two unrelated signals the same
/// distance apart, such as FT8, can look like it but don't.
struct Turns {
    /// How far one of the tones turns from sample to sample.
    turn: f32,
    rest: Vec<Iq>,
    /// Usual strength of both together, to leave out slow fading.
    usual: f32,
    mean: [f32; 2],
    /// Of the first with itself, of the second with itself, and of both.
    spread: [f32; 3],
    /// The correlation after each measurement.
    latest: History<f32>,
}

impl Turns {
    /// Samples in one measurement, a little less than a bit.
    const LEN: usize = 20;
    /// Averages go over this many measurements, two seconds, and the usual strength over fewer.
    const OVER: f32 = 100.0;
    const USUAL_OVER: f32 = 25.0;

    fn new(half_shift_hz: f32) -> Self {
        let turn = 2.0 * PI * half_shift_hz * FACTOR as f32 / RATE as f32;
        Self { turn, rest: Vec::new(), usual: 0.0, mean: [0.5; 2], spread: [0.0; 3], latest: History::new() }
    }

    fn hear(&mut self, slow: &[Iq]) {
        self.rest.extend_from_slice(slow);
        let whole = self.rest.len() / Self::LEN * Self::LEN;
        for run in self.rest[..whole].chunks(Self::LEN) {
            let power = |turn: f32| {
                run.iter().enumerate().map(|(i, z)| z * Iq::from_polar(1.0, turn * i as f32)).sum::<Iq>().norm_sqr()
            };
            let (low, high) = (power(self.turn), power(-self.turn));
            self.usual =
                if self.usual == 0.0 { low + high } else { self.usual + (low + high - self.usual) / Self::USUAL_OVER };
            let usual = self.usual.max(1e-30);
            // Where a signal begins, or for a click, nothing may count for too much.
            let off = [low, high].map(|x| (x / usual).min(2.0));
            let off = [off[0] - self.mean[0], off[1] - self.mean[1]];
            for (mean, off) in self.mean.iter_mut().zip(off) {
                *mean += off / Self::OVER;
            }
            for (spread, now) in self.spread.iter_mut().zip([off[0] * off[0], off[1] * off[1], off[0] * off[1]]) {
                *spread += (now - *spread) / Self::OVER;
            }
            self.latest.push(self.spread[2] / (self.spread[0] * self.spread[1]).sqrt().max(1e-30));
        }
        self.rest.drain(..whole);
        self.latest.forget_before(self.latest.end().saturating_sub(20 * Self::OVER as usize));
    }

    /// The correlation of the two strengths around this sample.
    fn at(&self, pos: f64) -> f32 {
        let now = pos.max(0.0) as usize / Self::LEN + Self::OVER as usize / 2;
        self.latest.get(now.min(self.latest.end().saturating_sub(1))).unwrap_or(0.0)
    }
}

impl Decoder for Skimmer {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Iq(iq) = samples else { return };
        if !self.clock.advance(at, iq.len()) {
            self.restart();
        }
        for part in iq.chunks(HOP) {
            self.signal.extend(part);
            while self.signal.end() >= self.next + FFT {
                self.hop();
            }
            self.read(out);
            self.signal.forget_before(self.signal.end().saturating_sub(PAST).min(self.next));
        }
    }

    fn reset(&mut self) {
        self.clock.reset();
        self.restart();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Rng;

    /// A tone at `hz` for each run, keyed on or off, over noise.
    fn band(seconds: usize, signals: &[(f32, &[f32])], noise: f32) -> Vec<Iq> {
        let mut rng = Rng(4);
        let mut phases = vec![0.0f32; signals.len()];
        (0..seconds * RATE as usize)
            .map(|n| {
                let mut sum = rng.noise() * noise;
                // Every signal moves between tones, each for a bit of 22 ms.
                for ((hz, tones), phase) in signals.iter().zip(&mut phases) {
                    let now = hz + tones[n / 1056 % tones.len()];
                    *phase = (*phase + 2.0 * PI * now / RATE as f32) % (2.0 * PI);
                    sum += Iq::from_polar(0.1, *phase);
                }
                sum
            })
            .collect()
    }

    fn channels(id: &str, signal: &[Iq]) -> (usize, Vec<f32>) {
        let info = crate::all().find(|i| i.id == id).expect("listed");
        let (engine, half_shift_hz): (fn() -> Box<dyn Engine>, f32) = match id {
            "cwskim" => (|| Box::new(crate::morse::Morse::new()), 0.0),
            _ => (|| Box::new(crate::rtty::Rtty::new(crate::HAM_RTTY)), 85.0),
        };
        let kind = Kind { engine, half_shift_hz, cutoff_hz: 165.0, own_hz: 25.5 };
        let mut skimmer = Skimmer::new(info, 7e6, None, kind);
        let mut out = Vec::new();
        for (n, block) in signal.chunks(960).enumerate() {
            skimmer.push(Samples::Iq(block), At { epoch: 1, sample: n as u64 * 960 }, &mut out);
        }
        (out.len(), skimmer.channels.iter().map(|c| c.hz).collect())
    }

    #[test]
    fn finds_signals_but_not_noise() {
        assert_eq!(channels("cwskim", &band(4, &[], 0.1)), (0, vec![]));
        let (_, mut found) = channels("cwskim", &band(4, &[(-7012.0, &[0.0]), (3300.0, &[0.0])], 0.3));
        found.sort_by(f32::total_cmp);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!((found[0] + 7012.0).abs() < 8.0 && (found[1] - 3300.0).abs() < 8.0, "{found:?}");
    }

    #[test]
    fn two_tones_that_do_not_take_turns_are_no_teletype() {
        let taking_turns = |signals: &[(f32, &[f32])]| {
            let mut turns = Turns::new(85.0);
            let slow: Vec<Iq> = band(5, signals, 0.05).into_iter().step_by(FACTOR).collect();
            turns.hear(&slow);
            turns.at(4000.0)
        };
        let both = [85.0, -85.0, -85.0, 85.0, -85.0, 85.0, 85.0];
        assert!(taking_turns(&[(0.0, &both)]) < TURNS);
        // Each wanders on its own, one a little faster than the other.
        let (one, other) = ([0.0, 0.0, 40.0, 0.0, 40.0], [40.0, 0.0, 0.0, 40.0, 0.0, 0.0, 0.0]);
        assert!(taking_turns(&[(-85.0, &one), (85.0, &other)]) > TURNS);
    }

    #[test]
    fn hostile_samples_do_no_harm() {
        let mut signal = band(3, &[(100.0, &[0.0])], 0.1);
        for (n, z) in signal.iter_mut().enumerate().filter(|(n, _)| n % 977 == 0) {
            *z = if n % 2 == 0 { Iq::new(f32::NAN, f32::INFINITY) } else { Iq::new(1e30, -1e30) };
        }
        channels("cwskim", &signal);
        channels("rttyskim", &signal);
    }
}
