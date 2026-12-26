use super::*;
use crate::testkit::Rng;
use cq_proto::Payload;
use std::{f32::consts::TAU, path::Path};

/// Letters from after SOH to ETX, with parity and sum.
fn bits(letters: &str) -> Vec<bool> {
    let odd = |b: u8| if b.count_ones().is_multiple_of(2) { b | 0x80 } else { b };
    let inner: Vec<u8> = letters.bytes().chain([0x03]).map(odd).collect();
    let sum = inner.iter().fold(0u16, |sum, b| {
        (0..8).fold(sum ^ u16::from(*b), |s, _| if s & 1 == 1 { s >> 1 ^ 0x8408 } else { s >> 1 })
    });
    let mut all = vec![0xFF; 16];
    all.extend(b"+*\x16\x16\x01".map(odd));
    all.extend(inner);
    all.extend(sum.to_le_bytes());
    all.push(0x7F);
    all.iter().flat_map(|b| (0..8).map(move |i| b >> i & 1 == 1)).collect()
}

/// `low` is the strength of the lower tone. Longer bits are those of a slow clock.
fn tones(bits: &[bool], low: f32, slow: f32) -> Vec<f32> {
    let per_bit = 5.0 * slow;
    let (mut phase, mut out) = (0.0f32, vec![0.0; 600]);
    for n in 0..(bits.len() as f32 * per_bit) as usize {
        let at = (n as f32 / per_bit) as usize;
        let same = at == 0 || bits[at] == bits[at - 1];
        phase = (phase + TAU * if same { 0.2 } else { 0.1 } / slow) % TAU;
        out.push(phase.sin() * 0.3 * if same { 1.0 } else { low });
    }
    out.resize(out.len() + 1200, 0.0);
    out
}

fn read(sound: &[f32]) -> Vec<Decoded> {
    let info = crate::all().find(|i| i.id == "acars").expect("it is listed");
    let mut decoder = Acars::new(info, 131.55e6, Some(RATE));
    let mut out = Vec::new();
    for (n, block) in (0..).zip(sound.chunks(240)) {
        decoder.push(Samples::Audio(block), At { epoch: 1, sample: n * 240 }, &mut out);
    }
    out
}

fn texts(sound: &[f32]) -> Vec<String> {
    let text = |d: Decoded| match d.payload {
        Payload::Message { text, .. } => text,
        other => panic!("not a message: {other:?}"),
    };
    read(sound).into_iter().map(text).collect()
}

// A made-up aircraft.
const SENT: &str = "2.N00XX \x15801\x02M01AXX0001ON TIME, GATE 5";
const TOLD: &str = "XX0001 (N00XX): ON TIME, GATE 5";

#[test]
fn it_is_read_whatever_the_radio_does_to_the_tones() {
    for low in [0.5, 1.0, 2.0] {
        for slow in [0.9995, 1.0, 1.0005] {
            let sound = tones(&bits(SENT), low, slow);
            assert_eq!(texts(&sound), [TOLD], "{low} {slow}");
            let turned: Vec<f32> = sound.iter().map(|x| -x).collect();
            assert_eq!(texts(&turned), [TOLD], "{low} {slow} upside down");
        }
    }
    let at = read(&tones(&bits(SENT), 1.0, 1.0))[0].at.sample;
    assert!(at.abs_diff(600) < 50, "began at {at}");
}

#[test]
fn the_longest_and_the_shortest() {
    let long = format!("2.N00XX \x15801\x02M01AXX0001{}", "FUEL ".repeat(42));
    assert_eq!(texts(&tones(&bits(&long), 1.0, 1.0))[0].len(), "XX0001 (N00XX): ".len() + 209);
    // Only says "received".
    assert!(texts(&tones(&bits("2.N00XX A_\x7f1"), 1.0, 1.0)).is_empty());
}

/// Noise as an AM receiver makes it of a carrier this strong.
fn noisy(sound: &[f32], noise: f32, rng: &mut Rng) -> Vec<f32> {
    sound.iter().map(|x| (rng.noise() * noise + 1.0 + x * 2.0).norm() - 1.0).collect()
}

#[test]
fn it_is_read_among_noise_and_nothing_is_made_up() {
    let mut rng = Rng(5);
    let clean = tones(&bits(SENT), 0.8, 1.0);
    for (noise, least) in [(0.3, 20), (0.4, 18), (0.5, 4)] {
        let found = texts(&(0..20).flat_map(|_| noisy(&clean, noise, &mut rng)).collect::<Vec<_>>());
        println!("noise {noise}: {} of 20", found.len());
        assert!(found.len() >= least && found.iter().all(|t| t == TOLD), "{noise}: {found:?}");
    }
    let nothing = vec![0.0; RATE as usize * 60];
    assert!(texts(&noisy(&nothing, 1.0, &mut rng)).is_empty());
    assert!(texts(&noisy(&nothing, 5.0, &mut rng)).is_empty());
}

#[test]
fn clicks_spoil_few_messages() {
    let clean = tones(&bits(SENT), 1.0, 1.0);
    // Anywhere after the start, which a message cannot do without.
    let places = (600 + 180 * 5..clean.len() - 1300).step_by(7);
    let sent = places.len();
    let mut read = 0;
    for at in places {
        for loud in [0.8, 3.0, -20.0] {
            let mut sound = clean.clone();
            sound[at..at + 4].iter_mut().for_each(|x| *x += loud);
            let found = texts(&sound);
            assert!(found.iter().all(|t| t == TOLD), "{found:?}");
            read += found.len();
        }
    }
    println!("{read} of {}", sent * 3);
    assert!(read * 100 >= sent * 3 * 95, "{read} of {}", sent * 3);
}

#[test]
fn any_letters_with_a_right_sum() {
    let mut rng = Rng(9);
    for _ in 0..200 {
        let len = (rng.noise().norm() * 80.0) as usize % 230;
        let letters: String = (0..len).map(|_| char::from((rng.noise().norm() * 1e4) as u8 & 0x7F)).collect();
        for text in texts(&tones(&bits(&letters), 1.0, 1.0)) {
            assert!(text.len() < 300 && !text.chars().any(char::is_control), "{text:?}");
        }
    }
}

#[test]
fn nothing_is_joined_across_a_gap() {
    let sound = tones(&bits(SENT), 1.0, 1.0);
    let info = crate::all().find(|i| i.id == "acars").expect("it is listed");
    let mut decoder = Acars::new(info, 131.55e6, Some(RATE));
    let mut out = Vec::new();
    let (first, second) = sound.split_at(sound.len() / 2);
    decoder.push(Samples::Audio(first), At { epoch: 1, sample: 0 }, &mut out);
    decoder.push(Samples::Audio(second), At { epoch: 1, sample: 50_000 }, &mut out);
    assert!(out.is_empty());
    decoder.push(Samples::Audio(&sound), At { epoch: 1, sample: 100_000 }, &mut out);
    assert_eq!(out.len(), 1);
    assert!(out[0].at.sample.abs_diff(100_600) < 50, "{}", out[0].at.sample);
}

#[test]
fn faults_do_no_harm() {
    let whole = tones(&bits(SENT), 1.0, 1.0);
    for end in (0..whole.len()).step_by(97) {
        assert!(texts(&whole[..end]).len() <= 1);
    }
    for odd in [f32::NAN, f32::INFINITY, f32::MIN, 1e30] {
        let mut sound = vec![odd; 50];
        sound.extend([0.0; 50]);
        sound.extend(&whole);
        assert_eq!(texts(&sound), [TOLD], "{odd}");
        assert!(texts(&vec![odd; 5000]).is_empty());
    }
}

/// Others' recordings, and made messages among noise with the faults of real
/// transmitters. acarsdec 4.7, set as this station had it, finds the numbers that stand
/// here: messages that say something, and all of them.
#[test]
fn as_many_as_acarsdec() {
    let Some(folder) = std::env::var_os("CQ_SAMPLES") else {
        println!("skipped: CQ_SAMPLES is not set");
        return;
    };
    for (file, say, all) in [
        ("acarsdec", 1, 7),
        ("gr-acars2", 1, 12),
        ("sigidwiki", 1, 3),
        ("sigidwiki-sound", 4, 12),
        ("made-clean", 215, 224),
        ("made-mild", 198, 201),
        ("made-hard", 165, 166),
        ("made-weak", 19, 20),
    ] {
        let Ok(bytes) = std::fs::read(Path::new(&folder).join(format!("text/acars/{file}-12k.s16"))) else {
            println!("skipped: there is no text/acars/{file}-12k.s16");
            continue;
        };
        let mut sound: Vec<f32> =
            bytes.as_chunks().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
        sound.extend([0.0; 1200]);
        let (mut modem, mut blocks) = (Modem::new(RATE as f32), 0);
        sound.iter().for_each(|x| modem.hear(*x, |_, _| blocks += 1));
        let told = texts(&sound).len();
        println!("{file}: {told} messages, acarsdec {say}; with empty ones {blocks}, acarsdec {all}");
        assert!(told >= say && blocks >= all, "{file}: {told} of {say}, {blocks} of {all}");
    }
}
