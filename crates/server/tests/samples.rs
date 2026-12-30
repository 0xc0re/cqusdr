//! Signals recorded or made by others, through the real signal path. They are
//! not in this repository: `CQ_SAMPLES` names the folder that holds them, each
//! set in a folder of its own with a SOURCES.txt. Without it, or without the
//! programs in PATH, these tests skip, saying so. Contents are only counted,
//! because some of them name people.

mod path;

use cq_proto::{Decoded, Epoch, Iq, Payload};
use path::Pace;
use std::{collections::BTreeMap, f64::consts::TAU, fs, path::PathBuf, time::Duration};

/// A slot of any length begins here.
const START_MS: u64 = 1_800_000_000_000;
/// The signal is this far from the middle of what the radio hears.
const ASIDE_HZ: f64 = 11_300.0;

#[derive(Clone)]
struct Sample {
    rate: f64,
    iq: Vec<Iq>,
}

fn file(name: &str) -> Option<Vec<u8>> {
    let Some(folder) = std::env::var_os("CQ_SAMPLES") else {
        println!("skipped: CQ_SAMPLES is not set");
        return None;
    };
    let path = PathBuf::from(folder).join("text").join(name);
    let bytes = fs::read(&path);
    if bytes.is_err() {
        println!("skipped: there is no {}", path.display());
    }
    bytes.ok()
}

impl Sample {
    /// Sound, which stays a real signal, or I/Q in two channels.
    fn wav(name: &str) -> Option<Self> {
        let bytes = file(name)?;
        let number = |at: usize, len: usize| bytes[at..at + len].iter().rev().fold(0, |n, b| n << 8 | usize::from(*b));
        let (mut at, mut format) = (12, (0, 0, 0, 0));
        loop {
            let (name, len) = (&bytes[at..at + 4], number(at + 4, 4));
            at += 8;
            match name {
                b"fmt " => format = (number(at, 2), number(at + 2, 2), number(at + 4, 4), number(at + 14, 2)),
                b"data" => break,
                _ => {}
            }
            at += len + len % 2;
        }
        let (kind, channels, rate, bits) = format;
        let values: Vec<f32> = match (kind, bits) {
            (3, 32) => bytes[at..].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
            (_, 16) => bytes[at..].as_chunks().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect(),
            (_, 8) => bytes[at..].iter().map(|b| (f32::from(*b) - 127.5) / 128.0).collect(),
            other => panic!("an unknown kind of WAV: {other:?}"),
        };
        let iq = match channels {
            1 => values.iter().map(|x| Iq::new(*x, 0.0)).collect(),
            _ => values.as_chunks::<2>().0.iter().map(|b| Iq::new(b[0], b[1])).collect(),
        };
        Some(Self { rate: rate as f64, iq })
    }

    /// As an RTL-SDR stick gives it.
    fn cu8(name: &str, rate: f64) -> Option<Self> {
        let part = |b: u8| (f32::from(b) - 127.5) / 128.0;
        let iq = file(name)?.as_chunks::<2>().0.iter().map(|b| Iq::new(part(b[0]), part(b[1]))).collect();
        Some(Self { rate, iq })
    }

    fn cf32(name: &str, rate: f64) -> Option<Self> {
        let part = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let iq = file(name)?.as_chunks::<8>().0.iter().map(|b| Iq::new(part(&b[..4]), part(&b[4..]))).collect();
        Some(Self { rate, iq })
    }

    /// Sound that a receiver took from FM, sent out again.
    fn fm(mut self, swing_hz: f64) -> Self {
        let mut phase = 0.0;
        for z in &mut self.iq {
            phase = (phase + TAU * swing_hz * f64::from(z.re) / self.rate) % TAU;
            *z = Iq::from_polar(0.5, phase as f32);
        }
        self
    }

    /// With what was at `hz` in the middle, where the decoder listens.
    fn tuned(mut self, hz: f64) -> Self {
        for (n, z) in self.iq.iter_mut().enumerate() {
            *z *= Iq::from_polar(1.0, (-TAU * (hz * n as f64 / self.rate).fract()) as f32);
        }
        self
    }

    /// Silence around it.
    fn within(mut self, before_s: f64, after_s: f64) -> Self {
        self.iq.splice(0..0, vec![Iq::default(); (before_s * self.rate) as usize]);
        self.iq.extend(vec![Iq::default(); (after_s * self.rate) as usize]);
        self
    }

    fn from(mut self, seconds: f64) -> Self {
        self.iq.drain(..((seconds * self.rate) as usize).min(self.iq.len()));
        self
    }

    /// One sample at another rate, moved in frequency, as the radio would give it.
    fn at(&self, n: usize, rate: f64, hz: f64) -> Iq {
        const REACH: isize = 12;
        let at = n as f64 * self.rate / rate;
        let middle = at.floor() as isize;
        let mut sum = Iq::default();
        for k in middle - REACH + 1..=middle + REACH {
            let Some(z) = usize::try_from(k).ok().and_then(|k| self.iq.get(k)) else { continue };
            let x = at - k as f64;
            let window = (x / REACH as f64 * TAU / 4.0).cos().powi(2);
            let sinc = if x.abs() < 1e-9 { 1.0 } else { (TAU / 2.0 * x).sin() / (TAU / 2.0 * x) };
            sum += z * (sinc * window) as f32;
        }
        sum * Iq::from_polar(0.5, (TAU * (hz * n as f64 / rate).fract()) as f32)
    }

    /// What `decoder` finds when this is received at `freq_hz`.
    fn decode(&self, decoder: &str, freq_hz: f64) -> Option<Vec<Decoded>> {
        let wide = self.rate > 100_000.0;
        let rate: u32 = if self.rate > 300_000.0 {
            2_400_000
        } else if wide {
            500_000
        } else {
            96_000
        };
        let epoch = Epoch { id: 1, center_hz: freq_hz - ASIDE_HZ, rate, started_ms: START_MS };
        let total = (self.iq.len() as f64 / self.rate * f64::from(rate)) as usize;
        let block = rate as usize / 50;
        let signal = (0..total / block)
            .map(|n| (n * block..(n + 1) * block).map(|n| self.at(n, rate.into(), ASIDE_HZ)).collect());
        // Those that read files have all they need at once, but take a while.
        let files = ["js8", "jt65", "jt9", "fst4", "fst4w", "q65"].contains(&decoder);
        let program = cq_decoders::keeps_program(decoder);
        let (pace, patience) = (if program { 4 } else { 0 }, if files { 100 } else { 5 });
        let pace = Pace { patience: Duration::from_secs(patience), ..Pace::new(Duration::from_millis(pace)) };
        path::decode(decoder, epoch, freq_hz, signal, pace)
    }
}

/// How many messages there are, how many say who sent them, and how many say where.
fn count(found: &[Decoded]) -> (usize, usize, usize) {
    let read = |d: &Decoded| match &d.payload {
        Payload::Message { from, position, .. } => Some((from.is_some(), position.is_some())),
        _ => None,
    };
    let all: Vec<_> = found.iter().filter_map(read).collect();
    (all.len(), all.iter().filter(|m| m.0).count(), all.iter().filter(|m| m.1).count())
}

fn messages(found: &[Decoded]) -> Vec<&str> {
    found
        .iter()
        .filter_map(|d| if let Payload::Message { text, .. } = &d.payload { Some(&**text) } else { None })
        .collect()
}

/// Everything read near one frequency.
fn text(found: &[Decoded], freq_hz: f64) -> String {
    let near = found.iter().filter(|d| (d.freq_hz - freq_hz).abs() < 60.0);
    near.filter_map(|d| if let Payload::Stream { text } = &d.payload { Some(&**text) } else { None }).collect()
}

/// Share of the words of `sent` that arrived, in the right order.
fn arrived(sent: &str, got: &str) -> f64 {
    let (sent, got): (Vec<&str>, Vec<&str>) = (sent.split_whitespace().collect(), got.split_whitespace().collect());
    let mut row = vec![0; got.len() + 1];
    for word in &sent {
        let mut before = 0;
        for (i, heard) in got.iter().enumerate() {
            let best = if word == heard { before + 1 } else { row[i].max(row[i + 1]) };
            before = std::mem::replace(&mut row[i + 1], best);
        }
    }
    f64::from(row[got.len()]) / sent.len() as f64
}

/// Recordings from the air that come with JS8Call and WSJT-X, for testing.
/// The counts are what the programs themselves find in the same files.
#[test]
fn contacts_between_amateurs() {
    for (decoder, file, all, from, placed) in [
        ("js8", "js8/A_1_4.wav", 5, 5, 0),
        ("js8", "js8/A_2_6.wav", 6, 5, 0),
        ("js8", "js8/A_2_9.wav", 9, 9, 0),
        ("jt65", "wsjtx/JT9+JT65/130610_2343.wav", 9, 8, 1),
        ("jt9", "wsjtx/JT9+JT65/130610_2343.wav", 7, 7, 5),
        ("jt9", "wsjtx/JT9/130418_1742.wav", 7, 7, 5),
        ("fst4", "wsjtx/FST4+FST4W/210115_0058.wav", 2, 2, 2),
        ("q65", "wsjtx/Q65/60A_EME_6m/210106_1621.wav", 4, 4, 2),
        ("msk144", "wsjtx/MSK144/181211_120500.wav", 1, 1, 1),
        ("msk144", "wsjtx/MSK144/181211_120800.wav", 2, 2, 2),
        // Made with fst4sim, the transmitter that comes with WSJT-X.
        ("fst4w", "made/fst4w-1480Hz-minus20.wav", 1, 1, 1),
        ("fst4w", "made/fst4w-1590Hz-minus30.wav", 1, 1, 1),
    ] {
        let Some(found) = Sample::wav(file).and_then(|s| s.decode(decoder, 14e6)) else { continue };
        let got = count(&found);
        println!("{decoder} in {file}: {got:?}");
        let enough = got.0 >= all && got.1 >= from && got.2 >= placed;
        assert!(enough, "{decoder} in {file}: {got:?}, {:?}", cq_decoders::health().get(decoder));
    }
}

/// Recorded next to the balloons by Project Horus. The M10 had not found its
/// place yet, and the DFM takes some seconds to say its number.
#[test]
fn weather_balloons() {
    for (decoder, file, places) in [
        ("rs41", "rs41", true),
        ("dfm", "dfm09", true),
        ("m10", "m10", false),
        ("m20", "m20", true),
        ("mts01", "mts01", true),
    ] {
        let Some(mut sample) = Sample::cf32(&format!("sondes/{file}_96k_float.bin"), 96_000.0) else { continue };
        sample.iq.truncate(20 * 96_000);
        let Some(found) = sample.decode(decoder, 403e6) else { continue };
        let got = count(&found);
        println!("{decoder}: {got:?}");
        assert!(got.0 >= 5 && got.1 == got.0 && got.2 == if places { got.0 } else { 0 }, "{decoder}: {got:?}");
    }
}

/// From the collection the makers of rtl_433 test it with.
#[test]
fn sensors_and_meters() {
    for (decoder, file, rate, begins) in [
        ("ism", "acurite_Acurite_3-in-1_02_g004_433.92M_250k", 250e3, "Acurite 3n1 "),
        ("ism", "ambient_weather_04_g008_915M_250k", 250e3, "AmbientWeather WH31E 43: "),
        ("ism", "lacrosse_tx141-bv3_g001_433.92M_250k", 250e3, "LaCrosse TX141Bv3 33: "),
        ("ism", "oregon_scientific_rthn129_g002_433.92M_250k", 250e3, "Oregon RTHN129 238: "),
        ("ism", "truck_tpms_g010_433.92M_250k", 250e3, "Truck "),
        ("wmbus", "m-bus_01_g002_868.95M_1200k", 1200e3, "Heat meter "),
        ("wmbus", "m_bus_01_g001_868.9M_1000k", 1000e3, "Water meter "),
        ("wmbus", "m-bus_05_g001_868.6M_1000k", 1000e3, "Cold Water meter "),
    ] {
        let Some(sample) = Sample::cu8(&format!("rtl433/{file}.cu8"), rate) else { continue };
        // Among sensors the level is found by itself, which perfect silence before it would upset.
        let before = if decoder == "ism" { 0.0 } else { 0.3 };
        let Some(found) = sample.within(before, 0.5).decode(decoder, 433.9e6) else { continue };
        println!("{decoder}: {:?}", messages(&found));
        assert!(messages(&found).iter().any(|m| m.starts_with(begins)), "{file}");
    }
}

/// Sound that fldigi sent as another program, with what it was told to send,
/// and two samples from Wikipedia, whose words are given there.
#[test]
fn olivia_and_contestia_from_other_transmitters() {
    let call = "CQ CQ de K1ABC K1ABC K1ABC pse k";
    let welcome = "Welcome to Wikipedia, the free encyclopedia that anyone can edit.";
    for (decoder, file, hz, sent) in [
        ("olivia8_250", "fldigi-olivia-8-250", 1500.0, call),
        ("olivia8_500", "fldigi-olivia-8-500", 1500.0, call),
        ("olivia16_500", "fldigi-olivia-16-500", 1500.0, call),
        ("olivia16_1000", "fldigi-olivia-16-1000", 1500.0, "K1ABC"),
        ("olivia32_1000", "fldigi-olivia-32-1000", 1500.0, call),
        ("contestia8_250", "fldigi-contestia-8-250", 1500.0, call),
        ("contestia8_500", "fldigi-contestia-8-500", 1500.0, "CQ CQ DE K1ABC"),
        ("contestia16_500", "fldigi-contestia-16-500", 1500.0, call),
        ("contestia16_1000", "fldigi-contestia-16-1000", 1500.0, "K1ABC"),
        ("contestia32_1000", "fldigi-contestia-32-1000", 1500.0, call),
        ("olivia16_500", "wiki-16-500", 1500.0, welcome),
        ("olivia32_1000", "wiki-32-1000", 1003.0, welcome),
    ] {
        let Some(sample) = Sample::wav(&format!("olivia/{file}.wav")) else { continue };
        for off in [-45.0, 0.0, 30.0] {
            let found = sample.clone().within(0.0, 5.0).tuned(hz + off).decode(decoder, 14.073e6).expect("runs");
            let got = text(&found, 14.073e6 - off);
            let sent = if decoder.starts_with("olivia") { sent.into() } else { sent.to_uppercase() };
            assert!(got.trim().contains(&sent), "{file}, {off} Hz off: {} of {} letters", got.len(), sent.len());
        }
    }
}

/// Samples of the Signal Identification Wiki. It doesn't say what was sent, so
/// letters are only counted.
#[test]
fn olivia_and_contestia_recorded_by_others() {
    for (decoder, file) in [
        ("olivia8_250", "Olivia_8-250"),
        ("olivia8_500", "Olivia_8-500"),
        ("olivia16_500", "Olivia_16-500"),
        ("olivia16_1000", "Olivia_16-1000"),
        ("olivia32_1000", "Olivia_32-1000"),
        ("contestia8_250", "Contestia_8-250"),
        ("contestia8_500", "Contestia_8-500"),
        ("contestia16_500", "Contestia_16-500"),
        ("contestia16_1000", "Contestia_16-1k"),
        ("contestia32_1000", "Contestia_32-1k"),
    ] {
        let Some(sample) = Sample::wav(&format!("olivia/{file}.wav")) else { continue };
        let found = sample.within(0.0, 5.0).tuned(1500.0).decode(decoder, 14.073e6).expect("runs");
        let got = text(&found, 14.073e6);
        let plain = got.chars().filter(|c| c.is_ascii_alphanumeric() || " ,.\"/?-".contains(*c)).count();
        println!("{decoder}: {} letters, {plain} plain", got.len());
        assert!(plain >= 50 && plain == got.chars().count(), "{file}: {plain} of {}", got.len());
    }
}

/// What fldigi sends, through all of the station: the band is cut and the signal brought to the decoder as on air.
#[test]
fn more_modes_sent_by_fldigi() {
    for (decoder, file, sent) in [
        ("qpsk31", "qpsk31", "The Quick Brown Fox Jumps Over The Lazy Dog 0123456789"),
        ("qpsk125", "qpsk125", "The Quick Brown Fox Jumps Over The Lazy Dog 0123456789"),
        ("mt63_500", "mt63_500-short", "The Quick Brown Fox Jumps Over The Lazy Dog 0123456789"),
        ("mt63_1000", "mt63_1000-long", "The Quick Brown Fox Jumps Over The Lazy Dog 0123456789"),
        ("mt63_2000", "mt63_2000-short", "The Quick Brown Fox Jumps Over The Lazy Dog 0123456789"),
        ("throb4", "throb4", "the quick brown fox jumps over the lazy dog 0123456789"),
        ("throbx2", "throbx2", "the quick brown fox jumps over the lazy dog 0123456789"),
    ] {
        let Some(sample) = Sample::wav(&format!("more/fldigi-{file}.wav")) else { continue };
        for off in [-10.0, 15.0] {
            let found = sample.clone().within(0.0, 10.0).tuned(1500.0 + off).decode(decoder, 14.073e6).expect("runs");
            let got = text(&found, 14.073e6 - off);
            assert!(got.contains(sent), "{file}, {off} Hz off: {} letters", got.len());
        }
    }
}

/// The burst that fldigi sends before each of these.
#[test]
fn bursts_that_name_a_mode() {
    for (file, name) in [
        ("olivia-8-250", "Olivia 8/250"),
        ("olivia-8-500", "Olivia 8/500"),
        ("olivia-16-500", "Olivia 16/500"),
        ("olivia-32-1000", "Olivia 32/1000"),
        ("contestia-8-250", "Contestia 8/250"),
        ("contestia-8-500", "Contestia 8/500"),
        ("contestia-16-500", "Contestia 16/500"),
        ("contestia-32-1000", "Contestia 32/1000"),
        ("rsid-MFSK16", "MFSK 16"),
        ("rsid-THOR16", "THOR 16"),
    ] {
        let Some(found) = Sample::wav(&format!("olivia/fldigi-{file}.wav")).and_then(|s| s.decode("rsid", 14.0715e6))
        else {
            continue;
        };
        assert_eq!(messages(&found), [name], "{file}");
        assert!((found[0].freq_hz - 14.073e6).abs() < 1.0, "{file}: {} Hz", found[0].freq_hz);
    }
}

/// Made with `loratx`. The MeshCore packet is a real one, from the documents of
/// meshcore-decoder; those of FANET follow its published description.
#[test]
fn repeaters_and_paragliders() {
    for file in ["meshcore-bw62-sf7", "meshcore-bw62-sf8"] {
        let Some(sample) = Sample::cf32(&format!("made/{file}.cf32"), 250_000.0) else { continue };
        let Some(found) = sample.within(0.5, 0.5).decode("meshcore", 910.525e6) else { continue };
        assert_eq!(count(&found), (1, 1, 1), "{file}");
        assert!(messages(&found)[0].ends_with(" is a repeater"));
    }
    // Twice as wide in America.
    for (file, rate, hz) in [("fanet-250k", 500_000.0, 868.2e6), ("fanet-500k", 1_000_000.0, 920.8e6)] {
        let Some(sample) = Sample::cf32(&format!("made/{file}.cf32"), rate) else { continue };
        let Some(found) = sample.within(0.5, 0.5).decode("fanet", hz) else { continue };
        let want = [
            "111234: A paraglider at 1500 m",
            "111234: is called Test Pilot",
            "111235: Weather station, 15.0 °C, wind from 90° at 10 km/h, gusts 30, humidity 40%",
        ];
        assert_eq!(messages(&found), want, "{file}");
    }
}

/// Real messages, from the sample data of dump978, sent with a modulator of our own.
#[test]
fn small_aircraft() {
    let Some(sample) = Sample::cf32("made/uat.cf32", 2_083_333.0) else { return };
    let Some(found) = sample.within(0.5, 0.2).decode("uat", 978e6) else { return };
    let got = count(&found);
    println!("uat: {got:?} of 60");
    assert!(got.0 >= 50 && got.2 == got.0);
}

/// Recordings from the air, from the Signal Identification Wiki.
#[test]
fn stations_at_sea() {
    if let Some(sample) = Sample::wav("sound/SITOR-B.wav") {
        for decoder in ["sitorb", "navtex"] {
            let found = sample.clone().tuned(2004.0).decode(decoder, 4.21e6).expect("always there");
            let text = text(&found, 4.21e6);
            for words in ["THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG", "\nZCZC UA69\n", "PROHIBITED.\nNNNN\n"] {
                assert!(text.contains(words), "{decoder}: {words}");
            }
        }
    }
    for (file, hz, calls) in
        [("Dsc_examples", 1700.0, 2), ("GMDSS_1", 973.0, 1), ("GMDSS_2", 1690.0, 1), ("GMDSS_3", 2220.0, 1)]
    {
        let Some(sample) = Sample::wav(&format!("sound/{file}.wav")) else { continue };
        let found = sample.tuned(hz).within(0.0, 3.0).decode("dsc", 8.4145e6).expect("always there");
        let text = text(&found, 8.4145e6);
        assert_eq!((text.lines().count(), text.matches("Call from ").count()), (calls, calls), "{file}");
    }
}

/// The names of the files say who is called; one of them is a recording from the air.
#[test]
fn tone_calls() {
    for (file, call) in [
        ("Zvei-1_5_tone", "ZVEI call to 91672"),
        ("Ccir-1_5-tones", "CCIR call to 91672"),
        ("Ccir-7_5-tone", "CCIR call to 91672"),
        ("CCIR_04221", "CCIR call to 04221"),
    ] {
        let Some(sample) = Sample::wav(&format!("sound/{file}.wav")) else { continue };
        let found = sample.fm(5000.0).decode("tones", 462e6).expect("always there");
        assert!(!found.is_empty() && messages(&found).iter().all(|m| *m == call), "{file}: {:?}", messages(&found));
    }
}

/// Practice text sent by W1AW, which comes with a copy of what was sent.
#[test]
fn morse_with_a_reference() {
    let Some(sent) = file("w1aw/260106_20.txt") else { return };
    let sent = String::from_utf8_lossy(&sent).to_uppercase().replace("  ", " ");
    let sent: Vec<&str> = sent.split_whitespace().take(16).collect();
    // The sound is real, so everything is there twice; the other one is out of reach.
    for (decoder, middle, at) in [("morse", 750.0, 0.0), ("cwskim", 10_300.0, 750.0 - 10_300.0)] {
        let Some(mut sample) = Sample::wav("sound/260106_20WPM.wav") else { return };
        sample.iq.truncate(50 * 12_000);
        let found = sample.tuned(middle).within(0.0, 6.0).decode(decoder, 7.03e6).expect("always there");
        let part = arrived(&sent.join(" "), &text(&found, 7.03e6 + at));
        println!("{decoder}: {part:.2} of the words");
        assert!(part > 0.9, "{decoder}: {part}");
    }
}

#[test]
fn teletype_side_by_side() {
    let (at, middle) = (14.09e6, 10_500.0);
    if let Some(sample) = Sample::wav("sound/RTTY_170Hz_45.45bd.wav") {
        let found = sample.clone().tuned(1011.0).within(0.0, 6.0).decode("rtty", at).expect("always there");
        assert!(text(&found, at).contains("THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG"));
        let found = sample.tuned(middle).within(0.0, 6.0).decode("rttyskim", at).expect("always there");
        assert!(text(&found, at + 1010.0 - middle).contains("THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG"));
    }
    // Several stations in a contest. Call signs stay here.
    if let Some(sample) = Sample::wav("sound/RTTY_contest_2015-08-15T18-48-13Z_14087.4kHz.wav") {
        let found = sample.tuned(middle).within(0.0, 6.0).decode("rttyskim", at).expect("always there");
        let places: Vec<i64> = found.iter().map(|d| d.freq_hz as i64).filter(|f| *f < at as i64 - 6000).collect();
        let busy = places.iter().filter(|f| text(&found, **f as f64).contains("TEST")).count();
        println!("rttyskim: {busy} pieces from those who call for the contest");
        assert!(busy >= 5);
    }
}

/// Other kinds of text, right where PSK is looked for.
#[test]
fn psk_skimmers_take_nothing_else_for_psk() {
    for (name, middle) in [
        ("sound/RTTY_contest_2015-08-15T18-48-13Z_14087.4kHz.wav", 1500.0),
        ("sound/OverlappingRTTY_Sound.wav", 1500.0),
        ("sound/260106_20WPM.wav", 1500.0),
        ("sound/SITOR-B.wav", 1500.0),
        ("sound/JS8-10-27-2020.wav", 1500.0),
    ] {
        let Some(mut sample) = Sample::wav(name) else { return };
        sample.iq.truncate((40.0 * sample.rate) as usize);
        let sample = sample.tuned(middle).within(0.0, 6.0);
        for decoder in ["pskskim", "psk63skim"] {
            let found = sample.decode(decoder, 14.072e6).expect("always there");
            println!("{decoder} on {name}: {} pieces", found.len());
            assert!(found.is_empty(), "{decoder} on {name}");
        }
    }
}

/// Half a minute of a quiet band.
#[test]
fn skimmers_are_quiet_without_signals() {
    let mut seed = 1_u64;
    let mut unit = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as f32 / (1 << 24) as f32
    };
    let mut noise = |_| Iq::from_polar(0.05 * (-(1.0 - unit()).ln()).sqrt(), TAU as f32 * unit());
    let sample = Sample { rate: 96_000.0, iq: (0..30 * 96_000).map(&mut noise).collect() };
    for decoder in ["cwskim", "rttyskim", "pskskim", "psk63skim"] {
        let found = sample.decode(decoder, 7.03e6).expect("always there");
        assert!(found.is_empty(), "{decoder}: {} pieces", found.len());
    }
    // Nor where the capture ends and silence begins, on both sides.
    for decoder in ["cwskim", "rttyskim", "pskskim", "psk63skim"] {
        for aside in [-46_000.0, 38_000.0] {
            let epoch = Epoch { id: 1, center_hz: 7e6, rate: 96_000, started_ms: START_MS };
            let signal = sample.iq.as_chunks::<1920>().0.iter().map(|block| block.to_vec());
            let pace = Pace::new(Duration::ZERO);
            let found = path::decode(decoder, epoch, 7e6 + aside, signal, pace).expect("always there");
            assert!(found.is_empty(), "{decoder} at {aside}: {} pieces", found.len());
        }
    }
}

/// For looking at a sample by hand: `CQ_LOOK="js8 js8/A_2_9.wav [RATE|fm=HZ] [from=S]"`.
#[test]
fn look() {
    let Ok(what) = std::env::var("CQ_LOOK") else { return };
    let words: Vec<&str> = what.split(' ').collect();
    let option = |name: &str| words.iter().find_map(|w| w.strip_prefix(name)).and_then(|v| v.parse::<f64>().ok());
    let rate = option("rate=").unwrap_or(48_000.0);
    let mut sample = match words[1].rsplit_once('.').expect("a kind of file").1 {
        "wav" => Sample::wav(words[1]),
        "cu8" => Sample::cu8(words[1], rate),
        _ => Sample::cf32(words[1], rate),
    }
    .expect("found");
    if let Some(hz) = option("fm=") {
        sample = sample.fm(hz);
    }
    sample = sample.from(option("from=").unwrap_or(0.0)).within(option("before=").unwrap_or(0.0), 0.5);
    if let Some(hz) = option("tone=") {
        sample = sample.tuned(hz);
    }
    if let Some(seconds) = option("for=") {
        sample.iq.truncate((seconds * sample.rate) as usize);
    }
    let found = sample.decode(words[0], option("at=").unwrap_or(14e6)).expect("runs");
    let mut streams: BTreeMap<i64, String> = BTreeMap::new();
    for d in &found {
        match &d.payload {
            Payload::Stream { text } => *streams.entry(d.freq_hz as i64).or_default() += text,
            other => println!("{:?} dB {:.0} Hz: {other:?}", d.snr_db, d.freq_hz),
        }
    }
    streams.iter().for_each(|(hz, text)| println!("{hz} Hz: {text:?}"));
    println!("{} found, {:?}", found.len(), cq_decoders::health().get(words[0]));
}
