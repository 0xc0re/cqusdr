use super::{CARRIERS, LATER, Mt63};
use crate::testkit::*;
use cq_proto::{Decoded, Decoder, Iq};
use std::f64::consts::PI;

const IDS: [&str; 3] = ["mt63_500", "mt63_1000", "mt63_2000"];
const LEVELS: [f32; 9] = [-12.0, -10.0, -8.0, -7.0, -6.0, -5.0, -4.0, -2.0, 2.0];

fn send(id: &str, text: &str) -> Vec<Iq> {
    send_spread(id, text, false)
}

/// Carriers whose phase turns where they are weakest, every other one half a character later.
fn send_spread(id: &str, text: &str, long: bool) -> Vec<Iq> {
    let width: f64 = id.trim_start_matches("mt63_").parse().expect("a width");
    let codes: Vec<u8> = text.bytes().collect();
    let last = if long { 63 } else { 31 };
    let count = codes.len() + 2 * last;
    let step = 100.0 / width * f64::from(RATE);
    let len = (count as f64 + 2.0) * step;
    let mut signal = vec![Iq::default(); len as usize];
    for (carrier, later) in LATER[usize::from(long)].into_iter().enumerate() {
        let hz = (carrier as f64 - 32.0) * width / 64.0;
        let mut phase = Iq::from_polar(1.0, (carrier * carrier) as f32);
        for n in 0..count {
            let text_at = n.checked_sub(usize::from(later) + last);
            // Nothing typed is character 0.
            let code = usize::from(text_at.and_then(|t| codes.get(t)).copied().unwrap_or(0));
            let odd = (code & 63 & (CARRIERS - 1 - carrier)).count_ones() % 2 == 1;
            if odd == (code >= 64) {
                phase = -phase;
            }
            let middle = (n as f64 + 0.75 + 0.5 * (carrier % 2) as f64) * step;
            let half = 0.85 * step;
            for i in (middle - half).max(0.0) as usize..((middle + half) as usize).min(signal.len()) {
                let x = (i as f64 - middle) / half;
                if x.abs() < 1.0 {
                    let level = (0.5 + 0.5 * (PI * x).cos()) / (0.75f64 * 0.85 * 64.0).sqrt();
                    let turn = (hz * i as f64 / f64::from(RATE)).fract();
                    signal[i] += phase * Iq::from_polar(level as f32, (2.0 * PI * turn) as f32);
                }
            }
        }
    }
    signal
}

#[test]
fn copies_strong_signals_anywhere_in_tuning_range() {
    let sent = "CQ CQ de N0CALL: The quick brown fox, (0123456789) jumps? {~}";
    for id in IDS {
        for (seed, hz) in [-37.0, -17.3, -8.0, 0.0, 3.9, 37.0].into_iter().enumerate() {
            assert_eq!(on_air(id, sent, hz, 8.0, None, seed as u64), sent, "{id} {hz} Hz off");
        }
    }
}

#[test]
fn copies_the_long_way_to_spread_and_through_a_gap() {
    let sent = TEXT.repeat(3);
    let mut signal = vec![Iq::default(); 36_000];
    signal.extend(send_spread("mt63_1000", &sent, true));
    signal.extend(vec![Iq::default(); 200_000]);
    // A second without any signal.
    signal[150_000..162_000].fill(Iq::default());
    add_noise(&mut signal, 6.0, &mut Rng(4));
    let got = text(&run(&mut *decoder("mt63_1000"), &signal));
    assert!(error_rate(&sent, &got) < 0.02, "{got}");
}

#[test]
fn copies_weak_and_fading_signals() {
    let sent = TEXT.repeat(3);
    for (id, snr) in IDS.into_iter().zip([-6.0, -3.0, 0.0]) {
        let steady = error_rate(&sent, &on_air(id, sent.trim(), 6.0, snr, None, 2));
        let fading = error_rate(&sent, &on_air(id, sent.trim(), 6.0, snr + 6.0, Some(0.5), 3));
        assert!(steady < 0.05 && fading < 0.05, "{id} at {snr} dB: {steady}, fading {fading}");
    }
}

#[test]
fn copies_beside_a_strong_carrier() {
    let sent = TEXT.repeat(2);
    let mut signal = vec![Iq::default(); 36_000];
    signal.extend(send("mt63_1000", &sent));
    signal.extend(vec![Iq::default(); 200_000]);
    for (n, z) in signal.iter_mut().enumerate() {
        *z += Iq::from_polar(1.0, (2.0 * PI * (203.0 * n as f64 / f64::from(RATE)).fract()) as f32);
    }
    add_noise(&mut signal, 8.0, &mut Rng(4));
    let got = text(&run(&mut *decoder("mt63_1000"), &signal));
    assert!(error_rate(&sent, &got) < 0.03, "{got}");
}

#[test]
fn reports_where_and_when() {
    let got = heard("mt63_1000", TEXT.trim(), 10.0, 3.0, None, 0);
    let at = got[0].at.sample as f64 / (f64::from(RATE) * RAW_RATIO as f64);
    // 31 characters of nothing come first.
    assert!((at - 6.1).abs() < 0.2, "{at} s");
    let last = got.last().expect("some text");
    assert!((last.freq_hz - 14_070_010.0).abs() < 2.0, "{}", last.freq_hz);
    let snr = got[got.len() / 2].snr_db.expect("measured");
    assert!((snr - 3.0).abs() < 4.0, "{snr} dB");
}

#[test]
fn every_carrier_is_late_by_its_own() {
    assert_eq!(LATER[0][..9], [0, 28, 23, 17, 10, 6, 1, 27, 20]);
    assert_eq!(LATER[1][28..35], [42, 13, 47, 15, 48, 15, 45]);
    assert_eq!(Mt63::rate(1000.0), 2000.0);
}

#[test]
fn reads_what_fldigi_sends() {
    let Some(folder) = samples("more") else { return };
    let sent = std::fs::read_to_string(folder.join("fldigi.txt")).expect("sample is there");
    for id in IDS {
        for spread in ["short", "long"] {
            for off in [-35.0, 0.0, 20.0] {
                let signal = wav(&folder.join(format!("fldigi-{id}-{spread}.wav")), 1500.0 + off);
                let got = text(&run(&mut *decoder(id), &signal));
                assert_eq!(got.trim(), sent.trim(), "{id} {spread} {off} Hz off");
            }
        }
    }
}

#[test]
fn noise_and_carriers_print_nothing() {
    for id in IDS {
        assert_eq!(text(&run(&mut *decoder(id), &noise(120.0, &mut Rng(5)))), "", "{id}");
        let mut carrier = vec![Iq::new(1.0, 0.0); 60 * RATE as usize];
        shift(&mut carrier, 5.0);
        add_noise(&mut carrier, 0.0, &mut Rng(6));
        assert_eq!(text(&run(&mut *decoder(id), &carrier)), "", "{id} on a carrier");
        assert_eq!(text(&run(&mut *decoder(id), &vec![Iq::default(); 240_000])), "", "{id} on nothing at all");
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn an_hour_of_noise_prints_almost_nothing() {
    std::thread::scope(|all| {
        for id in IDS {
            all.spawn(move || {
                let mut noise_of = Rng(8);
                let mut open = decoder(id);
                let mut printed = String::new();
                for _ in 0..60 {
                    printed += &text(&run(&mut *open, &noise(60.0, &mut noise_of)));
                }
                println!("{id}: {} characters in 60 minutes of noise", printed.chars().count());
                assert!(printed.chars().count() <= 15, "{id}: {printed}");
            });
        }
    });
}

/// Voices are no text. Only counts; what is said is private.
#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn voices_print_almost_nothing() {
    let Some(band) = recording::Recording::open("80m-3750kHz-500k.cs16", 3_750_000.0, 500_000) else { return };
    for id in IDS {
        let printed: usize = (3700..3990)
            .step_by(20)
            .map(|khz| text(&run(&mut *decoder(id), &band.channel(f64::from(khz) * 1000.0, 2400.0))).chars().count())
            .sum();
        println!("{id}: {printed} characters in 15 places of 80 m");
        assert!(printed <= 20, "{id}");
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn error_rate_against_noise() {
    let sent = TEXT.repeat(4);
    let sent = sent.trim();
    std::thread::scope(|all| {
        for id in IDS {
            all.spawn(move || {
                for snr in LEVELS {
                    let steady = error_rate(sent, &on_air(id, sent, 6.0, snr, None, 2));
                    let slow = error_rate(sent, &on_air(id, sent, 6.0, snr, Some(0.1), 3));
                    let fast = error_rate(sent, &on_air(id, sent, 6.0, snr, Some(1.0), 4));
                    println!("{id} {snr:>5} dB: steady {steady:.3}, slow fading {slow:.3}, fast fading {fast:.3}");
                }
            });
        }
    });
}

fn on_air(id: &str, sent: &str, hz: f32, snr: f32, fading: Option<f32>, seed: u64) -> String {
    text(&heard(id, sent, hz, snr, fading, seed))
}

fn heard(id: &str, sent: &str, hz: f32, snr: f32, fading: Option<f32>, seed: u64) -> Vec<Decoded> {
    let mut rng = Rng(seed);
    let mut signal = vec![Iq::default(); 36_000 + (seed as usize * 379) % 1500];
    signal.extend(send(id, sent));
    signal.extend(vec![Iq::default(); 200_000]);
    if let Some(spread) = fading {
        fade(&mut signal, spread, 1.0, &mut rng);
    }
    shift(&mut signal, hz);
    add_noise(&mut signal, snr, &mut rng);
    run(&mut *decoder(id), &signal)
}

fn decoder(id: &str) -> Box<dyn Decoder> {
    crate::create(id, 14_070_000.0).expect("known mode")
}
