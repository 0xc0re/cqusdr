use super::baudot::{Alphabet, encode};
use crate::testkit::*;
use cq_proto::{Decoder, Iq};

const MODES: [(&str, f32, f32); 3] = [("rtty", 45.45, 170.0), ("rtty450", 50.0, 450.0), ("rtty85", 50.0, 85.0)];

fn send(text: &str, baud: f32, shift_hz: f32, stop_bits: f32) -> Vec<Iq> {
    let alphabet = if baud > 46.0 { Alphabet::International } else { Alphabet::Ham };
    let per_bit = RATE as f32 / baud;
    let mut runs = vec![(true, 30.0)];
    for code in encode(text, alphabet) {
        runs.push((false, 1.0));
        runs.extend((0..5).map(|k| (code >> k & 1 == 1, 1.0)));
        runs.push((true, stop_bits));
    }
    runs.push((true, 5.0));
    let (mut out, mut phase, mut end) = (Vec::new(), 0.0f32, 0.0);
    for (mark, bits) in runs {
        end += bits * per_bit;
        // Amateur practice: mark is the higher radio frequency.
        let hz = if mark { shift_hz } else { -shift_hz } / 2.0;
        while (out.len() as f32) < end {
            phase = (phase + std::f32::consts::TAU * hz / RATE as f32) % std::f32::consts::TAU;
            out.push(Iq::from_polar(1.0, phase));
        }
    }
    out
}

fn decoder(id: &str) -> Box<dyn Decoder> {
    crate::create(id, 14_080_000.0).expect("known mode")
}

struct Air {
    hz: f32,
    snr: f32,
    fading: Option<f32>,
    inverted: bool,
    seed: u64,
}

fn on_air((id, baud, shift_hz): (&str, f32, f32), sent: &str, air: Air) -> String {
    let mut rng = Rng(air.seed);
    let mut signal = vec![Iq::default(); 30_000];
    signal.extend(send(sent, baud, if air.inverted { -shift_hz } else { shift_hz }, 1.5));
    signal.extend(vec![Iq::default(); 36_000]);
    if let Some(spread) = air.fading {
        fade(&mut signal, spread, 1.0, &mut rng);
    }
    shift(&mut signal, air.hz);
    add_noise(&mut signal, air.snr, &mut rng);
    text(&run(&mut *decoder(id), &signal))
}

#[test]
fn copies_both_polarities_and_mistuned() {
    let sent = TEXT.to_uppercase();
    for mode in MODES {
        for inverted in [false, true] {
            for hz in [-15.0, 6.0, 15.0] {
                let got = on_air(mode, &sent, Air { hz, snr: 8.0, fading: None, inverted, seed: 1 });
                let errors = error_rate(&sent, &got);
                assert!(errors < 0.02, "{mode:?} inverted {inverted}, {hz} Hz off: {errors} {got:?}");
            }
        }
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn error_rate_against_noise() {
    let sent = TEXT.repeat(6).to_uppercase();
    for mode in MODES {
        for snr in [-10.0, -9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -2.0, 0.0, 5.0, 10.0] {
            let rate = |fading, seed| {
                error_rate(&sent, &on_air(mode, &sent, Air { hz: 5.0, snr, fading, inverted: false, seed }))
            };
            let (steady, slow, fast) = (rate(None, 2), rate(Some(0.1), 3), rate(Some(1.0), 4));
            println!("{} {snr:>5} dB: steady {steady:.3}, slow fading {slow:.3}, fast fading {fast:.3}", mode.0);
            assert!(snr < -4.0 || steady < 0.03, "{mode:?} at {snr} dB");
        }
    }
}

#[test]
fn copies_weak_signals() {
    let sent = TEXT.repeat(2).to_uppercase();
    for mode in MODES {
        let got = on_air(mode, &sent, Air { hz: 5.0, snr: -4.0, fading: None, inverted: false, seed: 2 });
        assert!(error_rate(&sent, &got) < 0.04, "{mode:?} {got:?}");
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn an_hour_of_noise_prints_almost_nothing() {
    for (id, ..) in MODES {
        let printed = text(&run(&mut *decoder(id), &noise(3600.0, &mut Rng(8)))).chars().count();
        println!("{id}: {printed} characters in 60 minutes of noise");
        assert!(printed <= 5);
    }
}

#[test]
fn noise_carriers_and_idling_print_nothing() {
    for mode in MODES {
        assert_eq!(text(&run(&mut *decoder(mode.0), &noise(60.0, &mut Rng(5)))), "");
        for hz in [0.0, mode.2 / 2.0] {
            let mut carrier = vec![Iq::new(1.0, 0.0); 30 * RATE as usize];
            shift(&mut carrier, hz);
            add_noise(&mut carrier, 0.0, &mut Rng(6));
            assert_eq!(text(&run(&mut *decoder(mode.0), &carrier)), "", "{mode:?}");
        }
    }
}

fn key(bits: &[bool], inverted: bool) -> Vec<Iq> {
    let (mut out, mut phase) = (Vec::new(), 0.0f32);
    for bit in bits {
        let hz = if *bit == inverted { -85.0 } else { 85.0 };
        for _ in 0..RATE / 100 {
            phase = (phase + std::f32::consts::TAU * hz / RATE as f32) % std::f32::consts::TAU;
            out.push(Iq::from_polar(1.0, phase));
        }
    }
    out
}

fn at_sea(id: &str, bits: &[bool], hz: f32, snr: f32, inverted: bool, fading: Option<f32>) -> String {
    let mut rng = Rng(11);
    let mut signal = vec![Iq::default(); 30_037];
    signal.extend(key(bits, inverted));
    signal.extend(vec![Iq::default(); 36_000]);
    if let Some(spread) = fading {
        fade(&mut signal, spread, 1.0, &mut rng);
    }
    shift(&mut signal, hz);
    add_noise(&mut signal, snr, &mut rng);
    text(&run(&mut *decoder(id), &signal))
}

#[test]
fn navtex_through_noise_and_fading() {
    let sent = "ZCZC GA42\nGALE WARNING NO 17, WIND 45 KT\nLAT 29-30N LONG 094-15W\nSEAS 12 TO 15 FT EXPECTED UNTIL 0600 UTC\nNNNN\n";
    let bits = super::twice::testing::letters(sent);
    for (hz, snr, inverted, fading, most) in
        [(0.0, 10.0, false, None, 0.03), (-14.0, 6.0, true, None, 0.05), (9.0, 12.0, false, Some(0.5), 0.12)]
    {
        let got = at_sea("navtex", &bits, hz, snr, inverted, fading);
        let errors = error_rate(sent, &got);
        assert!(errors <= most, "{hz} Hz {snr} dB fading {fading:?}: {errors} {got:?}");
    }
}

#[test]
fn a_ship_calls_the_coast() {
    let mut call = vec![112, 36, 61, 23, 45, 60, 107, 99, 99, 99, 99, 99, 88, 88, 109];
    call.push(127);
    let bits = super::twice::testing::call(&call);
    for (snr, inverted) in [(10.0, false), (5.0, true)] {
        let got = at_sea("dsc", &bits, 5.0, snr, inverted, None);
        assert_eq!(got, "Distress call from 366123456\n", "{snr} dB");
    }
}

#[test]
fn an_empty_sea_says_nothing() {
    let noise = noise(120.0, &mut Rng(4));
    for id in ["navtex", "dsc"] {
        let got = text(&run(&mut *decoder(id), &noise));
        assert!(got.len() < 5, "{id}: {got:?}");
    }
}
