//! Single-sideband voices as the caller sees them: one look a second.

mod common;

use common::*;
use cq_dsp::{Channelizer, Finder};
use cq_proto::{Epoch, Iq, Mode, Signal};
use std::{collections::BTreeMap, f64::consts::TAU};

const RATE: u32 = 250_000;

/// The list after each second.
fn looks(epoch: Epoch, iq: &[Iq]) -> Vec<Vec<Signal>> {
    let mut channelizer = Channelizer::new(epoch).expect("a good rate");
    let mut finder = Finder::new(epoch);
    let mut blocks = Vec::new();
    iq.chunks(epoch.rate as usize)
        .enumerate()
        .map(|(second, part)| {
            channelizer.push(second as u64 * u64::from(epoch.rate), part, &mut blocks);
            blocks.drain(..).for_each(|b| finder.push(&b));
            finder.signals()
        })
        .collect()
}

/// Somebody talking around a pitch of `pitch` Hz between two moments. The dial is
/// `offset` from the center.
struct Talker {
    offset: f64,
    pitch: f64,
    upper: bool,
    from_s: f64,
    to_s: f64,
}

const TALKER: Talker = Talker { offset: 0.0, pitch: 130.0, upper: false, from_s: 0.0, to_s: 1e9 };

impl Talker {
    fn add_to(&self, iq: &mut [Iq]) {
        // Worked out at a tenth of the rate, with straight lines between.
        const STEP: usize = 10;
        let sound: Vec<Iq> =
            (0..iq.len() / STEP + 2).map(|n| self.sound(n as f64 * STEP as f64 / f64::from(RATE))).collect();
        for (n, sample) in iq.iter_mut().enumerate() {
            let (i, part) = (n / STEP, (n % STEP) as f32 / STEP as f32);
            let (sin, cos) = (TAU * (self.offset * n as f64 / f64::from(RATE)).fract()).sin_cos();
            *sample += (sound[i] + (sound[i + 1] - sound[i]) * part) * Iq::new(cos as f32, sin as f32);
        }
    }

    /// What is said, with the dial at zero.
    fn sound(&self, t: f64) -> Iq {
        let syllable = (TAU * 1.7 * t).sin().max(0.0) * (0.6 + 0.4 * (TAU * 0.23 * t).cos());
        if syllable == 0.0 || !(self.from_s..self.to_s).contains(&t) {
            return Iq::default();
        }
        let side = if self.upper { 1.0 } else { -1.0 };
        let turns = side * self.pitch * (t - 0.15 / (TAU * 0.6) * (TAU * 0.6 * t).cos());
        // Two formants that wander, so no harmonic is always the strongest.
        let formant = |hz: f64, middle: f64, width: f64| (-((hz - middle) / width).powi(2)).exp();
        let harmonics = 2..=(2600.0 / self.pitch) as u32;
        harmonics
            .map(|h| {
                let hz = f64::from(h) * self.pitch;
                let shape = formant(hz, 500.0 + 200.0 * (TAU * 0.9 * t).sin(), 250.0)
                    + 0.5 * formant(hz, 1600.0 + 500.0 * (TAU * 0.7 * t).cos(), 400.0);
                let (sin, cos) = (TAU * (f64::from(h) * turns).fract()).sin_cos();
                let size = 0.004 * syllable * shape;
                Iq::new((size * cos) as f32, (size * sin) as f32)
            })
            .sum()
    }
}

fn band(seconds: f64, talkers: &[Talker]) -> Vec<Iq> {
    let mut noise = Noise(77);
    let mut iq: Vec<Iq> = (0..(seconds * f64::from(RATE)) as usize).map(|_| noise.iq(0.01)).collect();
    talkers.iter().for_each(|t| t.add_to(&mut iq));
    iq
}

fn at(center_hz: f64) -> Epoch {
    Epoch { id: 1, center_hz, rate: RATE, started_ms: 0 }
}

/// In how many looks each dial was listed, in Hz.
fn dials(looks: &[Vec<Signal>], mode: Mode) -> BTreeMap<i64, usize> {
    let mut dials = BTreeMap::new();
    for s in looks.iter().flatten().filter(|s| s.mode == Some(mode)) {
        *dials.entry(s.freq_hz.round() as i64).or_default() += 1;
    }
    dials
}

#[test]
fn a_dial_is_right_and_stays_put_wherever_it_is() {
    // On a whole kilohertz, on a half, and where only the pitch can tell.
    let talkers = [(-60_000.0, 110.0), (-20_500.0, 150.0), (30_300.0, 125.0), (60_850.0, 190.0)]
        .map(|(offset, pitch)| Talker { offset, pitch, ..TALKER });
    let looks = looks(at(7_220_000.0), &band(16.0, &talkers));
    let found = dials(&looks[8..], Mode::Lsb);
    println!("{found:?}");
    assert_eq!(found, BTreeMap::from([(7_160_000, 8), (7_199_500, 8), (7_250_300, 8), (7_280_850, 8)]));
}

#[test]
fn upper_sideband_works_the_same_way() {
    let talkers =
        [(-20_000.0, 120.0), (30_300.0, 140.0)].map(|(offset, pitch)| Talker { offset, pitch, upper: true, ..TALKER });
    let looks = looks(at(14_250_000.0), &band(14.0, &talkers));
    assert_eq!(dials(&looks[8..], Mode::Usb), BTreeMap::from([(14_230_000, 6), (14_280_300, 6)]));
}

#[test]
fn a_pause_keeps_its_place_and_an_end_does_not() {
    let first = Talker { offset: -30_000.0, to_s: 14.0, ..TALKER };
    let again = Talker { from_s: 24.0, to_s: 34.0, ..first };
    let looks = looks(at(7_220_000.0), &band(60.0, &[first, again]));
    let on: Vec<bool> = looks.iter().map(|l| l.iter().any(|s| s.freq_hz == 7_190_000.0)).collect();
    println!("{on:?}");
    assert!(on[6..38].iter().all(|on| *on));
    assert!(on[54..].iter().all(|on| !on));
    // While nobody talks it is listed as weak as it is.
    let level = |second: usize| looks[second].iter().map(|s| s.snr_db).fold(0.0, f32::max);
    assert!(level(22) < 2.0 && level(12) > 5.0, "{} {}", level(22), level(12));
}

#[test]
fn somebody_who_moves_is_not_left_behind() {
    let before = Talker { offset: 10_000.0, to_s: 12.0, ..TALKER };
    let after = Talker { offset: 9_000.0, from_s: 12.0, ..TALKER };
    let looks = looks(at(7_220_000.0), &band(36.0, &[before, after]));
    assert_eq!(dials(&looks[8..11], Mode::Lsb), BTreeMap::from([(7_230_000, 3)]));
    assert_eq!(dials(&looks[30..], Mode::Lsb), BTreeMap::from([(7_229_000, 6)]));
    assert!(looks.iter().all(|l| l.len() <= 1));
}

#[test]
fn neighbours_that_touch_are_both_listed() {
    let low = Talker { offset: 10_000.0, pitch: 110.0, ..TALKER };
    let high = Talker { offset: 12_800.0, pitch: 170.0, ..TALKER };
    let looks = looks(at(7_220_000.0), &band(16.0, &[low, high]));
    assert_eq!(dials(&looks[10..], Mode::Lsb), BTreeMap::from([(7_230_000, 6), (7_232_800, 6)]));
}

#[test]
fn hum_that_wanders_and_keyed_tones_are_no_voices() {
    const SECONDS: f64 = 30.0;
    let mut iq = band(SECONDS, &[]);
    // Noise as wide as a voice and always equally strong, but never long in one place.
    let mut random = Noise(5);
    let (mut once, mut twice) = (Iq::default(), Iq::default());
    for (n, sample) in iq.iter_mut().enumerate() {
        let t = n as f64 / f64::from(RATE);
        once += (random.iq(0.25) - once) * 0.02;
        twice += (once - twice) * 0.02;
        let turns = 20_000.0 * t - 900.0 / (TAU * 0.11) * (TAU * 0.11 * t).cos();
        let (sin, cos) = (TAU * turns.fract()).sin_cos();
        *sample += twice * Iq::new(cos as f32, sin as f32);
    }
    let keyed = |t: f64| (if (t * 3.0).fract() < 0.5 { 0.004 } else { 0.0 }, -31_300.0 * t);
    add(&mut iq, &signal(RATE, SECONDS, keyed));
    let found = dials(&looks(at(7_220_000.0), &iq), Mode::Lsb);
    assert_eq!(found, BTreeMap::new());
}

/// Dials in kHz found by hand, from the pitch in the whole recording and longer
/// blocks than the finder has; and how many of 60 looks have to list each.
#[test]
fn voices_in_a_recording_are_listed_where_they_are() {
    const CLEAR: [i64; 12] = [3634, 3664, 3763, 3773, 3785, 3810, 3821, 3842, 3860, 3870, 3963, 3978];
    const NOT_ALWAYS: [i64; 7] = [3615, 3799, 3833, 3865, 3909, 3933, 3943];
    let Some((epoch, iq)) = recording("80m-3750kHz-500k.cs16", 0.0, 60.0) else { return };
    let found = dials(&looks(epoch, &iq), Mode::Lsb);
    println!("{found:?}");
    for khz in CLEAR {
        assert!(found.get(&(khz * 1000)).is_some_and(|n| *n >= 45), "{khz}");
    }
    // Between 3616 and 3620 kHz a hum wanders, which used to be listed all the time.
    let known = |hz: i64| CLEAR.iter().chain(&NOT_ALWAYS).any(|k| k * 1000 == hz);
    let wrong: usize = found.iter().filter(|(hz, _)| !known(**hz)).map(|(_, n)| n).sum();
    assert!(wrong <= 10, "{wrong} wrong of {}", found.values().sum::<usize>());
}

/// The same recording turned around, and in the 20 m band: people there use the
/// upper sideband. What was at 3750 kHz plus some is now at 14250 kHz minus that.
#[test]
fn voices_in_a_recording_turned_around_are_listed_too() {
    let Some((epoch, mut iq)) = recording("80m-3750kHz-500k.cs16", 0.0, 40.0) else { return };
    iq.iter_mut().for_each(|x| x.im = -x.im);
    let found = dials(&looks(Epoch { center_hz: 14_250_000.0, ..epoch }, &iq), Mode::Usb);
    println!("{found:?}");
    for khz in [3664, 3763, 3773, 3785, 3810, 3821, 3842] {
        assert!(found.get(&((18_000 - khz) * 1000)).is_some_and(|n| *n >= 25), "{khz}");
    }
}
