use super::*;
use crate::testkit::{Rng, add_noise, recording};
use cq_proto::{At, Decoded, Decoder, Iq, Samples};
use std::{
    collections::BTreeMap,
    f32::consts::{SQRT_2, TAU},
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Command,
};

/// The programs from the Docker image named in `CQ_WSJTX_IMAGE`, each behind a
/// small script, or None (and a note) when it is unset.
struct Wsjtx {
    folder: tempfile::TempDir,
}

impl Wsjtx {
    fn find() -> Option<Self> {
        let Some(image) = std::env::var_os("CQ_WSJTX_IMAGE") else {
            println!("skipped: CQ_WSJTX_IMAGE is not set");
            return None;
        };
        let folder = tempfile::tempdir().expect("a temporary folder");
        for name in ["jt9", "wsprd", "ft8code", "ft4code", "wsprsim"] {
            let script = format!(
                "#!/bin/sh\nexec docker run --rm --network none -u $(id -u):$(id -g) -v \"$PWD:$PWD\" -w \"$PWD\" \
                 --entrypoint /usr/bin/timeout {} 100 {name} \"$@\"\n",
                image.to_string_lossy()
            );
            let path = folder.path().join(name);
            fs::write(&path, script).expect("written");
            fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).expect("executable");
        }
        Some(Self { folder })
    }

    fn programs(&self) -> Programs {
        Programs {
            jt9: self.folder.path().join("jt9"),
            wsprd: self.folder.path().join("wsprd"),
            js8: "js8-text".into(),
        }
    }

    /// The row of tones for a message, as worked out by the programs themselves.
    fn tones(&self, program: &str, args: &[&str], count: usize) -> Vec<u8> {
        let run = Command::new(self.folder.path().join(program)).args(args).current_dir(self.folder.path()).output();
        let text = String::from_utf8(run.expect("runs").stdout).expect("text");
        let (_, after) = text.split_once("Channel symbols").expect("symbols are printed");
        let after = after.split_once('\n').expect("on the next line").1;
        after.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').take(count).collect()
    }
}

/// Upper sideband audio with tones `baud` apart starting at `low_hz`.
fn send(tones: &[u8], baud: f32, low_hz: f32, start_s: f32, slot_s: f32) -> Vec<Iq> {
    let mut phase = 0.0f32;
    (0..(slot_s * 12_000.0) as usize)
        .map(|n| {
            let t = n as f32 / 12_000.0 - start_s;
            let Some(tone) = (t >= 0.0).then(|| tones.get((t * baud) as usize)).flatten() else { return Iq::default() };
            phase = (phase + TAU * (low_hz + f32::from(*tone) * baud) / 12_000.0) % TAU;
            Iq::from_polar(1.0, phase)
        })
        .collect()
}

fn epoch(rate: u32, into_slot_ms: u64) -> Epoch {
    Epoch { id: 1, center_hz: 0.0, rate, started_ms: 1_800_000_000_000 + into_slot_ms }
}

fn decode(mut decoder: ProcessDecoder, audio: &[f32], ratio: f64) -> Vec<Decoded> {
    let mut out = Vec::new();
    for (n, block) in audio.chunks(600).enumerate() {
        let at = At { epoch: 1, sample: ((n * 600) as f64 * ratio) as u64 };
        decoder.push(Samples::Audio(block), at, &mut out);
    }
    assert!(decoder.finish(Duration::from_secs(100), &mut out), "took too long");
    out
}

#[test]
fn decodes_made_up_signals() {
    let Some(wsjtx) = Wsjtx::find() else { return };
    let text = "K1ABC W9XYZ EN37";
    let ft8 = wsjtx.tones("ft8code", &[text], 79);
    let ft4 = wsjtx.tones("ft4code", &[text], 103);
    let wspr = wsjtx.tones("wsprsim", &["-c", "-o", "150613_1920.c2", "K1ABC FN42 33"], 162);
    let cases = [
        ("ft8", Kind::Ft8, send(&ft8, 6.25, 1200.0, 0.5, 15.0), text, "W9XYZ", -10.0, 1200.0),
        ("ft4", Kind::Ft4, send(&ft4, 12_000.0 / 576.0, 2000.0, 0.5, 7.5), text, "W9XYZ", -8.0, 2000.0),
        (
            "wspr",
            Kind::Wspr,
            send(&wspr, 12_000.0 / 8192.0, 1520.0, 1.0, 120.0),
            "K1ABC FN42 33",
            "K1ABC",
            -20.0,
            1520.0,
        ),
    ];
    for (id, kind, mut signal, text, sender, snr, hz) in cases {
        // Taking one sideband folds the noise of the other on top of it.
        add_noise(&mut signal, snr + 3.0, &mut Rng(1));
        let audio: Vec<f32> = signal.iter().map(|z| z.re * SQRT_2).collect();
        let info = crate::all().find(|i| i.id == id).expect("listed");
        let decoder = kind.open(info, 14_000_000.0, Some(epoch(12_000, 0)), &wsjtx.programs()).expect("found");
        let got = decode(decoder, &audio, 1.0);
        assert_eq!(got.len(), 1, "{id}: {got:?} {:?}", crate::health().get(id));
        let Payload::Message { text: heard, from, position, .. } = &got[0].payload else { panic!("not a message") };
        println!("{id}: {:?} dB, {:.0} Hz, sample {}", got[0].snr_db, got[0].freq_hz - 14e6, got[0].at.sample);
        assert_eq!((heard.as_str(), from.as_deref()), (text, Some(sender)));
        assert!(position.is_some());
        assert!((got[0].freq_hz - 14e6 - hz).abs() < 6.0);
        assert!((got[0].snr_db.expect("given") - snr).abs() < 2.0);
        let start = if kind == Kind::Wspr { 12_000 } else { 6000 };
        assert!(got[0].at.sample.abs_diff(start) < 2400, "{id}: {}", got[0].at.sample);
    }
}

/// A radio that is 100 ppm fast is 8.6 seconds ahead after a day, unless that is put right.
#[test]
fn ft8_still_fits_its_time_slot_after_a_day_with_a_wrong_clock() {
    let Some(wsjtx) = Wsjtx::find() else { return };
    let tones = wsjtx.tones("ft8code", &["K1ABC W9XYZ EN37"], 79);
    let mut signal = send(&tones, 6.25, 1200.0, 0.5, 15.0);
    add_noise(&mut signal, -7.0, &mut Rng(1));
    for ppm in [100.0, -100.0] {
        // How many the radio really takes a second, though it says 12,000.
        let rate = 12_000.0 * (1.0 + ppm / 1e6);
        let (base, slot_s) = (std::time::Instant::now(), 86_400.0);
        let (mut clock, mut decoder, mut out) = (None, None, Vec::new());
        for second in 0..86_420u32 {
            let taken = |n: u32| f64::from(second) + f64::from(n) / rate;
            // One piece a second, whose samples come from that second of true time.
            let heard = |n: u32| {
                let place = (taken(n) - slot_s) * 12_000.0;
                let (i, part) = (place.floor(), place.fract() as f32);
                let sample =
                    |i: f64| if i < 0.0 { Iq::default() } else { signal.get(i as usize).copied().unwrap_or_default() };
                if i < -1.0 { Iq::default() } else { sample(i) * (1.0 - part) + sample(i + 1.0) * part }
            };
            let from = (f64::from(second) * rate).ceil() as u64;
            let to = (f64::from(second + 1) * rate).ceil() as u64;
            let late = (from as f64 - f64::from(second) * rate) as u32;
            let piece: Vec<Iq> = (0..(to - from) as u32).map(|n| heard(n + late)).collect();
            let seconds = f64::from(second + 1);
            let now = cq_radio::Now {
                steady: base + Duration::from_secs_f64(seconds),
                wall_ms: 1_800_000_000_000 + (seconds * 1000.0) as u64,
            };
            let clock = clock.get_or_insert_with(|| cq_radio::OnTime::new(1, 14_000_000.0, 12_000, piece.len(), now));
            let mut chunks = Vec::new();
            while let Some(silence) = clock.silence() {
                chunks.push(silence);
            }
            chunks.push(clock.place(piece, now));
            if f64::from(second) < slot_s - 30.0 {
                continue;
            }
            for chunk in chunks {
                let info = crate::all().find(|i| i.id == "ft8").expect("listed");
                let open = || Kind::Ft8.open(info, 14_000_000.0, Some(chunk.epoch), &wsjtx.programs()).expect("found");
                let decoder = decoder.get_or_insert_with(open);
                let audio: Vec<f32> = chunk.samples.iter().map(|z| z.re * SQRT_2).collect();
                decoder.push(Samples::Audio(&audio), At { epoch: 1, sample: chunk.first }, &mut out);
            }
        }
        assert!(decoder.expect("opened").finish(Duration::from_secs(100), &mut out), "took too long");
        let found = out
            .iter()
            .filter(|d| matches!(&d.payload, Payload::Message { from, .. } if from.as_deref() == Some("W9XYZ")));
        assert_eq!(found.count(), 1, "{ppm} ppm: {out:?}");
    }
}

/// Decodes the recorded slots and counts how many known messages were found.
/// Prints numbers only: the messages are private.
#[test]
#[cfg_attr(debug_assertions, ignore = "too slow without --release")]
fn finds_the_recorded_ft8_messages() {
    let (Some(folder), Some(wsjtx)) = (recording::folder(), Wsjtx::find()) else { return };
    let text = fs::read_to_string(folder.join("expected/ft8.json")).expect("expected results");
    let expected: BTreeMap<String, serde_json::Value> = serde_json::from_str(&text).expect("valid");
    let (mut known, mut found, mut extra) = (0, 0, 0);
    for (name, band) in &expected {
        let center_hz = if name.starts_with("80m") { 3_750_000.0 } else { 7_150_000.0 };
        let dial_hz = band["dial_hz"].as_f64().expect("a number");
        let recording = recording::Recording::open(name, center_hz, 500_000).expect("folder is set");
        // Upper sideband: take 0 to 4 kHz above the dial and move it back up.
        let mut channel = recording.channel(dial_hz + 2000.0, 2000.0);
        crate::testkit::shift(&mut channel, 2000.0);
        let mut audio: Vec<f32> = channel.iter().map(|z| z.re).collect();
        audio.extend([0.0; 12_000]);
        let slots = band["slots"].as_array().expect("a list");
        let start = |slot: &serde_json::Value| slot["starts_at_s"].as_f64().expect("a number");
        // The recording began this long into a slot.
        let into_ms = ((15.0 - start(&slots[0])) * 1000.0) as u64;
        let decoder = Kind::Ft8.open(&crate::FT8, dial_hz, Some(epoch(500_000, into_ms)), &wsjtx.programs());
        let got = decode(decoder.expect("found"), &audio, 500.0 / 12.0);
        for slot in slots {
            let from = start(slot) - 3.0;
            let mut heard: Vec<&str> = got
                .iter()
                .filter(|d| (from..from + 15.0).contains(&(d.at.sample as f64 / 500_000.0)))
                .filter_map(|d| if let Payload::Message { text, .. } = &d.payload { Some(text.as_str()) } else { None })
                .collect();
            let messages = slot["messages"].as_array().expect("a list");
            known += messages.len();
            for message in messages {
                let text = message["text"].as_str().expect("text").trim();
                if let Some(i) = heard.iter().position(|h| *h == text) {
                    heard.swap_remove(i);
                    found += 1;
                }
            }
            extra += heard.len();
        }
    }
    println!("FT8: {found} of {known} known messages found, {extra} others");
    assert!(found >= 95);
}

#[test]
fn reads_program_output() {
    let reply = read_jt9("054715 -12  0.3 1234 ~  CQ K1ABC FN42", FT_START_S).expect("a decode");
    assert_eq!((reply.seconds, reply.offset_hz, reply.snr_db), (Some(0.8), 1234.0, Some(-12.0)));
    let same = |line| read_jt9(line, FT_START_S).map(|r| r.payload) == Some(reply.payload.clone());
    assert!(same("054715  -9 -0.1  300 ~  CQ K1ABC FN42                       a1"));
    assert!(same("0547  -9 -0.1  300 +  CQ K1ABC FN42   "));
    assert_eq!(read_jt9("054715 -24  0.3 1234 ~  CQ K1ABC FN42                 ? a2", FT_START_S), None);
    assert_eq!(read_jt9("<DecodeFinished>   0   1        0", FT_START_S), None);
    assert_eq!(read_jt9("", FT_START_S), None);

    let reply = read_wsprd("0550 -21  0.3   0.001512  0  K1ABC FN42 37 ").expect("a spot");
    assert!((reply.offset_hz - 1512.0).abs() < 0.1);
    assert_eq!(reply.seconds, Some(1.3));
    assert!(read_wsprd("0550 -21  0.3   0.001512  0  <PJ4/K1ABC> FK52UD 37").is_some());
    assert_eq!(read_wsprd("0550 -21  0.3   0.001512  0  <...> FK52UD 37"), None);
    assert_eq!(read_wsprd("<DecodeFinished>"), None);

    let reply = read_fst4w("0000 -20  0.3 1480 `  K1ABC FN42 33").expect("a beacon");
    let Payload::Message { from, position, .. } = reply.payload else { panic!("not a message") };
    assert!(from.as_deref() == Some("K1ABC") && position.is_some());
    assert_eq!(read_fst4w("0000 -20  0.3 1480 `  CQ K1ABC FN42"), None);
}

#[test]
fn jt65_too_weak_to_be_true_is_left_out() {
    let line = |snr: i32| format!("1612 {snr:3}  0.3 1234 #  CQ K1ABC FN42");
    assert!(read_jt65(&line(-25)).is_some() && read_jt65(&line(-1)).is_some());
    assert_eq!(read_jt65(&line(-30)), None);
}

#[test]
fn names_files_by_time_and_reports_missing_programs() {
    assert_eq!(file_name(1_800_000_000_000), "080000.wav");
    assert_eq!(file_name(1_800_000_022_500), "080022.wav");
    let nowhere =
        Programs { jt9: "/nowhere/jt9".into(), wsprd: "wsprd-that-is-missing".into(), js8: "js8-text".into() };
    assert!(Kind::Ft8.program(&nowhere).is_err_and(|e| e.contains("/nowhere/jt9")));
    assert!(Kind::Wspr.program(&nowhere).is_err_and(|e| e.contains("not installed")));
    assert!(find_program(Path::new("/nowhere/jt9")).is_err());
}

#[test]
fn reads_js8() {
    let reply = read_js8("184500 -12 0.3 1234 + K1ABC: W9XYZ SNR -05").expect("a message");
    let Payload::Message { text, from, .. } = reply.payload else { panic!("a message") };
    assert_eq!((text.as_str(), from.as_deref()), ("K1ABC: W9XYZ SNR -05", Some("K1ABC")));
    assert_eq!((reply.offset_hz, reply.snr_db), (1234.0, Some(-12.0)));
    assert!(read_js8("184500 -12 0.3 1234 +").is_none() && read_js8("").is_none());
}
