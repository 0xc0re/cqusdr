//! Reads every Morse, teletype or PSK signal in a stretch of band, side by side.
//!
//! 1. Average the spectrum over some seconds and look for what stands out: one
//!    narrow tone for Morse, two the right distance apart for teletype, a hump as
//!    wide as the signal for PSK. A hump gets a channel only once it is seen to
//!    reverse its phase at the right speed, see [`Reversals`].
//! 2. Give each a channel with the same engine that reads a single signal. It
//!    first hears the last seconds again, so the beginning isn't lost.
//! 3. The engines print nothing for noise. A channel that stays silent is no
//!    such signal, and its place goes to another for a while.

use crate::{
    clock::Clock,
    filter::Decimator,
    history::History,
    psk::{self, Reversals},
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
/// The noise is measured this far around each signal.
const AROUND_HZ: f32 = 500.0;
/// A signal is this many times as strong as the noise in its bin. After the
/// averaging, noise alone stays below 2.
const CLEAR: f32 = 4.0;
/// PSK is averaged over the width of its hump, where noise stays below 1.6.
const PSK_CLEAR: f32 = 2.8;
/// Only the strongest within so many bins is looked at. The rest of teletype is wider.
const MORSE_BESIDE: usize = 6;
const TELETYPE_BESIDE: usize = 8;
/// Half the hump of PSK for each bit per second, in hertz, and how much wider the
/// view for the strongest is.
const HUMP: f32 = 0.75;
const PSK_BESIDE: usize = 1;
/// Copies of the line of a PSK signal stand out this much, to get a channel and to
/// be believed: in a weak signal, and in one of 0 dB or more.
const REVERSES: [f32; 2] = [1.5, 5.0];
const WEAK_DB: f32 = -6.0;
/// How far a hump's middle may be from the real one, for each bit per second.
const PSK_OFF: f32 = 0.6;
/// Looks over which the strongest counts. Text comes three seconds after it was sent.
const LEVELS: usize = 10;
/// What does not reverse its phase is not looked at again for so long, in samples.
const PSK_REST: usize = 2 * RATE as usize;
/// No more than this many are looked at in one go.
const PSK_TRIALS: usize = 6;
/// A new channel hears so much of the past, in samples.
const PAST: usize = 5 * RATE as usize;
/// Each costs about one percent of a processor core.
const CHANNELS: usize = 16;
/// A channel that has printed nothing for so long is closed, in samples.
const PATIENCE: usize = 25 * RATE as usize;
/// And its frequency is left alone for so long.
const REST: usize = 60 * RATE as usize;
/// The first letters on a tone wait until there are so many. Fewer are chance.
const LEAST: usize = 6;
/// Then they go out in pieces of about this length, or after so many samples.
const PIECE: usize = 12;
const LONGEST_WAIT: usize = 4 * RATE as usize;

/// Two tones that take turns give -0.5 or less, two that have nothing to do
/// with each other about 0.
const TURNS: f32 = -0.3;

/// What to look for and how to read it.
pub struct Kind {
    /// How far to each side signals are looked for.
    pub reach_hz: f32,
    /// Samples for each one the engine gets.
    pub factor: usize,
    /// Bits per second of PSK, or 0 for what isn't.
    pub baud: f32,
    pub engine: fn() -> Box<dyn Engine>,
    /// From the middle to each of two tones, or 0 for a single one.
    pub half_shift_hz: f32,
    /// Half the width of a channel.
    pub cutoff_hz: f32,
    /// What is further off belongs to the neighbor.
    pub own_hz: f32,
    /// A transmitter stays this close to its tone from letter to letter. Voices don't.
    pub steady_hz: f32,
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
    /// Keeps neighbors out of PSK, which stands closer together than the first filter can tell apart.
    sharp: Option<Decimator>,
    turns: Option<Turns>,
    reversals: Option<Reversals>,
    /// First sample it heard.
    start: usize,
    /// First sample it has not heard yet.
    heard: usize,
    /// How strong PSK was at the last looks. What it says itself is right for weak signals only.
    levels: [f32; LEVELS],
    /// When it last printed something.
    active: usize,
    /// Letters in a row on the same tone, too few to believe them yet.
    trial: Vec<Char>,
    /// Where the tone is, and how many letters it has had.
    tone: f32,
    run: usize,
    waiting: Vec<Char>,
    proven: bool,
}

impl Channel {
    /// Sorts out letters that jump from tone to tone. Returns whether any were good.
    fn believe(&mut self, chars: Vec<Char>, steady_hz: f32) -> bool {
        let before = self.waiting.len();
        for x in chars {
            if !x.text.is_whitespace() {
                let off = x.offset_hz - self.tone;
                if off.abs() <= steady_hz {
                    self.run += 1;
                    self.tone += off * 0.3;
                } else {
                    self.trial.clear();
                    (self.run, self.tone) = (1, x.offset_hz);
                }
            }
            self.trial.push(x);
            if self.run >= LEAST {
                self.waiting.append(&mut self.trial);
            }
        }
        self.waiting.len() > before
    }
}

fn reverses(seen: psk::Measured, snr_db: f32) -> bool {
    let strong = (1.0 - snr_db / WEAK_DB).clamp(0.0, 1.0);
    seen.clear >= REVERSES[0] + (REVERSES[1] - REVERSES[0]) * strong
}

/// `new`, which begins with sample `first`, with what is at `hz` in the middle.
fn moved(new: &[Iq], first: usize, hz: f32) -> Vec<Iq> {
    let turn = -TAU * f64::from(hz) / f64::from(RATE);
    (first..).zip(new).map(|(n, z)| z * Iq::from_polar(1.0, (turn * n as f64 % TAU) as f32)).collect()
}

impl Kind {
    fn decimator(&self) -> Decimator {
        Decimator::new(RATE as f32, self.factor, self.cutoff_hz)
    }

    /// Lets through what the signal needs and hardly more.
    fn sharp(&self) -> Option<Decimator> {
        let rate = self.baud * psk::PER_BIT as f32;
        (self.baud > 0.0).then(|| Decimator::with_length(rate, 1, self.baud * 1.05, 6 * psk::PER_BIT + 1))
    }

    fn reversals(&self) -> Option<Reversals> {
        (self.baud > 0.0).then(|| Reversals::new(self.baud, self.baud * PSK_OFF))
    }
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
            if !c.proven && c.reversals.is_none() {
                self.resting.push_back((c.hz, now + REST));
            }
        }
        for i in 0..self.channels.len() {
            if self.channels[i].reversals.is_some() {
                let level = self.snr_db(self.channels[i].hz);
                let levels = &mut self.channels[i].levels;
                levels.rotate_left(1);
                levels[LEVELS - 1] = level;
            }
        }
        let mut trials = 0;
        for mut hz in self.found() {
            if self.channels.len() == CHANNELS {
                break;
            }
            let apart = 2.0 * self.kind.own_hz;
            let known = self.channels.iter().map(|c| c.hz).chain(self.resting.iter().map(|r| r.0));
            if known.into_iter().any(|f| (f - hz).abs() < apart) {
                continue;
            }
            let start = self.signal.first().max(now.saturating_sub(PAST));
            if let Some(mut reversals) = self.kind.reversals() {
                trials += 1;
                if trials > PSK_TRIALS {
                    break;
                }
                let (mut slow, mut own) = (Vec::new(), Vec::new());
                self.kind.decimator().push(&moved(self.signal.slice(start, now), start, hz), &mut slow);
                self.kind.sharp().expect("for PSK").push(&slow, &mut own);
                reversals.hear(&own, &slow);
                let seen = reversals.last();
                if !reverses(seen, self.snr_db(hz)) {
                    self.resting.push_back((hz, now + PSK_REST));
                    continue;
                }
                hz += seen.offset_hz;
                if self.channels.iter().any(|c| (c.hz - hz).abs() < apart) {
                    continue;
                }
            }
            self.channels.push(Channel {
                hz,
                engine: (self.kind.engine)(),
                decimator: self.kind.decimator(),
                sharp: self.kind.sharp(),
                turns: (self.kind.half_shift_hz > 0.0).then(|| Turns::new(self.kind.half_shift_hz, self.kind.factor)),
                reversals: self.kind.reversals(),
                start,
                heard: start,
                levels: [f32::NEG_INFINITY; LEVELS],
                active: now,
                trial: Vec::new(),
                tone: 0.0,
                run: 0,
                waiting: Vec::new(),
                proven: false,
            });
        }
    }

    /// How strong the hump of a PSK signal is, in 2500 Hz of noise.
    fn snr_db(&self, hz: f32) -> f32 {
        let bin_hz = RATE as f32 / FFT as f32;
        let k = (FFT as i32 / 2 + (hz / bin_hz).round() as i32) as usize;
        let around = (AROUND_HZ / bin_hz) as usize;
        let mut noise = self.power[k - around..=k + around].to_vec();
        let noise = *noise.select_nth_unstable_by(around, f32::total_cmp).1;
        let half = (self.kind.baud / bin_hz).ceil() as usize;
        let own: f32 = self.power[k - half..=k + half].iter().map(|p| p - noise).sum();
        10.0 * (own / (noise * 2500.0 / bin_hz).max(1e-30)).max(1e-3).log10()
    }

    /// Frequencies where something stands out, the strongest first.
    fn found(&self) -> Vec<f32> {
        let bin_hz = RATE as f32 / FFT as f32;
        let (reach, around) = ((self.kind.reach_hz / bin_hz) as usize, (AROUND_HZ / bin_hz) as usize);
        let half = (self.kind.half_shift_hz / bin_hz).round() as usize;
        let middle = FFT / 2;
        let hump = (self.kind.baud * HUMP / bin_hz).round() as usize;
        let mean = |k: usize, n: usize| self.power[k - n..=k + n].iter().sum::<f32>() / (2 * n + 1) as f32;
        // Teletype is spread out around each of its tones, and both are there.
        let near = |k: usize| mean(k, 2);
        let strength = |k: usize| if half == 0 { mean(k, hump) } else { near(k - half).min(near(k + half)) };
        let all: Vec<f32> = (middle - reach - 8..=middle + reach + 8).map(strength).collect();
        let (beside, clear) = match (half, hump) {
            (0, 0) => (MORSE_BESIDE, CLEAR),
            (0, _) => (hump + PSK_BESIDE, PSK_CLEAR),
            _ => (TELETYPE_BESIDE, CLEAR),
        };
        let mut found = Vec::new();
        for i in 8..all.len() - 8 {
            if all[i - beside..=i + beside].iter().any(|x| *x > all[i]) {
                continue;
            }
            let k = middle - reach - 8 + i;
            let mut noise = self.power[k - around..=k + around].to_vec();
            let noise = *noise.select_nth_unstable_by(around, f32::total_cmp).1;
            if all[i] > clear * noise && noise > 0.0 {
                found.push((all[i] / noise, (k as f32 - middle as f32) * bin_hz));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().map(|(_, hz)| hz).collect()
    }

    fn read(&mut self, out: &mut Vec<Decoded>) {
        let end = self.signal.end();
        for c in &mut self.channels {
            let new = moved(self.signal.slice(c.heard, end), c.heard, c.hz);
            c.heard = end;
            let (mut slow, mut chars) = (Vec::new(), Vec::new());
            c.decimator.push(&new, &mut slow);
            let mut wide = Vec::new();
            if let Some(sharp) = &mut c.sharp {
                wide = std::mem::take(&mut slow);
                sharp.push(&wide, &mut slow);
            }
            c.engine.feed(&slow, &mut chars);
            if let Some(turns) = &mut c.turns {
                turns.hear(&slow);
                chars.retain(|x| turns.at(x.pos) < TURNS);
            }
            if let Some(reversals) = &mut c.reversals {
                reversals.hear(&slow, &wide);
                let level = c.levels.into_iter().fold(f32::NEG_INFINITY, f32::max);
                chars.retain(|x| reverses(reversals.at(x.pos), level));
                // It may send nothing for a while and still be there.
                if reverses(reversals.last(), level) {
                    c.active = end;
                }
            }
            chars.retain(|x| x.offset_hz.abs() < self.kind.own_hz);
            if c.believe(chars, self.kind.steady_hz) {
                (c.active, c.proven) = (end, true);
            }
            let (Some(first), Some(last)) = (c.waiting.first(), c.waiting.last()) else { continue };
            let at = |x: &Char| c.start + (x.pos.max(0.0) * self.kind.factor as f64) as usize;
            let whole = last.text.is_whitespace() || end > at(last) + LONGEST_WAIT;
            if (c.waiting.len() < PIECE || !whole) && end < at(first) + 2 * LONGEST_WAIT {
                continue;
            }
            out.push(Decoded {
                decoder: self.info.id.into(),
                at: self.clock.at(at(first) as f64),
                // The same for all of it, so that it stays together in a list.
                freq_hz: self.freq_hz + f64::from((c.hz / 10.0).round() * 10.0),
                snr_db: c.levels.into_iter().reduce(f32::max).filter(|x| x.is_finite()).or(first.snr_db),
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

    fn new(half_shift_hz: f32, factor: usize) -> Self {
        let turn = 2.0 * PI * half_shift_hz * factor as f32 / RATE as f32;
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
mod psk_tests;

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
            "cwskim" => (|| Box::new(crate::morse::Morse::new(35.0)), 0.0),
            _ => (|| Box::new(crate::rtty::Rtty::new(crate::HAM_RTTY)), 85.0),
        };
        let kind = Kind { engine, half_shift_hz, cutoff_hz: 165.0, own_hz: 25.5, steady_hz: 1.0, ..crate::MORSE_KIND };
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
            let mut turns = Turns::new(85.0, 48);
            let slow: Vec<Iq> = band(5, signals, 0.05).into_iter().step_by(48).collect();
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

    /// Both texts, sent side by side, and how much of each was read wrong.
    fn two_stations(apart_hz: f32, weaker_db: f32, wpm: [f32; 2], snr_db: f32, seed: u64) -> [f32; 2] {
        let mut rng = Rng(seed);
        let texts = [
            "CQ CQ DE K1ABC K1ABC THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG ",
            "TEST W9XYZ W9XYZ PACK MY BOX WITH FIVE DOZEN LIQUOR JUGS QRL ",
        ];
        let len = 60 * 12_000;
        let sent: Vec<(String, Vec<Iq>)> = (0..2)
            .map(|i| {
                let mut text = String::new();
                let mut signal = vec![Iq::default(); 24_000 + i * 7000];
                while signal.len() < len {
                    text += texts[i];
                    signal.extend(crate::morse::tests::send(texts[i], wpm[i], 0.05, &mut rng));
                }
                (text, signal)
            })
            .collect();
        let places = [1000.0, 1000.0 + apart_hz];
        let sizes = [1.0, 10f32.powf(-weaker_db / 20.0)];
        // Power 1 for the stronger; the noise is given in 2500 Hz.
        let noise = (10f32.powf(-snr_db / 10.0) * RATE as f32 / 2500.0).sqrt();
        let band: Vec<Iq> = (0..(len + 5 * 12_000) * 4)
            .map(|n| {
                let mut sum = rng.noise() * noise;
                for i in 0..2 {
                    let (at, part) = (n / 4, (n % 4) as f32 / 4.0);
                    let key = |k: usize| sent[i].1.get(k).filter(|_| k < len).map_or(0.0, |z| z.re);
                    let level = key(at) + (key(at + 1) - key(at)) * part;
                    let turn = (f64::from(places[i]) * n as f64 / f64::from(RATE)).fract() as f32 * 2.0 * PI;
                    sum += Iq::from_polar(level * sizes[i], turn);
                }
                sum * 0.01
            })
            .collect();
        let mut skimmer = crate::create("cwskim", 7e6).expect("known mode");
        let mut out = Vec::new();
        for (n, block) in band.chunks(960).enumerate() {
            skimmer.push(Samples::Iq(block), At { epoch: 1, sample: n as u64 * 960 }, &mut out);
        }
        std::array::from_fn(|i| {
            let mine = |d: &&Decoded| {
                let off = places.map(|p| (d.freq_hz as f32 - 7e6 - p).abs());
                off[i] < off[1 - i]
            };
            let got: String = out
                .iter()
                .filter(mine)
                .filter_map(|d| if let Payload::Stream { text } = &d.payload { Some(text.as_str()) } else { None })
                .collect();
            // What was cut off at the end was sent, too, but isn't missed.
            crate::testkit::error_rate(&sent[i].0[..sent[i].0.len().min(got.len() + 12)], &got)
                .max(f32::from(u8::from(got.len() < 60)))
        })
    }

    #[test]
    fn two_stations_a_hundred_hertz_apart_are_both_read() {
        for weaker in [0.0, 10.0, 20.0] {
            let wrong = two_stations(100.0, weaker, [20.0, 25.0], 15.0 + weaker / 2.0, 100);
            println!("{weaker} dB weaker: {wrong:.2?} wrong");
            assert!(wrong.iter().all(|w| *w < 0.15), "{weaker}");
        }
    }

    #[test]
    #[ignore = "slow; run with --release --ignored --nocapture"]
    fn how_close_two_stations_may_be() {
        for (weaker, wpm, snr) in [
            (0.0, [20.0, 25.0], 15.0),
            (10.0, [20.0, 25.0], 20.0),
            (20.0, [20.0, 25.0], 30.0),
            (10.0, [30.0, 18.0], 20.0),
        ] {
            for apart in [40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 100.0, 120.0, 150.0, 200.0, 300.0] {
                let both = two_stations(apart, weaker, wpm, snr, apart as u64);
                println!("{apart} Hz apart, {weaker} dB weaker, {wpm:?} words per minute: {both:.2?} wrong");
            }
        }
    }

    /// One station, or two that answer each other on the same channel. `about` changes the
    /// signal at 12 kHz before it is moved to its place. Returns what was read.
    fn one_channel(texts: &[(&str, f32)], snr_db: f32, steady_hz: f32, about: impl Fn(&mut [Iq], &mut Rng)) -> String {
        let mut rng = Rng(11);
        let mut signal = vec![Iq::default(); 12_000];
        for (text, hz) in texts {
            let mut part = crate::morse::tests::send(text, 22.0, 0.08, &mut rng);
            crate::testkit::shift(&mut part, *hz);
            signal.extend(part);
        }
        signal.extend(vec![Iq::default(); 6 * 12_000]);
        about(&mut signal, &mut rng);
        let noise = (10f32.powf(-snr_db / 10.0) * RATE as f32 / 2500.0).sqrt();
        let band: Vec<Iq> = (0..(signal.len() - 1) * 4)
            .map(|n| {
                let part = signal[n / 4] + (signal[n / 4 + 1] - signal[n / 4]) * ((n % 4) as f32 / 4.0);
                (part * Iq::from_polar(1.0, 2.0 * PI * (n % 48) as f32 / 48.0) + rng.noise() * noise) * 0.01
            })
            .collect();
        let info = crate::all().find(|i| i.id == "cwskim").expect("listed");
        let engine: fn() -> Box<dyn Engine> = || Box::new(crate::morse::Morse::new(35.0));
        let mut skimmer = Skimmer::new(info, 7e6, None, Kind { engine, steady_hz, ..crate::MORSE_KIND });
        let mut out = Vec::new();
        for (n, block) in band.chunks(960).enumerate() {
            skimmer.push(Samples::Iq(block), At { epoch: 1, sample: n as u64 * 960 }, &mut out);
        }
        out.iter()
            .filter_map(|d| if let Payload::Stream { text } = &d.payload { Some(text.as_str()) } else { None })
            .collect()
    }

    #[test]
    fn unsteady_stations_are_still_read() {
        let text = "CQ CQ DE K1ABC K1ABC THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG DE K1ABC K";
        let answers: Vec<(&str, f32)> = [
            "CQ CQ CQ DE K1ABC K1ABC K",
            "K1ABC DE W9XYZ W9XYZ GOOD EVENING",
            "W9XYZ DE K1ABC UR RST 579 579 NAME IS JOE",
        ]
        .into_iter()
        .zip([0.0, 18.0, 0.0])
        .collect();
        let all = answers.iter().map(|a| a.0).collect::<Vec<_>>().join(" ");
        let fading = |spread: f32| move |s: &mut [Iq], rng: &mut Rng| crate::testkit::fade(s, spread, 1.0, rng);
        let drift = |hz_per_s: f64| {
            move |s: &mut [Iq], _: &mut Rng| {
                for (n, z) in s.iter_mut().enumerate() {
                    let t = n as f64 / 12_000.0;
                    *z *= Iq::from_polar(1.0, (TAU * (hz_per_s * t * t / 2.0).fract()) as f32);
                }
            }
        };
        // An old transmitter: the tone starts low and rises while the key is down.
        let chirp = |s: &mut [Iq], _: &mut Rng| {
            let (mut held, mut phase) = (0.0f32, 0.0f32);
            for z in s.iter_mut() {
                held = if z.norm() > 0.1 { held + 1.0 } else { 0.0 };
                phase = (phase + 2.0 * PI * -30.0 * (-held / 600.0).exp() / 12_000.0) % (2.0 * PI);
                *z *= Iq::from_polar(1.0, phase);
            }
        };
        type About = Box<dyn Fn(&mut [Iq], &mut Rng)>;
        type Case<'a> = (&'a str, &'a [(&'a str, f32)], f32, About);
        let one = [(text, 0.0)];
        let cases: Vec<Case<'_>> = vec![
            ("strong", &one, 15.0, Box::new(|_, _| {})),
            ("weak", &one, -6.0, Box::new(|_, _| {})),
            ("very weak", &one, -8.0, Box::new(|_, _| {})),
            ("slow fading", &one, 10.0, Box::new(fading(0.1))),
            ("fast fading", &one, 15.0, Box::new(fading(1.0))),
            ("drift", &one, 10.0, Box::new(drift(0.3))),
            ("chirp", &one, 10.0, Box::new(chirp)),
            ("answers", &answers, 10.0, Box::new(|_, _| {})),
        ];
        for (name, texts, snr, about) in cases {
            let sent = if texts.len() == 1 { text } else { &all };
            let wrong = [1.0, f32::INFINITY]
                .map(|steady| crate::testkit::error_rate(sent, &one_channel(texts, snr, steady, &about)));
            println!("{name}: {wrong:.2?} wrong, and without the rule");
            assert!(wrong[0] < 0.2 && wrong[0] < wrong[1] + 0.05, "{name}");
        }
    }

    #[test]
    #[ignore = "slow; run with --release --ignored --nocapture"]
    fn letters_on_real_bands() {
        use crate::testkit::recording::Recording;
        for (file, center, places) in [
            ("80m-3750kHz-500k.cs16", 3.75e6, vec![3.53e6, 3.585e6, 3.7e6, 3.86e6, 3.91e6]),
            ("40m-7150kHz-500k.cs16", 7.15e6, vec![6.98e6, 7.03e6, 7.075e6, 7.2e6, 7.25e6]),
        ] {
            let Some(band) = Recording::open(file, center, 500_000) else { return };
            for place in places {
                let signal = band.channel_at(place, 12_000.0, RATE);
                let mut skimmer = crate::create("cwskim", place).expect("known mode");
                let (mut out, clock) = (Vec::new(), std::time::Instant::now());
                for (n, block) in signal.chunks(960).enumerate() {
                    skimmer.push(Samples::Iq(block), At { epoch: 1, sample: n as u64 * 960 }, &mut out);
                }
                let mut places: Vec<i64> = out.iter().map(|d| d.freq_hz as i64).collect();
                places.sort_unstable();
                places.dedup();
                let letters: usize = out
                    .iter()
                    .map(|d| if let Payload::Stream { text } = &d.payload { text.trim().len() } else { 0 })
                    .sum();
                println!("{place}: {letters} letters on {} frequencies, in {:?}", places.len(), clock.elapsed());
            }
        }
    }
}
