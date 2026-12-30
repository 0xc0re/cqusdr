use super::{Alphabet, IDLE, Plan, SHIFT, alphabet::list};
use crate::testkit::*;
use cq_proto::{Decoded, Decoder, Iq};
use std::f32::consts::PI;

const IDS: [&str; 6] = ["throb1", "throb2", "throb4", "throbx1", "throbx2", "throbx4"];
const LEVELS: [f32; 9] = [-18.0, -17.0, -16.0, -15.0, -14.0, -13.0, -12.0, -10.0, -6.0];

fn plan(id: &str) -> Plan {
    [super::THROB1, super::THROB2, super::THROB4, super::THROBX1, super::THROBX2, super::THROBX4]
        [IDS.iter().position(|i| *i == id).expect("known mode")]
}

fn send(id: &str, text: &str) -> Vec<Iq> {
    let plan = plan(id);
    let mut codes = Vec::new();
    // ThrobX says "nobody types" with its two spaces in turn.
    let idle =
        |codes: &mut Vec<_>| codes.extend((0..4).map(|n| if plan.x { [(5, 10), (0, 5)][n % 2] } else { (4, 4) }));
    idle(&mut codes);
    let tones =
        |code: u8| list(plan.x).iter().find(|(.., c)| *c == code).map(|(a, b, _)| (*a, *b)).expect("in the alphabet");
    for c in text.chars() {
        match c {
            '\n' if !plan.x => codes.extend([tones(SHIFT), tones(IDLE)]),
            '-' | '?' | '@' if !plan.x => {
                codes.extend([
                    tones(SHIFT),
                    tones(if c == '-' {
                        b'i'
                    } else if c == '?' {
                        b't'
                    } else {
                        b'm'
                    }),
                ]);
            }
            c => codes.push(tones(c as u8)),
        }
    }
    idle(&mut codes);
    let per_sample = 1.0 / super::FACTOR as f32;
    let middle = (Alphabet::new(plan.x).tones - 1) as f32 / 2.0;
    let long = plan.len * super::FACTOR;
    let mut signal = Vec::with_capacity(codes.len() * long);
    for (a, b) in codes {
        for n in 0..long {
            let hz = |tone: usize| (tone as f32 - middle) * plan.spacing_hz;
            let wave = |tone| Iq::from_polar(1.0, 2.0 * PI * hz(tone) * n as f32 / RATE as f32);
            let both = if a == b { wave(a) } else { (wave(a) + wave(b)) * 0.5f32.sqrt() };
            signal.push(both * plan.shape((n as f32 * per_sample) as usize) * 1.25);
        }
    }
    signal
}

#[test]
fn every_character_has_tones_of_its_own() {
    for x in [false, true] {
        let mut seen = std::collections::HashSet::new();
        for (a, b, code) in list(x) {
            assert!(seen.insert((a.min(b), a.max(b))) && a.max(b) < &Alphabet::new(x).tones, "{code}");
        }
    }
}

#[test]
fn copies_strong_signals_anywhere_in_tuning_range() {
    let sent = "cq cq de n0call? the quick brown fox 0123456789 jumps - over";
    for id in IDS {
        let offsets: &[f32] = if id.ends_with('1') { &[-20.0, 7.3] } else { &[-30.0, -17.3, 0.0, 7.8, 30.0] };
        for (seed, hz) in offsets.iter().enumerate() {
            let got = on_air(id, sent, *hz, 5.0, None, seed as u64);
            // Up to one stray letter where it begins.
            assert!(got.trim().ends_with(sent) && got.trim().len() <= sent.len() + 1, "{id} {hz} Hz off: {got}");
        }
    }
}

#[test]
fn copies_weak_signals() {
    for (id, snr) in IDS.into_iter().zip([-15.0, -13.0, -10.0, -15.0, -13.0, -10.0]) {
        let errors = error_rate(TEXT, &on_air(id, TEXT.trim(), 6.0, snr, None, 2));
        assert!(errors < 0.06, "{id} at {snr} dB: {errors}");
    }
}

#[test]
fn reports_where_and_when() {
    for id in ["throb4", "throbx4"] {
        let got = heard(id, TEXT.trim(), 10.0, 0.0, None, 0);
        let at = got[0].at.sample as f64 / (f64::from(RATE) * RAW_RATIO as f64);
        assert!((at - 3.0 - 4.0 * 0.256).abs() < 0.2, "{id}: {at} s");
        let last = got.last().expect("some text");
        assert!((last.freq_hz - 14_070_010.0).abs() < 2.0, "{id}: {}", last.freq_hz);
        let snr = got[got.len() / 2].snr_db.expect("measured");
        assert!(snr.abs() < 4.0, "{id}: {snr} dB");
    }
}

#[test]
fn reads_what_fldigi_sends() {
    let Some(folder) = samples("more") else { return };
    for (id, file) in IDS.into_iter().zip(["short", "short", "fldigi", "short", "short", "fldigi"]) {
        let sent = std::fs::read_to_string(folder.join(format!("{file}.txt"))).expect("sample is there").to_lowercase();
        // What the alphabet lacks goes out as a space.
        let lacks = if id.contains('x') { "<>%$" } else { ":;<>%!\"+=" };
        let words = |text: &str| {
            let plain = text.replace(|c: char| lacks.contains(c) || c == '\n', " ");
            plain.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        for off in [-20.0, 0.0, 20.0] {
            let got = text(&run(&mut *decoder(id), &wav(&folder.join(format!("fldigi-{id}.wav")), 1500.0 + off)));
            assert_eq!(words(&got), words(&sent), "{id} {off} Hz off");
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
        // A quarter of a second of anything narrow looks like a character of the fastest.
        assert!(printed <= if id.ends_with('4') { 60 } else { 20 }, "{id}");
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
