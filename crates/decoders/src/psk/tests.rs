use super::varicode;
use crate::testkit::*;
use cq_proto::{Decoder, Iq};
use std::f32::consts::PI;

pub fn send(text: &str, baud: f32) -> Vec<Iq> {
    let mut bits = vec![false; 40];
    for c in text.chars() {
        bits.extend(varicode::encode(c).expect("ascii").bytes().map(|b| b == b'1'));
        bits.extend([false, false]);
    }
    bits.extend([true; 32]);
    let mut signs = vec![1.0f32];
    for b in bits {
        let last = signs[signs.len() - 1];
        signs.push(if b { last } else { -last });
    }
    let per_bit = RATE as f32 / baud;
    let len = ((signs.len() - 1) as f32 * per_bit) as usize;
    (0..len)
        .map(|n| {
            let t = n as f32 / per_bit;
            let (k, x) = (t as usize, t.fract());
            let rise = 0.5 * (1.0 - (PI * x).cos());
            Iq::new(signs[k] * (1.0 - rise) + signs[k + 1] * rise, 0.0)
        })
        .collect()
}

/// The same with a quarter turn as the smallest step.
fn send_quad(text: &str, baud: f32) -> Vec<Iq> {
    let mut bits = vec![false; 60];
    for c in text.chars() {
        bits.extend(varicode::encode(c).expect("ascii").bytes().map(|b| b == b'1'));
        bits.extend([false, false]);
    }
    bits.extend([false; 60]);
    let mut points = vec![Iq::new(1.0, 0.0)];
    for turn in super::quad::turns(&bits) {
        points.push(points[points.len() - 1] * turn);
    }
    let per_bit = RATE as f32 / baud;
    (0..((points.len() - 1) as f32 * per_bit) as usize)
        .map(|n| {
            let t = n as f32 / per_bit;
            let rise = 0.5 * (1.0 - (PI * t.fract()).cos());
            points[t as usize] * (1.0 - rise) + points[t as usize + 1] * rise
        })
        .collect()
}

fn decoder(id: &str) -> Box<dyn Decoder> {
    crate::create(id, 14_070_000.0).expect("known mode")
}

fn on_air(id: &str, baud: f32, sent: &str, hz: f32, snr: f32, fading: Option<f32>, seed: u64) -> String {
    let mut rng = Rng(seed);
    let mut signal = vec![Iq::default(); 30_000];
    signal.extend(if id.starts_with('q') { send_quad(sent, baud) } else { send(sent, baud) });
    signal.extend(vec![Iq::default(); 30_000]);
    if let Some(spread) = fading {
        fade(&mut signal, spread, 1.0, &mut rng);
    }
    shift(&mut signal, hz);
    add_noise(&mut signal, snr, &mut rng);
    text(&run(&mut *decoder(id), &signal))
}

#[test]
fn copies_strong_signals_anywhere_in_tuning_range() {
    let sent = TEXT.repeat(2);
    for (id, baud) in [("psk31", 31.25), ("psk63", 62.5), ("psk125", 125.0)] {
        for hz in [-18.0, -7.3, 0.0, 4.1, 15.0, 18.0] {
            assert_eq!(on_air(id, baud, &sent, hz, 5.0, None, 1).trim(), sent.trim(), "{id} {hz} Hz off");
        }
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn error_rate_against_noise() {
    let sent = TEXT.repeat(6);
    for (id, baud, good_at) in [("psk31", 31.25, -9.0), ("psk63", 62.5, -6.0), ("psk125", 125.0, -3.0)] {
        for snr in [-14.0, -13.0, -12.0, -11.0, -10.0, -9.0, -8.0, -6.0, -3.0, 0.0] {
            let steady = error_rate(&sent, &on_air(id, baud, &sent, 6.0, snr, None, 2));
            let slow = error_rate(&sent, &on_air(id, baud, &sent, 6.0, snr, Some(0.1), 3));
            let fast = error_rate(&sent, &on_air(id, baud, &sent, 6.0, snr, Some(1.0), 4));
            println!("{id} {snr:>5} dB: steady {steady:.3}, slow fading {slow:.3}, fast fading {fast:.3}");
            assert!(snr < good_at || steady < 0.02, "{id} at {snr} dB");
        }
    }
}

#[test]
fn copies_weak_signals() {
    let sent = TEXT.repeat(2);
    assert!(error_rate(&sent, &on_air("psk31", 31.25, &sent, 6.0, -9.0, None, 2)) < 0.03);
    assert!(error_rate(&sent, &on_air("psk63", 62.5, &sent, 6.0, -6.0, None, 2)) < 0.03);
    assert!(error_rate(&sent, &on_air("psk125", 125.0, &sent, 6.0, -3.0, None, 2)) < 0.03);
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn an_hour_of_noise_prints_almost_nothing() {
    for id in ["psk31", "psk63", "psk125"] {
        let printed = text(&run(&mut *decoder(id), &noise(3600.0, &mut Rng(8)))).chars().count();
        println!("{id}: {printed} characters in 60 minutes of noise");
        assert!(printed <= 5);
    }
}

#[test]
fn noise_and_carriers_print_nothing() {
    for id in ["psk31", "psk63", "psk125"] {
        assert_eq!(text(&run(&mut *decoder(id), &noise(120.0, &mut Rng(5)))), "");
        let mut carrier = vec![Iq::new(1.0, 0.0); 30 * RATE as usize];
        shift(&mut carrier, 5.0);
        add_noise(&mut carrier, 0.0, &mut Rng(6));
        assert_eq!(text(&run(&mut *decoder(id), &carrier)), "");
    }
}

#[test]
fn reports_where_and_when() {
    let mut signal = vec![Iq::default(); 24_000];
    signal.extend(send("e", 31.25));
    signal.extend(vec![Iq::default(); 36_000]);
    shift(&mut signal, 10.0);
    add_noise(&mut signal, 0.0, &mut Rng(7));
    let got = run(&mut *decoder("psk31"), &signal);
    assert_eq!(text(&got), "e");
    // 40 idle bits come first.
    let expected = (24_000.0 + 40.0 * 384.0) * RAW_RATIO as f64;
    assert!((got[0].at.sample as f64 - expected).abs() < 480.0 * RAW_RATIO as f64, "{:?} {expected}", got[0].at);
    assert!((got[0].freq_hz - 14_070_010.0).abs() < 1.0);
    assert!((got[0].snr_db.expect("measured")).abs() < 4.0);
}

const QUAD: [(&str, f32); 3] = [("qpsk31", 31.25), ("qpsk63", 62.5), ("qpsk125", 125.0)];

#[test]
fn quarters_copy_strong_signals_anywhere_in_tuning_range() {
    let sent = TEXT.repeat(2);
    for (id, baud) in QUAD {
        for hz in [-18.0, -7.3, 0.0, 4.1, 15.0, 18.0] {
            let got = on_air(id, baud, &sent, hz, 8.0, None, 1);
            // Up to two stray letters where it begins, before the tuning is certain.
            assert!(got.trim().ends_with(sent.trim()) && got.len() <= sent.len() + 2, "{id} {hz} Hz off: {got}");
        }
    }
}

#[test]
fn quarters_copy_weak_signals() {
    let sent = TEXT.repeat(3);
    for ((id, baud), snr) in QUAD.into_iter().zip([-7.0, -4.0, -1.0]) {
        let errors = error_rate(&sent, &on_air(id, baud, &sent, 6.0, snr, None, 2));
        assert!(errors < 0.03, "{id}: {errors}");
    }
}

#[test]
fn quarters_print_nothing_from_noise_carriers_and_halves() {
    for (id, baud) in QUAD {
        assert_eq!(text(&run(&mut *decoder(id), &noise(120.0, &mut Rng(5)))), "", "{id}");
        let mut carrier = vec![Iq::new(1.0, 0.0); 30 * RATE as usize];
        shift(&mut carrier, 5.0);
        add_noise(&mut carrier, 0.0, &mut Rng(6));
        assert_eq!(text(&run(&mut *decoder(id), &carrier)), "", "{id} on a carrier");
        let mut halves = send(&TEXT.repeat(4), baud);
        add_noise(&mut halves, 5.0, &mut Rng(7));
        let got = text(&run(&mut *decoder(id), &halves));
        assert!(got.chars().count() <= 5, "{id} on PSK with halves: {got}");
        let mut quarters = send_quad(&TEXT.repeat(4), baud);
        add_noise(&mut quarters, 5.0, &mut Rng(7));
        let got = text(&run(&mut *decoder(&id[1..]), &quarters));
        assert!(got.chars().count() <= 20, "{id} read as PSK: {got}");
    }
}

#[test]
fn quarters_read_what_fldigi_sends() {
    let Some(folder) = samples("more") else { return };
    let sent = std::fs::read_to_string(folder.join("fldigi.txt")).expect("sample is there");
    for (id, _) in QUAD {
        for off in [-15.0, 0.0, 15.0] {
            let got = text(&run(&mut *decoder(id), &wav(&folder.join(format!("fldigi-{id}.wav")), 1500.0 + off)));
            println!("{id} {off}: {:.3} wrong", error_rate(&sent, &got));
            assert!(got.contains(sent.trim()), "{id} {off} Hz off: {got}");
        }
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn quarters_error_rate_against_noise() {
    let sent = TEXT.repeat(6);
    for (id, baud) in QUAD {
        for snr in [-12.0, -11.0, -10.0, -9.0, -8.0, -7.0, -6.0, -5.0, -3.0, 0.0, 3.0] {
            let steady = error_rate(&sent, &on_air(id, baud, &sent, 6.0, snr, None, 2));
            let slow = error_rate(&sent, &on_air(id, baud, &sent, 6.0, snr, Some(0.1), 3));
            let fast = error_rate(&sent, &on_air(id, baud, &sent, 6.0, snr, Some(1.0), 4));
            println!("{id} {snr:>5} dB: steady {steady:.3}, slow fading {slow:.3}, fast fading {fast:.3}");
        }
        let printed = text(&run(&mut *decoder(id), &noise(3600.0, &mut Rng(8)))).chars().count();
        println!("{id}: {printed} characters in 60 minutes of noise");
        assert!(printed <= 5);
    }
}
