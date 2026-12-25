//! The signal finder on a made-up band.

mod common;

use common::*;
use cq_dsp::{Channelizer, Finder};
use cq_proto::{Epoch, Iq, Mode, Signal};
use std::f64::consts::TAU;

const RATE: u32 = 250_000;

fn find(center_hz: f64, iq: &[Iq]) -> Vec<Signal> {
    let epoch = Epoch { id: 1, center_hz, rate: RATE, started_ms: 0 };
    let mut channelizer = Channelizer::new(epoch).expect("a good rate");
    let mut finder = Finder::new(epoch);
    let mut blocks = Vec::new();
    channelizer.push(0, iq, &mut blocks);
    blocks.iter().for_each(|b| finder.push(b));
    finder.signals()
}

fn noise(seconds: f64, amplitude: f64) -> Vec<Iq> {
    let mut noise = Noise(77);
    (0..(seconds * f64::from(RATE)) as usize).map(|_| noise.iq(amplitude)).collect()
}

/// A lower-sideband voice with the dial `offset` from the center.
fn voice(seconds: f64, offset: f64, amplitude: f64) -> Vec<Iq> {
    let mut sum = vec![Iq::default(); (seconds * f64::from(RATE)) as usize];
    for h in 2..19 {
        let part = signal(RATE, seconds, |t| {
            let syllable = (TAU * 1.7 * t).sin().max(0.0) * (TAU * 0.23 * t).cos().max(0.0);
            let turns = 140.0 * t - 14.0 / (TAU * 0.6) * (TAU * 0.6 * t).cos();
            (amplitude * syllable, offset * t - f64::from(h) * turns)
        });
        add(&mut sum, &part);
    }
    sum
}

#[test]
fn an_empty_band_has_no_signals() {
    assert_eq!(find(7_200_000.0, &noise(5.0, 0.01)), []);
}

#[test]
fn even_thin_lines_are_ignored() {
    let mut iq = noise(5.0, 0.01);
    for n in -14..15 {
        add(&mut iq, &tone(RATE, 5.0, CENTER + 7813.0 * f64::from(n) + 1200.0, 0.0008));
    }
    // Even in the Morse section, where thin lines are welcome otherwise.
    assert_eq!(find(7_050_000.0, &iq), []);
}

#[test]
fn a_voice_among_interference_is_found_where_it_is() {
    let mut iq = noise(6.0, 0.01);
    for n in -14..15 {
        add(&mut iq, &tone(RATE, 6.0, CENTER + 7813.0 * f64::from(n) + 1200.0, 0.0008));
    }
    add(&mut iq, &voice(6.0, 35_000.0, 0.002));
    let found = find(7_200_000.0, &iq);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].mode, Some(Mode::Lsb));
    assert!((found[0].freq_hz - 7_235_000.0).abs() <= 200.0, "{}", found[0].freq_hz);
    assert!(!found[0].why.is_empty());
}

#[test]
fn morse_and_a_broadcaster_are_told_apart() {
    let mut iq = noise(6.0, 0.003);
    add(&mut iq, &signal(RATE, 6.0, |t| (if (t * 8.0).fract() < 0.5 { 0.003 } else { 0.0 }, -31_300.0 * t)));
    let found = find(7_050_000.0, &iq);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].mode, Some(Mode::Cw));
    assert!((found[0].freq_hz - 7_018_700.0).abs() <= 20.0);

    let mut iq = noise(6.0, 0.003);
    let mut speech = Noise(5);
    let mut level = 0.0;
    let sound: Vec<f64> = (0..iq.len())
        .map(|_| {
            level += (f64::from(speech.iq(1.0).re) - level) * 0.06;
            level
        })
        .collect();
    let am = signal(RATE, 6.0, |t| {
        (0.05 * (1.0 + 1.2 * sound[((t * f64::from(RATE)).round() as usize).min(sound.len() - 1)]), 30_000.0 * t)
    });
    add(&mut iq, &am);
    let found = find(9_550_000.0, &iq);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].mode, found[0].freq_hz), (Some(Mode::Am), 9_580_000.0));
}
