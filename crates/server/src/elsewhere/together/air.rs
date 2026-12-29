//! What is on the air in these tests: one made-up voice that goes round and round, as our
//! antenna hears it and as others do.

use cq_dsp::lineup::RATE;
use cq_proto::{Epoch, Iq, IqChunk, IqSource, Mode, SourceError};
use std::{
    f64::consts::{PI, TAU},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread::sleep,
    time::{Duration, Instant},
};

pub const CENTER_HZ: f64 = 7_200_000.0;
/// Of the made-up radio: eight samples for each of the voice.
pub const RADIO_RATE: u32 = 96_000;
const EIGHT: usize = (RADIO_RATE / RATE) as usize;
/// The talker's carrier. They use the lower side band.
pub const CARRIER_HZ: f64 = 7_195_000.0;
const SECONDS: usize = 40;
const LEN: usize = SECONDS * RATE as usize;
/// What a receiver lets through of the noise.
const PASSBAND_HZ: f64 = 2700.0;

pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        let mut dice = Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        (0..8).for_each(|_| _ = dice.uniform());
        dice
    }

    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    }

    fn within(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.uniform()
    }

    /// Noise of power 1 on both parts together.
    fn noise(&mut self) -> Iq {
        let (size, turn) = ((-self.uniform().ln()).sqrt(), TAU * self.uniform());
        Iq::new((size * turn.cos()) as f32, (size * turn.sin()) as f32)
    }
}

/// Syllables of a voice as a complex signal, whose real part is what one hears. As loud
/// as RMS 0.1 there, with pauses between the phrases.
pub static VOICE: LazyLock<Vec<Iq>> = LazyLock::new(|| {
    let mut dice = Dice::new(5);
    let mut out: Vec<Iq> = Vec::with_capacity(LEN);
    let mut turn = [0.0_f64; 24];
    let mut phrase = 2.0;
    while out.len() < LEN {
        let seconds = dice.within(0.10, 0.28);
        let count = ((seconds * f64::from(RATE)) as usize).min(LEN - out.len());
        let pitch = [dice.within(95.0, 150.0), dice.within(95.0, 150.0)];
        let formants = [dice.within(300.0, 800.0), dice.within(900.0, 1900.0), dice.within(2000.0, 2600.0)];
        let loud = dice.within(0.4, 1.0);
        for n in 0..count {
            let part = n as f64 / count as f64;
            let hz = pitch[0] + (pitch[1] - pitch[0]) * part;
            let mut sum = Iq::default();
            for (k, turn) in turn.iter_mut().enumerate() {
                let tone = hz * (k + 1) as f64;
                *turn = (*turn + tone / f64::from(RATE)).fract();
                if (250.0..2750.0).contains(&tone) {
                    let near = |f: &f64| 1.0 / (1.0 + ((tone - f) / 120.0).powi(2));
                    let size = loud * (PI * part).sin() * (0.03 + formants.iter().map(near).sum::<f64>());
                    sum += Iq::new((size * (TAU * *turn).cos()) as f32, (size * (TAU * *turn).sin()) as f32);
                }
            }
            out.push(sum);
        }
        phrase -= seconds;
        if phrase < 0.0 {
            phrase = dice.within(1.2, 3.0);
            let rest = (dice.within(0.25, 0.6) * f64::from(RATE)) as usize;
            out.resize((out.len() + rest).min(LEN), Iq::default());
        }
    }
    let gain = 0.1 / (out.iter().map(|z| z.re * z.re).sum::<f32>() / LEN as f32).sqrt();
    out.iter_mut().for_each(|z| *z *= gain);
    out
});

/// The voice at a moment between two samples.
fn voice_at(at: f64) -> Iq {
    let (whole, x) = (at.floor(), (at - at.floor()) as f32);
    let near = |n: i64| VOICE[(whole as i64 + n).rem_euclid(LEN as i64) as usize];
    let (a, b, c, d) = (near(-1), near(0), near(1), near(2));
    b + (c - a) * (0.5 * x)
        + (a * 2.0 - b * 5.0 + c * 4.0 - d) * (0.5 * x * x)
        + (b * 3.0 - a - c * 3.0 + d) * (0.5 * x * x * x)
}

/// How loud noise is that leaves the voice so many decibels above it.
fn noise_for(db: f64) -> f64 {
    0.1 * 10_f64.powf(-db / 20.0)
}

/// Our radio.
pub struct Antenna {
    signal: Arc<Vec<Iq>>,
    next: u64,
    epoch: Epoch,
    /// Samples of the signal that were left out without a word.
    pub skipped: Arc<AtomicU64>,
    pub dead: Arc<AtomicBool>,
    pub began: Instant,
}

impl Antenna {
    /// `mode` is LSB, or AM with a carrier.
    pub fn new(db: f64, mode: Mode) -> Self {
        let mut dice = Dice::new(77);
        // The real part of the voice has half the power of both, and so does noise.
        let loud = noise_for(db) * (2.0 * f64::from(RADIO_RATE) / PASSBAND_HZ).sqrt();
        let step = (CARRIER_HZ - CENTER_HZ) / f64::from(RADIO_RATE);
        let one = |n: usize| {
            let turn = TAU * (step * n as f64).fract();
            let carrier = Iq::new(turn.cos() as f32, turn.sin() as f32);
            let voice = voice_at(n as f64 / EIGHT as f64);
            let sent = if mode == Mode::Am { Iq::new(0.35 + voice.re, 0.0) } else { voice.conj() };
            // The other half of the band has as much noise, and adds as much.
            let loud = if mode == Mode::Am { loud / 2_f64.sqrt() } else { loud };
            sent * carrier + dice.noise() * loud as f32
        };
        let signal = Arc::new((0..LEN * EIGHT).map(one).collect());
        let epoch = Epoch { id: 0, center_hz: CENTER_HZ, rate: RADIO_RATE, started_ms: 0 };
        Self { signal, next: 0, epoch, skipped: Arc::default(), dead: Arc::default(), began: Instant::now() }
    }
}

impl IqSource for Antenna {
    /// The same is on the air everywhere, and always as wide.
    fn tune(&mut self, center_hz: f64, _: u32) -> Result<(), SourceError> {
        self.epoch = Epoch { id: self.epoch.id + 1, center_hz, ..self.epoch };
        Ok(())
    }

    fn read(&mut self) -> Result<IqChunk, SourceError> {
        if self.dead.load(Relaxed) {
            sleep(Duration::from_millis(100));
            return Err(SourceError::Lost("made up".into()));
        }
        let (first, count) = (self.next, u64::from(RADIO_RATE / 100));
        self.next += count;
        let due = self.began + Duration::from_secs_f64(self.next as f64 / f64::from(RADIO_RATE));
        sleep(due.saturating_duration_since(Instant::now()));
        let from = first + self.skipped.load(Relaxed);
        let samples = (from..from + count).map(|n| self.signal[n as usize % self.signal.len()]).collect();
        Ok(IqChunk { epoch: self.epoch, first, samples })
    }
}

/// Lets through what a receiver does, up to 2.8 kHz.
static LOW_PASS: LazyLock<Vec<f32>> = LazyLock::new(|| {
    let (turns, reach) = (2800.0 / f64::from(RATE), 32.0);
    let weight = |n: i32| {
        let n = f64::from(n);
        let sinc = if n == 0.0 { 2.0 * turns } else { (TAU * turns * n).sin() / (PI * n) };
        (sinc * (PI * n / (2.0 * reach)).cos().powi(2)) as f32
    };
    (-31..=31).map(weight).collect()
});

fn filtered(piece: &[f32]) -> f32 {
    piece.iter().zip(LOW_PASS.iter()).map(|(x, w)| x * w).sum()
}

/// How another place hears the same talker.
#[derive(Clone, Copy)]
pub struct There {
    pub late_s: f64,
    /// How much higher everything sounds there.
    pub tuning_hz: f64,
    pub db: f64,
    pub seed: u64,
}

impl There {
    /// Its sound: number `n` since `began`, by its own clock.
    pub fn voice(self, air: Instant, began: Instant) -> impl Fn(u64) -> f32 + Send + Sync {
        let sound = self.sound(air, began);
        move |n| sound(n as f64 / f64::from(RATE))
    }

    /// The same so many seconds after `began`.
    pub fn sound(self, air: Instant, began: Instant) -> impl Fn(f64) -> f32 + Send + Sync {
        let mut dice = Dice::new(self.seed);
        let white: Vec<f32> = (0..LEN / 2).map(|_| dice.noise().re).collect();
        let mut noise: Vec<f32> = white.windows(LOW_PASS.len()).map(filtered).collect();
        let power = noise.iter().map(|x| x * x).sum::<f32>() / noise.len() as f32;
        let gain = noise_for(self.db) as f32 / power.sqrt();
        noise.iter_mut().for_each(|x| *x *= gain);
        let (after, before) = (began.saturating_duration_since(air), air.saturating_duration_since(began));
        let start_s = after.as_secs_f64() - before.as_secs_f64() - self.late_s;
        move |time| {
            let turn = TAU * (self.tuning_hz * time).fract();
            let voice = voice_at((start_s + time) * f64::from(RATE)) * Iq::new(turn.cos() as f32, turn.sin() as f32);
            // The site has an automatic gain, so how loud it is says nothing.
            1.3 * (voice.re + noise[(time * f64::from(RATE)) as usize % noise.len()])
        }
    }
}

/// How sound compares with the voice that was sent.
#[derive(Debug, Clone, Copy)]
pub struct Match {
    /// How much later it is than it says.
    pub late_ms: f64,
    /// The voice in it against everything else.
    pub db: f64,
}

/// `first` is where it says that it begins, in samples of the voice. Takes a while, so
/// nobody should be waiting for the one who asks.
pub fn compare(sound: &[f32], first: f64) -> Match {
    const PIECE: usize = 480;
    let score = |sound: &[f32], lag: f64| {
        let (mut like, mut all) = (0.0, 0.0);
        for (p, piece) in sound.as_chunks::<PIECE>().0.iter().enumerate() {
            let from = first + (p * PIECE) as f64 - lag;
            let (mut part, mut power) = (Iq::default(), 0.0);
            for (n, x) in piece.iter().enumerate() {
                let voice = voice_at(from + n as f64);
                part += voice.conj() * *x;
                power += voice.norm_sqr();
            }
            // Only where somebody speaks.
            if power > 0.004 * PIECE as f32 {
                like += f64::from(2.0 * part.norm_sqr() / power);
                all += f64::from(piece.iter().map(|x| x * x).sum::<f32>());
            }
        }
        (like, all)
    };
    let best = |sound: &[f32], lags: &mut dyn Iterator<Item = f64>| {
        lags.map(|lag| (lag, score(sound, lag).0)).max_by(|a, b| a.1.total_cmp(&b.1)).expect("some lags").0
    };
    let short = &sound[..sound.len().min(2 * RATE as usize)];
    let near = best(short, &mut (-900..=900).step_by(4).map(f64::from));
    let near = best(short, &mut (-4..=4).map(|n| near + f64::from(n)));
    let lag = best(sound, &mut (-5..=5).map(|n| near + f64::from(n) / 5.0));
    let (like, all) = score(sound, lag);
    Match { late_ms: lag / f64::from(RATE) * 1000.0, db: 10.0 * (like / (all - like).max(1e-12)).log10() }
}

#[test]
fn comparing_finds_what_was_done_to_the_voice() {
    let count = 6 * RATE as usize;
    let mut dice = Dice::new(1);
    for (late, db) in [(0.0, 3.0), (60.0, 10.0), (-120.5, 6.0)] {
        let loud = (noise_for(db) * 2_f64.sqrt()) as f32;
        let sound: Vec<f32> =
            (0..count).map(|n| voice_at(5000.0 + n as f64 - late).re + dice.noise().re * loud).collect();
        let found = compare(&sound, 5000.0);
        assert!((found.late_ms - late / 12.0).abs() < 0.15, "{found:?}");
        // More than in the whole, since pauses don't count.
        assert!((db..db + 3.0).contains(&found.db), "{db}: {found:?}");
    }
}
