use super::*;
use crate::testkit::{Rng, recording};
use cq_proto::{Iq, Payload};
use std::{
    collections::HashMap,
    f32::consts::TAU,
    path::Path,
    sync::{Arc, Mutex},
};

/// Steps in which the made signal is drawn, for each sample.
const STEPS: usize = 20;
const STEPS_PER_US: f32 = STEPS as f32 * RATE as f32 / 1e6;

/// Two halves of a position, from the textbook.
const EVEN: &str = "8d40621d58c382d690c8ac2863a7";
const ODD: &str = "8d40621d58c386435cc412692ad6";
/// The same aircraft, asked for its height.
const HEIGHT: [u8; 4] = [0x02, 0xE1, 0x95, 0xB8];

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex")).collect()
}

/// Puts the checksum behind a message, with an address hidden in it.
fn sealed(words: &[u8], address: u32) -> Vec<u8> {
    let sum = leftover(&[words, &[0; 3]].concat()) ^ address;
    [words, &sum.to_be_bytes()[1..]].concat()
}

/// A stretch of noise of strength 1 that bursts can be put into.
struct Air(Vec<Iq>);

impl Air {
    fn new(samples: usize, rng: &mut Rng) -> Self {
        Self((0..samples).map(|_| rng.noise()).collect())
    }

    /// `at` in samples; the carrier is `off_hz` beside the middle.
    fn add(&mut self, message: &[u8], at: f32, strength: f32, off_hz: f32, wrong: &[usize]) {
        let mut pulses = vec![0.0, 1.0, 3.5, 4.5];
        for n in 0..message.len() * 8 {
            let one = (message[n / 8] >> (7 - n % 8) & 1 == 1) != wrong.contains(&n);
            pulses.push(8.0 + n as f32 + if one { 0.0 } else { 0.5 });
        }
        for start in pulses {
            let from = (at * STEPS as f32 + start * STEPS_PER_US).round() as usize;
            for step in from..from + (0.5 * STEPS_PER_US) as usize {
                let turn = off_hz / RATE as f32 * step as f32 / STEPS as f32;
                // A sample is what arrives in the time around it.
                if let Some(z) = self.0.get_mut((step + STEPS / 2) / STEPS) {
                    *z += Iq::from_polar(strength / STEPS as f32, TAU * turn.fract());
                }
            }
        }
    }
}

/// The messages found, as they are written, and what the page is told.
fn hear(signal: &[Iq], block: usize) -> (Vec<String>, Vec<Decoded>) {
    let raw = Arc::new(Mutex::new(Vec::new()));
    let keep = raw.clone();
    let mut decoder = Aircraft::new(&crate::ADSB, 1.09e9, Some(RATE)).telling(Arc::new(move |line: &[u8]| {
        let line = String::from_utf8(line.to_vec()).expect("plain");
        keep.lock().expect("one thread").push(line.trim_matches(['*', ';']).to_string());
    }));
    let (mut out, mut at) = (Vec::new(), 0);
    let silence = vec![Iq::default(); 1000];
    for block in signal.chunks(block).chain([&silence[..]]) {
        decoder.push(Samples::Iq(block), At { epoch: 1, sample: at }, &mut out);
        at += block.len() as u64;
    }
    let raw = raw.lock().expect("one thread").clone();
    (raw, out)
}

#[test]
fn an_aircraft_is_placed_wherever_its_pulses_fall_between_samples() {
    for part in 0..12 {
        let mut air = Air::new(3000, &mut Rng(part));
        let shift = part as f32 / 12.0;
        air.add(&bytes(EVEN), 100.0 + shift, 12.0, 200e3, &[]);
        air.add(&bytes(ODD), 1000.0 + shift, 12.0, -200e3, &[]);
        air.add(&sealed(&HEIGHT, 0x40_621D), 2000.0 + shift, 12.0, 0.0, &[]);
        for block in [7, 480, 48_000] {
            let (raw, out) = hear(&air.0, block);
            assert_eq!(raw.len(), 3, "{shift} {block}");
            assert_eq!(raw[..2], [EVEN, ODD]);
            let [Decoded { payload: Payload::Message { position: Some(place), .. }, .. }] = &out[..] else {
                panic!("one place: {out:?}")
            };
            assert!((place.lat - 52.2657).abs() < 0.02 && (place.lon - 3.938).abs() < 0.03, "{place:?}");
        }
    }
}

#[test]
fn a_hidden_address_counts_only_when_it_is_known() {
    let mut rng = Rng(1);
    let hidden = sealed(&HEIGHT, 0x40_621D);
    let mut air = Air::new(2000, &mut rng);
    air.add(&hidden, 100.0, 12.0, 0.0, &[]);
    assert!(hear(&air.0, 480).0.is_empty(), "nobody is known yet");
    air.add(&bytes(EVEN), 600.0, 12.0, 0.0, &[]);
    air.add(&hidden, 1200.0, 12.0, 0.0, &[]);
    air.add(&sealed(&HEIGHT, 0x40_621E), 1600.0, 12.0, 0.0, &[]);
    assert_eq!(hear(&air.0, 480).0.len(), 2);
}

#[test]
fn one_wrong_bit_is_mended_only_when_that_is_safe() {
    let alone = |wrong: &[usize]| {
        let mut air = Air::new(1000, &mut Rng(2));
        air.add(&bytes(EVEN), 100.0, 12.0, 0.0, wrong);
        hear(&air.0, 480).0
    };
    assert_eq!(alone(&[]), [EVEN]);
    // Loud and clear, and still wrong: only from an aircraft that is known.
    assert!(alone(&[40]).is_empty());
    assert!(alone(&[40, 77]).is_empty());
    for wrong in [&[40][..], &[111], &[40, 77]] {
        let mut air = Air::new(2000, &mut Rng(3));
        air.add(&bytes(EVEN), 100.0, 12.0, 0.0, &[]);
        air.add(&bytes(ODD), 1000.0, 12.0, 0.0, wrong);
        assert_eq!(hear(&air.0, 480).0.len(), if wrong.len() == 1 { 2 } else { 1 }, "{wrong:?}");
    }
}

/// A strong aircraft that starts in the middle of a weak one's message.
#[test]
fn the_stronger_of_two_at_once_is_heard() {
    let mut air = Air::new(2000, &mut Rng(4));
    air.add(&bytes(EVEN), 100.0, 10.0, 100e3, &[]);
    for start in [130.3, 180.8, 260.1] {
        let mut both = Air(air.0.clone());
        both.add(&bytes(ODD), start, 80.0, -150e3, &[]);
        assert_eq!(hear(&both.0, 480).0, [ODD], "{start}");
    }
}

/// Several aircraft, weaker and weaker. The program dump1090 11.1 finds fewer than half
/// as many in a harder set of this kind.
#[test]
fn weak_ones_are_heard_too() {
    let mut rng = Rng(5);
    let mut found = Vec::new();
    for strength in [8.0, 5.0, 4.0] {
        let mut air = Air::new(200 * 500, &mut rng);
        for n in 0..200 {
            let mut words = bytes(EVEN)[..11].to_vec();
            words[10] = n as u8;
            air.add(&sealed(&words, 0), n as f32 * 500.0 + 50.0 + rng.unit(), strength, (rng.unit() - 0.5) * 6e5, &[]);
        }
        let raw = hear(&air.0, 48_000).0;
        assert!(raw.iter().all(|m| leftover(&bytes(m)) == 0 && m.starts_with("8d40621d58c382d690c8")));
        found.push(raw.len());
    }
    println!("{found:?} of 200 each");
    assert!(found[0] >= 199 && found[1] >= 170 && found[2] >= 80, "{found:?}");
}

#[test]
fn noise_and_nonsense_say_nothing() {
    let mut rng = Rng(6);
    let mut noise: Vec<Iq> = (0..RATE).map(|_| rng.noise() * 0.01).collect();
    assert!(hear(&noise, 48_000).0.is_empty());
    for (n, odd) in [f32::NAN, f32::INFINITY, f32::MAX, f32::MIN_POSITIVE, 1e30].into_iter().enumerate() {
        noise[5000 * n + 100..5000 * n + 900].fill(Iq::new(odd, -odd));
        noise[5000 * n + 2500] = Iq::new(0.0, odd);
    }
    noise.truncate(40_000);
    assert!(hear(&noise, 480).0.is_empty());
    // And it still hears.
    let mut air = Air(noise);
    air.add(&bytes(EVEN), 30_000.0, 1.0, 0.0, &[]);
    assert_eq!(hear(&air.0, 480).0, [EVEN]);
    assert!(hear(&[], 1).0.is_empty());
}

/// Two halves with this many seconds between them that were never received.
fn places_across(gap_s: f64, epoch: u32) -> usize {
    let mut decoder = Aircraft::new(&crate::ADSB, 1.09e9, Some(RATE));
    let mut out = Vec::new();
    let after = 2000 + (gap_s * f64::from(RATE)) as u64;
    for (at, message) in [(At { epoch: 1, sample: 0 }, EVEN), (At { epoch, sample: after }, ODD)] {
        let mut air = Air::new(2000, &mut Rng(7));
        air.add(&bytes(message), 100.0, 12.0, 0.0, &[]);
        decoder.push(Samples::Iq(&air.0), at, &mut out);
    }
    decoder.push(Samples::Iq(&[Iq::default(); 1000]), At { epoch, sample: after + 2000 }, &mut out);
    out.len()
}

#[test]
fn halves_meet_across_a_short_gap_only() {
    assert_eq!([0.0, 0.2, 3.0, 9.0].map(|s| places_across(s, 1)), [1; 4]);
    assert_eq!([11.0, 3600.0, 1e12].map(|s| places_across(s, 1)), [0; 3]);
    assert_eq!(places_across(0.2, 2), 0, "another band");
}

/// The pulses of ordinary transponders and of distance measuring, and a carrier:
/// all of them share the channel and are much more common.
#[test]
fn other_signals_on_the_channel_say_nothing() {
    let mut rng = Rng(8);
    let mut air = Air::new(RATE as usize / 4, &mut rng);
    for n in 0..4000 {
        let (start, strength) = (rng.unit() * (air.0.len() - 400) as f32, 3.0 + 60.0 * rng.unit());
        let (pulses, wide): (Vec<f32>, f32) = if n % 3 == 0 {
            (vec![0.0, 12.0], 3.5)
        } else {
            let some = (1..14).filter(|_| rng.unit() < 0.5).map(|i| 1.45 * i as f32);
            ([0.0, 20.3].into_iter().chain(some).collect(), 0.45)
        };
        for pulse in pulses {
            for step in 0..(wide * STEPS_PER_US) as usize {
                let at = start + pulse * RATE as f32 / 1e6 + step as f32 / STEPS as f32;
                air.0[at as usize] += Iq::new(strength / STEPS as f32, 0.0);
            }
        }
    }
    assert!(hear(&air.0, 48_000).0.is_empty());
    air.0.iter_mut().for_each(|z| *z += 100.0);
    assert!(hear(&air.0, 48_000).0.is_empty());
}

fn samples(path: &Path) -> Option<Vec<Iq>> {
    let Ok(bytes) = std::fs::read(path) else {
        println!("skipped: there is no {}", path.display());
        return None;
    };
    let part = |b: &[u8]| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0;
    Some(bytes.as_chunks::<4>().0.iter().map(|b| Iq::new(part(&b[..2]), part(&b[2..]))).collect())
}

/// Traffic over Madrid, Porto and elsewhere. dump1090 11.1 with `--fix` finds the number
/// that stands here, some of which are not real.
#[test]
#[cfg_attr(debug_assertions, ignore = "too slow without --release")]
fn as_many_as_dump1090_in_published_recordings() {
    let Some(folder) = std::env::var_os("CQ_SAMPLES") else {
        println!("skipped: CQ_SAMPLES is not set");
        return;
    };
    for (file, theirs) in [
        ("madrid-2400k.cs16", 6325),
        ("porto-2400k.cs16", 122),
        ("modes1-2400k.cs16", 326),
        ("rs-1641427457780.iq", 4),
        ("rs-1641428106243.iq", 6),
        ("rs-1641428165033.iq", 5),
    ] {
        let Some(signal) = samples(&Path::new(&folder).join("text/adsb").join(file)) else { continue };
        let ours = hear(&signal, 48_000).0.len();
        println!("{file}: {ours}, dump1090 {theirs}");
        assert!(ours >= theirs, "{file}: {ours} of {theirs}");
    }
}

/// Rising noise, every place between two samples, and crowds that talk over each other.
/// Only messages that were really sent count, for dump1090 as well.
#[test]
#[cfg_attr(debug_assertions, ignore = "too slow without --release")]
fn more_than_dump1090_among_noise_and_crowds() {
    let Some(folder) = std::env::var_os("CQ_SAMPLES") else {
        println!("skipped: CQ_SAMPLES is not set");
        return;
    };
    let folder = Path::new(&folder).join("text/adsb/made");
    for (name, theirs) in [
        ("rising-a", 498),
        ("rising-b", 217),
        ("phases", 149),
        ("offset", 712),
        ("crowd-1k", 1308),
        ("crowd-3k", 1396),
        ("crowd-6k", 2209),
    ] {
        let Some(signal) = samples(&folder.join(format!("{name}.cs16"))) else { continue };
        let sent = std::fs::read_to_string(folder.join(format!("{name}.txt"))).expect("the list of what was sent");
        let mut left = HashMap::new();
        sent.lines().for_each(|l| *left.entry(l.trim_matches(['*', ';'])).or_insert(0) += 1);
        let heard = hear(&signal, 48_000).0;
        let real = |m: &&String| left.get_mut(m.as_str()).is_some_and(|n| std::mem::replace(n, *n - 1) > 0);
        let good = heard.iter().filter(real).count();
        println!("{name}: {good} and {} false, dump1090 {theirs}", heard.len() - good);
        assert!(good >= theirs && heard.len() - good <= 6, "{name}: {good} of {theirs}, {} heard", heard.len());
    }
}

/// Only counts: who flew there is private.
#[test]
#[cfg_attr(debug_assertions, ignore = "too slow without --release")]
fn as_many_as_dump1090_on_this_antenna() {
    let Some(signal) = recording::folder().and_then(|f| samples(&f.join("adsb-1090MHz-2400k.cs16"))) else { return };
    let (raw, out) = hear(&signal, 48_000);
    println!("{} messages, dump1090 54; {} places", raw.len(), out.len());
    assert!(raw.len() >= 54 && !out.is_empty(), "{} messages, {} places", raw.len(), out.len());
}

#[test]
fn it_may_begin_with_a_single_sample() {
    for len in 1..=6 {
        let mut ear = Ear::new();
        for _ in 0..3 {
            ear.hear(&vec![Iq::default(); len], |_, _| panic!("nothing was sent"));
            ear.skip(100);
        }
    }
}
