use super::{Kind, Plan, code, gray, varicode};
use crate::testkit::*;
use cq_proto::{Decoder, Iq};
use std::{f64::consts::PI, path::PathBuf};

const ALL: [(&str, Plan); 7] = [
    ("mfsk16", super::MFSK16),
    ("mfsk32", super::MFSK32),
    ("dominoex8", super::DOMINO8),
    ("dominoex11", super::DOMINO11),
    ("dominoex16", super::DOMINO16),
    ("dominoex22", super::DOMINO22),
    ("thor16", super::THOR16),
];

fn decoder(id: &str) -> Box<dyn Decoder> {
    crate::create(id, 14_070_000.0).expect("known mode")
}

/// The tones of a text, as the descriptions say, with some idling around it.
fn tones(plan: &Plan, text: &str) -> Vec<usize> {
    let mut groups: Vec<usize> = Vec::new();
    if plan.kind == Kind::Domino {
        // While nobody types: spaces of the second alphabet.
        let idle = [3, 8, 8].repeat(4);
        groups.extend(&idle);
        groups.extend(text.chars().flat_map(varicode::groups).map(usize::from));
        groups.extend(&idle);
    } else {
        let mut bits = vec![false; 32];
        bits.extend(text.chars().flat_map(varicode::bits));
        bits.push(true);
        bits.extend([false; 71]);
        let mut register = 0u32;
        let coded: Vec<bool> = bits
            .iter()
            .flat_map(|b| {
                register = register << 1 | u32::from(*b);
                code::TAPS.map(|taps| (register & taps).count_ones() % 2 == 1)
            })
            .collect();
        // Each bit of a tone comes from 10 tones earlier than the one before it.
        let bit = |tone: usize, i: usize| tone.checked_sub(i * code::STAGE).is_some_and(|t| coded[4 * t + i]);
        groups.extend((0..coded.len() / 4).map(|t| (0..4).fold(0, |group, i| group << 1 | usize::from(bit(t, i)))));
    }
    if plan.kind == Kind::Mfsk {
        return groups.iter().map(|g| (0..16).find(|t| gray(*t) == *g).expect("one of 16")).collect();
    }
    let mut tone = 0;
    let mut all = vec![0];
    all.extend(groups.iter().map(|g| {
        tone = (tone + g + 2) % 18;
        tone
    }));
    all
}

fn send(plan: &Plan, text: &str) -> Vec<Iq> {
    let tones = tones(plan, text);
    let per_tone = f64::from(RATE) / f64::from(plan.baud);
    let middle = (plan.tones() - 1) as f64 / 2.0;
    let mut phase = 0.0;
    (0..(tones.len() as f64 * per_tone) as usize)
        .map(|n| {
            let hz =
                (tones[(n as f64 / per_tone) as usize] as f64 - middle) * f64::from(plan.baud) * plan.spread as f64;
            phase = (phase + hz / f64::from(RATE)).fract();
            Iq::from_polar(1.0, (2.0 * PI * phase) as f32)
        })
        .collect()
}

fn on_air(id: &str, plan: &Plan, sent: &str, hz: f32, snr: f32, fading: Option<f32>, seed: u64) -> String {
    let mut rng = Rng(seed);
    let mut signal = vec![Iq::default(); 30_000 + (seed as usize * 379) % 1500];
    signal.extend(send(plan, sent));
    signal.extend(vec![Iq::default(); 90_000]);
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
    for (id, plan) in &ALL {
        for (seed, hz) in [-30.0, -17.3, 0.0, 7.8, 30.0].into_iter().enumerate() {
            let got = on_air(id, plan, &sent, hz, 5.0, None, seed as u64);
            assert!(got.contains(sent.trim()) && error_rate(&sent, &got) < 0.03, "{id} {hz} Hz off: {got}");
        }
    }
}

#[test]
fn copies_weak_signals() {
    let sent = TEXT.repeat(2);
    for (id, plan) in &ALL {
        let snr = match *id {
            "mfsk16" => -13.0,
            "mfsk32" | "dominoex16" | "thor16" => -10.0,
            "dominoex8" | "dominoex11" => -11.0,
            _ => -8.0,
        };
        let errors = error_rate(&sent, &on_air(id, plan, &sent, 6.0, snr, None, 2));
        assert!(errors < 0.06, "{id} at {snr} dB: {errors}");
    }
}

/// Up to 10 Hz a minute, as a warming transmitter drifts, over more than a tone spacing.
#[test]
fn follows_drift() {
    let sent = TEXT.repeat(3);
    for (id, plan) in &ALL {
        let mut signal = vec![Iq::default(); 24_000];
        signal.extend(send(plan, &sent));
        signal.extend(vec![Iq::default(); 90_000]);
        let rate = f64::from(RATE);
        for (n, z) in signal.iter_mut().enumerate() {
            let t = n as f64 / rate;
            *z *= Iq::from_polar(1.0, (2.0 * PI * (-10.0 * t + t * t / 12.0).fract()) as f32);
        }
        add_noise(&mut signal, 0.0, &mut Rng(3));
        let errors = error_rate(&sent, &text(&run(&mut *decoder(id), &signal)));
        assert!(errors < 0.03, "{id}: {errors}");
    }
}

#[test]
fn noise_and_carriers_print_nothing() {
    for (id, _) in &ALL {
        assert_eq!(text(&run(&mut *decoder(id), &noise(120.0, &mut Rng(5)))), "", "{id}");
        let mut carrier = vec![Iq::new(1.0, 0.0); 30 * RATE as usize];
        shift(&mut carrier, 5.0);
        add_noise(&mut carrier, 0.0, &mut Rng(6));
        let got = text(&run(&mut *decoder(id), &carrier));
        assert_eq!(got, "", "{id} on a carrier");
        assert_eq!(text(&run(&mut *decoder(id), &vec![Iq::default(); 120_000])), "", "{id} on nothing at all");
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn an_hour_of_noise_prints_almost_nothing() {
    for (id, _) in &ALL {
        let started = std::time::Instant::now();
        let mut noise_of = Rng(8);
        let mut open = decoder(id);
        let mut printed = 0;
        for _ in 0..60 {
            open.reset();
            printed += text(&run(&mut *open, &noise(60.0, &mut noise_of))).chars().count();
        }
        println!("{id}: {printed} characters in 60 minutes of noise, read in {:.1?}", started.elapsed());
        assert!(printed <= 5);
    }
}

/// Voices are no text. Only counts; what is said is private.
#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn voices_print_almost_nothing() {
    let Some(band) = recording::Recording::open("80m-3750kHz-500k.cs16", 3_750_000.0, 500_000) else { return };
    for (id, _) in &ALL {
        let (mut printed, mut places) = (0, 0);
        for khz in (3700..3990).step_by(20) {
            let signal = band.channel(f64::from(khz) * 1000.0, 1000.0);
            printed += text(&run(&mut *decoder(id), &signal)).chars().count();
            places += signal.len() / RATE as usize;
        }
        println!("{id}: {printed} characters in {places} seconds of 80 m");
        assert!(printed <= 20, "{id}");
    }
}

/// Every mode among the others: what one is sent, the rest hardly print.
#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn other_modes_print_little() {
    let sent = TEXT.repeat(4);
    for (sender, plan) in &ALL {
        for (id, _) in ALL.iter().filter(|(id, _)| id != sender) {
            let printed = on_air(id, plan, &sent, 3.0, 10.0, None, 1).chars().count();
            println!("{sender} read as {id}: {printed} of {} characters", sent.len());
            assert!(printed <= 40, "{sender} read as {id}");
        }
    }
}

#[test]
fn reports_where_and_when() {
    for (id, plan) in &ALL {
        let mut signal = vec![Iq::default(); 24_000];
        signal.extend(send(plan, TEXT));
        signal.extend(vec![Iq::default(); 90_000]);
        shift(&mut signal, 10.0);
        add_noise(&mut signal, 0.0, &mut Rng(7));
        let got = run(&mut *decoder(id), &signal);
        // The idling before the text: 12 groups after a first tone, or 32 bits.
        let idle = if plan.kind == Kind::Domino { 13.0 } else { 16.0 };
        let expected = 2.0 + idle / f64::from(plan.baud);
        let at = got[0].at.sample as f64 / (f64::from(RATE) * RAW_RATIO as f64);
        assert!((at - expected).abs() < 0.5, "{id}: {at} s, not {expected}");
        let last = got.last().expect("some text");
        assert!((last.freq_hz - 14_070_010.0).abs() < 4.0, "{id}: {}", last.freq_hz);
        let snr = got[got.len() / 2].snr_db.expect("measured");
        assert!(snr.abs() < 4.0, "{id}: {snr} dB");
    }
}

/// What a program by others sent: fldigi, and recordings of the Signal
/// Identification Wiki, whose text is the usual one about the fox.
#[test]
fn reads_what_others_send() {
    let Some(folder) = std::env::var_os("CQ_SAMPLES").map(|f| PathBuf::from(f).join("text/multitone")) else {
        println!("skipped: CQ_SAMPLES is not set");
        return;
    };
    let sent = std::fs::read_to_string(folder.join("fldigi.txt")).expect("sample is there");
    let published = [
        ("MFSK_16", 1500.0),
        ("MFSK_32", 1500.0),
        ("DominoEX_7-8Bd", 1182.0),
        ("DominoEX_11Bd", 1161.0),
        ("DominoEX_16Bd", 1183.0),
        ("DominoEX_22Bd", 1262.0),
        ("THOR16", 1500.0),
    ];
    for ((id, _), (file, center_hz)) in ALL.iter().zip(published) {
        for off in [-30.0, 0.0, 20.0] {
            let signal = wav(&folder.join(format!("fldigi-{id}.wav")), 1500.0 + off);
            let got = text(&run(&mut *decoder(id), &signal));
            let errors = error_rate(&sent, &got);
            println!("{id} by fldigi, {off} Hz off: {errors:.3} wrong");
            assert!(got.contains(sent.trim()) && errors < 0.02, "{id} {off}: {errors}");
        }
        let got = text(&run(&mut *decoder(id), &wav(&folder.join(format!("{file}.wav")), center_hz)));
        assert!(got.to_lowercase().contains("quick brown fox jumps over the lazy do"), "{file}");
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn error_rate_against_noise() {
    let sent = TEXT.repeat(4);
    for (id, plan) in &ALL {
        for snr in [-15.0, -14.0, -13.0, -12.0, -11.0, -10.0, -9.0, -8.0, -6.0, -3.0, 0.0, 10.0] {
            let steady = error_rate(&sent, &on_air(id, plan, &sent, 6.0, snr, None, 2));
            let slow = error_rate(&sent, &on_air(id, plan, &sent, 6.0, snr, Some(0.1), 3));
            let fast = error_rate(&sent, &on_air(id, plan, &sent, 6.0, snr, Some(1.0), 4));
            println!("{id} {snr:>5} dB: steady {steady:.3}, slow fading {slow:.3}, fast fading {fast:.3}");
        }
    }
}

/// Sound at 12 kHz in a WAV file as raw signal, with `center_hz` in its middle.
fn wav(path: &std::path::Path, center_hz: f32) -> Vec<Iq> {
    let bytes = std::fs::read(path).expect("sample is there");
    let start = bytes.windows(4).position(|w| w == b"data").expect("a WAV file") + 8;
    let mut signal: Vec<Iq> = bytes[start..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| Iq::new(f32::from(i16::from_le_bytes(*b)) / 32768.0, 0.0))
        .collect();
    shift(&mut signal, -center_hz);
    signal
}
