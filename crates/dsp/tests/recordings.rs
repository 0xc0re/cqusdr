//! Real reception. Only numbers are printed, never what was said.

mod common;

use common::*;
use cq_dsp::{AudioTap, Channelizer, Finder};
use cq_proto::{Mode, RxSpec, Signal};

/// How much the loudness changes at the speed of syllables (2 to 8 per second)
/// compared with faster flutter (12 to 24 per second), which noise has as well.
fn speech_rhythm(audio: &[f32], rate: usize) -> f64 {
    let loudness: Vec<f32> = audio.chunks_exact(rate / 50).map(|c| rms(c) as f32).collect();
    let mean = loudness.iter().sum::<f32>() / loudness.len() as f32;
    let steady: Vec<f32> = loudness.iter().map(|l| l / mean - 1.0).collect();
    let band = |from: u32, to: u32| {
        (from * 4..to * 4).map(|q| fit(&steady, 50.0, f64::from(q) / 4.0).0.powi(2)).sum::<f64>() / f64::from(to - from)
    };
    band(2, 8) / band(12, 24)
}

/// Difference between loud and quiet moments in dB.
fn range_db(audio: &[f32], rate: usize) -> f64 {
    let mut levels: Vec<f64> = audio.chunks_exact(rate / 10).map(|c| to_db(rms(c))).collect();
    levels.sort_by(f64::total_cmp);
    levels[levels.len() * 9 / 10] - levels[levels.len() / 10]
}

fn hear(name: &str, freq_hz: f64, mode: Mode, seconds: f64) -> Option<Vec<f32>> {
    let (epoch, iq) = recording(name, 0.0, seconds)?;
    let mut blocks = Vec::new();
    Channelizer::new(epoch).expect("a good rate").push(0, &iq, &mut blocks);
    let mut tap = AudioTap::new(epoch.rate, epoch.center_hz, RxSpec::new(freq_hz, mode), 12_000).expect("in band");
    let mut audio = Vec::new();
    for b in &blocks {
        tap.process(b, &mut audio);
    }
    Some(audio)
}

fn find(name: &str, from_s: f64, seconds: f64) -> Option<Vec<Signal>> {
    let (epoch, iq) = recording(name, from_s, seconds)?;
    let mut blocks = Vec::new();
    Channelizer::new(epoch).expect("a good rate").push(0, &iq, &mut blocks);
    let mut finder = Finder::new(epoch);
    blocks.iter().for_each(|b| finder.push(b));
    Some(finder.signals())
}

#[test]
fn the_net_sounds_like_speech() {
    let name = "80m-3750kHz-500k.cs16";
    let Some(net) = hear(name, 3_909_000.0, Mode::Lsb, 29.0) else { return };
    // A spot nobody uses, for comparison.
    let empty = hear(name, 3_692_000.0, Mode::Lsb, 29.0).expect("same file");
    let (net_rhythm, empty_rhythm) = (speech_rhythm(&net, 12_000), speech_rhythm(&empty, 12_000));
    let (net_range, empty_range) = (range_db(&net, 12_000), range_db(&empty, 12_000));
    println!("net: rhythm {net_rhythm:.1}, range {net_range:.1} dB");
    println!("empty: rhythm {empty_rhythm:.1}, range {empty_range:.1} dB");
    assert!(net_rhythm > 3.0 * empty_rhythm);
    assert!(net_range > 5.0 && empty_range < 3.0);
}

#[test]
fn the_weather_station_sounds_like_speech() {
    let Some(audio) = hear("weather-162400kHz-250k.cs16", 162_400_000.0, Mode::Fm, 13.0) else { return };
    let (rhythm, range) = (speech_rhythm(&audio, 12_000), range_db(&audio, 12_000));
    println!("weather: rhythm {rhythm:.1}, range {range:.1} dB");
    assert!(rhythm > 3.0 && range > 5.0);
}

#[test]
fn known_stations_are_listed_and_interference_is_not() {
    let near =
        |list: &[Signal], hz: f64, mode| list.iter().any(|s| s.mode == Some(mode) && (s.freq_hz - hz).abs() <= 150.0);
    for from in [0.0, 10.0, 20.0, 40.0] {
        let Some(list) = find("80m-3750kHz-500k.cs16", from, 8.0) else { return };
        for s in &list {
            println!("80 m at {from} s: {:.2} kHz {:?} {:.0} dB", s.freq_hz / 1000.0, s.mode, s.snr_db);
        }
        assert!(near(&list, 3_573_000.0, Mode::Usb));
        // The interference in this recording sits on multiples of 8 kHz, 50 Hz low.
        // Somebody sends Morse right on such a multiple.
        let on_comb = |s: &&Signal| s.mode == Some(Mode::Cw) && ((s.freq_hz + 70.0) % 8000.0) < 40.0;
        assert_eq!(list.iter().find(on_comb), None);
        assert!(list.len() < 25);
    }
    let weather = find("weather-162400kHz-250k.cs16", 0.0, 8.0).expect("recordings are there");
    assert!(weather.len() == 1 && near(&weather, 162_400_000.0, Mode::Fm));
    let repeater = find("repeater-146920kHz-250k.cs16", 0.0, 8.0).expect("recordings are there");
    assert!(repeater.len() == 1 && near(&repeater, 146_920_000.0, Mode::Fm));
}

#[test]
fn stations_with_digital_copies_are_found_where_they_are() {
    let Some(signals) = find("hd-102500kHz-2000k.cs16", 0.0, 3.0) else { return };
    let stations: Vec<_> = signals
        .iter()
        .map(|s| ((s.freq_hz / 1e5).round() as u32, s.why.iter().any(|w| w == "sends HD Radio too")))
        .collect();
    println!("{stations:?}");
    assert!(stations.contains(&(1021, true)) && stations.contains(&(1029, true)));
    assert_eq!(stations.len(), 2);
}
