//! Outside programs and skimmers on real recordings, through the real signal path. Only
//! counts what comes out; the contents are private and never shown.
//!
//! Needs `CQ_RECORDINGS` and the programs in PATH; skips, saying so, without them.

mod path;

use cq_proto::{Decoded, Epoch, Iq, Payload};
use path::Pace;
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Seek, SeekFrom},
    ops::Range,
    path::Path,
    time::Duration,
};

struct Found {
    messages: usize,
    senders: usize,
    placed: usize,
}

/// Everything a decoder finds in a recording.
fn decode(decoder: &str, file: &str, center_hz: f64, rate: u32, freq_hz: f64, seconds: u32) -> Option<Vec<Decoded>> {
    let Some(folder) = std::env::var_os("CQ_RECORDINGS") else {
        println!("skipped: CQ_RECORDINGS is not set");
        return None;
    };
    let block = Duration::from_millis(if cq_decoders::keeps_program(decoder) { 4 } else { 0 });
    decode_file(decoder, &Path::new(&folder).join(file), center_hz, rate, freq_hz, 0..seconds, Pace::new(block))
}

/// The same for the signals others offer for testing, which are not in the repository either.
fn decode_sample(
    decoder: &str,
    file: &str,
    khz: f64,
    rate: u32,
    seconds: Range<u32>,
    pace: Pace,
) -> Option<Vec<Decoded>> {
    let path = std::env::var_os("CQ_SAMPLES").map(|folder| Path::new(&folder).join("pictures").join(file));
    let Some(path) = path.filter(|p| p.exists()) else {
        println!("skipped: CQ_SAMPLES has no pictures/{file}");
        return None;
    };
    decode_file(decoder, &path, khz * 1000.0, rate, khz * 1000.0, seconds, pace)
}

/// What a decoder finds in these seconds of a recording.
fn decode_file(
    decoder: &str,
    path: &Path,
    center_hz: f64,
    rate: u32,
    freq_hz: f64,
    seconds: Range<u32>,
    pace: Pace,
) -> Option<Vec<Decoded>> {
    let epoch = Epoch { id: 1, center_hz, rate, started_ms: 1_700_000_000_000 };
    let mut file = File::open(path).expect("the recording is there");
    file.seek(SeekFrom::Start(u64::from(seconds.start) * u64::from(rate) * 4)).expect("it is that long");
    let mut bytes = vec![0; rate as usize / 50 * 4];
    let signal = (0..seconds.len() * 50).map_while(|_| {
        file.read_exact(&mut bytes).ok()?;
        let part = |b: &[u8]| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0;
        Some(bytes.as_chunks::<4>().0.iter().map(|b| Iq::new(part(&b[..2]), part(&b[2..]))).collect())
    });
    path::decode(decoder, epoch, freq_hz, signal, pace)
}

fn run(decoder: &str, file: &str, center_hz: f64, rate: u32, freq_hz: f64, seconds: u32) -> Option<Found> {
    let found = decode(decoder, file, center_hz, rate, freq_hz, seconds)?;
    let messages: Vec<_> = found
        .iter()
        .filter_map(|d| match &d.payload {
            Payload::Message { from, position, .. } => Some((from.clone(), position.is_some())),
            _ => None,
        })
        .collect();
    let senders: HashSet<_> = messages.iter().filter_map(|(from, _)| from.as_ref()).collect();
    let found = Found {
        messages: found.len(),
        senders: senders.len(),
        placed: messages.iter().filter(|(_, placed)| *placed).count(),
    };
    println!("{decoder}: {} messages, {} senders, {} places", found.messages, found.senders, found.placed);
    Some(found)
}

#[test]
fn packets_from_amateurs() {
    if let Some(f) = run("aprs", "aprs-144390kHz-250k.cs16", 144_390_000.0, 250_000, 144_390_000.0, 75) {
        assert!(f.messages >= 4 && f.placed >= 4);
    }
}

#[test]
fn airliners_near_the_airport() {
    if let Some(f) = run("vdl2", "vdl2-136800kHz-1000k.cs16", 136_800_000.0, 1_000_000, 136_650_000.0, 16) {
        assert!(f.senders >= 2);
    }
    if let Some(f) = run("acars", "acars-131500kHz-2M.cs16", 131_500_000.0, 2_000_000, 131_725_000.0, 40) {
        assert!(f.messages >= 1);
    }
}

#[test]
fn aircraft_overhead() {
    if let Some(f) = run("adsb", "adsb-1090MHz-2400k.cs16", 1_090_000_000.0, 2_400_000, 1_090_000_000.0, 15) {
        assert!(f.messages >= 1 && f.placed == f.messages);
    }
}

#[test]
fn airliners_over_the_ocean() {
    if let Some(f) = run("hfdl", "aircraft-11080kHz-6M.cs16", 11_080_000.0, 6_000_000, 8_936_000.0, 30) {
        assert!(f.messages >= 1 && f.senders >= 1);
    }
}

#[test]
fn the_name_of_a_station() {
    if let Some(f) = run("rds", "fm-92400kHz-2000k.cs16", 92_400_000.0, 2_000_000, 92_100_000.0, 8) {
        assert!(f.messages >= 1 && f.senders == 1);
    }
}

#[test]
fn a_weather_chart() {
    let (center, rate) = (12_788_000.0, 250_000);
    let Some(found) = decode("fax", "fax-12788kHz-250k.cs16", center, rate, 12_748_100.0, 60) else { return };
    let lines: Vec<_> = found
        .iter()
        .filter_map(|d| if let Payload::Picture { width, rgb, .. } = &d.payload { Some((*width, rgb)) } else { None })
        .collect();
    if let Some(folder) = std::env::var_os("CQ_SHOTS") {
        let mut image = format!("P6 {} {} 255\n", lines[0].0, lines.len()).into_bytes();
        lines.iter().for_each(|(_, rgb)| image.extend(rgb.iter()));
        std::fs::write(Path::new(&folder).join("chart.ppm"), image).expect("written");
    }
    println!("fax: {} lines", lines.len());
    assert!(lines.len() > 80);
}

/// Made with `loratx`, because nobody sends these near here.
#[test]
fn packets_of_small_radios() {
    let told = |decoder, file, hz, rate| -> Option<Vec<String>> {
        let found = decode(decoder, file, hz, rate, hz, 9)?;
        let text = |d: &Decoded| match &d.payload {
            Payload::Message { text, .. } => Some(text.clone()),
            _ => None,
        };
        Some(found.iter().filter_map(text).collect())
    };
    for (decoder, file, hz, rate, want) in [
        ("meshtastic", "made-meshtastic-906875kHz-500k.cs16", 906_875_000.0, 500_000, "!12345678: hello there"),
        ("loraaprs", "made-loraaprs-433775kHz-250k.cs16", 433_775_000.0, 250_000, "K1ABC-7: hello"),
        (
            "lorawan",
            "made-lorawan-903900kHz-250k.cs16",
            903_900_000.0,
            250_000,
            "Device 26011234 sends 17 sealed bytes",
        ),
    ] {
        let Some(got) = told(decoder, file, hz, rate) else { return };
        assert_eq!(got, [want], "{decoder}");
    }
}

/// The skimmers find Morse where there is some, and are quiet among voices, FT8
/// and noise. Only counts: what was sent is private.
#[test]
fn skimmers_on_a_real_band() {
    let (low, high) = ("80m-3750kHz-500k.cs16", "40m-7150kHz-500k.cs16");
    for (decoder, file, center, khz, expected) in [
        ("cwskim", low, 3_750_000.0, 3530.0, 60..2000),
        // Half of what it takes in is below the capture.
        ("cwskim", low, 3_750_000.0, 3510.0, 60..2000),
        ("cwskim", high, 7_150_000.0, 7200.0, 0..10),
        ("rttyskim", low, 3_750_000.0, 3585.0, 0..60),
        ("rttyskim", high, 7_150_000.0, 7075.0, 0..60),
        ("rttyskim", high, 7_150_000.0, 7200.0, 0..60),
        ("pskskim", low, 3_750_000.0, 3582.0, 0..1),
        ("pskskim", high, 7_150_000.0, 7072.0, 0..1),
    ] {
        let Some(found) = decode(decoder, file, center, 500_000, khz * 1000.0, 60) else { return };
        let letters: usize = found
            .iter()
            .map(|d| if let Payload::Stream { text } = &d.payload { text.trim().chars().count() } else { 0 })
            .sum();
        let places: HashSet<i64> = found.iter().map(|d| d.freq_hz as i64).collect();
        println!("{decoder} at {khz} kHz: {letters} letters on {} frequencies", places.len());
        assert!(expected.contains(&letters), "{decoder} at {khz} kHz");
    }
}

fn texts(found: &[Decoded]) -> Vec<(String, bool)> {
    let text = |d: &Decoded| match &d.payload {
        Payload::Message { text, position, .. } => Some((text.clone(), position.is_some())),
        _ => None,
    };
    found.iter().filter_map(text).collect()
}

/// Lines of the first picture, by number.
fn picture(name: &str, found: &[Decoded]) -> Vec<Vec<u8>> {
    let lines = found.iter().filter_map(|d| match &d.payload {
        Payload::Picture { id: 1, line, width, rgb } => Some((*line, *width, rgb.clone())),
        _ => None,
    });
    let lines: Vec<_> = lines.collect();
    assert!(lines.iter().enumerate().all(|(n, (line, width, _))| usize::from(*line) == n && *width == lines[0].1));
    println!("{name}: {} lines", lines.len());
    if let Some(folder) = std::env::var_os("CQ_SHOTS").filter(|_| !lines.is_empty()) {
        let mut image = format!("P6 {} {} 255\n", lines[0].1, lines.len()).into_bytes();
        lines.iter().for_each(|(_, _, rgb)| image.extend(rgb));
        std::fs::write(Path::new(&folder).join(format!("{name}.ppm")), image).expect("written");
    }
    lines.into_iter().map(|(_, _, rgb)| rgb).collect()
}

/// A recording from the Signal Identification Wiki.
#[test]
fn ships_near_a_harbor() {
    let pace = Pace::new(Duration::from_millis(4));
    let Some(found) = decode_sample("ais", "ais-161975kHz-48k.cs16", 161_975.0, 48_000, 0..42, pace) else { return };
    let found = texts(&found);
    let placed = found.iter().filter(|(_, placed)| *placed).count();
    println!("ais: {} messages, {placed} places", found.len());
    // As many as Dire Wolf finds in the same file on its own.
    assert!(found.len() >= 12 && placed >= 11);
}

/// Made with `loratx`. The last is the worked example of the firmware's own tests.
#[test]
fn amateurs_texting_with_meshcom() {
    let (file, pace) = ("made-meshcom-433175kHz-500k.cs16", Pace::new(Duration::from_millis(8)));
    let Some(found) = decode_sample("meshcom", file, 433_175.0, 500_000, 0..7, pace) else { return };
    let found = texts(&found);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(found[0], ("N0CALL-1: hello there".into(), false));
    assert_eq!(found[1], ("N0CALL-1: is here, battery 100%, 21.5 \u{b0}C".into(), true));
    assert!(found[2].0.ends_with(": Test") && !found[2].1);
}

/// A pass of Meteor-M2-2, recorded by a listener in Germany. It arrives while the satellite passes.
#[test]
fn clouds_from_a_passing_satellite() {
    let pace = Pace::new(Duration::from_millis(19));
    let Some(found) = decode_sample("meteor", "meteor-137900kHz-144k.cs16", 137_900.0, 144_000, 150..210, pace) else {
        return;
    };
    let lines = picture("meteor", &found);
    assert!(lines.len() >= 200);
    // Not black, and each line much like the one before.
    let far =
        |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b))).sum::<u32>() / a.len() as u32;
    let steps: u32 = lines.windows(2).map(|w| far(&w[0], &w[1])).sum::<u32>() / lines.len() as u32;
    let bright = far(&lines[100], &vec![0; lines[100].len()]);
    println!("meteor: brightness {bright}, {steps} from line to line");
    assert!(bright > 30 && steps < 25);
}

/// Made with `programs/satellites/test-signal.py`: a round Earth with a bright corner.
#[test]
fn the_whole_earth() {
    let (file, pace) = (
        "made-elektro-1691000kHz-1000k.cs16",
        Pace { silence: Duration::from_secs(44), ..Pace::new(Duration::from_millis(18)) },
    );
    let Some(found) = decode_sample("elektro", file, 1_691_000.0, 1_000_000, 0..26, pace) else { return };
    let lines = picture("elektro", &found);
    assert!(lines.len() >= 300 && lines[0].len() == 3000);
    assert!(lines[30][60] > 200 && lines[10][1500] < 40 && lines[250][60] < 20);
}
