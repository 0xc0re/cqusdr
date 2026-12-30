use super::*;
use crate::testkit::*;
use cq_proto::{Decoded, Decoder};

const SIZES: [(usize, f32); 5] = [(8, 250.0), (8, 500.0), (16, 500.0), (16, 1000.0), (32, 1000.0)];
const CALL: &str = "CQ CQ DE K1ABC K1ABC NAME ANN QTH NOWHERE HOW COPY W9XYZ DE K1ABC 73 KN ";

fn all() -> impl Iterator<Item = Settings> {
    let kinds = [Kind::Olivia, Kind::Contestia];
    kinds.into_iter().flat_map(|kind| SIZES.map(|(tones, width_hz)| Settings { kind, tones, width_hz }))
}

fn id(s: Settings) -> String {
    let name = if s.kind == Kind::Olivia { "olivia" } else { "contestia" };
    format!("{name}{}_{}", s.tones, s.width_hz)
}

fn decoder(s: Settings) -> Box<dyn Decoder> {
    crate::create(&id(s), 14_073_000.0).expect("known mode")
}

/// Tones for the text, and some of silence at the end so that all of it is a whole block.
fn symbols(s: Settings, sent: &str) -> Vec<usize> {
    let (len, bits) = (s.kind.len(), s.tones.ilog2() as usize);
    let code = |c: char| match (s.kind, c) {
        (Kind::Olivia, c) => c as usize,
        (_, ' ') => 59,
        (_, c) => c as usize - 32,
    };
    let codes: Vec<usize> = sent.chars().map(code).collect();
    let mut out = Vec::new();
    for block in codes.chunks(bits) {
        for n in 0..len {
            let mut symbol = 0;
            for character in 0..bits {
                let code = block.get(character).copied().unwrap_or(0);
                // Written out as in the description: a Walsh function, inverted for the upper half.
                let minus = ((code % len) & !n).count_ones() % 2 == 1;
                let one = (minus != (code >= len)) != s.kind.scramble(character, n);
                symbol |= usize::from(one) << ((character + n) % bits);
            }
            out.push(symbol ^ symbol >> 1);
        }
    }
    out
}

fn send(s: Settings, sent: &str, rng: &mut Rng) -> Vec<Iq> {
    let step = (RATE as f32 / s.spacing()) as usize;
    let tones = symbols(s, sent);
    let mut out = vec![Iq::default(); step * (tones.len() + 1)];
    let mut phase = 0.0;
    for (n, tone) in tones.into_iter().enumerate() {
        phase += if rng.unit() < 0.5 { PI / 2.0 } else { -PI / 2.0 };
        let hz = (tone as f32 - (s.tones - 1) as f32 / 2.0) * s.spacing();
        for (i, z) in out[n * step..(n + 2) * step].iter_mut().enumerate() {
            let shape = pulse((i as f32 + 0.5) / step as f32 * PI - PI);
            *z += Iq::from_polar(shape, 2.0 * PI * hz * i as f32 / RATE as f32 + phase);
        }
    }
    let power = out.iter().map(Iq::norm_sqr).sum::<f32>() / out.len() as f32;
    out.iter_mut().for_each(|z| *z /= power.sqrt());
    out
}

fn on_air(s: Settings, sent: &str, hz: f32, snr: f32, fading: Option<f32>, seed: u64) -> Vec<Decoded> {
    let mut rng = Rng(seed);
    let mut signal = vec![Iq::default(); 17_123];
    signal.extend(send(s, sent, &mut rng));
    signal.extend(vec![Iq::default(); 60_000]);
    if let Some(spread) = fading {
        fade(&mut signal, spread, 1.0, &mut rng);
    }
    shift(&mut signal, hz);
    add_noise(&mut signal, snr, &mut rng);
    run(&mut *decoder(s), &signal)
}

#[test]
fn copies_every_size_wherever_it_is_tuned() {
    for s in all() {
        for hz in [-50.0, -13.0, 0.0, 28.0, 50.0] {
            let got = on_air(s, CALL, hz, 3.0, None, 1);
            assert_eq!(text(&got).trim(), CALL.trim(), "{} {hz} Hz off", id(s));
            assert!(
                got.iter().all(|d| (d.freq_hz - 14_073_000.0 - f64::from(hz)).abs() < f64::from(s.spacing()) / 10.0),
                "{} {hz}",
                id(s)
            );
        }
    }
}

/// In 2500 Hz, where nearly all of the text must arrive.
fn good_at(s: Settings) -> f32 {
    let slower = if s.kind == Kind::Olivia { -11.5 } else { -8.5 };
    slower + if s.spacing() > 40.0 { 3.0 } else { 0.0 }
}

#[test]
fn copies_weak_signals() {
    for s in all() {
        let sent = CALL.repeat(2);
        let wrong = error_rate(&sent, &text(&on_air(s, &sent, 11.0, good_at(s), None, 2)));
        assert!(wrong < 0.05, "{} at {} dB: {wrong}", id(s), good_at(s));
    }
}

#[test]
fn reports_where_when_and_how_strong() {
    for s in all() {
        let level = |snr| {
            let got = on_air(s, CALL, 20.0, snr, None, 3);
            got.iter().filter_map(|d| d.snr_db).sum::<f32>() / got.len() as f32
        };
        println!("{}: 0 dB as {:.1}, 5 as {:.1}, 10 as {:.1}", id(s), level(0.0), level(5.0), level(10.0));
        let got = on_air(s, CALL, 20.0, -5.0, None, 3);
        let half = f64::from(RATE) / f64::from(s.spacing()) / 2.0;
        let begins = (17_123.0 + half) * RAW_RATIO as f64;
        assert!((got[0].at.sample as f64 - begins).abs() < half * RAW_RATIO as f64, "{}: {:?} {begins}", id(s), got[0]);
        let snr = got.iter().filter_map(|d| d.snr_db).sum::<f32>() / got.len() as f32;
        println!("{}: {snr:.1} dB", id(s));
        assert!((snr + 5.0).abs() < 1.5, "{}: {snr} dB", id(s));
    }
}

/// A carrier, Morse, and the other sizes and kinds.
#[test]
fn other_signals_print_nothing() {
    for s in all() {
        for hz in [0.0, 40.0, 100.0] {
            let mut keyed: Vec<Iq> =
                (0..60 * RATE as usize).map(|n| Iq::new(f32::from(hz < 90.0 || n / 700 % 3 > 0), 0.0)).collect();
            shift(&mut keyed, hz);
            add_noise(&mut keyed, 10.0, &mut Rng(6));
            assert_eq!(text(&run(&mut *decoder(s), &keyed)), "", "{} {hz}", id(s));
        }
        for other in all().filter(|o| id(*o) != id(s)) {
            let mut signal = send(other, &CALL.repeat(2), &mut Rng(7));
            add_noise(&mut signal, 5.0, &mut Rng(8));
            assert_eq!(text(&run(&mut *decoder(s), &signal)), "", "{} hears {}", id(s), id(other));
        }
    }
}

#[test]
fn noise_prints_nothing() {
    for s in all() {
        assert_eq!(text(&run(&mut *decoder(s), &noise(120.0, &mut Rng(5)))), "", "{}", id(s));
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn hours_of_noise_print_almost_nothing() {
    for s in all() {
        let began = std::time::Instant::now();
        let mut fits: Vec<f32> = Vec::new();
        let mut engine = Olivia::new(s);
        let factor = (RATE as f32 / s.rate()) as usize;
        let mut decimator = crate::filter::Decimator::new(RATE as f32, factor, s.width_hz / 2.0 + REACH_HZ + 20.0);
        let (mut slow, mut chars, mut rng) = (Vec::new(), Vec::new(), Rng(8));
        for _ in 0..2 * 3600 {
            slow.clear();
            decimator.push(&noise(1.0, &mut rng), &mut slow);
            engine.feed(&slow, &mut chars);
            fits.push(engine.looks.iter().map(|l| l.fit).fold(0.0, f32::max));
        }
        fits.sort_by(f32::total_cmp);
        println!(
            "{}: {} characters in 2 hours of noise; best fit of a second {:.3} usually, {:.3} at most; limits {:?}; {:.2} s of work",
            id(s),
            chars.len(),
            fits[3600],
            fits[7199],
            engine.limits,
            began.elapsed().as_secs_f32()
        );
    }
}

#[test]
#[ignore = "slow; run with --release --ignored --nocapture"]
fn error_rate_against_noise() {
    let sent = CALL.repeat(5);
    for s in all() {
        for below in [3.0, 2.0, 1.0, 0.0, -1.0, -3.0, -6.0] {
            let snr = good_at(s) - below;
            let rate = |fading, seed| error_rate(&sent, &text(&on_air(s, &sent, 11.0, snr, fading, seed)));
            let (steady, slow, fast) = (rate(None, 2), rate(Some(0.1), 3), rate(Some(1.0), 4));
            println!("{} {snr:>5} dB: steady {steady:.3}, slow fading {slow:.3}, fast fading {fast:.3}", id(s));
        }
    }
}
