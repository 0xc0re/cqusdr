//! Recordings through the radio thread and the history, bit for bit.

use cq_proto::{Iq, IqSource, SourceError};
use cq_radio::{FileSource, Health, HistoryWriter, Options, Pace, Radio, Read};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const FAST: Options = Options { pace: Pace::Fast, repeat: false };
const SECOND: Duration = Duration::from_secs(1);

/// A made-up recording in the temporary directory, removed afterwards.
struct Made(PathBuf);

impl Made {
    fn new(label: &str, bytes: &[u8]) -> Self {
        let dir = std::env::temp_dir().join(format!("cq-radio-{}-{label}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temporary directory");
        let path = dir.join("test-7150kHz-250k.cs16");
        std::fs::write(&path, bytes).expect("temporary file");
        Self(path)
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().expect("made in a directory"));
    }
}

fn noise(samples: usize) -> Vec<u8> {
    let mut x = 1u32;
    let mut next = || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 16) as u16
    };
    (0..samples * 2).flat_map(|_| next().to_le_bytes()).collect()
}

fn append_bytes(samples: &[Iq], out: &mut Vec<u8>) {
    for part in samples.iter().flat_map(|s| [s.re, s.im]) {
        out.extend(((part * 32768.0) as i16).to_le_bytes());
    }
}

/// Never prints the contents, which are private.
fn assert_round_trip(path: &Path) {
    let original = std::fs::read(path).expect("readable recording");
    let whole = original.len() / 4 * 4;
    let writer = HistoryWriter::new(whole + whole / 50 + 200_000);
    let mut reader = writer.history().reader();
    let radio = Radio::spawn(FileSource::open(path, FAST).expect("opens"), writer).expect("starts");
    let (mut back, mut out, mut next) = (Vec::with_capacity(whole), Vec::new(), 0);
    loop {
        match reader.read(&mut out, SECOND) {
            Read::Samples { first, .. } => {
                assert_eq!(first, next);
                next += out.len() as u64;
                append_bytes(&out, &mut back);
            }
            Read::Closed => break,
            other => panic!("{other:?}"),
        }
    }
    let differs = back.iter().zip(&original).position(|(a, b)| a != b);
    assert_eq!((back.len(), differs), (whole, None), "length and first difference");
    assert_eq!(radio.state().health, Health::Stopped("the recording ended".into()));
}

#[test]
fn made_up_recording_survives_with_a_cut_off_end() {
    let mut bytes = noise(100_001);
    bytes.extend([1, 2, 3]);
    assert_round_trip(&Made::new("exact", &bytes).0);
}

#[test]
fn real_recordings_survive() {
    let Some(dir) = std::env::var_os("CQ_RECORDINGS") else {
        eprintln!("skipped: CQ_RECORDINGS is not set");
        return;
    };
    // The ADS-B file ends in the middle of a sample.
    for name in ["80m-3750kHz-500k.cs16", "repeater-146920kHz-250k.cs16", "adsb-1090MHz-2400k.cs16"] {
        assert_round_trip(&Path::new(&dir).join(name));
    }
}

#[test]
fn real_time_takes_as_long_as_it_should() {
    let file = Made::new("pace", &noise(125_000));
    let mut source = FileSource::open(&file.0, Options { pace: Pace::RealTime, repeat: false }).expect("opens");
    let start = Instant::now();
    while source.read().is_ok() {}
    let took = start.elapsed().as_secs_f64();
    assert!((0.499..0.8).contains(&took), "half a second took {took}");
}

#[test]
fn repeats_and_tunes_only_to_itself() {
    let file = Made::new("repeat", &noise(3000));
    let mut source = FileSource::open(&file.0, Options { pace: Pace::Fast, repeat: true }).expect("opens");
    assert!(source.tune(7_150_000.0, 250_000).is_ok());
    let chunks: Vec<_> = (0..4).map(|_| source.read().expect("repeats")).collect();
    assert_eq!(
        chunks.iter().map(|c| (c.epoch.id, c.first)).collect::<Vec<_>>(),
        [(0, 0), (0, 2500), (0, 3000), (0, 5500)]
    );
    assert_eq!(chunks[0].samples, chunks[2].samples);
    assert!(matches!(source.tune(7_150_000.0, 500_000), Err(SourceError::Unsupported(_))));
    assert!(matches!(source.tune(3_750_000.0, 250_000), Err(SourceError::Unsupported(_))));
    assert!(source.tune(7_150_000.0, 250_000).is_ok());
    let c = source.read().expect("continues");
    assert_eq!((c.epoch.id, c.first), (1, 0));
}
