//! Everything but side-band voices in the signal list, on a made-up band where
//! it is known what is sent.

mod common;

use common::*;
use cq_dsp::{Channelizer, Finder};
use cq_proto::{Epoch, Iq, Mode, Signal};
use std::f64::consts::TAU;

const RATE: u32 = 250_000;
/// Noise of this size reads as `LEVEL` squared per bin.
const QUIET: f64 = 0.003;

/// A tone this many dB over the noise in its bin.
fn over_noise(db: f64) -> f64 {
    QUIET * (2.0 / f64::from(RATE / 25)).sqrt() * 10f64.powf(db / 20.0)
}

fn band(seconds: f64) -> Vec<Iq> {
    let mut noise = Noise(4321);
    (0..(seconds * f64::from(RATE)) as usize).map(|_| noise.iq(QUIET)).collect()
}

/// The lists a listener gets, one each second from the second one on.
fn looks(center_hz: f64, iq: &[Iq]) -> Vec<Vec<Signal>> {
    looks_at(Epoch { id: 1, center_hz, rate: RATE, started_ms: 0 }, iq)
}

fn looks_at(epoch: Epoch, iq: &[Iq]) -> Vec<Vec<Signal>> {
    let mut channelizer = Channelizer::new(epoch).expect("a good rate");
    let mut finder = Finder::new(epoch);
    let (mut lists, mut blocks) = (Vec::new(), Vec::new());
    for (n, second) in iq.chunks_exact(epoch.rate as usize).enumerate() {
        channelizer.push(n as u64 * u64::from(epoch.rate), second, &mut blocks);
        blocks.drain(..).for_each(|b| finder.push(&b));
        lists.push(finder.signals());
    }
    lists.split_off(2)
}

fn told(list: &[Signal]) -> Vec<(f64, Mode, Option<&str>)> {
    list.iter().map(|s| (s.freq_hz, s.mode.expect("always given"), s.decoder.as_deref())).collect()
}

/// Every look lists exactly this one signal.
fn always(center_hz: f64, iq: &[Iq], freq_hz: f64, within_hz: f64, mode: Mode, decoder: Option<&str>) {
    let looks = looks(center_hz, iq);
    let told: Vec<_> = looks.iter().map(|list| told(list)).collect();
    let right = |t: &Vec<(f64, Mode, Option<&str>)>| {
        t.len() == 1 && (t[0].0 - freq_hz).abs() <= within_hz && t[0].1 == mode && t[0].2 == decoder
    };
    assert!(told.iter().all(right), "instead of {freq_hz} {mode:?} {decoder:?}: {told:#?}");
}

fn never(center_hz: f64, iq: &[Iq]) {
    let looks = looks(center_hz, iq);
    let told: Vec<_> = looks.iter().map(|list| told(list)).collect();
    assert!(told.iter().all(Vec::is_empty), "instead of nothing: {told:#?}");
}

/// A steady tone `offset_hz` from the center.
fn carrier(seconds: f64, offset_hz: f64, db: f64) -> Vec<Iq> {
    signal(RATE, seconds, |t| (over_noise(db), offset_hz * t))
}

/// Tones that follow each other without a break, picked at random: FT8 and its relatives.
fn hopping(
    seconds: f64,
    offset_hz: f64,
    db: f64,
    (tones, spacing_hz, per_second): (u64, f64, f64),
    seed: u64,
) -> Vec<Iq> {
    let mut state = seed * 7919 + 1;
    let mut turns = 0.0;
    let per_tone = f64::from(RATE) / per_second;
    let mut hz = 0.0;
    let mut left = 0.0;
    (0..(seconds * f64::from(RATE)) as usize)
        .map(|_| {
            if left <= 0.0 {
                left += per_tone;
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                hz = offset_hz + (state >> 33) as f64 % tones as f64 * spacing_hz;
            }
            left -= 1.0;
            turns = (turns + hz / f64::from(RATE)).fract();
            let (sin, cos) = (TAU * turns).sin_cos();
            Iq::new((over_noise(db) * cos) as f32, (over_noise(db) * sin) as f32)
        })
        .collect()
}

/// Morse for "PARIS " over and over while `sending`, with edges of 5 ms.
fn morse(seconds: f64, offset_hz: f64, db: f64, wpm: f64, sending: impl Fn(f64) -> bool) -> Vec<Iq> {
    const PARIS: &[u8] = b"10111011101000101110001011101000101000101010000000";
    let on = |t: f64| f64::from(PARIS[(t * wpm / 1.2).max(0.0) as usize % PARIS.len()] - b'0');
    signal(RATE, seconds, |t| {
        let edge = (-2..=2).map(|k| on(t + f64::from(k) * 0.001)).sum::<f64>() / 5.0;
        (if sending(t) { over_noise(db) * edge } else { 0.0 }, offset_hz * t)
    })
}

/// Something like speech from -1 to 1: a changing pitch in syllables.
fn speech(t: f64) -> f64 {
    let syllable = (TAU * 1.7 * t).sin().max(0.0) * (0.6 + 0.4 * (TAU * 0.37 * t).sin());
    let turns = 140.0 * t - 14.0 / (TAU * 0.6) * (TAU * 0.6 * t).cos();
    let sum: f64 = (1..=18).map(|h| (TAU * f64::from(h) * turns + f64::from(h * h)).sin() / f64::from(h).sqrt()).sum();
    syllable * sum / 4.0
}

fn am(seconds: f64, offset_hz: f64, db: f64) -> Vec<Iq> {
    let mut hiss = Noise(5);
    let mut level = 0.0;
    let sound: Vec<f64> = (0..(seconds * f64::from(RATE)) as usize)
        .map(|_| {
            level += (f64::from(hiss.iq(1.0).re) - level) * 0.06;
            level
        })
        .collect();
    signal(RATE, seconds, |t| {
        let i = ((t * f64::from(RATE)).round() as usize).min(sound.len() - 1);
        (over_noise(db) * (1.0 + 1.2 * sound[i]), offset_hz * t)
    })
}

/// FM of a voice with this much deviation, on the air while `sending`.
fn fm(seconds: f64, offset_hz: f64, db: f64, deviation_hz: f64, sending: impl Fn(f64) -> bool) -> Vec<Iq> {
    let mut turns = 0.0;
    (0..(seconds * f64::from(RATE)) as usize)
        .map(|n| {
            let t = n as f64 / f64::from(RATE);
            turns = (turns + (offset_hz + deviation_hz * speech(t).clamp(-1.0, 1.0)) / f64::from(RATE)).fract();
            let (sin, cos) = (TAU * turns).sin_cos();
            let size = if sending(t) { over_noise(db) } else { 0.0 };
            Iq::new((size * cos) as f32, (size * sin) as f32)
        })
        .collect()
}

fn sum(parts: &[Vec<Iq>]) -> Vec<Iq> {
    let mut all = band(parts[0].len() as f64 / f64::from(RATE));
    parts.iter().for_each(|p| add(&mut all, p));
    all
}

#[test]
fn ft8_and_ft4_are_told_from_other_things_on_their_frequency() {
    let many = |spacing_hz: f64, tones: u64| -> Vec<Vec<Iq>> {
        let places = [(420.0, 9.0), (700.0, 14.0), (1130.0, 22.0), (1480.0, 11.0), (2210.0, 17.0), (2600.0, 12.0)];
        (1..)
            .zip(places)
            .map(|(n, (hz, db))| hopping(9.0, hz - 6000.0, db, (tones, spacing_hz, spacing_hz), n))
            .collect()
    };
    always(7_080_000.0, &sum(&many(6.25, 8)), 7_074_000.0, 0.0, Mode::Usb, Some("ft8"));
    always(7_053_500.0, &sum(&many(20.833, 4)), 7_047_500.0, 0.0, Mode::Usb, Some("ft4"));
}

#[test]
fn steady_tones_are_not_ft8() {
    let tones = [(500.0, 25.0), (1212.0, 15.0), (1900.0, 12.0), (2511.0, 20.0)];
    let tones: Vec<_> = tones.iter().map(|(hz, db)| carrier(9.0, hz - 6000.0, *db)).collect();
    never(7_080_000.0, &sum(&tones[..1]));
    never(7_080_000.0, &sum(&tones));
}

#[test]
fn a_voice_is_not_ft8() {
    let voice: Vec<Vec<Iq>> = (2..19)
        .map(|h| {
            signal(RATE, 9.0, |t| {
                let syllable = (TAU * 1.7 * t).sin().max(0.0) * (TAU * 0.23 * t).cos().max(0.0);
                let turns = 140.0 * t - 14.0 / (TAU * 0.6) * (TAU * 0.6 * t).cos();
                (over_noise(24.0) * syllable, f64::from(h) * turns - 6000.0 * t)
            })
        })
        .collect();
    never(7_080_000.0, &sum(&voice));
}

#[test]
fn morse_is_listed_whatever_its_speed_and_pauses() {
    for wpm in [10.0, 13.0, 20.0, 30.0, 40.0] {
        always(7_050_000.0, &sum(&[morse(9.0, -31_300.0, 18.0, wpm, |_| true)]), 7_018_700.0, 15.0, Mode::Cw, None);
    }
    // A short call, then nothing for a while.
    always(
        7_050_000.0,
        &sum(&[morse(7.0, -31_300.0, 26.0, 20.0, |t| (1.0..2.0).contains(&t))]),
        7_018_700.0,
        15.0,
        Mode::Cw,
        None,
    );
}

#[test]
fn morse_right_beside_a_line_of_interference_keeps_its_frequency() {
    let mut parts = vec![morse(9.0, -29_950.0, 24.0, 20.0, |_| true)];
    parts.extend((-14..15).map(|n| carrier(9.0, f64::from(n) * 8000.0 + 2000.0, 13.0)));
    always(7_050_000.0, &sum(&parts), 7_020_050.0, 15.0, Mode::Cw, None);
}

#[test]
fn a_strong_morse_station_is_listed_once() {
    always(7_050_000.0, &sum(&[morse(9.0, -31_300.0, 55.0, 22.0, |_| true)]), 7_018_700.0, 15.0, Mode::Cw, None);
}

#[test]
fn teletype_is_not_morse() {
    never(7_050_000.0, &sum(&[hopping(9.0, -31_300.0, 20.0, (2, 170.0, 45.45), 3)]));
}

#[test]
fn a_fading_carrier_is_not_morse() {
    let faded = signal(RATE, 9.0, |t| (over_noise(20.0) * (0.55 + 0.45 * (TAU * 0.4 * t).sin()), -31_300.0 * t));
    never(7_050_000.0, &sum(&[faded]));
}

#[test]
fn beacons_beside_the_morse_section_are_not_morse() {
    let faded = signal(RATE, 9.0, |t| (over_noise(18.0) * (0.6 + 0.4 * (TAU * 0.13 * t).sin()), -30_010.0 * t));
    never(3_600_000.0, &sum(&[faded]));
}

#[test]
fn broadcasters_are_listed_on_the_channels_of_their_band() {
    // Weak shortwave, nine-kilohertz medium wave, and one near the edge of what is received.
    always(9_550_000.0, &sum(&[am(9.0, 30_003.0, 40.0)]), 9_580_000.0, 0.0, Mode::Am, None);
    always(1_100_000.0, &sum(&[am(9.0, -11_000.0, 46.0)]), 1_089_000.0, 0.0, Mode::Am, None);
    always(1_100_000.0, &sum(&[am(9.0, 20_000.0, 46.0)]), 1_120_000.0, 0.0, Mode::Am, None);
    always(9_550_000.0, &sum(&[am(9.0, 120_000.0, 46.0)]), 9_670_000.0, 0.0, Mode::Am, None);
    // Off the channels, but with nothing else it could be.
    always(9_550_000.0, &sum(&[am(9.0, 32_000.0, 46.0)]), 9_582_000.0, 0.0, Mode::Am, None);
    never(9_550_000.0, &sum(&[carrier(9.0, 30_000.0, 40.0)]));
}

#[test]
fn aircraft_are_listed_on_their_channel() {
    // Transmitters may be a few parts in a million off.
    always(132_250_000.0, &sum(&[am(9.0, 24_256.0, 45.0)]), 132_275_000.0, 0.0, Mode::Am, None);
    always(132_250_000.0, &sum(&[am(9.0, 33_300.0, 45.0)]), 132_283_300.0, 50.0, Mode::Am, None);
}

/// Bursts of data 14 kHz wide.
fn data(seconds: f64, offset_hz: f64, db: f64, sending: impl Fn(f64) -> bool) -> Vec<Iq> {
    let mut hiss = Noise(99);
    let mut level = Iq::default();
    (0..(seconds * f64::from(RATE)) as usize)
        .map(|n| {
            let t = n as f64 / f64::from(RATE);
            level += (hiss.iq(1.0) - level) * 0.16;
            let (sin, cos) = (TAU * (offset_hz * t).fract()).sin_cos();
            if sending(t) {
                level * Iq::new(cos as f32, sin as f32) * over_noise(db) as f32 * 15.0
            } else {
                Iq::default()
            }
        })
        .collect()
}

#[test]
fn aircraft_data_is_not_taken_for_a_voice() {
    let bursts = data(9.0, 25_000.0, 45.0, |t| (t * 0.8).fract() < 0.12);
    always(136_950_000.0, &sum(&[bursts]), 136_975_000.0, 0.0, Mode::Fm, Some("vdl2"));
}

#[test]
fn packets_are_listed_where_they_are_sent_and_short_bursts_nowhere() {
    // The lower tone is stronger, which pulls the balance aside.
    let lopsided = |offset_hz: f64| {
        let on = |t: f64| (t * 0.5).fract() < 0.4;
        sum(&[fm(9.0, offset_hz, 40.0, 3000.0, on), hopping(9.0, offset_hz - 3500.0, 40.0, (8, 100.0, 1200.0), 2)])
    };
    always(144_350_000.0, &lopsided(40_000.0), 144_390_000.0, 0.0, Mode::Fm, Some("aprs"));
    never(151_000_000.0, &sum(&[data(9.0, 25_000.0, 45.0, |t| (t * 0.25).fract() < 0.03)]));
}

#[test]
fn two_way_radio_is_listed_on_its_channel() {
    for (channel, deviation) in [(20_000.0, 2500.0), (20_000.0, 4500.0), (22_500.0, 2000.0), (-15_000.0, 1200.0)] {
        let alone = fm(9.0, channel + 300.0, 42.0, deviation, |_| true);
        always(151_000_000.0, &sum(&[alone]), 151_000_000.0 + channel, 0.0, Mode::Fm, None);
    }
}

#[test]
fn a_neighbor_does_not_pull_two_way_radio_aside() {
    let both = [fm(9.0, 20_000.0, 42.0, 3000.0, |_| true), fm(9.0, 32_500.0, 42.0, 2000.0, |_| true)];
    for (n, list) in looks(151_000_000.0, &sum(&both)).iter().enumerate() {
        let mut hz: Vec<f64> = list.iter().map(|s| s.freq_hz).collect();
        hz.sort_by(f64::total_cmp);
        assert_eq!(hz, [151_020_000.0, 151_032_500.0], "look {n}");
    }
}

/// In real reception: every kind but side-band voices that is listed, its place
/// in kHz, and in how many of the looks.
fn heard(name: &str, from_s: f64, seconds: f64) -> Option<Vec<(String, f64, usize)>> {
    let (epoch, iq) = recording(name, from_s, seconds)?;
    let mut seen: Vec<(String, f64, usize)> = Vec::new();
    for s in looks_at(epoch, &iq).into_iter().flatten().filter(|s| s.decoder.is_some() || s.mode != Some(Mode::Lsb)) {
        let kind = s.decoder.unwrap_or_else(|| format!("{:?}", s.mode.expect("always given")).to_lowercase());
        let khz = (s.freq_hz / 100.0).round() / 10.0;
        match seen.iter_mut().find(|x| x.0 == kind && (x.1 - khz).abs() < 0.05) {
            Some(x) => x.2 += 1,
            None => seen.push((kind, khz, 1)),
        }
    }
    seen.sort_by(|a, b| a.1.total_cmp(&b.1));
    println!("{name}: {seen:?}");
    Some(seen)
}

/// Exactly these are listed, each in at least so many looks.
fn heard_exactly(name: &str, from_s: f64, seconds: f64, there: &[(&str, f64, usize)]) {
    let Some(seen) = heard(name, from_s, seconds) else { return };
    let places = |x: &[(String, f64, usize)]| x.iter().map(|s| (s.0.clone(), s.1)).collect::<Vec<_>>();
    let there: Vec<_> = there.iter().map(|t| (t.0.to_string(), t.1, t.2)).collect();
    assert_eq!(places(&seen), places(&there), "{name}");
    assert!(seen.iter().zip(&there).all(|(s, t)| s.2 >= t.2), "{name}: {seen:?}");
}

#[test]
fn shortwave_traffic_is_listed_steadily_and_nothing_else() {
    // 59 looks of 80 m. The Morse at 3528 pauses, and beacons are on the air at 3570.
    let morse = [("cw", 3506.6, 59), ("cw", 3507.4, 59), ("cw", 3527.0, 59), ("cw", 3528.0, 22)];
    let all: Vec<_> = morse.into_iter().chain([("ft8", 3573.0, 59)]).collect();
    heard_exactly("80m-3750kHz-500k.cs16", 0.0, 61.0, &all);
    heard_exactly("40m-7150kHz-500k.cs16", 0.0, 39.0, &[("ft8", 7074.0, 37), ("am", 7355.0, 37)]);
    let there = [("am", 9770.0, 7), ("am", 9915.0, 7), ("ft8", 10_136.0, 7)];
    heard_exactly("aircraft-11080kHz-6M.cs16", 0.0, 9.0, &there);
}

#[test]
fn aircraft_and_packets_are_listed_on_their_channels() {
    let there = [("acars", 131_725.0, 4), ("am", 132_275.0, 15)];
    heard_exactly("acars-131500kHz-2M.cs16", 10.0, 20.0, &there);
    let there = [("vdl2", 136_650.0, 9), ("vdl2", 136_800.0, 9), ("vdl2", 136_975.0, 9)];
    heard_exactly("vdl2-136800kHz-1000k.cs16", 0.0, 15.0, &there);
    heard_exactly("aprs-144390kHz-250k.cs16", 0.0, 75.0, &[("aprs", 144_390.0, 27)]);
}
