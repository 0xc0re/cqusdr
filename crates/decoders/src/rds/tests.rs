use super::{
    code::{BLOCK, Block, CHECKS, OFFSETS, OTHER_THIRD},
    *,
};
use crate::testkit::{Rng, recording::Recording};
use cq_proto::Iq;
use std::{f64::consts::TAU, path::Path};

type Words = [u16; 4];

/// KGTB, an example in the standard.
const PI: u16 = 0x21C7;
const COUNTRY: u16 = 10 << 5;

fn name(text: &str) -> Vec<Words> {
    let parts = text.as_bytes().as_chunks::<2>().0;
    (0..).zip(parts).map(|(n, c)| [PI, 0x0008 | COUNTRY | n, 0xE0E0, u16::from_be_bytes(*c)]).collect()
}

fn words(text: &str) -> Vec<Words> {
    let word = |c: &[u8]| u16::from_be_bytes([c[0], c[1]]);
    let parts = text.as_bytes().as_chunks::<4>().0;
    (0..).zip(parts).map(|(n, c)| [PI, 0x2000 | COUNTRY | n, word(&c[..2]), word(&c[2..])]).collect()
}

fn levels(groups: &[Words]) -> Vec<bool> {
    let mut level = false;
    let mut out = vec![level];
    for group in groups {
        for (n, word) in group.iter().enumerate() {
            let offset = if n == 2 && group[1] & 0x0800 != 0 { OTHER_THIRD } else { OFFSETS[n] };
            let bits = (0..16).map(|k| word >> (15 - k) & 1 == 1);
            // The last ten of what each bit adds stand for the ten bits of the check.
            let check = bits.clone().zip(CHECKS).filter(|(bit, _)| *bit).fold(offset, |s, (_, c)| s ^ c);
            for bit in bits.chain((0..BLOCK - 16).map(|k| check >> (9 - k) & 1 == 1)) {
                level ^= bit;
                out.push(level);
            }
        }
    }
    out
}

/// What the station adds to its sound. `late` is in bits, `off_hz` how far its carrier is off.
fn subcarrier(groups: &[Words], late: f64, off_hz: f64) -> Vec<f64> {
    let levels = levels(groups);
    let shape: Vec<f64> = (-5 * 64..=5 * 64).map(|n| wave::bit(f64::from(n) / 64.0) / 100.0).collect();
    let per_bit = f64::from(RATE) / 1187.5 / (1.0 + off_hz / 57_000.0);
    (0..((levels.len() + 700) as f64 * per_bit) as usize)
        .map(|n| {
            let place = n as f64 / per_bit - late;
            let near = (place - 4.0).max(0.0) as usize..((place + 5.0) as usize).min(levels.len());
            let sum = near.map(|k| {
                let shape = shape[((place - k as f64 + 5.0) * 64.0) as usize];
                if levels[k] { shape } else { -shape }
            });
            sum.sum::<f64>() * (TAU * (57_000.0 + off_hz) * n as f64 / f64::from(RATE) + late).cos()
        })
        .collect()
}

/// An FM station with a pilot tone and a low hum, and noise so many decibels below it.
fn station(data: &[f64], noise_db: f32, seed: u64) -> Vec<Iq> {
    let mut rng = Rng(seed);
    let level = 10f32.powf(-noise_db / 20.0);
    let mut phase = 0.0;
    let sound = |t: f64| 0.4 * (TAU * 440.0 * t).sin() + 0.09 * (TAU * 19_000.0 * t).sin();
    let sent = data.iter().enumerate().map(|(n, x)| 75_000.0 * (sound(n as f64 / f64::from(RATE)) + 0.03 * x) + 1500.0);
    sent.map(|hz| {
        phase = (phase + TAU * hz / f64::from(RATE)) % TAU;
        (Iq::from_polar(1.0, phase as f32) + rng.noise() * level) * 0.1
    })
    .collect()
}

fn told(signal: &[Iq], block: usize) -> Vec<(Option<String>, String)> {
    let info = crate::all().find(|i| i.id == "rds").expect("it is listed");
    let mut decoder = Rds::new(info, 1e8, Some(RATE));
    let mut out = Vec::new();
    for (n, iq) in signal.chunks(block).enumerate() {
        decoder.push(Samples::Iq(iq), At { epoch: 1, sample: (n * block) as u64 }, &mut out);
    }
    assert!(out.iter().all(|d| d.at.sample <= signal.len() as u64));
    let said = |d: Decoded| match d.payload {
        Payload::Message { text, from, .. } => (from, text),
        other => panic!("not a message: {other:?}"),
    };
    out.into_iter().map(said).collect()
}

/// Groups of which every block is likely right.
fn sure(signal: &[Iq]) -> usize {
    let (mut subcarrier, mut groups, mut count) = (Subcarrier::new(), [Groups::new(), Groups::new()], 0);
    for iq in signal.chunks(3840) {
        subcarrier.hear(iq, |which, levels| {
            groups[which].hear(&levels, |g| count += usize::from(g.blocks.iter().all(|b| b.doubt < 0.1)));
        });
    }
    count
}

fn programme() -> Vec<Words> {
    let once = [name("RADIO  1"), words("A song by a band\r   ")].concat();
    once.repeat(4)
}

#[test]
fn a_station_is_read_in_noise_and_off_frequency() {
    let want = |t: &[(Option<String>, String)]| {
        let kgtb = Some("KGTB".to_owned());
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t.contains(&(kgtb.clone(), "A song by a band".into())), "{t:?}");
        assert!(t.contains(&(kgtb, "KGTB, RADIO 1 (Country)".into())), "{t:?}");
    };
    for (seed, late, off_hz, noise_db) in [(1, 0.0, 0.0, 40.0), (2, 0.3, 4.0, 20.0), (3, 0.7, -6.0, 17.0)] {
        want(&told(&station(&subcarrier(&programme(), late, off_hz), noise_db, seed), 3840));
    }
    let signal = station(&subcarrier(&programme(), 0.5, 1.0), 20.0, 4);
    want(&told(&signal, 77));
    want(&told(&signal, signal.len()));
}

/// Some stations send two of these at once.
#[test]
fn two_signals_on_top_of_each_other_are_told_apart() {
    let one = subcarrier(&programme(), 0.2, -1.0);
    let other = subcarrier(&[name("NETWORK "), words("Something else to read  \r   ")].concat().repeat(4), 0.8, 0.1);
    let both: Vec<f64> = one.iter().zip(&other).map(|(a, b)| a + 0.8 * b).collect();
    let texts: Vec<String> = told(&station(&both, 25.0, 5), 3840).into_iter().map(|(_, t)| t).collect();
    for want in ["KGTB, RADIO 1", "A song by a band", "KGTB, NETWORK", "Something else to read"] {
        assert!(texts.iter().any(|t| t.starts_with(want)), "{want} is not in {texts:?}");
    }
    assert_eq!(texts.len(), 4, "{texts:?}");
}

#[test]
fn noise_says_nothing_and_nonsense_does_no_harm() {
    let mut rng = Rng(6);
    let noise: Vec<Iq> = (0..RATE * 20).map(|_| rng.noise() * 0.1).collect();
    assert!(told(&noise, 3840).is_empty());
    let good = station(&subcarrier(&programme(), 0.0, 0.0), 30.0, 7);
    for odd in [f32::NAN, f32::INFINITY, 1e30, 1e-30, 0.0] {
        let mut signal = vec![Iq::new(odd, -odd); 100_000];
        signal.extend(&good);
        assert_eq!(told(&signal, 3840).len(), 2, "{odd}");
    }
}

/// Names that change with every pass, as some stations send whole sentences.
#[test]
fn names_that_pass_by_are_told() {
    let names = ["ONE FISH", "TWO BIRD", "RED CARS", "BLUE SKY", "OLD SHOE", "NEW YEAR"];
    let groups: Vec<Words> = names.iter().flat_map(|n| name(n)).collect();
    let texts: Vec<String> =
        told(&station(&subcarrier(&groups, 0.4, 1.0), 30.0, 8), 3840).into_iter().map(|(_, t)| t).collect();
    // The first is cut at the beginning, and so nothing is known about the second.
    for want in &names[2..5] {
        assert!(texts.iter().any(|t| t.contains(want)), "{want} is not in {texts:?}");
    }
    assert!(texts.iter().all(|t| names.iter().any(|n| t.contains(n))), "{texts:?}");
}

/// Not every transmitter ties its bits to the frequency, and some are far off.
#[test]
fn a_poor_clock_is_followed() {
    let data = subcarrier(&programme().repeat(3), 0.0, -9.0);
    assert_eq!(told(&station(&data, 18.0, 9), 3840).len(), 2);
    // Bits 300 parts in a million too fast, the frequency right.
    let fast = subcarrier(&programme().repeat(3), 0.0, 57_000.0 * 3e-4);
    let turn = |n: usize, hz: f64| TAU * hz * n as f64 / f64::from(RATE);
    let (mut last, mut slow) = (Iq::default(), Vec::new());
    for (n, x) in fast.iter().enumerate() {
        // Down to nothing, smoothed, and up again where it belongs.
        let down = Iq::from_polar(*x as f32, -turn(n, 57_000.0 * (1.0 + 3e-4)) as f32);
        last += (down - last) * 0.2;
        slow.push(2.0 * f64::from((last * Iq::from_polar(1.0, turn(n, 57_000.0) as f32)).re));
    }
    assert_eq!(told(&station(&slow, 17.0, 10), 3840).len(), 2);
}

/// Interference in bursts must not make letters of its own.
#[test]
fn clicks_do_not_change_letters() {
    let once = [name("RADIO  1"), words("A song by a band\r   ")].concat();
    let mut signal = station(&subcarrier(&once.repeat(20), 0.1, 0.5), 30.0, 11);
    let mut rng = Rng(12);
    for place in (0..signal.len() - 20).step_by(4001) {
        let click = rng.noise() * 0.5;
        signal[place..place + 20].iter_mut().for_each(|z| *z += click);
    }
    assert_eq!(told(&signal, 3840).len(), 2);
}

/// Noise turns weak bits over. A block that needs a clear one to be wrong is no block.
#[test]
fn a_clear_bit_is_not_turned_over() {
    let sent: Vec<f32> = levels(&name("HI"))[..=BLOCK].iter().map(|up| if *up { 25.0 } else { -25.0 }).collect();
    let mut weigher = code::Weigher::new();
    let mut doubt = |change: f32| {
        let mut levels = sent.clone();
        levels[9] *= change;
        let block = weigher.weigh(&levels, &OFFSETS[..1]);
        assert_eq!(block.word, PI);
        block.doubt
    };
    assert!(doubt(1.0) < 0.001 && doubt(-0.1) < 0.001 && doubt(-1.0) > 0.99);
}

/// Anything may be sent with the right checks.
#[test]
fn nonsense_with_the_right_checks_does_no_harm() {
    let mut rng = Rng(13);
    let mut word = || (rng.noise().re.to_bits() >> 3) as u16;
    let (mut station, mut said) = (Station::default(), Said::default());
    for n in 0..200_000 {
        let kind = [0x0000, 0x0800, 0x2000, 0x2800][n / 7 % 4];
        let pi = if n % 1000 < 990 { PI } else { word() };
        let blocks = [pi, kind | (word() & 0x07FF), word(), word()].map(|word| Block { word, doubt: 0.0 });
        if let Some(told) = station.hear(&blocks, &mut said) {
            assert!(told.text.chars().count() < 100 && !told.text.chars().any(char::is_control));
        }
    }
}

#[test]
fn numbers_become_call_signs() {
    for (pi, want) in [
        (0x21C7, Some("KGTB")),
        (0x7106, Some("WKTI")),
        (0x994F, Some("WZZZ")),
        (0xA3F2, Some("KMMK")),
        (0xAFA1, Some("KAAA")),
        (0x9950, Some("KEX")),
        (0xB201, Some("NPR-1")),
        // Perhaps a station with traffic messages, whose first digit is not its own.
        (0x11C7, None),
        (0xC123, None),
        (0x0000, None),
        (0xFFFF, None),
    ] {
        assert_eq!(call::call(pi).as_deref(), want, "{pi:04X}");
    }
    (0..=u16::MAX).for_each(|pi| assert!(call::call(pi).is_none_or(|c| c.len() >= 3)));
    let all: String = (0x20..=0xFF).map(call::character).collect();
    assert_eq!((all.chars().count(), all.contains("Ç")), (224, true));
}

fn compare(what: &str, signal: &[Iq], (groups, said): (usize, usize)) {
    let (ours, told) = (sure(signal), told(signal, 3840).len());
    println!("{what}: {ours} groups and {told} told, redsea {groups} and {said}");
    assert!(ours >= groups && told >= said, "{what}");
}

/// Five stations on air. What stands here is what redsea 1.3.1 found, set as this station
/// had it: whole groups, and names and texts, leaving out one that was cut short.
#[test]
#[cfg_attr(debug_assertions, ignore = "too slow without --release")]
fn as_much_as_redsea_on_air() {
    for (file, center, stations) in [
        ("fm-92400kHz-2000k.cs16", 92.4e6, &[(92.1e6, (44, 2))][..]),
        (
            "hd-102500kHz-2000k.cs16",
            102.5e6,
            &[(101.7e6, (179, 5)), (102.1e6, (179, 4)), (102.9e6, (179, 1)), (103.3e6, (179, 1))],
        ),
    ] {
        let Some(recording) = Recording::open(file, center, 2_000_000) else { return };
        for (freq, redsea) in stations {
            // We read a little later than redsea, so both were given some silence at the end.
            let mut signal = recording.channel_at(*freq, 90e3, RATE);
            signal.resize(signal.len() + 120_000, Iq::new(1e-4, 0.0));
            compare(&format!("{freq}"), &signal, *redsea);
        }
    }
}

/// Published samples, those of a generator by others, and ours, the last two among more and
/// more noise.
#[test]
#[cfg_attr(debug_assertions, ignore = "too slow without --release")]
fn as_much_as_redsea_among_noise() {
    let Some(folder) = std::env::var_os("CQ_SAMPLES") else {
        println!("skipped: CQ_SAMPLES is not set");
        return;
    };
    for (file, redsea) in [
        ("pysdr", (42, 2)),
        ("redsea-minirds", (17, 1)),
        ("redsea-yksi", (1, 0)),
        ("pifmrds-st", (211, 2)),
        ("pifmrds-mono", (218, 1)),
        ("made-0", (214, 6)),
        ("made-1", (315, 6)),
        ("made-2", (437, 2)),
        ("made-3", (671, 14)),
        ("made-4", (214, 8)),
        ("made-5", (277, 5)),
    ] {
        let Ok(bytes) = std::fs::read(Path::new(&folder).join(format!("text/rds/{file}.cs8"))) else {
            println!("skipped: there is no text/rds/{file}.cs8");
            continue;
        };
        let part = |b: u8| f32::from(b.cast_signed()) / 128.0;
        let signal: Vec<Iq> = bytes.as_chunks().0.iter().map(|[re, im]| Iq::new(part(*re), part(*im))).collect();
        compare(file, &signal, redsea);
    }
}
