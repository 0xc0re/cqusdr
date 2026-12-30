//! Many made-up PSK signals side by side, and everything that is none.

use super::*;
use crate::testkit::{RATE as SLOW, Rng, error_rate, fade, recording::Recording};
use std::time::{Duration, Instant};

const TEXTS: [&str; 5] = [
    "CQ CQ CQ de K1ABC K1ABC K1ABC pse k ",
    "W9XYZ de K1ABC tnx fer call, ur rst 599 599 in Springfield, name is Bob ",
    "the quick brown fox jumps over the lazy dog 1234567890 ",
    "QRZ? de W9XYZ rig here is 25 watts to a dipole up 10 meters, wx is rainy 12 C ",
    "BTU Bob, all copied fine here. K1ABC de W9XYZ kn ",
];
const DIAL: f64 = 14_072_000.0;

struct Sent {
    hz: f32,
    snr_db: f32,
    text: String,
    /// Power 1, at 12 kHz.
    signal: Vec<Iq>,
}

/// Begins after `wait` seconds with so many seconds without text.
fn psk(baud: f32, n: usize, hz: f32, snr_db: f32, wait: f32, seconds: f32) -> Sent {
    let mut text = String::new();
    // About eight bits for each letter.
    while (text.len() as f32) < seconds * baud / 8.0 {
        text += TEXTS[n % TEXTS.len()];
    }
    let mut signal = vec![Iq::default(); (wait * SLOW as f32) as usize];
    signal.extend(crate::psk::tests::send(&text, baud));
    Sent { hz, snr_db, text, signal }
}

/// All of them on a band of noise, 48 kHz wide.
fn band(seconds: f32, sent: &[Sent], seed: u64) -> Vec<Iq> {
    let mut rng = Rng(seed);
    let noise = (RATE as f32 / 2500.0).sqrt();
    let mut out: Vec<Iq> = (0..(seconds * RATE as f32) as usize).map(|_| rng.noise() * noise).collect();
    for s in sent {
        let size = 10f32.powf(s.snr_db / 20.0);
        for (n, z) in out.iter_mut().enumerate() {
            let (Some(a), Some(b)) = (s.signal.get(n / 4), s.signal.get(n / 4 + 1)) else { break };
            let turn = (f64::from(s.hz) * n as f64 / f64::from(RATE)).fract() as f32 * 2.0 * PI;
            *z += (a + (b - a) * ((n % 4) as f32 / 4.0)) * Iq::from_polar(size, turn);
        }
    }
    out.iter_mut().for_each(|z| *z *= 0.001);
    out
}

fn skim(id: &str, band: &[Iq]) -> (Vec<Decoded>, Duration) {
    let mut skimmer = crate::create(id, DIAL).expect("always there");
    let (mut out, clock) = (Vec::new(), Instant::now());
    for (n, block) in band.chunks(960).enumerate() {
        skimmer.push(Samples::Iq(block), At { epoch: 1, sample: n as u64 * 960 }, &mut out);
    }
    (out, clock.elapsed())
}

fn letters(found: &[Decoded]) -> usize {
    crate::testkit::text(found).chars().filter(|c| !c.is_whitespace()).count()
}

fn at(found: &[Decoded], hz: f32) -> Vec<Decoded> {
    found.iter().filter(|d| (d.freq_hz - DIAL - f64::from(hz)).abs() < 25.0).cloned().collect()
}

/// How much of each was read wrong, and how many letters belong to nobody.
fn compare(name: &str, found: &[Decoded], sent: &[Sent]) -> (Vec<f32>, usize) {
    let mut own = 0;
    let wrong = sent
        .iter()
        .map(|s| {
            let mine = at(found, s.hz);
            own += letters(&mine);
            error_rate(&s.text, &crate::testkit::text(&mine))
        })
        .collect();
    let stray = letters(found) - own;
    println!("{name}: {wrong:.3?} wrong, {stray} stray");
    (wrong, stray)
}

/// Tones 6.25 Hz apart that change every 160 ms, for 12.6 of every 15 seconds.
fn ft8(hz: f32, snr_db: f32, seconds: f32, rng: &mut Rng) -> Sent {
    let (mut phase, mut tone) = (0.0f32, 0.0);
    let signal = (0..(seconds * SLOW as f32) as usize)
        .map(|n| {
            if n % 1920 == 0 {
                tone = (rng.unit() * 8.0).floor() * 6.25;
            }
            phase = (phase + 2.0 * PI * tone / SLOW as f32) % (2.0 * PI);
            let on = n % (15 * SLOW as usize) < 151_680;
            Iq::from_polar(f32::from(u8::from(on)), phase)
        })
        .collect();
    Sent { hz, snr_db, text: String::new(), signal }
}

/// Overtones of a wandering pitch, syllable by syllable.
fn voice(hz: f32, snr_db: f32, seconds: f32, rng: &mut Rng) -> Sent {
    let (mut pitch, mut goal, mut phase, mut level, mut loud) = (120.0f32, 120.0, 0.0f32, 0.0f32, 1.0);
    let signal = (0..(seconds * SLOW as f32) as usize)
        .map(|n| {
            if n % 2200 == 0 {
                goal = 90.0 + 110.0 * rng.unit();
                loud = if rng.unit() < 0.3 { 0.0 } else { 0.4 + rng.unit() };
            }
            pitch += (goal - pitch) * 0.0008;
            level += (loud - level) * 0.003;
            phase = (phase + 2.0 * PI * pitch / SLOW as f32) % (2.0 * PI);
            let sum: Iq = (3..18).map(|k| Iq::from_polar(1.0 / (k as f32).sqrt(), k as f32 * phase)).sum();
            sum * level * 0.6
        })
        .collect();
    Sent { hz, snr_db, text: String::new(), signal }
}

fn morse(hz: f32, snr_db: f32, wpm: f32, seconds: f32, rng: &mut Rng) -> Sent {
    let mut signal = Vec::new();
    while signal.len() < (seconds * SLOW as f32) as usize {
        signal.extend(crate::morse::tests::send("CQ TEST DE K1ABC K1ABC 5NN 599 HIS HIS EEE", wpm, 0.03, rng));
    }
    Sent { hz, snr_db, text: String::new(), signal }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn how_clearly_reversals_show() {
    let mut rng = Rng(3);
    let long = 60.0;
    let mut cases: Vec<(String, Sent)> = Vec::new();
    for snr in [-12.0, -10.0, -8.0, 0.0, 20.0] {
        cases.push((format!("PSK31 {snr} dB"), psk(31.25, 1, 5.0, snr, 0.0, long)));
        let mut faded = psk(31.25, 1, 5.0, snr, 0.0, long);
        fade(&mut faded.signal, 1.0, 1.0, &mut rng);
        cases.push((format!("PSK31 {snr} dB fading"), faded));
    }
    let mut idle = psk(31.25, 0, 5.0, 0.0, 0.0, 1.0);
    idle.signal = crate::psk::tests::send("", 31.25).into_iter().take(12_000).cycle().take(720_000).collect();
    cases.push(("idle in pieces".into(), idle));
    cases.push(("PSK63".into(), psk(62.5, 1, 5.0, 10.0, 0.0, long)));
    cases.push(("PSK125".into(), psk(125.0, 1, 5.0, 10.0, 0.0, long)));
    for wpm in [15.0, 25.0, 37.5, 45.0] {
        cases.push((format!("Morse {wpm}"), morse(5.0, 20.0, wpm, long, &mut rng)));
    }
    cases.push(("FT8".into(), ft8(-15.0, 20.0, long, &mut rng)));
    cases.push(("voice".into(), voice(-800.0, 30.0, long, &mut rng)));
    cases.push(("noise".into(), ft8(0.0, -90.0, 600.0, &mut rng)));
    for (name, sent) in cases {
        let signal = band(sent.signal.len() as f32 / SLOW as f32, &[sent], 9);
        for kind in [crate::PSK31_KIND, crate::PSK63_KIND] {
            let (mut slow, mut own) = (Vec::new(), Vec::new());
            kind.decimator().push(&signal, &mut slow);
            kind.sharp().expect("PSK").push(&slow, &mut own);
            let mut reversals = kind.reversals().expect("PSK");
            let mut clear = Vec::new();
            for (part, wide) in own.chunks(256).zip(slow.chunks(256)) {
                reversals.hear(part, wide);
                clear.push(reversals.last().clear);
            }
            clear.drain(..16);
            clear.sort_by(f32::total_cmp);
            let part = |p: f32| clear[((clear.len() - 1) as f32 * p) as usize];
            println!(
                "{name:<22} {}: {:9.1} {:9.1} {:9.1} {:9.1}",
                kind.baud,
                part(0.05),
                part(0.5),
                part(0.95),
                part(1.0)
            );
        }
    }
}

/// Ten at once, some idle at first, two of them neighbors if they are slow.
fn ten(baud: f32, seconds: f32) -> Vec<Sent> {
    let places = [-1890.0, -1520.0, -1411.0, -1003.0, -640.0, -212.0, 95.0, 730.0, 1277.0, 1840.0];
    let levels = [0.0, 12.0, 6.0, -5.0, 3.0, 20.0, -7.0, 0.0, 9.0, 5.0];
    let place = |n: usize| if n == 2 && baud > 40.0 { -1300.0 } else { places[n] };
    let made = |n: usize| psk(baud, n, place(n), levels[n] + 10.0 * (baud / 31.25).log10(), n as f32 * 1.7, seconds);
    (0..10).map(made).collect()
}

#[test]
fn ten_signals_at_once_are_all_read() {
    for (id, baud) in [("pskskim", 31.25), ("psk63skim", 62.5)] {
        let sent = ten(baud, 40.0);
        let (found, took) = skim(id, &band(80.0, &sent, 5));
        println!("{id}: {took:?}");
        let (wrong, stray) = compare(id, &found, &sent);
        assert!(wrong.iter().all(|w| *w < 0.06) && stray == 0, "{id}");
        for s in &sent {
            let mut told: Vec<f32> = at(&found, s.hz).iter().filter_map(|d| d.snr_db).collect();
            told.sort_by(f32::total_cmp);
            let told = told[told.len() / 2];
            println!("{:.0} dB is told as {told:.1}", s.snr_db);
            // A quarter of the power is gone in the reversals.
            assert!((told - s.snr_db + 1.5).abs() < 2.5, "{id}: {told} for {}", s.snr_db);
        }
    }
}

#[test]
fn fading_signals_are_read() {
    let mut sent = ten(31.25, 40.0);
    let mut rng = Rng(21);
    for s in &mut sent {
        s.snr_db += 10.0;
        fade(&mut s.signal, 0.2, 1.0, &mut rng);
    }
    let (wrong, stray) = compare("fading", &skim("pskskim", &band(80.0, &sent, 6)).0, &sent);
    let read = wrong.iter().filter(|w| **w < 0.15).count();
    assert!(read >= 8 && stray < 5, "{read} read, {stray} stray");
}

#[test]
fn neighbors_a_hundred_hertz_apart_are_told_apart() {
    for weaker in [0.0, 10.0, 15.0] {
        let sent = [psk(31.25, 1, 300.0, 18.0, 0.0, 30.0), psk(31.25, 2, 400.0, 18.0 - weaker, 1.0, 30.0)];
        let (wrong, stray) = compare("neighbors", &skim("pskskim", &band(45.0, &sent, 7)).0, &sent);
        assert!(wrong.iter().all(|w| *w < 0.05) && stray == 0, "{weaker}");
    }
}

/// Minutes of idling are no reason to give the place away.
#[test]
fn what_idles_is_waited_for() {
    let mut late = psk(31.25, 0, -500.0, 0.0, 0.0, 10.0);
    let idle: Vec<Iq> = crate::psk::tests::send("", 31.25).into_iter().take(12_288).collect();
    // 32 reversals, after which the phase is as before.
    let mut signal: Vec<Iq> = idle.iter().copied().cycle().take(12_288 * 70).collect();
    signal.append(&mut late.signal);
    late.signal = signal;
    let sent = [late];
    let (found, _) = skim("pskskim", &band(100.0, &sent, 8));
    let (wrong, stray) = compare("idle", &found, &sent);
    assert!(wrong[0] < 0.05 && stray == 0);
}

#[test]
fn what_is_no_psk_prints_nothing() {
    print_nothing(31);
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn what_is_no_psk_prints_nothing_for_long() {
    (100..112).for_each(print_nothing);
}

fn print_nothing(seed: u64) {
    let mut rng = Rng(seed);
    let long = 60.0;
    let mut cases = vec![("noise", vec![])];
    // From 14.0741 MHz as on the air, but reaching down into the stretch.
    cases.push(("FT8", (0..25).map(|n| ft8(1000.0 + 71.0 * n as f32, 10.0, long, &mut rng)).collect()));
    cases.push(("voices", (0..3).map(|n| voice(-2500.0 + 1700.0 * n as f32, 25.0, long, &mut rng)).collect()));
    let speeds = [12.0, 18.0, 25.0, 31.0, 37.5, 45.0];
    cases.push((
        "Morse",
        (0..12).map(|n| morse(-1900.0 + 310.0 * n as f32, 15.0, speeds[n % 6], long, &mut rng)).collect(),
    ));
    // Weaker, the Morse is harder to know by its carrier.
    for (name, snr) in [("weak Morse", 0.0), ("very weak Morse", -7.0)] {
        let sent = (0..12).map(|n| morse(-1900.0 + 310.0 * n as f32, snr, speeds[n % 6], long, &mut rng)).collect();
        cases.push((name, sent));
    }
    for (name, sent) in &cases {
        let band = band(long, sent, seed);
        for id in ["pskskim", "psk63skim"] {
            let (found, took) = skim(id, &band);
            println!("{id} on {name}: {} letters, {took:?}", letters(&found));
            assert!(found.is_empty(), "{id} on {name}");
        }
    }
}

#[test]
fn another_speed_is_left_alone() {
    for (id, other) in [("pskskim", 62.5), ("pskskim", 125.0), ("psk63skim", 31.25), ("psk63skim", 125.0)] {
        for snr in [15.0, 5.0, 0.0, -2.0, -5.0] {
            let sent: Vec<Sent> = (0..5).map(|n| psk(other, n, -1500.0 + 700.0 * n as f32, snr, 0.0, 60.0)).collect();
            let (found, _) = skim(id, &band(70.0, &sent, 13));
            println!("{id} on {other} baud, {snr} dB: {} letters", letters(&found));
            // PSK125 too weak to be read may look like it for a moment.
            assert!(letters(&found) < if snr > -5.0 { 1 } else { 20 }, "{id} on {other}");
        }
    }
}

/// FT8 beside the stretch must not take places or hide anybody.
#[test]
fn a_crowd_of_ft8_beside_it_does_no_harm() {
    let mut rng = Rng(41);
    let mut sent: Vec<Sent> = (0..20).map(|n| ft8(2150.0 + 110.0 * n as f32, 25.0, 50.0, &mut rng)).collect();
    sent.push(psk(31.25, 2, 1500.0, -4.0, 0.0, 35.0));
    let (found, _) = skim("pskskim", &band(50.0, &sent, 14));
    let (wrong, stray) = compare("beside FT8", &found, &sent[20..]);
    assert!(wrong[0] < 0.05 && stray == 0);
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn how_weak_and_how_close() {
    for (id, baud) in [("pskskim", 31.25), ("psk63skim", 62.5)] {
        for snr in [-12.0, -11.0, -10.0, -9.0, -8.0, -7.0, -6.0, -5.0, -3.0] {
            let sent: Vec<Sent> = (0..10).map(|n| psk(baud, n, -1800.0 + 390.0 * n as f32, snr, 0.0, 60.0)).collect();
            compare(&format!("{id} {snr} dB"), &skim(id, &band(70.0, &sent, 15)).0, &sent);
        }
        for (apart, weaker) in [50.0, 60.0, 70.0, 80.0, 100.0, 150.0].iter().flat_map(|a| [(a, 0.0), (a, 20.0)]) {
            let sent = [psk(baud, 1, 300.0, 20.0, 0.0, 30.0), psk(baud, 2, 300.0 + apart, 20.0 - weaker, 1.0, 30.0)];
            compare(&format!("{id} {apart} Hz, {weaker} dB"), &skim(id, &band(45.0, &sent, 16)).0, &sent);
        }
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn what_it_costs() {
    for (id, baud) in [("pskskim", 31.25), ("psk63skim", 62.5)] {
        for (name, sent) in [("idle", Vec::new()), ("10 signals", ten(baud, 110.0))] {
            let (_, took) = skim(id, &band(120.0, &sent, 17));
            println!("{id}, {name}: {:.2} percent of a core", took.as_secs_f64() / 1.2);
        }
    }
    let (_, took) = skim("cwskim", &band(120.0, &[], 17));
    println!("cwskim, idle: {:.2} percent of a core", took.as_secs_f64() / 1.2);
}

/// Real bands without PSK, or with little. Only counts: what was sent is private.
#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn letters_on_real_bands() {
    for (file, center, places) in [
        ("80m-3750kHz-500k.cs16", 3.75e6, vec![3.53e6, 3.575e6, 3.582e6, 3.7e6, 3.75e6, 3.86e6, 3.91e6]),
        ("40m-7150kHz-500k.cs16", 7.15e6, vec![7.03e6, 7.042e6, 7.072e6, 7.076e6, 7.15e6, 7.2e6, 7.25e6]),
    ] {
        let Some(real) = Recording::open(file, center, 500_000) else { return };
        for place in places {
            let signal = real.channel_at(place, 12_000.0, RATE);
            for id in ["pskskim", "psk63skim"] {
                let (found, took) = skim(id, &signal);
                let seconds = signal.len() as f32 / RATE as f32;
                println!("{id} at {place}: {} letters in {seconds:.0} s, {took:?}", letters(&found));
                assert_eq!(letters(&found), 0, "{id} at {place}");
            }
        }
    }
}
