//! The listening chain, heard through whole receivers.

mod common;

use common::*;
use cq_dsp::{AudioTap, Channel};
use cq_proto::{Clarity, Iq, Mode, RxSpec};
use std::f64::consts::TAU;

const RATE: u32 = 250_000;

fn listen(iq: &[Iq], spec: RxSpec) -> Vec<f32> {
    let mut channel = Channel::new(RATE, CENTER, spec).expect("a good receiver");
    let mut out = Vec::new();
    for b in blocks(RATE, iq) {
        channel.process(&b, &mut out);
    }
    out
}

fn noise(seconds: f64, amplitude: f64, seed: u64) -> Vec<Iq> {
    let mut noise = Noise(seed);
    (0..(seconds * f64::from(RATE)) as usize).map(|_| noise.iq(amplitude)).collect()
}

/// Voice-like sound: a gliding buzz in syllables, silent during `pause`.
fn voice(seconds: f64, amplitude: f64, pause: std::ops::Range<f64>) -> Vec<Iq> {
    let mut sum = vec![Iq::default(); (seconds * f64::from(RATE)) as usize];
    for h in 3..18 {
        let part = signal(RATE, seconds, |t| {
            let syllable = if pause.contains(&t) { 0.0 } else { (TAU * 1.7 * t).sin().max(0.0) };
            let turns = 140.0 * t - 14.0 / (TAU * 0.6) * (TAU * 0.6 * t).cos();
            (amplitude * syllable / f64::from(h), f64::from(h) * turns)
        });
        add(&mut sum, &part);
    }
    sum
}

fn spec(clarity: Clarity) -> RxSpec {
    RxSpec { clarity, ..RxSpec::new(CENTER, Mode::Usb) }
}

fn part(x: &[f32], from_s: f64, to_s: f64) -> &[f32] {
    &x[(from_s * 12_000.0) as usize..(to_s * 12_000.0) as usize]
}

#[test]
fn noise_goes_down_but_never_away() {
    let mut iq = noise(8.0, 0.03, 5);
    add(&mut iq, &voice(8.0, 0.1, 4.0..6.0));
    let raw = listen(&iq, spec(Clarity::RAW));
    let clean = listen(&iq, spec(Clarity { noise: 100, ..Clarity::RAW }));
    let gap = |x: &[f32]| to_db(rms(part(x, 4.5, 5.3)));
    let loud = |x: &[f32]| to_db(rms(part(x, 2.0, 4.0)));
    let drop = gap(&raw) - gap(&clean);
    assert!((6.0..13.0).contains(&drop), "noise went down by {drop} dB");
    let voice_change = loud(&raw) - loud(&clean);
    assert!(voice_change.abs() < 2.5, "the voice changed by {voice_change} dB");
}

#[test]
fn whistles_go_but_not_in_morse() {
    let mut iq = noise(6.0, 0.01, 9);
    add(&mut iq, &voice(6.0, 0.05, 9.0..9.0));
    add(&mut iq, &tone(RATE, 6.0, CENTER + 1333.3, 0.05));
    let on = Clarity { whistle: true, ..Clarity::RAW };
    let level = |x: &[f32], hz| to_db(fit(part(x, 4.0, 5.8), 12_000.0, hz).0 / rms(part(x, 4.0, 5.8)));
    let (raw, clean) = (level(&listen(&iq, spec(Clarity::RAW)), 1333.3), level(&listen(&iq, spec(on)), 1333.3));
    assert!(raw - clean > 20.0, "only {} dB down", raw - clean);

    let morse = RxSpec { clarity: on, ..RxSpec::new(CENTER + 1333.3, Mode::Cw) };
    assert!(level(&listen(&iq, morse), 500.0) > -1.0);
}

#[test]
fn speech_alone_is_not_taken_for_a_whistle() {
    let mut iq = noise(6.0, 0.01, 9);
    add(&mut iq, &voice(6.0, 0.05, 9.0..9.0));
    let raw = listen(&iq, spec(Clarity::RAW));
    let filtered = listen(&iq, spec(Clarity { whistle: true, ..Clarity::RAW }));
    let change: Vec<f32> = raw.iter().zip(&filtered).map(|(a, b)| a - b).collect();
    assert!(to_db(rms(&change) / rms(&raw)) < -30.0);
}

#[test]
fn level_control_brings_stations_together_but_leaves_noise_quiet() {
    let loudness = |amplitude: f64| {
        let mut iq = noise(5.0, 0.001, 11);
        add(&mut iq, &voice(5.0, amplitude, 9.0..9.0));
        to_db(rms(part(&listen(&iq, spec(Clarity::RAW)), 2.0, 4.8)))
    };
    let (weak, strong) = (loudness(0.005), loudness(0.5));
    assert!((weak - strong).abs() < 4.0, "weak {weak} dB, strong {strong} dB");
    let empty = to_db(rms(part(&listen(&noise(5.0, 0.001, 11), spec(Clarity::RAW)), 2.0, 4.8)));
    assert!((-42.0..-30.0).contains(&empty), "noise alone at {empty} dB");
}

#[test]
fn a_sudden_loud_station_stays_below_full_scale() {
    let mut iq = noise(3.0, 0.0001, 13);
    let start = 400_000;
    add(&mut iq[start..], &tone(RATE, 1.0, CENTER + 1000.0, 1.0));
    let out = listen(&iq, spec(Clarity { noise: 50, tone: 100, level: 100, whistle: true }));
    assert!(out.iter().all(|x| x.abs() < 0.99));
}

#[test]
fn quiet_gaps_silences_only_the_gaps() {
    let mut iq = noise(8.0, 0.03, 15);
    add(&mut iq, &voice(8.0, 0.1, 3.0..6.0));
    let out = listen(&iq, RxSpec { quiet_gaps: true, ..spec(Clarity::RAW) });
    assert_eq!(rms(part(&out, 4.3, 5.9)), 0.0, "the gap should be silent");
    let open = listen(&iq, spec(Clarity::RAW));
    // From the second syllable on, nothing may be cut off, pauses between words included.
    assert_eq!(part(&out, 1.0, 2.9), part(&open, 1.0, 2.9));
    assert_eq!(part(&out, 7.0, 7.9), part(&open, 7.0, 7.9));
}

#[test]
fn quiet_gaps_ignores_pure_noise_and_lone_whistles() {
    let mut iq = noise(6.0, 0.03, 21);
    add(&mut iq, &tone(RATE, 6.0, CENTER + 1500.0, 0.02));
    let out = listen(&iq, RxSpec { quiet_gaps: true, ..spec(Clarity::RAW) });
    let heard = out.iter().filter(|x| **x != 0.0).count();
    assert_eq!(heard, 0, "{heard} samples of noise came through");
}

/// A radio whose clock is slow gets a quarter of a second of silence now and then.
#[test]
fn a_moment_without_any_signal_opens_nothing_and_changes_no_level() {
    let put_in = |iq: &mut [Iq]| iq[(4.0 * f64::from(RATE)) as usize..][..RATE as usize / 4].fill(Iq::default());
    for seed in 31..36 {
        let mut iq = noise(7.0, 0.03, seed);
        put_in(&mut iq);
        for mode in [Mode::Usb, Mode::Am, Mode::Fm] {
            let out = listen(&iq, RxSpec { quiet_gaps: true, ..RxSpec::new(CENTER, mode) });
            let heard = out.iter().filter(|x| **x != 0.0).count();
            assert_eq!(heard, 0, "{mode:?}: {heard} samples of noise came through");
        }
    }
    let mut iq = noise(8.0, 0.01, 40);
    add(&mut iq, &voice(8.0, 0.1, 9.0..9.0));
    let whole = listen(&iq, spec(GENTLE));
    put_in(&mut iq);
    let out = listen(&iq, spec(GENTLE));
    assert!(out.iter().all(|x| x.is_finite()));
    for from in [4.4, 4.9, 5.9] {
        let change = to_db(rms(part(&out, from, from + 0.5)) / rms(part(&whole, from, from + 0.5)));
        println!("{from} s: {change:.2} dB");
        assert!(change.abs() < 1.5, "{change:.1} dB louder after {from} s");
    }
}

#[test]
fn fm_goes_silent_when_the_carrier_goes() {
    let mut iq = noise(3.0, 0.02, 17);
    let talk = signal(RATE, 1.5, |t| (0.2, 20_000.0 * t - 2.5 / TAU * (TAU * 1000.0 * t).cos()));
    add(&mut iq, &talk);
    let out = listen(&iq, RxSpec::new(CENTER + 20_000.0, Mode::Fm));
    assert!(rms(part(&out, 0.5, 1.4)) > 0.1);
    assert_eq!(rms(part(&out, 1.7, 2.9)), 0.0);
    let burst = part(&out, 1.45, 1.7).iter().fold(0.0_f32, |a, b| a.max(b.abs()));
    assert!(burst < 0.99);
}

// ---------- the level control ----------

/// Enough for one voice, and quick to make.
const NARROW: u32 = 50_000;
const GENTLE: Clarity = Clarity { noise: 30, tone: 18, level: 27, whistle: true };
const CLEAR: Clarity = Clarity { noise: 60, tone: 36, level: 54, whistle: true };
const STRONG: Clarity = Clarity { noise: 90, tone: 54, level: 81, whistle: true };

fn hear(iq: &[Iq], spec: RxSpec) -> Vec<f32> {
    let mut channel = Channel::new(NARROW, CENTER, spec).expect("a good receiver");
    let mut out = Vec::new();
    for b in blocks(NARROW, iq) {
        channel.process(&b, &mut out);
    }
    out
}

fn hiss(seconds: f64, amplitude: f64, seed: u64) -> Vec<Iq> {
    let mut noise = Noise(seed);
    (0..(seconds * f64::from(NARROW)) as usize).map(|_| noise.iq(amplitude)).collect()
}

/// How far the mouth is open: four syllables a second, some stressed, with gaps between.
fn mouth(t: f64) -> f64 {
    const STRESS: [f64; 7] = [1.0, 0.7, 0.45, 0.9, 0.55, 1.0, 0.35];
    let (n, part) = ((t * 4.0) as usize, (t * 4.0).fract() / 0.75);
    if part < 1.0 { (part * TAU / 2.0).sin().powf(0.7) * STRESS[n % 7] } else { 0.0 }
}

/// Speech-like sound: a gliding pitch, its harmonics shaped by two resonances, and syllables.
fn talk(seconds: f64, amplitude: f64, pitch: f64, says: impl Fn(f64) -> bool) -> Vec<Iq> {
    let mut sum = vec![Iq::default(); (seconds * f64::from(NARROW)) as usize];
    for h in (300.0 / pitch).ceil() as u32..(2500.0 / pitch) as u32 {
        let hz = f64::from(h) * pitch;
        let near = |middle: f64, width: f64| 1.0 / (1.0 + ((hz - middle) / width).powi(2));
        let size = amplitude * (near(600.0, 250.0) + 0.4 * near(1600.0, 300.0)) * (pitch / 140.0).sqrt();
        let part = signal(NARROW, seconds, |t| {
            let turns = pitch * (t - 0.1 / (TAU * 0.6) * (TAU * 0.6 * t).cos());
            (if says(t) { size * mouth(t) } else { 0.0 }, f64::from(h) * turns)
        });
        add(&mut sum, &part);
    }
    sum
}

fn at(x: &[f32], from_s: f64, to_s: f64) -> f64 {
    to_db(rms(part(x, from_s, to_s)))
}

/// Moments of 50 ms in which a syllable sounds from start to end.
fn spoken(from_s: f64, to_s: f64) -> impl Iterator<Item = f64> {
    let count = ((to_s - from_s) / 0.05).round() as usize;
    (0..count).map(move |i| from_s + 0.05 * i as f64).filter(|t| mouth(t + 0.005) > 0.2 && mouth(t + 0.045) > 0.2)
}

#[test]
fn a_crash_of_static_does_not_silence_the_voice() {
    for (seconds, louder_db, back_after, clarity) in [
        (0.005, 20.0, 0.3, Clarity::RAW),
        (0.005, 20.0, 0.3, GENTLE),
        (0.02, 30.0, 0.5, GENTLE),
        (0.02, 30.0, 0.5, STRONG),
    ] {
        let mut iq = hiss(8.0, 0.006, 3);
        add(&mut iq, &talk(8.0, 0.05, 120.0, |_| true));
        let calm = hear(&iq, spec(clarity));
        // Noise over the whole band, this much above the voice within its own 2.7 kHz.
        let size = 0.05 * 10.0_f64.powf(louder_db / 20.0) * (50.0_f64 / 2.7).sqrt() * 0.6;
        add(&mut iq[(4.02 * f64::from(NARROW)) as usize..], &hiss(seconds, size, 9));
        let struck = hear(&iq, spec(clarity));
        for t in spoken(4.0 + back_after, 7.0) {
            let change = at(&struck, t, t + 0.05) - at(&calm, t, t + 0.05);
            assert!(change.abs() < 3.0, "{seconds} s, {louder_db} dB: off by {change:.1} dB at {t:.2} s");
        }
        let most = |x: &[f32]| x.iter().fold(0.0_f32, |a, b| a.max(b.abs()));
        let (crash, voice) = (most(part(&struck, 4.0, 4.1)), most(part(&calm, 1.0, 7.0)));
        assert!(crash < 1.3 * voice, "the crash peaks at {crash}, the voice at {voice}");
    }
}

#[test]
fn a_weak_voice_keeps_its_loudness_among_crashes() {
    let mut iq = hiss(16.0, 0.004, 3);
    add(&mut iq, &talk(16.0, 0.003, 120.0, |_| true));
    let calm = hear(&iq, spec(GENTLE));
    for i in 0..22 {
        let from = (2.0 + 0.61 * f64::from(i)) * f64::from(NARROW);
        add(&mut iq[from as usize..], &hiss(0.01, 0.08, 100 + i as u64));
    }
    let struck = hear(&iq, spec(GENTLE));
    let mut change: Vec<f64> = spoken(3.0, 15.0).map(|t| at(&struck, t, t + 0.05) - at(&calm, t, t + 0.05)).collect();
    change.sort_by(f64::total_cmp);
    let (tenth, half) = (change[change.len() / 10], change[change.len() / 2]);
    assert!(half.abs() < 0.5 && tenth > -1.5, "half the time off by {half:.1} dB, a tenth by {tenth:.1} dB");
}

#[test]
fn a_far_weaker_answer_is_heard_within_a_second() {
    for gap in [0.0, 0.4] {
        for clarity in [Clarity::RAW, GENTLE, STRONG] {
            let mut iq = hiss(12.0, 0.0008, 3);
            add(&mut iq, &talk(12.0, 0.3, 110.0, |t| t < 5.0 - gap));
            add(&mut iq, &talk(12.0, 0.3 * 10.0_f64.powf(-30.0 / 20.0), 180.0, |t| t >= 5.0));
            let out = hear(&iq, spec(clarity));
            // The stresses repeat every 1.75 s.
            for later in [6.0, 6.25, 6.5, 7.0] {
                let short = at(&out, later, later + 0.25) - at(&out, later + 3.5, later + 3.75);
                assert!(short.abs() < 6.0, "gap {gap}: {short:.1} dB at {later} s");
            }
        }
    }
}

#[test]
fn voices_are_as_loud_as_they_were_and_pauses_quieter() {
    // Measured before the level control had two parts: voice and pause at each strength.
    for (amplitude, clarity, voice_before, pause_before, calmer) in [
        (0.0015, Clarity::RAW, -28.0, -33.1, -0.5),
        (0.0015, GENTLE, -26.1, -33.0, -0.5),
        (0.0015, STRONG, -21.6, -32.1, -0.5),
        (0.003, GENTLE, -21.6, -33.0, -0.5),
        (0.003, STRONG, -20.9, -32.7, 3.0),
        (0.006, CLEAR, -20.9, -34.4, 4.0),
        (0.006, STRONG, -20.6, -34.2, 6.0),
        (0.02, CLEAR, -20.7, -41.5, 6.0),
    ] {
        let mut iq = hiss(15.0, 0.004, 3);
        add(&mut iq, &talk(15.0, amplitude, 120.0, |t| t % 5.0 < 3.0));
        let out = hear(&iq, spec(clarity));
        let mean = |from: f64, to: f64| {
            let both: f64 = [5.0, 10.0].iter().map(|s| rms(part(&out, s + from, s + to)).powi(2)).sum();
            to_db((both / 2.0).sqrt())
        };
        let (voice, pause) = (mean(0.0, 3.0), mean(3.2, 4.9));
        assert!((voice - voice_before).abs() < 1.0, "{amplitude} {clarity:?}: voice at {voice:.1} dB");
        assert!(pause < pause_before - calmer, "{amplitude} {clarity:?}: pause at {pause:.1} dB");
    }
}

#[test]
fn the_level_does_not_pump_with_the_syllables() {
    let mut iq = hiss(10.0, 0.0004, 3);
    add(&mut iq, &talk(10.0, 0.05, 120.0, |_| true));
    let out = hear(&iq, spec(Clarity { level: 80, ..Clarity::RAW }));
    let mut tap = AudioTap::new(NARROW, CENTER, spec(Clarity::RAW), 12_000).expect("in band");
    let mut plain = Vec::new();
    for b in blocks(NARROW, &iq) {
        tap.process(&b, &mut plain);
    }
    // The receiver starts later by its longer delay, but both leave that out.
    let gain: Vec<f64> = spoken(3.0, 9.0).map(|t| at(&out, t, t + 0.05) - at(&plain, t, t + 0.05)).collect();
    let (low, high) = gain.iter().fold((f64::MAX, f64::MIN), |(l, h), g| (l.min(*g), h.max(*g)));
    assert!(high - low < 2.5, "the gain moves between {low:.1} and {high:.1} dB");
}

#[test]
fn a_real_change_of_noise_is_believed_within_seconds() {
    let mut iq = hiss(10.0, 0.0005, 3);
    add(&mut iq[4 * NARROW as usize..], &hiss(6.0, 0.005, 5));
    let out = hear(&iq, spec(Clarity::RAW));
    let (before, after) = (at(&out, 2.0, 4.0), at(&out, 7.0, 9.5));
    assert!((after - before).abs() < 1.5, "noise at {before:.1} dB, then {after:.1} dB");
}

#[test]
fn a_weak_fm_carrier_does_not_roar_between_words() {
    let quiet = |carrier_db: f64| {
        let noise = 0.2 * 10.0_f64.powf(-carrier_db / 20.0) * (50.0_f64 / 12.0).sqrt();
        let mut iq = hiss(12.0, noise, 3);
        let voice = talk(12.0, 600.0 * 1.4 / f64::from(NARROW), 120.0, |t| t % 4.0 < 2.0);
        let mut turns = 0.0;
        for (z, v) in iq.iter_mut().zip(voice) {
            turns = (turns + f64::from(v.re)).fract();
            let (sin, cos) = (TAU * turns).sin_cos();
            *z += Iq::new((0.2 * cos) as f32, (0.2 * sin) as f32);
        }
        let fm = RxSpec { quiet_gaps: false, clarity: GENTLE, ..RxSpec::new(CENTER, Mode::Fm) };
        let out = hear(&iq, fm);
        (at(&out, 8.0, 10.0), at(&out, 10.3, 11.8))
    };
    for (carrier_db, pause_before) in [(7.0, -23.8), (10.0, -26.4), (15.0, -31.6)] {
        let (voice, pause) = quiet(carrier_db);
        assert!((-22.0..-19.0).contains(&voice), "carrier {carrier_db} dB: voice at {voice:.1} dB");
        assert!(pause < pause_before - 4.0, "carrier {carrier_db} dB: pause at {pause:.1} dB");
    }
}
