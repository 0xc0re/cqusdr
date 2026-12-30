use super::{LOOK_EVERY, Morse, SPEEDS, code};
use crate::testkit::*;
use cq_proto::{Decoder, Iq};

/// Keyed tone with soft edges. `uneven` is the spread of mark and gap lengths.
pub fn send(text: &str, wpm: f32, uneven: f32, rng: &mut Rng) -> Vec<Iq> {
    let dot = 1.2 / wpm * RATE as f32;
    let mut keyed: Vec<f32> = Vec::new();
    let mut add = |on: bool, dots: f32, rng: &mut Rng| {
        let n = dots * dot * (uneven * 1.41 * rng.noise().re).exp();
        keyed.extend(std::iter::repeat_n(f32::from(u8::from(on)), n as usize));
    };
    for word in text.split_whitespace() {
        for c in word.chars() {
            for (i, mark) in code::encode(c).expect("known letter").chars().enumerate() {
                if i > 0 {
                    add(false, 1.0, rng);
                }
                add(true, if mark == '-' { 3.0 } else { 1.0 }, rng);
            }
            add(false, 3.0, rng);
        }
        add(false, 4.0, rng);
    }
    let rise = 60;
    let mut total: f32 = 0.0;
    (0..keyed.len())
        .map(|n| {
            total += keyed[n] - if n >= rise { keyed[n - rise] } else { 0.0 };
            Iq::new(total / rise as f32, 0.0)
        })
        .collect()
}

struct Air {
    wpm: f32,
    uneven: f32,
    hz: f32,
    snr: f32,
    fading: Option<f32>,
    seed: u64,
}

const PLAIN: Air = Air { wpm: 20.0, uneven: 0.0, hz: 20.0, snr: 10.0, fading: None, seed: 1 };

fn decoder() -> Box<dyn Decoder> {
    crate::create("morse", 7_020_000.0).expect("known mode")
}

fn on_air(sent: &str, air: Air) -> String {
    let mut rng = Rng(air.seed);
    let mut signal = vec![Iq::default(); 30_000];
    signal.extend(send(sent, air.wpm, air.uneven, &mut rng));
    signal.extend(vec![Iq::default(); 8 * RATE as usize]);
    if let Some(spread) = air.fading {
        fade(&mut signal, spread, 1.0, &mut rng);
    }
    shift(&mut signal, air.hz);
    add_noise(&mut signal, air.snr, &mut rng);
    text(&run(&mut *decoder(), &signal))
}

#[test]
fn copies_every_speed_and_offset() {
    let sent = "CQ CQ DE K1ABC K1ABC = HELLO WORLD 599";
    for (wpm, hz) in [(5.0, 40.0), (12.0, -100.0), (20.0, 0.0), (32.0, 100.0), (45.0, -20.0)] {
        let got = on_air(sent, Air { wpm, hz, ..PLAIN });
        assert!(error_rate(sent, &got) < 0.06, "{wpm} words per minute, {hz} Hz off: {got:?}");
    }
}

#[test]
fn copies_uneven_weak_and_fading_signals() {
    let sent = TEXT.to_uppercase();
    for air in
        [Air { uneven: 0.15, ..PLAIN }, Air { snr: -5.0, ..PLAIN }, Air { snr: 15.0, fading: Some(0.1), ..PLAIN }]
    {
        let label = format!("uneven {}, {} dB, fading {:?}", air.uneven, air.snr, air.fading);
        let got = on_air(&sent, air);
        assert!(error_rate(&sent, &got) < 0.08, "{label}: {got:?}");
    }
}

#[test]
fn follows_a_change_of_speed() {
    let mut rng = Rng(9);
    let (first, second) = ("CQ CQ CQ DE K1ABC K1ABC K", "K1ABC DE W9XYZ W9XYZ GOOD EVENING");
    let mut signal = send(first, 28.0, 0.0, &mut rng);
    signal.extend(send(second, 13.0, 0.0, &mut rng));
    signal.extend(vec![Iq::default(); 5 * RATE as usize]);
    add_noise(&mut signal, 10.0, &mut rng);
    let got = text(&run(&mut *decoder(), &signal));
    assert!(error_rate(&format!("{first} {second}"), &got) < 0.1, "{got:?}");
}

#[test]
fn noise_and_carriers_print_nothing() {
    assert_eq!(text(&run(&mut *decoder(), &noise(120.0, &mut Rng(5)))), "");
    let mut carrier = vec![Iq::new(1.0, 0.0); 30 * RATE as usize];
    shift(&mut carrier, 20.0);
    add_noise(&mut carrier, 0.0, &mut Rng(6));
    assert_eq!(text(&run(&mut *decoder(), &carrier)), "");
}

#[test]
fn reports_where_and_when() {
    let mut signal = vec![Iq::default(); 24_000];
    signal.extend(send("TEST", 20.0, 0.0, &mut Rng(1)));
    signal.extend(vec![Iq::default(); 48_000]);
    shift(&mut signal, 30.0);
    add_noise(&mut signal, 12.0, &mut Rng(2));
    let got = run(&mut *decoder(), &signal);
    assert_eq!(text(&got), "TEST");
    assert!(got[0].at.sample.abs_diff(24_000 * RAW_RATIO) < 480 * RAW_RATIO, "{:?}", got[0].at);
    assert!((got[0].freq_hz - 7_020_030.0).abs() < 3.0, "{}", got[0].freq_hz);
    assert!((got[0].snr_db.expect("measured") - 12.0).abs() < 4.0);
}

/// Counts only: what was sent is private.
#[test]
#[cfg_attr(debug_assertions, ignore = "too slow without --release")]
fn copies_real_morse_and_ignores_voices() {
    let Some(band) = recording::Recording::open("80m-3750kHz-500k.cs16", 3_750_000.0, 500_000) else { return };
    let letters = |id: &str, hz: f64| {
        let mut decoder = crate::create(id, hz).expect("known mode");
        let got = text(&run(&mut *decoder, &band.channel(hz, 1500.0)));
        got.chars().filter(|c| !c.is_whitespace()).count()
    };
    let copied = letters("morse", 3_526_965.0);
    println!("{copied} letters near 3527 kHz");
    assert!(copied >= 60);
    // The net on 3909 kHz, lower sideband: voices lie just below.
    for id in ["morse", "psk31", "psk63", "rtty", "rtty450", "rtty85", "olivia8_250", "olivia32_1000", "contestia8_500"]
    {
        let wrong = letters(id, 3_908_300.0);
        println!("{id}: {wrong} characters from a minute of voices");
        assert!(wrong <= 10, "{id}");
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn error_rate_against_noise() {
    let sent = TEXT.repeat(4).to_uppercase();
    for wpm in [8.0, 12.0, 20.0, 35.0] {
        for snr in [-12.0, -10.0, -8.0, -6.0, -4.0, -2.0, 0.0, 5.0, 10.0, 20.0] {
            let air = Air { wpm, snr, ..PLAIN };
            let steady = error_rate(&sent, &on_air(&sent, Air { seed: 2, ..air }));
            let hand = error_rate(&sent, &on_air(&sent, Air { seed: 3, uneven: 0.15, ..air }));
            let slow = error_rate(&sent, &on_air(&sent, Air { seed: 4, fading: Some(0.1), ..air }));
            let fast = error_rate(&sent, &on_air(&sent, Air { seed: 5, fading: Some(1.0), ..air }));
            println!(
                "{wpm} words per minute {snr:>5} dB: steady {steady:.3}, by hand {hand:.3}, \
                 slow fading {slow:.3}, fast fading {fast:.3}"
            );
            assert!(snr < -2.0 || steady < 0.03);
        }
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn an_hour_of_noise_prints_almost_nothing() {
    let printed = text(&run(&mut *decoder(), &noise(3600.0, &mut Rng(8)))).chars().count();
    println!("morse: {printed} characters in 60 minutes of noise");
    assert!(printed <= 5);
}

#[test]
fn dots_without_end_are_not_kept() {
    let mut morse = Morse::new(150.0);
    let speed = &mut morse.speeds[SPEEDS / 2];
    let dot = speed.keying.dot.round() as usize;
    let mut most = 0;
    for n in 0..dot * 1000 {
        let evidence = if (n / dot).is_multiple_of(2) { 3.0 } else { -3.0 };
        speed.keying.push(evidence, evidence);
        if n.is_multiple_of(LOOK_EVERY) {
            speed.look();
            most = most.max(speed.letter.len());
        }
    }
    assert_eq!(most, code::LONGEST + 1);
}
