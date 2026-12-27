//! Broadcast FM with two channels, made and measured.

mod common;

use common::*;
use cq_dsp::{Block, Channel, Channelizer};
use cq_proto::{Clarity, Iq, Mode, RxSpec};
use std::{f64::consts::TAU, sync::Arc};

const RATE: u32 = 500_000;
const SOUND: f64 = 48_000.0;

/// What a station sends: left and right as functions of time, with the usual pilot and
/// a full swing of 75 kHz.
fn station(seconds: f64, pilot: f64, sound: impl Fn(f64) -> (f64, f64)) -> Vec<Iq> {
    let mut turns = 0.0;
    let per = 1.0 / f64::from(RATE);
    (0..(seconds / per) as u64)
        .map(|n| {
            // In finer steps than the samples, as the real thing has none.
            for k in 0..2 {
                let t = (n as f64 + f64::from(k) / 2.0) * per;
                let (left, right) = sound(t);
                let tone = (TAU * 19_000.0 * t).sin();
                let double = (TAU * 38_000.0 * t).sin();
                let all = 0.9 * ((left + right) / 2.0 + (left - right) / 2.0 * double) + pilot * tone;
                turns += 75_000.0 * all * per / 2.0;
            }
            let (sin, cos) = (TAU * turns.fract()).sin_cos();
            Iq::new(0.3 * cos as f32, 0.3 * sin as f32)
        })
        .collect()
}

fn spec(stereo: bool) -> RxSpec {
    RxSpec { stereo, ..RxSpec::new(CENTER, Mode::Wfm) }
}

/// The middle and the difference, or an empty one if there never was any.
fn hear(blocks: &[Arc<Block>], spec: RxSpec) -> (Vec<f32>, Vec<f32>) {
    let mut channel = Channel::new(RATE, CENTER, spec).expect("a good receiver");
    let (mut middle, mut side) = (Vec::new(), Vec::new());
    for b in blocks {
        let before = side.len();
        channel.process_both(b, &mut middle, &mut side);
        assert!(side.len() == before || side.len() - before <= 960);
        if side.len() > before || !side.is_empty() {
            side.resize(middle.len(), 0.0);
        }
    }
    (middle, side)
}

/// The same with what came before the second channel filled up.
fn ears(blocks: &[Arc<Block>], spec: RxSpec) -> (Vec<f32>, Vec<f32>) {
    let mut channel = Channel::new(RATE, CENTER, spec).expect("a good receiver");
    let (mut left, mut right, mut middle, mut side) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for b in blocks {
        middle.clear();
        side.clear();
        channel.process_both(b, &mut middle, &mut side);
        side.resize(middle.len(), 0.0);
        left.extend(middle.iter().zip(&side).map(|(m, s)| m + s));
        right.extend(middle.iter().zip(&side).map(|(m, s)| m - s));
    }
    (left, right)
}

fn late(x: &[f32]) -> &[f32] {
    &x[x.len() - 24_000..]
}

fn noisy(mut iq: Vec<Iq>, amplitude: f64) -> Vec<Iq> {
    let mut noise = Noise(11);
    iq.iter_mut().for_each(|z| *z += noise.iq(amplitude));
    iq
}

#[test]
fn left_stays_left() {
    // How loud pre-emphasis lets them be.
    for (hz, loud) in [(100.0, 0.6), (1000.0, 0.55), (10_000.0, 0.2)] {
        let tone = |t: f64| loud * (TAU * hz * t).sin();
        let (left, right) = ears(&blocks(RATE, &station(1.6, 0.1, |t| (tone(t), 0.0))), spec(true));
        let apart = to_db(fit(late(&left), SOUND, hz).0 / fit(late(&right), SOUND, hz).0);
        println!("{hz} Hz: {apart:.1} dB apart");
        assert!(apart > 35.0, "{hz} Hz: {apart} dB");
    }
    let iq = station(1.6, 0.1, |t| (0.0, 0.5 * (TAU * 1000.0 * t).sin()));
    let (left, right) = ears(&blocks(RATE, &iq), spec(true));
    assert!(to_db(fit(late(&right), SOUND, 1000.0).0 / fit(late(&left), SOUND, 1000.0).0) > 35.0);
}

#[test]
fn the_middle_is_the_same_with_and_without_it() {
    let sound = |t: f64| (0.4 * (TAU * 700.0 * t).sin(), 0.3 * (TAU * 1300.0 * t).sin());
    let iq = blocks(RATE, &noisy(station(1.6, 0.1, sound), 0.01));
    for clarity in [Clarity::RAW, Clarity { noise: 60, tone: 36, level: 54, whistle: true }] {
        let (one, none) = hear(&iq, RxSpec { clarity, ..spec(false) });
        let (middle, side) = hear(&iq, RxSpec { clarity, ..spec(true) });
        assert!(none.is_empty());
        assert!(rms(late(&side)) > 0.03, "{}", rms(late(&side)));
        let apart: Vec<f32> = one.iter().zip(&middle).map(|(a, b)| a - b).collect();
        // Only where a side is loud enough to be held down may it differ.
        let off = to_db(rms(&apart) / rms(&one));
        assert!(off < -40.0, "{off} dB");
    }
}

#[test]
fn a_station_in_mono_and_plain_noise_have_no_second_channel() {
    let tone = |t: f64| 0.6 * (TAU * 900.0 * t).sin();
    let mono = blocks(RATE, &station(1.0, 0.0, |t| (tone(t), tone(t))));
    assert!(hear(&mono, spec(true)).1.is_empty());
    let nothing = blocks(RATE, &noisy(vec![Iq::default(); RATE as usize * 2], 0.1));
    assert!(hear(&nothing, spec(true)).1.is_empty());
}

#[test]
fn the_news_is_sent_once_and_music_after_it_twice() {
    // A pilot all along, but both sides differ only from one second to two and from 13 on.
    let iq = station(14.5, 0.1, |t| {
        let (voice, music) = (0.4 * (TAU * 500.0 * t).sin(), 0.2 * (TAU * 900.0 * t).sin());
        if (1.0..2.0).contains(&t) || t > 13.0 { (voice + music, voice - music) } else { (voice, voice) }
    });
    let mut channel = Channel::new(RATE, CENTER, spec(true)).expect("a good receiver");
    let two: Vec<bool> = blocks(RATE, &noisy(iq, 0.001))
        .iter()
        .map(|b| {
            let mut side = Vec::new();
            channel.process_both(b, &mut Vec::new(), &mut side);
            !side.is_empty()
        })
        .collect();
    let at = |s: f64| two[(s * 50.0) as usize];
    assert!(!at(0.9) && at(1.3) && at(5.0) && at(11.5) && !at(12.8) && at(13.4) && at(14.4));
}

/// Hiss in one ear, in dB against the loudest there can be, and how much of the
/// difference is left, for noise of this size beside a carrier of 0.3.
fn weak(noise: f64) -> (f64, f64, f64) {
    // The second channel is there first, and then nothing covers its hiss.
    let quiet = |t: f64| (if t < 0.7 { 0.6 * (TAU * 1000.0 * t).sin() } else { 0.0 }, 0.0);
    let quiet = blocks(RATE, &noisy(station(1.6, 0.1, quiet), noise));
    let one = to_db(rms(late(&hear(&quiet, spec(false)).0)));
    let ear = to_db(rms(late(&ears(&quiet, spec(true)).0)));
    let loud = blocks(RATE, &noisy(station(1.6, 0.1, |t| (0.6 * (TAU * 1000.0 * t).sin(), 0.0)), noise));
    let (left, right) = ears(&loud, spec(true));
    let (l, r) = (fit(late(&left), SOUND, 1000.0).0, fit(late(&right), SOUND, 1000.0).0);
    (one, ear, to_db(l / r))
}

#[test]
fn weak_stations_go_back_to_mono_and_never_hiss_more() {
    let mut before = f64::INFINITY;
    // From a carrier 48 dB above the noise in its channel down to 6.
    for noise in [0.002, 0.008, 0.016, 0.03, 0.06, 0.25] {
        let (one, ear, apart) = weak(noise);
        println!("noise {noise}: hiss {one:.1} dB in mono, {ear:.1} dB in stereo, {apart:.1} dB apart");
        // As much more than mono as nobody hears, which is 60 dB below a loud voice.
        assert!(ear < one + 1.0 || ear < -58.0, "noise {noise}: {ear} dB instead of {one}");
        assert!(apart < before + 3.0, "the weaker, the closer together");
        before = apart;
    }
    assert!(before < 1.0, "nothing is left: {before} dB");
}

#[test]
fn it_comes_and_goes_without_a_click() {
    // The noise rises until there is no second channel left, and falls again.
    let mut iq = station(5.5, 0.1, |t| (0.3 * (TAU * 300.0 * t).sin(), 0.0));
    let mut noise = Noise(5);
    for (n, z) in iq.iter_mut().enumerate() {
        let t = n as f64 / f64::from(RATE);
        *z += noise.iq(if (1.5..3.0).contains(&t) { 0.1 } else { 0.0005 });
    }
    let (_, side) = hear(&blocks(RATE, &iq), spec(true));
    let at = |s: f64| rms(&side[(s * SOUND) as usize..][..4800]);
    assert!(at(1.3) > 0.05 && at(2.8) < 0.001 && at(5.3) > 0.05, "{} {} {}", at(1.3), at(2.8), at(5.3));
    // While it is quiet a tone of 300 Hz moves slowly; nothing may jump.
    let step = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    let usual = step(&side[(5.0 * SOUND) as usize..]);
    let most = step(&side[..(1.4 * SOUND) as usize]).max(step(&side[(3.2 * SOUND) as usize..]));
    assert!(most < usual * 1.2, "{most} instead of {usual}");
}

#[test]
fn switching_it_and_the_filter_make_no_click() {
    let iq = station(4.0, 0.1, |t| (0.3 * (TAU * 300.0 * t).sin(), 0.0));
    let mut channel = Channel::new(RATE, CENTER, spec(true)).expect("a good receiver");
    let (mut middle, mut side, mut long) = (Vec::new(), Vec::new(), Vec::new());
    for (n, b) in blocks(RATE, &iq).into_iter().enumerate() {
        match n {
            // Another filter, and only for a while one channel.
            90 => channel.set_spec(RxSpec { low_hz: -100_000.0, high_hz: 100_000.0, ..spec(true) }).expect("good"),
            120 => channel.set_spec(RxSpec { low_hz: -100_000.0, high_hz: 100_000.0, ..spec(false) }).expect("good"),
            140 => channel.set_spec(RxSpec { low_hz: -100_000.0, high_hz: 100_000.0, ..spec(true) }).expect("good"),
            _ => {}
        }
        middle.clear();
        side.clear();
        channel.process_both(&b, &mut middle, &mut side);
        if n == 139 {
            assert!(side.is_empty());
        }
        side.resize(middle.len(), 0.0);
        long.extend_from_slice(&side);
    }
    let at = |s: f64| rms(&long[(s * SOUND) as usize..][..1920]);
    assert!(at(1.7) > 0.05 && at(1.9) > 0.8 * at(1.7), "the second channel goes on through another filter");
    assert!(at(3.9) > 0.05);
    let step = |x: &[f32]| x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(step(&long) < step(&long[(3.6 * SOUND) as usize..]) * 1.2);
}

#[test]
fn the_treble_is_cut_as_it_was_raised() {
    // At once, so that both are made as loud as each other.
    let both = |t: f64| 0.2 * ((TAU * 100.0 * t).sin() + (TAU * 5000.0 * t).sin());
    let blocks = blocks(RATE, &station(0.6, 0.0, |t| (both(t), both(t))));
    for us in [50, 75] {
        let mut channel = Channel::new(RATE, CENTER, spec(false)).expect("a good receiver");
        channel.set_treble(us);
        let mut out = Vec::new();
        for b in &blocks {
            channel.process(b, &mut out);
        }
        let level = |hz| fit(&out[out.len() - 9600..], SOUND, hz).0;
        let cut = to_db(level(5000.0) / level(100.0));
        let want = -10.0 * (1.0 + (TAU * 5000.0 * f64::from(us) * 1e-6).powi(2)).log10();
        println!("{us} microseconds: {cut:.1} dB at 5 kHz, wanted {want:.1}");
        assert!((cut - want).abs() < 0.6);
    }
}

#[test]
fn hostile_filters_and_signals_do_no_harm() {
    let wild: Vec<Iq> = (0..RATE as usize / 2)
        .map(|n| match n % 7 {
            0 => Iq::new(f32::NAN, 0.0),
            1 => Iq::new(1e30, -1e30),
            _ => Iq::new(1.0, -1.0),
        })
        .collect();
    // The most a radio can send: what is louder is cut off before it comes here.
    let loud: Vec<Iq> =
        (0..RATE as usize / 2).map(|n| if n * n % 11 < 5 { Iq::new(1.0, -1.0) } else { Iq::new(-1.0, 1.0) }).collect();
    let (wild, loud) = (blocks(RATE, &wild), blocks(RATE, &loud));
    for (low_hz, high_hz) in [(-25.0, 25.0), (-60_000.0, 60_000.0), (0.0, 220_000.0), (-110_000.0, 110_000.0)] {
        let mut channel = Channel::new(RATE, CENTER, RxSpec { low_hz, high_hz, ..spec(true) }).expect("possible");
        let (mut out, mut side) = (Vec::new(), Vec::new());
        for b in &wild {
            channel.process_both(b, &mut out, &mut side);
        }
        assert!(!out.is_empty() && side.len() <= out.len());

        let mut channel = Channel::new(RATE, CENTER, RxSpec { low_hz, high_hz, ..spec(true) }).expect("possible");
        let (mut out, mut side) = (Vec::new(), Vec::new());
        for b in &loud {
            channel.process_both(b, &mut out, &mut side);
        }
        assert!(!out.is_empty() && out.iter().chain(&side).all(|x| x.abs() <= 1.0), "never louder than full scale");
    }
}

#[test]
fn real_stations_are_heard_in_stereo() {
    for (name, stations) in
        [("fm-92400kHz-2000k.cs16", &[92.1e6, 92.5e6, 92.9e6][..]), ("hd-102500kHz-2000k.cs16", &[102.1e6, 102.9e6])]
    {
        let Some((epoch, iq)) = recording(name, 0.0, 3.0) else { return };
        let mut blocks = Vec::new();
        Channelizer::new(epoch).expect("a good rate").push(0, &iq, &mut blocks);
        for hz in stations {
            let spec = RxSpec { stereo: true, ..RxSpec::new(*hz, Mode::Wfm) };
            let mut channel = Channel::new(epoch.rate, epoch.center_hz, spec).expect("in the band");
            let (mut middle, mut side) = (Vec::new(), Vec::new());
            for b in &blocks {
                channel.process_both(b, &mut middle, &mut side);
            }
            // Those that are there have two, and next to them there is only noise.
            let strong = channel.snr_db() > 20.0;
            assert_eq!(side.len() * 10 > middle.len() * 7, strong, "{hz}");
            assert!(strong || side.is_empty(), "{hz}");
            println!(
                "{name} {hz}: {:.0} dB, {} of {} samples in stereo, difference {:.1} dB below the middle",
                channel.snr_db(),
                side.len(),
                middle.len(),
                to_db(rms(&middle) / rms(&side).max(1e-9))
            );
        }
    }
}

/// How long a block of 20 ms takes: `cargo test --release -p cq-dsp --test stereo -- --ignored --nocapture`.
#[test]
#[ignore = "only its numbers matter, on a quiet machine"]
fn what_it_costs() {
    let sound = |t: f64| (0.4 * (TAU * 700.0 * t).sin(), 0.3 * (TAU * 1300.0 * t).sin());
    let blocks = blocks(RATE, &noisy(station(8.0, 0.1, sound), 0.002));
    let all = Clarity { noise: 60, tone: 36, level: 54, whistle: true };
    for (clarity, name) in [(Clarity::RAW, "as received"), (all, "with every aid")] {
        let took = [false, true].map(|stereo| {
            let mut best = f64::INFINITY;
            for _ in 0..3 {
                let mut channel = Channel::new(RATE, CENTER, RxSpec { clarity, ..spec(stereo) }).expect("good");
                let (mut middle, mut side) = (Vec::new(), Vec::new());
                let mut encoder = cq_dsp::adpcm::Encoder::new(0);
                let mut frame = Vec::new();
                let began = std::time::Instant::now();
                for b in &blocks {
                    middle.clear();
                    side.clear();
                    frame.clear();
                    if let Some(at) = channel.process_both(b, &mut middle, &mut side) {
                        encoder.frame(at, &middle, &mut frame);
                        encoder.side(&side, &mut frame);
                    }
                }
                best = best.min(began.elapsed().as_secs_f64() * 1e6 / blocks.len() as f64);
            }
            best
        });
        println!("{name}: {:.0} us a block in mono, {:.0} us in stereo", took[0], took[1]);
    }
    println!("said to cost {} us", cq_dsp::cost_us(&spec(true)));
}
