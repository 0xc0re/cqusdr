//! Digital voice and broadcasts from published samples, through the real signal
//! path and the real outside program, in the time they were sent in.
//!
//! Needs `CQ_SAMPLES`, a folder with `voice/cases.json` and the signals it names,
//! and `digital-voice` in PATH; skips, saying so, without them. Who talks and
//! what is said stays in that folder. `CQ_VOICE` picks the cases whose name
//! contains it.

use cq_decoders::voice::Talker;
use cq_proto::{Epoch, Iq, Mode, RxSpec, Samples};
use cq_server::{
    connect,
    parts::{Opener, PathOutput, Radio, SignalPath, Want, Wanted},
    radios::{Device, Radios},
    votes::ListenerId,
};
use serde::Deserialize;
use std::{
    f32::consts::TAU,
    fs,
    num::NonZero,
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Case {
    name: String,
    mode: Mode,
    file: String,
    kind: Kind,
    rate: u32,
    freq_hz: f64,
    /// Of the capture. 21 kHz below the signal when not given.
    center_hz: Option<f64>,
    /// Where in the file the signal is.
    #[serde(default)]
    offset_hz: f32,
    /// What must be told about who is talking.
    talker: Option<String>,
    /// Seconds of sound that must come out.
    least_s: f32,
    /// The same words from the original or another decoder, 16 bits at 8 kHz.
    reference: Option<String>,
    /// Music doesn't have to sound like speech.
    #[serde(default)]
    music: bool,
}

impl Case {
    fn seconds(&self, folder: &Path) -> f32 {
        let size = fs::metadata(folder.join(&self.file)).map_or(0, |m| m.len());
        let sample = match self.kind {
            Kind::Iq | Kind::Swapped => 4,
            Kind::Fm | Kind::Upper | Kind::Lower | Kind::Bytes => 2,
        };
        size as f32 / (self.rate * sample) as f32
    }
}

/// How the file holds the signal. All but `Bytes` is 16 bits, little endian.
#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    /// What an FM receiver hears.
    Fm,
    /// What a shortwave receiver hears; sent on this side.
    Upper,
    Lower,
    Iq,
    /// I and Q the wrong way around.
    Swapped,
    Bytes,
}

/// Several times the rate, keeping `keep_hz` to each side of `middle_hz`.
fn faster(iq: &[Iq], rate: u32, times: usize, middle_hz: f32, keep_hz: f32) -> Vec<Iq> {
    let (half, out_rate) = (12 * times as i32, rate as f32 * times as f32);
    let taps: Vec<Iq> = (-half..half)
        .map(|n| {
            let (t, edge) = (n as f32 / out_rate, 2.0 * keep_hz / rate as f32);
            let x = TAU * keep_hz * t;
            let window = 0.5 + 0.5 * (TAU / 2.0 * n as f32 / half as f32).cos();
            Iq::from_polar(edge * window * if n == 0 { 1.0 } else { x.sin() / x }, TAU * middle_hz * t)
        })
        .collect();
    (0..iq.len() * times)
        .map(|n| {
            let first = n % times;
            taps[first..].iter().step_by(times).zip(iq[..=n / times].iter().rev()).map(|(t, s)| t * s).sum()
        })
        .collect()
}

fn shorts(path: &Path) -> Vec<f32> {
    let bytes = fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    bytes.as_chunks().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect()
}

const RATE: u32 = 192_000;

/// The signal as the radio would hear it.
fn sent(case: &Case, folder: &Path) -> (u32, Vec<Iq>) {
    let path = folder.join(&case.file);
    if case.kind == Kind::Bytes {
        let bytes = fs::read(path).expect("the sample is there");
        let part = |b: u8| (f32::from(b) - 127.5) / 128.0;
        return (case.rate, bytes.as_chunks().0.iter().map(|[i, q]| Iq::new(part(*i), part(*q))).collect());
    }
    let sound = shorts(&path);
    let (iq, middle_hz, keep_hz): (Vec<Iq>, _, _) = match case.kind {
        Kind::Fm => {
            let mut sizes: Vec<f32> = sound.iter().map(|x| x.abs()).collect();
            sizes.sort_by(f32::total_cmp);
            // The loudest are 2.4 kHz off.
            let step = TAU * 2400.0 / case.rate as f32 / sizes[sizes.len() * 99 / 100];
            let mut phase = 0.0;
            let turn = |x: &f32| {
                phase = (phase + x * step) % TAU;
                Iq::from_polar(0.1, phase)
            };
            (sound.iter().map(turn).collect(), 0.0, 9000.0)
        }
        Kind::Upper => (sound.iter().map(|x| Iq::new(x * 0.2, 0.0)).collect(), 1500.0, 1400.0),
        Kind::Lower => (sound.iter().map(|x| Iq::new(x * 0.2, 0.0)).collect(), -1500.0, 1400.0),
        Kind::Swapped => (sound.as_chunks().0.iter().map(|[q, i]| Iq::new(*i, *q)).collect(), 0.0, 14_000.0),
        _ => (sound.as_chunks().0.iter().map(|[i, q]| Iq::new(*i, *q)).collect(), 0.0, 20_000.0),
    };
    if case.rate > RATE {
        return (case.rate, iq);
    }
    (RATE, faster(&iq, case.rate, (RATE / case.rate) as usize, middle_hz, keep_hz))
}

#[derive(Default)]
struct Ear {
    sound: Vec<f32>,
    talkers: Vec<Talker>,
}

impl PathOutput for Ear {
    fn row(&mut self, _: ListenerId, _: Vec<u8>) {}
    fn channel(&mut self, _: u32, _: u64, samples: Samples<'_>) {
        if let Samples::Audio(audio) = samples {
            self.sound.extend(audio);
        }
    }
    fn talker(&mut self, _: u32, _: u64, talker: Talker) {
        self.talkers.push(talker);
    }
}

/// The parts want to know how to start a radio, but none is needed here.
struct NoRadio;

impl Opener for NoRadio {
    fn wanted(&self, _: &Radios) -> Vec<Wanted> {
        Vec::new()
    }
    fn open(&self, _: &Device, _: &str, _: u64) -> Result<Arc<dyn Radio>, String> {
        Err("not here".into())
    }
}

/// A path with nothing in it.
fn path(epoch: &Epoch) -> Box<dyn SignalPath> {
    connect::parts(Arc::new(NoRadio)).dsp.path(epoch)
}

/// Put it on the air among a little noise and listen.
fn listen(case: &Case, folder: &Path) -> Ear {
    let (rate, signal) = sent(case, folder);
    let center_hz = case.center_hz.unwrap_or(case.freq_hz - 21_000.0);
    let shift_hz = if case.center_hz.is_some() { 0.0 } else { 21_000.0 - case.offset_hz };
    let epoch = Epoch { id: 1, center_hz, rate, started_ms: 1_700_000_000_000 };
    let mut path = path(&epoch);
    path.open(1, &Want::Listen(RxSpec::new(case.freq_hz, case.mode)));
    let (mut ear, mut seed) = (Ear::default(), 1u32);
    let mut noise = || {
        // xorshift, the same noise every time
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed as f32 / u32::MAX as f32 - 0.5) * 0.002
    };
    let step = rate as usize / 50;
    let (before, after) = (rate as usize * 3, rate as usize * 2);
    let total = before + signal.len() + after;
    let started = Instant::now();
    for (n, from) in (0..total).step_by(step).enumerate() {
        let one = |i: usize| {
            let s = i.checked_sub(before).and_then(|i| signal.get(i)).copied().unwrap_or_default();
            let turns = f64::from(shift_hz) * i as f64 / f64::from(rate);
            s * Iq::from_polar(1.0, turns.fract() as f32 * TAU) + Iq::new(noise(), noise())
        };
        let iq: Vec<Iq> = (from..from + step).map(one).collect();
        path.push(from as u64, &iq, &mut ear);
        thread::sleep((started + Duration::from_millis(20 * n as u64)).saturating_duration_since(Instant::now()));
    }
    ear
}

/// How much of the loud part has the steady pitch of a voice. Noise has none,
/// and a voice codec fed with nonsense about an eighth.
fn voiced(sound: &[f32]) -> f32 {
    const FRAME: usize = 320;
    let frames: Vec<(f32, f32, usize)> = (0..sound.len().saturating_sub(FRAME))
        .step_by(FRAME / 2)
        .map(|at| {
            let mean = sound[at..at + FRAME].iter().sum::<f32>() / FRAME as f32;
            let x: Vec<f32> = sound[at..at + FRAME].iter().map(|s| s - mean).collect();
            let alike = |lag: usize| {
                let (a, b) = (&x[lag..], &x[..FRAME - lag]);
                let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
                dot(a, b) / (dot(a, a) * dot(b, b) + 1e-12).sqrt()
            };
            // 70 to 400 Hz
            let (lag, best) =
                (20..115).map(|lag| (lag, alike(lag))).max_by(|a, b| a.1.total_cmp(&b.1)).expect("some lag");
            (x.iter().map(|s| s * s).sum(), best, lag)
        })
        .collect();
    let mut sizes: Vec<f32> = frames.iter().map(|f| f.0).collect();
    sizes.sort_by(f32::total_cmp);
    let loud = sizes.get(sizes.len() * 95 / 100).copied().unwrap_or(0.0) * 0.01;
    let pairs: Vec<_> = frames.windows(2).filter(|w| w[1].0 > loud).collect();
    let steady = pairs
        .iter()
        .filter(|w| w[0].1 > 0.6 && w[1].1 > 0.6 && (w[0].2 as f32 - w[1].2 as f32).abs() <= 0.12 * w[1].2 as f32);
    steady.count() as f32 / pairs.len().max(1) as f32
}

/// Rise and fall of low and high tones every 20 ms.
fn shape(sound: &[f32]) -> Vec<[f32; 2]> {
    let mut low = 0.0;
    let parts: Vec<(f32, f32)> = sound
        .iter()
        .map(|x| {
            low += (x - low) * 0.4;
            (low, x - low)
        })
        .collect();
    let level = |sum: f32| (sum + 1e-5).log10();
    let loudness =
        |c: &[(f32, f32)]| [level(c.iter().map(|p| p.0 * p.0).sum()), level(c.iter().map(|p| p.1 * p.1).sum())];
    parts.as_chunks::<160>().0.iter().map(|c| loudness(c)).collect()
}

/// How alike two versions of the same words are: 5 seconds at a time, wherever
/// they fit best, the middle one of all. Other words get about 0.3.
fn alike(sound: &[f32], reference: &[f32]) -> f32 {
    const LONG: usize = 250;
    let flat = |part: &[[f32; 2]]| -> Vec<f32> {
        let mut out = Vec::new();
        for band in 0..2 {
            let mean = part.iter().map(|p| p[band]).sum::<f32>() / LONG as f32;
            let size = (part.iter().map(|p| (p[band] - mean).powi(2)).sum::<f32>() + 1e-6).sqrt();
            out.extend(part.iter().map(|p| (p[band] - mean) / size / 2.0f32.sqrt()));
        }
        out
    };
    let (sound, reference) = (shape(sound), shape(reference));
    let places: Vec<Vec<f32>> = sound.windows(LONG).map(flat).collect();
    let mut found: Vec<f32> = reference
        .as_chunks::<LONG>()
        .0
        .iter()
        .map(|part| flat(part))
        .map(|r| places.iter().map(|p| p.iter().zip(&r).map(|(a, b)| a * b).sum()).fold(0.0, f32::max))
        .collect();
    found.sort_by(f32::total_cmp);
    found.get(found.len() / 2).copied().unwrap_or(0.0)
}

fn check(case: &Case, folder: &Path) -> Vec<String> {
    let ear = listen(case, folder);
    let rate = case.mode.audio_rate();
    let spoken = ear.sound.chunks(rate as usize / 50).filter(|c| c.iter().any(|x| *x != 0.0)).count() as f32 / 50.0;
    // Compared at 8 kHz, as everything here is.
    let sound: Vec<f32> = match rate {
        16_000 => ear.sound.as_chunks::<2>().0.iter().map(|[a, b]| (a + b) / 2.0).collect(),
        _ => ear.sound.clone(),
    };
    let voiced = voiced(&sound);
    // Music has less of it than speech, but noise has none.
    let least = if case.music { 0.15 } else { 0.25 };
    let alike = case.reference.as_ref().map(|r| alike(&sound, &shorts(&folder.join(r))));
    let named = case.talker.as_ref().map(|t| ear.talkers.iter().any(|h| h.text == *t));
    println!("{}: {spoken:.1} s of sound, voiced {voiced:.2}, like the original {alike:?}, named {named:?}", case.name);
    let mut wrong = Vec::new();
    let mut must = |good: bool, what: &str| {
        if !good {
            wrong.push(format!("{}: {what}", case.name));
        }
    };
    must(spoken >= case.least_s, "too little sound");
    must(voiced > least, "nothing but noise in it");
    must(alike.is_none_or(|a| a > 0.6), "not the words that were sent");
    must(named != Some(false), "not the right name");
    wrong
}

/// Every case is heard in the time it was sent in, and its program may take a whole
/// core and half a gigabyte. So many run side by side as leave a quarter of the machine
/// to others, but no more than this.
fn most_at_once(cores: usize) -> usize {
    (cores * 3 / 4).clamp(FEWEST, 12)
}
/// So many run however busy the machine is.
const FEWEST: usize = 4;

/// The next case, once the machine has room for its program. None when there are no more.
fn next(waiting: &Mutex<(Vec<Case>, usize)>, most: usize) -> Option<Case> {
    loop {
        {
            let mut now = waiting.lock().expect("no case broke off");
            if now.0.is_empty() {
                return None;
            }
            if now.1 < FEWEST || busy() < most as f32 {
                now.1 += 1;
                return now.0.pop();
            }
        }
        thread::sleep(Duration::from_secs(1));
    }
}

/// How many cores had work in the last minute, ours and everybody's.
fn busy() -> f32 {
    let load = fs::read_to_string("/proc/loadavg").unwrap_or_default();
    load.split(' ').next().and_then(|l| l.parse().ok()).unwrap_or(0.0)
}

#[test]
fn published_signals_become_speech() {
    let Some(folder) = std::env::var_os("CQ_SAMPLES") else {
        println!("skipped: CQ_SAMPLES is not set");
        return;
    };
    let folder = Path::new(&folder).join("voice");
    let Ok(cases) = fs::read(folder.join("cases.json")) else {
        println!("skipped: there is no {}", folder.join("cases.json").display());
        return;
    };
    if let Some(why) = cq_decoders::voice::unavailable() {
        println!("skipped: {why}");
        return;
    }
    let mut cases: Vec<Case> = serde_json::from_slice(&cases).expect("a list of cases");
    if let Ok(name) = std::env::var("CQ_VOICE") {
        cases.retain(|c| c.name.contains(&name));
    }
    cq_decoders::voice::look();
    let missing = cq_decoders::voice::missing();
    cases.retain(|c| {
        let kind = serde_json::to_value(c.mode).expect("a word");
        let here = !missing.iter().any(|m| kind == **m);
        if !here {
            println!("skipped: {}, whose program is not installed", c.name);
        }
        here
    });
    // The longest first, so that none is left to run by itself at the end.
    cases.sort_by(|a, b| a.seconds(&folder).total_cmp(&b.seconds(&folder)));
    let most = most_at_once(thread::available_parallelism().map_or(1, NonZero::get));
    let (waiting, wrong) = (Mutex::new((cases, 0)), Mutex::new(Vec::new()));
    thread::scope(|s| {
        for _ in 0..most {
            s.spawn(|| {
                while let Some(case) = next(&waiting, most) {
                    let found = check(&case, &folder);
                    wrong.lock().expect("no case broke off").extend(found);
                    waiting.lock().expect("no case broke off").1 -= 1;
                }
            });
        }
    });
    let wrong = wrong.into_inner().expect("every case ran");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn noise_is_no_voice() {
    let mut seed = 1u32;
    let noise: Vec<f32> = (0..40_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65536.0 - 0.5
        })
        .collect();
    assert!(voiced(&noise) < 0.05);
    let hum: Vec<f32> = (0..40_000).map(|n| (n as f32 * TAU * 120.0 / 8000.0).sin()).collect();
    assert!(voiced(&hum) > 0.9);
    assert!(alike(&noise, &hum) < 0.5 && alike(&hum[..], &hum[..]) >= 0.0);
}
