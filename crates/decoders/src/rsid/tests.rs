use super::*;
use crate::testkit::{RAW_RATIO, Rng, recording};
use std::f64::consts::TAU;

/// The tones of bursts that fldigi sent for Olivia 8/500 and 8/125 and Contestia 8/500.
#[test]
fn spells_codes_as_others_do() {
    assert_eq!(codes::word(72), 0x00BC_9423_7E1F_56A8);
    assert_eq!(codes::word(163), 0x006A_B9D5_C78F_14E3);
    assert_eq!(codes::word(52), 0x001C_1805_DC59_D844);
}

fn send(code: u8, hz: f64) -> Vec<f32> {
    let word = codes::word(code);
    let mut phase = 0.0;
    let len = (15.0 * SYMBOL) as usize;
    (0..len)
        .map(|n| {
            let tone = word >> (4 * (14 - (n as f64 / SYMBOL) as usize)) & 15;
            phase += TAU * (hz + (tone as f64 - 7.0) * f64::from(SPACING)) / f64::from(RATE);
            (phase.sin() * 2f64.sqrt()) as f32
        })
        .collect()
}

/// Real noise with a signal of power 1 this strong in 2500 Hz.
fn on_air(signal: &[f32], before: usize, snr_db: f32, seed: u64) -> Vec<f32> {
    let mut rng = Rng(seed);
    let level = (10f32.powf(-snr_db / 10.0) * RATE as f32 / 5000.0).sqrt() * 2f32.sqrt();
    (0..before + signal.len() + 6000)
        .map(|n| n.checked_sub(before).and_then(|n| signal.get(n)).unwrap_or(&0.0) + rng.noise().re * level)
        .collect()
}

fn hear(audio: &[f32]) -> Vec<Decoded> {
    let mut decoder = crate::create("rsid", 14_071_500.0).expect("known mode");
    let mut out = Vec::new();
    for (n, block) in audio.chunks(600).enumerate() {
        decoder.push(Samples::Audio(block), At { epoch: 1, sample: n as u64 * 600 * RAW_RATIO }, &mut out);
    }
    out
}

fn says(d: &Decoded) -> &str {
    if let Payload::Message { text, .. } = &d.payload { text } else { "" }
}

#[test]
fn says_what_follows_where_and_when() {
    for (code, name, hz) in [(72, "Olivia 8/500", 1500.0), (1, "PSK31", 333.3), (49, "Contestia 8/250", 2817.9)] {
        for before in [100, 7345, 20_001] {
            let got = hear(&on_air(&send(code, hz), before, 0.0, 1));
            assert_eq!(got.iter().map(says).collect::<Vec<_>>(), [name]);
            assert!((got[0].freq_hz - 14_071_500.0 - hz).abs() < 1.0, "{name}: {}", got[0].freq_hz);
            assert!(got[0].at.sample.abs_diff(before as u64 * RAW_RATIO) < 300 * RAW_RATIO, "{:?}", got[0].at);
            assert!(got[0].snr_db.expect("measured").abs() < 2.0, "{:?}", got[0].snr_db);
        }
    }
}

#[test]
fn hears_two_at_once() {
    let (a, b) = (send(72, 700.0), send(39, 2100.0));
    let both: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a + b).collect();
    let got = hear(&on_air(&both, 5000, 0.0, 2));
    let mut names: Vec<&str> = got.iter().map(says).collect();
    names.sort_unstable();
    assert_eq!(names, ["Olivia 8/500", "RTTY 45"]);
}

#[test]
fn hears_weak_ones() {
    let heard = |snr| (0..20).filter(|n| hear(&on_air(&send(72, 1234.0), 3000, snr, *n)).len() == 1).count();
    let counts = [-12.0, -14.0, -15.0, -16.0, -17.0].map(|snr| (snr, heard(snr)));
    println!("of 20: {counts:?}");
    assert!(counts[1].1 >= 18, "{counts:?}");
}

#[test]
fn every_code_is_far_from_every_other() {
    for (n, (a, _)) in codes::ALL.iter().enumerate() {
        assert!(codes::ALL[..n].iter().all(|(b, _)| wrong(codes::word(*a), codes::word(*b)) >= 13));
    }
}

#[test]
fn noise_and_carriers_say_nothing() {
    assert!(hear(&on_air(&[], 60 * RATE as usize, 0.0, 3)).is_empty());
    let carrier: Vec<f32> = (0..20 * RATE).map(|n| (n as f32 * 0.7).sin()).collect();
    assert!(hear(&on_air(&carrier, 0, 10.0, 4)).is_empty());
}

#[test]
#[cfg_attr(debug_assertions, ignore = "too slow without --release")]
fn voices_say_nothing() {
    let Some(band) = recording::Recording::open("80m-3750kHz-500k.cs16", 3_750_000.0, 500_000) else { return };
    for dial in [3_855_000.0, 3_905_500.0, 3_908_300.0] {
        let turn = |n: usize| (TAU * (1500.0 * n as f64 / f64::from(RATE)).fract()) as f32;
        let above = band.channel(dial + 1500.0, 1500.0);
        let audio: Vec<f32> =
            above.iter().enumerate().map(|(n, z)| (z * Complex32::from_polar(1.0, turn(n))).re).collect();
        assert_eq!(hear(&audio).len(), 0, "{dial}");
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn an_hour_of_noise_says_nothing() {
    let began = std::time::Instant::now();
    let got: Vec<String> = (0..60)
        .flat_map(|n| hear(&on_air(&[], 60 * RATE as usize, 0.0, 100 + n)))
        .map(|d| says(&d).to_owned())
        .collect();
    println!("{got:?} in an hour of noise; {:.1} s of work", began.elapsed().as_secs_f32());
    assert!(got.is_empty());
}
