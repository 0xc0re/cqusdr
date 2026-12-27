//! Filters, demodulators and positions, checked with generated signals.

mod common;

use common::*;
use cq_dsp::{AudioTap, Channel, Channelizer, DspError, IqTap, ShiftedIq};
use cq_proto::{Clarity, Iq, Mode, RxSpec};
use std::f64::consts::TAU;

/// Everything a flat channel puts out, with the position of its first sample.
fn flat(rate: u32, iq: &[Iq], spec: RxSpec, audio_rate: u32) -> (u64, Vec<f32>) {
    let mut tap = AudioTap::new(rate, CENTER, spec, audio_rate).expect("a good receiver");
    let mut out = Vec::new();
    let mut first = None;
    for b in blocks(rate, iq) {
        let at = tap.process(&b, &mut out);
        first = first.or(at.map(|a| a.sample));
    }
    (first.expect("some sound"), out)
}

fn listen(rate: u32, iq: &[Iq], spec: RxSpec) -> Vec<f32> {
    let mut channel = Channel::new(rate, CENTER, spec).expect("a good receiver");
    let mut out = Vec::new();
    for b in blocks(rate, iq) {
        channel.process(&b, &mut out);
    }
    out
}

#[test]
fn frequency_and_position_are_exact_at_every_rate() {
    for rate in [250_000, 500_000, 2_000_000, 2_400_000, 6_000_000, 8_000_000] {
        // Awkward numbers on purpose: nothing falls on a bin.
        let dial = CENTER - f64::from(rate) * 0.31 + 3.37;
        let iq = tone(rate, 0.3, dial + 1234.5, 0.5);
        let (first, audio) = flat(rate, &iq, RxSpec::new(dial, Mode::Usb), 12_000);
        assert_eq!(first, 0);
        let audio = &audio[600..];
        let (size, phase, rest) = fit(audio, 12_000.0, 1234.5);
        assert!((size - 0.5).abs() < 0.005, "{rate}: size {size}");
        assert!(to_db(rest / size) < -60.0, "{rate}: other sound at {} dB", to_db(rest / size));
        // Phase at the first sample tells where in time it really is.
        let want = TAU * ((1234.5 * 600.0 / 12_000.0_f64).fract());
        let error = (phase - want + TAU * 1.5).rem_euclid(TAU) - TAU / 2.0;
        assert!((error / TAU / 1234.5).abs() < 1e-6, "{rate}: {} us late", error / TAU / 1234.5 * 1e6);
        // Drift over the second half against the first gives the frequency error.
        let half = audio.len() / 2;
        let (_, a, _) = fit(&audio[..half], 12_000.0, 1234.5);
        let (_, b, _) = fit(&audio[half..], 12_000.0, 1234.5);
        let moved = b - a - TAU * (1234.5 * half as f64 / 12_000.0);
        let hz = ((moved + TAU / 2.0).rem_euclid(TAU) - TAU / 2.0) / TAU / (half as f64 / 12_000.0);
        assert!(hz.abs() < 0.05, "{rate}: {hz} Hz off");
    }
}

#[test]
fn filter_rejects_neighbors_and_the_other_sideband() {
    let rate = 500_000;
    let dial = CENTER + 40_003.0;
    for (offset, mode) in
        [(3050.0, Mode::Usb), (-150.0, Mode::Usb), (-1500.0, Mode::Usb), (20_000.0, Mode::Usb), (1500.0, Mode::Lsb)]
    {
        let (_, audio) = flat(rate, &tone(rate, 0.3, dial + offset, 1.0), RxSpec::new(dial, mode), 12_000);
        let left = to_db(rms(&audio[600..]) * std::f64::consts::SQRT_2);
        assert!(left < -60.0, "{mode:?} at {offset} Hz: {left} dB");
    }
    // Nor may the far edge of the capture wrap around into a receiver at the other end.
    let edge = CENTER + 249_000.0;
    let spec = RxSpec { low_hz: 100.0, high_hz: 900.0, ..RxSpec::new(edge, Mode::Usb) };
    let (_, audio) = flat(rate, &tone(rate, 0.3, CENTER - 249_500.0, 1.0), spec, 12_000);
    assert!(to_db(rms(&audio[600..])) < -60.0);
}

#[test]
fn passband_is_flat() {
    let rate = 250_000;
    for hz in [300.0, 1000.0, 2600.0] {
        let (_, audio) =
            flat(rate, &tone(rate, 0.3, CENTER - 5000.0 + hz, 1.0), RxSpec::new(CENTER - 5000.0, Mode::Usb), 12_000);
        let (size, _, _) = fit(&audio[600..], 12_000.0, hz);
        assert!(to_db(size).abs() < 0.1, "{hz} Hz: {} dB", to_db(size));
    }
}

#[test]
fn morse_is_heard_at_its_pitch() {
    let rate = 250_000;
    let (_, audio) =
        flat(rate, &tone(rate, 0.4, CENTER + 12_345.6, 0.5), RxSpec::new(CENTER + 12_345.6, Mode::Cw), 12_000);
    let (size, _, rest) = fit(&audio[600..], 12_000.0, 500.0);
    assert!((size - 0.5).abs() < 0.01 && to_db(rest) < -60.0, "{size} {rest}");
}

/// 1 kHz sound on an AM carrier that is slightly off the dial.
fn am(rate: u32, seconds: f64, off_hz: f64) -> Vec<Iq> {
    signal(rate, seconds, |t| (0.2 * (1.0 + 0.5 * (TAU * 1000.0 * t).sin()), (30_000.0 + off_hz) * t))
}

#[test]
fn am_and_locked_am_recover_the_sound() {
    let rate = 250_000;
    for (mode, off) in [(Mode::Am, 0.0), (Mode::Am, 37.0), (Mode::Sam, 0.0), (Mode::Sam, 37.0), (Mode::Sam, -230.0)] {
        let (_, audio) = flat(rate, &am(rate, 1.5, off), RxSpec::new(CENTER + 30_000.0, mode), 12_000);
        let (size, _, rest) = fit(&audio[9_000..], 12_000.0, 1000.0);
        assert!((size - 0.1).abs() < 0.003, "{mode:?} {off}: {size}");
        assert!(to_db(size / rest) > 40.0, "{mode:?} {off}: SNR {} dB", to_db(size / rest));
    }
}

#[test]
fn locked_am_survives_a_vanishing_carrier() {
    // The carrier drops far below the sidebands: envelopes distort badly, a lock doesn't.
    let rate = 250_000;
    let iq = signal(rate, 2.0, |t| {
        let carrier = if t < 1.0 { 1.0 } else { 0.4 };
        (0.2 * (carrier + 0.6 * (TAU * 1000.0 * t).sin()), 30_000.0 * t)
    });
    let quality = |mode| {
        let (_, audio) = flat(rate, &iq, RxSpec::new(CENTER + 30_000.0, mode), 12_000);
        let (size, _, rest) = fit(&audio[15_000..], 12_000.0, 1000.0);
        to_db(size / rest)
    };
    let (locked, envelope) = (quality(Mode::Sam), quality(Mode::Am));
    assert!(locked > 35.0 && envelope < 20.0, "locked {locked} dB, envelope {envelope} dB");
}

#[test]
fn locked_am_falls_back_to_the_envelope() {
    // A carrier jumping about in phase can't be followed; the envelope doesn't care.
    let rate = 250_000;
    let iq = signal(rate, 1.5, |t| {
        (0.2 * (1.0 + 0.5 * (TAU * 1000.0 * t).sin()), 30_000.0 * t + 3.0 * (TAU * 60.0 * t).sin())
    });
    let (_, audio) = flat(rate, &iq, RxSpec::new(CENTER + 30_000.0, Mode::Sam), 12_000);
    let (size, _, rest) = fit(&audio[9_000..], 12_000.0, 1000.0);
    assert!(to_db(size / rest) > 25.0, "SNR {} dB", to_db(size / rest));
}

/// A station whose carrier is a little weaker than all the noise in the passband together.
fn weak_am(rate: u32, seconds: f64, fade: impl Fn(f64) -> f64) -> Vec<Iq> {
    let mut noise = Noise(11);
    let in_passband = (f64::from(rate) / 9000.0).sqrt();
    let mut iq = signal(rate, seconds, |t| (0.2 * (fade(t) + 0.5 * (TAU * 1000.0 * t).sin()), (30_000.0 + 7.0) * t));
    iq.iter_mut().for_each(|z| *z += noise.iq(0.26 * in_passband));
    iq
}

fn weak_quality(iq: &[Iq], mode: Mode) -> f64 {
    let (_, audio) = flat(250_000, iq, RxSpec::new(CENTER + 30_000.0, mode), 12_000);
    let (size, _, rest) = fit(&audio[24_000..], 12_000.0, 1000.0);
    to_db(size / rest)
}

#[test]
fn locked_am_helps_a_weak_station() {
    let iq = weak_am(250_000, 8.0, |_| 1.0);
    let (locked, envelope) = (weak_quality(&iq, Mode::Sam), weak_quality(&iq, Mode::Am));
    assert!(locked > envelope + 1.5, "locked {locked} dB, envelope {envelope} dB");
}

#[test]
fn locked_am_holds_on_through_fades() {
    // Down to a tenth for a moment, twice in three seconds, as shortwave does.
    let iq = weak_am(250_000, 8.0, |t| 1.6 * (TAU * t / 3.0).sin().abs().max(0.1));
    let (locked, envelope) = (weak_quality(&iq, Mode::Sam), weak_quality(&iq, Mode::Am));
    assert!(locked > envelope + 1.5, "locked {locked} dB, envelope {envelope} dB");
}

#[test]
fn noise_alone_is_no_carrier() {
    let mut noise = Noise(5);
    let iq: Vec<Iq> = (0..250_000 * 8).map(|_| noise.iq(0.5)).collect();
    let hear = |mode| flat(250_000, &iq, RxSpec::new(CENTER + 30_000.0, mode), 12_000).1;
    let (locked, envelope) = (hear(Mode::Sam), hear(Mode::Am));
    let rest: Vec<f32> = locked.iter().zip(&envelope).map(|(a, b)| a - b).collect();
    assert!(rms(&rest) < 0.3 * rms(&envelope), "{} of {}", rms(&rest), rms(&envelope));
}

#[test]
fn fm_recovers_the_sound() {
    for (mode, rate, swing, pitch, full) in
        [(Mode::Fm, 250_000, 2500.0, 1000.0, 5000.0), (Mode::Wfm, 250_000, 50_000.0, 3000.0, 75_000.0)]
    {
        let offset = if mode == Mode::Fm { 30_120.0 } else { 0.0 };
        let iq = signal(rate, 0.6, |t| (0.3, offset * t - swing / pitch / TAU * (TAU * pitch * t).cos()));
        let audio_rate = mode.audio_rate();
        let (_, audio) = flat(rate, &iq, RxSpec::new(CENTER + offset, mode), audio_rate);
        let (size, _, rest) = fit(&audio[audio_rate as usize / 5..], f64::from(audio_rate), pitch);
        assert!((size - swing / full).abs() < 0.02, "{mode:?}: {size}");
        assert!(to_db(size / rest) > 40.0, "{mode:?}: SNR {} dB", to_db(size / rest));
    }
}

#[test]
fn noise_adds_up_as_theory_says() {
    // 20 dB in the 2700 Hz passband.
    let rate = 250_000;
    let mut iq = tone(rate, 2.0, CENTER + 21_000.0, 0.1);
    let mut noise = Noise(7);
    let amplitude = 0.1 / 10.0 * (f64::from(rate) / 2700.0).sqrt();
    iq.iter_mut().for_each(|z| *z += noise.iq(amplitude));
    let (_, audio) = flat(rate, &iq, RxSpec::new(CENTER + 20_000.0, Mode::Usb), 12_000);
    let (size, _, rest) = fit(&audio[600..], 12_000.0, 1000.0);
    let snr = to_db(size / std::f64::consts::SQRT_2 / rest);
    assert!((snr - 20.0).abs() < 0.7, "{snr} dB");
}

#[test]
fn block_sizes_do_not_matter() {
    let rate = 250_000;
    let mut iq = tone(rate, 0.4, CENTER + 1000.0, 0.3);
    let mut noise = Noise(3);
    iq.iter_mut().for_each(|z| *z += noise.iq(0.1));
    let whole = blocks(rate, &iq);
    let mut channelizer = Channelizer::new(epoch(rate)).expect("a good rate");
    let (mut parts, mut at, mut size) = (Vec::new(), 0, 1);
    while at < iq.len() {
        let end = (at + size).min(iq.len());
        channelizer.push(at as u64, &iq[at..end], &mut parts);
        (at, size) = (end, size * 7 % 9973 + 1);
    }
    assert_eq!(whole.len(), parts.len());
    let mut taps = [(); 2].map(|()| AudioTap::new(rate, CENTER, RxSpec::new(CENTER, Mode::Usb), 12_000).expect("good"));
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for (x, y) in whole.iter().zip(&parts) {
        assert_eq!(taps[0].process(x, &mut a), taps[1].process(y, &mut b));
    }
    assert_eq!(a, b);
}

#[test]
fn positions_follow_each_other_and_survive_a_jump() {
    let rate = 500_000;
    let iq = tone(rate, 0.3, CENTER + 1000.0, 0.3);
    let mut channelizer = Channelizer::new(epoch(rate)).expect("a good rate");
    let mut got = Vec::new();
    channelizer.push(0, &iq, &mut got);
    channelizer.push(9_000_001, &iq, &mut got);
    let mut channel = Channel::new(rate, CENTER, RxSpec::new(CENTER, Mode::Usb)).expect("good");
    let mut spots = Vec::new();
    for b in &got {
        let mut out = Vec::new();
        if let Some(at) = channel.process(b, &mut out) {
            spots.push((at.sample, out.len() as u64));
        }
    }
    assert_eq!(spots[0].0, 0);
    let jump = spots.iter().position(|s| s.0 == 9_000_001).expect("restarts exactly at the new position");
    for run in [&spots[..jump], &spots[jump..]] {
        for pair in run.windows(2) {
            assert_eq!(pair[1].0 - pair[0].0, pair[0].1 * u64::from(rate) / 12_000);
        }
    }
}

/// Largest second difference, which a click makes stand out.
fn roughness(x: &[f32]) -> f32 {
    x.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0, f32::max)
}

#[test]
fn changing_settings_does_not_click() {
    let rate = 250_000;
    let mut iq = tone(rate, 3.0, CENTER + 700.0, 0.1);
    add(&mut iq, &signal(rate, 3.0, |t| (0.1, -5000.0 * t)));
    let start =
        RxSpec { clarity: Clarity { noise: 0, tone: 0, level: 0, whistle: false }, ..RxSpec::new(CENTER, Mode::Usb) };
    let mut channel = Channel::new(rate, CENTER, start).expect("good");
    let mut out = Vec::new();
    let changes = [
        (60, RxSpec { freq_hz: CENTER + 50.0, ..start }),
        (75, RxSpec { freq_hz: CENTER - 200.0, ..start }),
        // Dragging: several changes before the first one is through.
        (90, RxSpec { freq_hz: CENTER - 210.0, ..start }),
        (91, RxSpec { freq_hz: CENTER - 220.0, ..start }),
        (92, RxSpec { freq_hz: CENTER - 230.0, ..start }),
        (105, RxSpec { high_hz: 1500.0, ..start }),
        (120, RxSpec { clarity: Clarity { noise: 60, tone: 80, level: 50, whistle: false }, ..start }),
    ];
    for (i, b) in blocks(rate, &iq).iter().enumerate() {
        for (_, spec) in changes.iter().filter(|c| c.0 == i) {
            channel.set_spec(*spec).expect("good settings");
        }
        channel.process(b, &mut out);
    }
    let calm = roughness(&out[3_000..13_000]);
    let busy = roughness(&out[13_000..]);
    // The highest pitch heard is 930 Hz, which by itself is this much rougher than 700 Hz.
    let allowed = calm * (930.0_f32 / 700.0).powi(2) * 1.7;
    assert!(busy < allowed, "{busy} against {allowed}");
}

#[test]
fn retuning_lands_on_the_last_wish() {
    let rate = 250_000;
    let iq = tone(rate, 1.0, CENTER + 700.0, 0.1);
    let mut channel = Channel::new(rate, CENTER, RxSpec::new(CENTER, Mode::Usb)).expect("good");
    let mut out = Vec::new();
    for (i, b) in blocks(rate, &iq).iter().enumerate() {
        if (10..15).contains(&i) {
            channel.set_spec(RxSpec::new(CENTER - 100.0 * (i - 9) as f64, Mode::Usb)).expect("good");
        }
        channel.process(b, &mut out);
    }
    let (size, _, rest) = fit(&out[7_000..], 12_000.0, 1200.0);
    assert!(rest < size * 0.02, "{size} {rest}");
}

#[test]
fn raw_only_changes_the_volume() {
    let rate = 250_000;
    let mut iq = tone(rate, 2.0, CENTER + 1000.0, 0.01);
    add(&mut iq, &tone(rate, 2.0, CENTER + 1700.0, 0.007));
    let spec = RxSpec::new(CENTER, Mode::Usb);
    let heard = listen(rate, &iq, spec);
    let (_, plain) = flat(rate, &iq, spec, 12_000);
    let (heard, plain) = (&heard[12_000..20_000], &plain[12_000..20_000]);
    let gain = heard.iter().zip(plain).map(|(a, b)| a * b).sum::<f32>() / plain.iter().map(|b| b * b).sum::<f32>();
    let rest: Vec<f32> = heard.iter().zip(plain).map(|(a, b)| a - b * gain).collect();
    assert!(to_db(rms(&rest) / rms(heard)) < -40.0, "{} dB", to_db(rms(&rest) / rms(heard)));
    assert!(rms(heard) > 0.1, "should be loud enough: {}", rms(heard));
}

#[test]
fn iq_for_decoders_is_centered_and_exact() {
    let rate = 2_000_000;
    let freq = CENTER + 333_333.3;
    for out_rate in [500, 12_000, 48_000, 192_000] {
        let mut tap = IqTap::new(rate, CENTER, freq, out_rate).expect("good");
        let mut out = Vec::new();
        for b in blocks(rate, &tone(rate, 0.3, freq + 50.0, 0.5)) {
            let before = out.len();
            let at = tap.process(&b, &mut out);
            assert_eq!(at.sample * u64::from(out_rate) / u64::from(rate), before as u64);
        }
        for (n, z) in out.iter().enumerate().skip(out_rate as usize / 20) {
            let a = TAU * 50.0 * n as f64 / f64::from(out_rate);
            let want = Iq::new((0.5 * a.cos()) as f32, (0.5 * a.sin()) as f32);
            assert!((z - want).norm() < 0.005, "{out_rate} at {n}: {z} instead of {want}");
        }
    }
}

#[test]
fn other_programs_get_any_rate_and_silence_beyond_the_capture() {
    let (rate, freq) = (500_000, CENTER + 60_003.7);
    // Slower than the capture, faster, and a rate that has no simple ratio to it.
    for out_rate in [250_000, 1_024_000, 2_048_000] {
        let mut shifted = ShiftedIq::new(CENTER, CENTER, out_rate).expect("good");
        shifted.tune(freq);
        let mut out = Vec::new();
        for b in blocks(rate, &tone(rate, 0.3, freq + 1050.0, 0.5)) {
            shifted.process(&b, &mut out);
        }
        for (n, z) in out.iter().enumerate().skip(out_rate as usize / 20) {
            let a = TAU * 1050.0 * n as f64 / f64::from(out_rate);
            let want = Iq::new((0.5 * a.cos()) as f32, (0.5 * a.sin()) as f32);
            assert!((z - want).norm() < 0.005, "{out_rate} at {n}: {z} instead of {want}");
        }
    }
    // What is next door must not fold in: 200 kHz away at 250 kHz would show at -50 kHz.
    let mut narrow = ShiftedIq::new(CENTER, CENTER - 100_000.0, 250_000).expect("good");
    let mut far = ShiftedIq::new(CENTER, 1e9, 2_048_000).expect("good");
    let (mut aliased, mut nothing) = (Vec::new(), Vec::new());
    for b in blocks(rate, &tone(rate, 0.3, CENTER + 100_000.0, 0.5)) {
        narrow.process(&b, &mut aliased);
        far.process(&b, &mut nothing);
    }
    let loudest = |all: &[Iq]| f64::from(all.iter().skip(20_000).map(|z| z.norm()).fold(0.0, f32::max));
    assert!(to_db(loudest(&aliased) / 0.5) < -65.0, "{} dB", to_db(loudest(&aliased) / 0.5));
    assert_eq!(loudest(&nothing), 0.0);
    far.tune(f64::NAN);
    assert!(ShiftedIq::new(CENTER, CENTER, 2_048_050).is_err() && ShiftedIq::new(CENTER, CENTER, 0).is_err());
}

#[test]
fn bad_requests_are_refused() {
    assert!(Channelizer::new(epoch(44_123)).is_err());
    assert!(Channelizer::new(epoch(0)).is_err());
    let far = RxSpec::new(CENTER + 300_000.0, Mode::Usb);
    assert_eq!(Channel::new(500_000, CENTER, far).err(), Some(DspError::OutOfBand(CENTER + 300_000.0)));
    let nan = RxSpec { freq_hz: f64::NAN, ..far };
    assert_eq!(Channel::new(500_000, CENTER, nan).err(), Some(DspError::BadSpec));
    let good = RxSpec::new(CENTER, Mode::Usb);
    let mut channel = Channel::new(500_000, CENTER, good).expect("good");
    assert!(channel.set_spec(far).is_err() && channel.set_spec(nan).is_err());
    assert!(channel.set_spec(RxSpec { clarity: Clarity { noise: 200, ..Clarity::RAW }, ..good }).is_err());
    assert_eq!(*channel.spec(), good);
    assert!(IqTap::new(500_000, CENTER, f64::INFINITY, 12_000).is_err());
    assert!(IqTap::new(500_000, CENTER, CENTER, 0).is_err());
    assert!(AudioTap::new(500_000, CENTER, good, 11_025).is_err());
}

#[test]
fn every_allowed_filter_works() {
    let rate = 250_000;
    let iq = tone(rate, 0.1, CENTER + 300.0, 0.5);
    let blocks = blocks(rate, &iq);
    for mode in [Mode::Usb, Mode::Lsb, Mode::Cw, Mode::Am, Mode::Sam, Mode::Fm, Mode::Wfm] {
        let widest = mode.max_width();
        for (low, high) in
            [(-25.0, 25.0), (0.0, widest), (-widest, 0.0), (-widest / 2.0, widest / 2.0), (widest - 50.0, widest)]
        {
            let spec = RxSpec { low_hz: low, high_hz: high, ..RxSpec::new(CENTER, mode) };
            let Ok(mut channel) = Channel::new(rate, CENTER, spec) else {
                assert!(mode == Mode::Wfm, "{mode:?} {low} {high}");
                continue;
            };
            let mut out = Vec::new();
            for b in &blocks {
                channel.process(b, &mut out);
            }
            assert!(!out.is_empty() && out.iter().all(|x| x.abs() < 1.0), "{mode:?} {low} {high}");
        }
    }
}

#[test]
fn heavier_receivers_are_said_to_cost_more() {
    let cost = |mode| cq_dsp::cost_us(&RxSpec::new(98e6, mode));
    assert!((30..60).contains(&cost(Mode::Usb)));
    assert!(cost(Mode::Am) > cost(Mode::Usb) && cost(Mode::Sam) > cost(Mode::Am));
    assert!(cost(Mode::Wfm) > 6 * cost(Mode::Usb));
    let wide = RxSpec { low_hz: -110_000.0, high_hz: 110_000.0, ..RxSpec::new(98e6, Mode::Wfm) };
    assert!(cq_dsp::cost_us(&wide) > cost(Mode::Wfm));
}

#[test]
fn parts_can_move_between_threads() {
    fn movable<T: Send>() {}
    fn shared<T: Send + Sync>() {}
    shared::<cq_dsp::Block>();
    movable::<Channelizer>();
    movable::<Channel>();
    movable::<AudioTap>();
    movable::<IqTap>();
    movable::<cq_dsp::Spectrum>();
    movable::<cq_dsp::Finder>();
}
