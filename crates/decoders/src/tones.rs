//! Calls made of tones on voice channels: five in a row that open one
//! particular radio (ZVEI, CCIR and EEA), and the pairs of a telephone's keys.

use crate::clock::Clock;
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Payload, Samples};
use std::f32::consts::TAU;

pub const RATE: u32 = 12_000;
/// 10 ms.
const LOOK: usize = RATE as usize / 100;
/// Looks taken together, 20 ms: enough to tell the closest tones apart.
const WINDOW: usize = 2;
/// This share of all sound has to be in the tones.
const CLEAR: f32 = 0.6;

/// The tones for 0 to 9, then the one that stands for "the same again".
struct System {
    name: &'static str,
    tones: [f32; 11],
    /// Looks its tones last on average, from and to.
    lasts: (f32, f32),
}

const ZVEI: [f32; 11] = [2400.0, 1060.0, 1160.0, 1270.0, 1400.0, 1530.0, 1670.0, 1830.0, 2000.0, 2200.0, 2600.0];
const CCIR: [f32; 11] = [1981.0, 1124.0, 1197.0, 1275.0, 1358.0, 1446.0, 1540.0, 1640.0, 1747.0, 1860.0, 2110.0];
const SYSTEMS: [System; 3] = [
    System { name: "ZVEI", tones: ZVEI, lasts: (4.5, 8.5) },
    // 100 ms or 70 ms, of which a radio may swallow some.
    System { name: "CCIR", tones: CCIR, lasts: (5.0, 11.5) },
    System { name: "EEA", tones: CCIR, lasts: (2.0, 5.0) },
];
const FIVE: usize = 5;
/// A call is over after this many looks without a tone. Some radios leave 50 ms between two.
const GAP: usize = 6;

const LOW: [f32; 4] = [697.0, 770.0, 852.0, 941.0];
const HIGH: [f32; 4] = [1209.0, 1336.0, 1477.0, 1633.0];
const KEYS: [[char; 4]; 4] = [['1', '2', '3', 'A'], ['4', '5', '6', 'B'], ['7', '8', '9', 'C'], ['*', '0', '#', 'D']];
/// A number typed is over after this many looks.
const TYPED: usize = 150;

pub struct Tones {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    audio: Vec<f32>,
    /// For the two sets of five-tone systems: the tone now and for how many looks.
    calls: [Run; 2],
    key: (Option<char>, usize),
    typed: String,
    quiet: usize,
}

#[derive(Default)]
struct Run {
    tone: Option<usize>,
    looks: usize,
    /// Looks without any tone, as between two of them.
    gap: usize,
    /// Tones and how long each lasted.
    done: Vec<(usize, usize)>,
}

fn power(audio: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0.0, 0.0);
    for (n, x) in audio.iter().enumerate() {
        let (s, c) = (TAU * hz * n as f32 / RATE as f32).sin_cos();
        re += x * c;
        im += x * s;
    }
    (re * re + im * im) * 2.0 / audio.len() as f32
}

fn strongest(audio: &[f32], tones: &[f32]) -> (usize, f32) {
    let all = tones.iter().enumerate().map(|(i, hz)| (i, power(audio, *hz)));
    all.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or_default()
}

impl Tones {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>) -> Self {
        Self {
            info,
            freq_hz,
            clock: Clock::new(RATE, raw_rate),
            audio: Vec::new(),
            calls: Default::default(),
            key: (None, 0),
            typed: String::new(),
            quiet: 0,
        }
    }

    fn look(&mut self, out: &mut Vec<String>) {
        let audio = &self.audio[..LOOK * WINDOW];
        let all = audio.iter().map(|x| x * x).sum::<f32>().max(1e-9);
        for (run, tones) in self.calls.iter_mut().zip([&ZVEI, &CCIR]) {
            let (tone, strength) = strongest(audio, tones);
            let now = (strength > CLEAR * all).then_some(tone);
            out.extend(run.next(now, tones));
        }
        let (low, high) = (strongest(audio, &LOW), strongest(audio, &HIGH));
        // Both are about as strong, or it is a voice.
        let pair = low.1 + high.1 > CLEAR * all && low.1.max(high.1) < 8.0 * low.1.min(high.1);
        let key = pair.then(|| KEYS[low.0][high.0]);
        self.key = if key == self.key.0 { (key, self.key.1 + 1) } else { (key, 1) };
        self.quiet += 1;
        if let (Some(key), 3) = self.key {
            self.typed.push(key);
            self.quiet = 0;
        }
        if !self.typed.is_empty() && (self.quiet > TYPED || self.typed.len() >= 30) {
            out.push(format!("Keys {}", std::mem::take(&mut self.typed)));
        }
    }
}

impl Run {
    fn next(&mut self, now: Option<usize>, tones: &[f32; 11]) -> Option<String> {
        if now.is_some() && now == self.tone {
            // A look at the edge that heard two tones at once belongs to one of them.
            self.looks += 1;
            self.gap = 0;
            return None;
        }
        if now.is_none() && self.gap < GAP {
            self.gap += 1;
            return None;
        }
        if let Some(tone) = self.tone {
            // Between two tones a look may catch a little of a third.
            // More than five are no call, however many more.
            if self.looks >= 2 && self.done.len() <= FIVE {
                self.done.push((tone, self.looks + 1));
            }
        }
        (self.tone, self.looks, self.gap) = (now, 1, 0);
        if now.is_some() {
            return None;
        }
        let done = std::mem::take(&mut self.done);
        if done.len() != FIVE {
            return None;
        }
        let average = done.iter().map(|(_, looks)| *looks as f32).sum::<f32>() / FIVE as f32;
        // All about as long, or it is something else.
        if done.iter().any(|(_, looks)| (*looks as f32 - average).abs() > 2.0) {
            return None;
        }
        let fits = |s: &&System| s.tones == *tones && (s.lasts.0..s.lasts.1).contains(&average);
        let system = SYSTEMS.iter().find(fits)?;
        let mut last = 0;
        let digits = done.iter().map(|(tone, _)| {
            last = if *tone == 10 { last } else { *tone };
            last.to_string()
        });
        Some(format!("{} call to {}", system.name, digits.collect::<String>()))
    }
}

impl Decoder for Tones {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Audio(audio) = samples else { return };
        if !self.clock.advance(at, audio.len()) {
            self.audio.clear();
        }
        self.audio.extend_from_slice(audio);
        let mut found = Vec::new();
        while self.audio.len() >= LOOK * WINDOW {
            self.look(&mut found);
            self.audio.drain(..LOOK);
        }
        out.extend(found.into_iter().map(|text| Decoded {
            decoder: self.info.id.into(),
            at,
            freq_hz: self.freq_hz,
            snr_db: None,
            drift: None,
            topic: self.info.topic,
            payload: Payload::Message { text, from: None, to: None, position: None },
        }));
    }

    fn reset(&mut self) {
        let clock = self.clock.clone();
        *self = Self { clock, ..Self::new(self.info, self.freq_hz, None) };
        self.clock.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Rng;

    fn hear(tones: &[(&[f32], f32)], noise: f32) -> Vec<String> {
        let mut audio = vec![0.0; 3000];
        for (hz, ms) in tones {
            let n = (ms * RATE as f32 / 1000.0) as usize;
            let one = |t: usize| hz.iter().map(|hz| (TAU * hz * t as f32 / RATE as f32).sin() * 0.3).sum::<f32>();
            audio.extend((0..n).map(one));
        }
        audio.extend([0.0; 24_000]);
        let mut rng = Rng(2);
        audio.iter_mut().for_each(|x| *x += rng.noise().re * noise);
        let mut decoder = crate::create("tones", 462e6).expect("always there");
        let mut out = Vec::new();
        for (n, block) in audio.chunks(240).enumerate() {
            decoder.push(Samples::Audio(block), At { epoch: 1, sample: n as u64 * 5000 }, &mut out);
        }
        let text = |d: Decoded| if let Payload::Message { text, .. } = d.payload { text } else { String::new() };
        out.into_iter().map(text).collect()
    }

    #[test]
    fn five_tones_of_each_system() {
        for noise in [0.0, 0.08] {
            let call = |tones: &[f32; 11], digits: [usize; 5], ms: f32| {
                let all: Vec<([f32; 1], f32)> = digits.iter().map(|d| ([tones[*d]], ms)).collect();
                hear(&all.iter().map(|(t, ms)| (&t[..], *ms)).collect::<Vec<_>>(), noise)
            };
            assert_eq!(call(&ZVEI, [1, 2, 3, 10, 5], 70.0), ["ZVEI call to 12335"], "{noise}");
            assert_eq!(call(&CCIR, [9, 0, 1, 7, 4], 100.0), ["CCIR call to 90174"], "{noise}");
            assert_eq!(call(&CCIR, [9, 0, 1, 7, 4], 70.0), ["CCIR call to 90174"], "{noise}");
            assert_eq!(call(&CCIR, [9, 0, 1, 7, 4], 40.0), ["EEA call to 90174"], "{noise}");
            let digit = |d: usize| -> [(&[f32], f32); 2] { [(&CCIR[d..=d], 65.0), (&[], 40.0)] };
            let apart = [0, 4, 2, 10, 1].map(digit).concat();
            assert_eq!(hear(&apart, noise), ["CCIR call to 04221"], "{noise}");
        }
    }

    #[test]
    fn a_telephone_number() {
        let key = |low: usize, high: usize| [LOW[low], HIGH[high]];
        let (one, two, hash) = (key(0, 0), key(0, 1), key(3, 2));
        let keys: Vec<(&[f32], f32)> =
            vec![(&one, 80.0), (&[], 60.0), (&two, 80.0), (&[], 60.0), (&two, 80.0), (&[], 60.0), (&hash, 80.0)];
        assert_eq!(hear(&keys, 0.05), ["Keys 122#"]);
    }

    #[test]
    fn tones_without_end_are_not_kept() {
        let mut run = Run::default();
        for n in 0..10_000 {
            assert_eq!(run.next(Some(n / 5 % 2), &ZVEI), None);
        }
        assert!(run.done.len() <= FIVE + 1, "{}", run.done.len());
        assert!((0..=GAP).all(|_| run.next(None, &ZVEI).is_none()) && run.done.is_empty());
    }

    #[test]
    fn noise_calls_nobody() {
        assert_eq!(hear(&[(&[], 60_000.0)], 0.3), Vec::<String>::new());
    }
}
