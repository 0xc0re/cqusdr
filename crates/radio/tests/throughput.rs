//! Many readers at the radio's top speed.

use cq_proto::{Epoch, Iq, IqChunk};
use cq_radio::{HistoryWriter, Read};
use std::{
    thread,
    time::{Duration, Instant},
};

const RATE: u32 = 8_000_000;
/// 5 ms, a prime number of samples so chunks never line up with blocks.
const CHUNK: u64 = 40_009;
const SECONDS: u64 = 3;

fn value(n: u64) -> f32 {
    ((n % 65_521) as f32 - 32_760.0) / 32768.0
}

#[test]
fn nothing_is_lost_at_8_million_samples_per_second() {
    let epoch = Epoch { id: 0, center_hz: 1e7, rate: RATE, started_ms: 0 };
    let mut writer = HistoryWriter::new(200 << 20);
    let history = writer.history();
    let chunks = SECONDS * u64::from(RATE) / CHUNK;

    let live: Vec<_> = (0..6)
        .map(|_| {
            let mut reader = history.reader();
            thread::spawn(move || {
                let (mut out, mut next) = (Vec::new(), 0u64);
                loop {
                    match reader.read(&mut out, Duration::from_secs(1)) {
                        Read::Samples { first, .. } => {
                            assert_eq!(first, next);
                            let wrong = out.iter().zip(first..).find(|(s, n)| **s != Iq::new(value(*n), -value(*n)));
                            assert_eq!(wrong, None);
                            next += out.len() as u64;
                        }
                        Read::Closed => return next,
                        other => panic!("{other:?} at {next}"),
                    }
                }
            })
        })
        .collect();

    // Readers that jump around as fast as they can must not disturb the others.
    let jumping: Vec<_> = (0..2)
        .map(|_| {
            let mut reader = history.reader();
            thread::spawn(move || {
                let (mut out, mut jumps) = (Vec::new(), 0u64);
                loop {
                    // Every 97th jump goes live, where the end is seen.
                    let _ = reader.seek_seconds_ago((jumps % 97) as f64 * 0.05);
                    match reader.read(&mut out, Duration::from_millis(5)) {
                        Read::Samples { first, .. } => assert_eq!(out[0].re, value(first)),
                        Read::Closed => return jumps,
                        _ => {}
                    }
                    jumps += 1;
                }
            })
        })
        .collect();

    let start = Instant::now();
    let (mut slowest, mut latest) = (Duration::ZERO, Duration::ZERO);
    for i in 0..chunks {
        let first = i * CHUNK;
        let samples = (first..first + CHUNK).map(|n| Iq::new(value(n), -value(n))).collect();
        let due = start + Duration::from_secs_f64((first + CHUNK) as f64 / f64::from(RATE));
        thread::sleep(due.saturating_duration_since(Instant::now()));
        let before = Instant::now();
        writer.write(&IqChunk { epoch, first, samples });
        slowest = slowest.max(before.elapsed());
        latest = latest.max(due.elapsed());
    }
    let took = start.elapsed().as_secs_f64();
    drop(writer);
    for r in live {
        assert_eq!(r.join().expect("reader is fine"), chunks * CHUNK);
    }
    let jumps: u64 = jumping.into_iter().map(|j| j.join().expect("jumper is fine")).sum();
    let signal = (chunks * CHUNK) as f64 / f64::from(RATE);
    println!("{signal:.2} s of signal in {took:.2} s, slowest write {slowest:?}, latest {latest:?}, {jumps} jumps");
    // On a shared machine the speed is told but says nothing.
    let is_slow = std::env::var_os("CQ_SLOW").is_some();
    assert!(is_slow || took < signal + 1.0, "could not keep up: {took:.2} s for {signal:.2} s");
}
