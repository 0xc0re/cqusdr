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

fn decoder(id: &str) -> Box<dyn Decoder> {
    crate::create(id, 14_070_000.0).expect("known mode")
}

fn on_air(id: &str, baud: f32, sent: &str, hz: f32, snr: f32, fading: Option<f32>, seed: u64) -> String {
    let mut rng = Rng(seed);
    let mut signal = vec![Iq::default(); 30_000];
    signal.extend(send(sent, baud));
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
