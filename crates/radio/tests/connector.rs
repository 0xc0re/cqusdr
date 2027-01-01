//! `ConnectorSource` against a fake radio program that misbehaves on demand.

use cq_proto::{Iq, IqChunk, IqSource, SourceError, source::Setup};
use cq_radio::{ConnectorSource, Health, HistoryWriter, Radio, Read};
use std::{
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

const RATE: u32 = 250_000;

/// Streams samples whose I is the center in kHz last asked for and whose Q
/// counts down from -1, so stale, lost or shifted data all show.
struct Fake {
    data: SocketAddr,
    control: SocketAddr,
    commands: Receiver<String>,
    silent: Arc<AtomicBool>,
    /// Going up by one drops all connections.
    cut: Arc<AtomicU64>,
}

impl Fake {
    /// `splits` are the sizes of successive TCP writes.
    fn start(splits: &'static [usize]) -> Self {
        let listen = || TcpListener::bind("127.0.0.1:0").expect("free port");
        let (data, control) = (listen(), listen());
        let (sender, commands) = mpsc::channel();
        let (silent, cut, center) =
            (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let fake = Self {
            data: data.local_addr().expect("bound"),
            control: control.local_addr().expect("bound"),
            commands,
            silent: silent.clone(),
            cut: cut.clone(),
        };
        let tuned = center.clone();
        thread::spawn(move || {
            for stream in control.incoming().flatten() {
                let (sender, tuned) = (sender.clone(), tuned.clone());
                thread::spawn(move || {
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        if let Some(hz) = line.strip_prefix("center_freq:") {
                            // The tuner needs a moment, as the real one does.
                            thread::sleep(Duration::from_millis(20));
                            tuned.store(hz.parse().expect("whole hertz"), SeqCst);
                        }
                        let _ = sender.send(line);
                    }
                });
            }
        });
        thread::spawn(move || {
            for stream in data.incoming().flatten() {
                let (silent, cut, center) = (silent.clone(), cut.clone(), center.clone());
                thread::spawn(move || stream_samples(stream, splits, &silent, &cut, &center));
            }
        });
        fake
    }

    fn source(&self, center_hz: f64) -> ConnectorSource {
        ConnectorSource::new(self.data, self.control, center_hz, RATE).expect("valid band")
    }
}

fn stream_samples(mut to: TcpStream, splits: &[usize], silent: &AtomicBool, cut: &AtomicU64, center: &AtomicU64) {
    to.set_nodelay(true).expect("socket option");
    let born = cut.load(SeqCst);
    let start = Instant::now();
    let (mut n, mut sizes) = (0u32, splits.iter().cycle());
    while cut.load(SeqCst) == born {
        let batch: Vec<u8> = (n..n + 500)
            .flat_map(|n| [(center.load(SeqCst) / 1000) as f32, -1.0 - n as f32])
            .flat_map(f32::to_le_bytes)
            .collect();
        n += 500;
        let mut rest = batch.as_slice();
        while !rest.is_empty() && !silent.load(SeqCst) {
            let (now, later) = rest.split_at(rest.len().min(*sizes.next().expect("cycles")));
            if to.write_all(now).is_err() {
                return;
            }
            rest = later;
        }
        let due = start + Duration::from_secs_f64(f64::from(n) / f64::from(RATE));
        thread::sleep(due.saturating_duration_since(Instant::now()));
    }
}

#[test]
fn settings_go_out_when_they_change_and_again_after_an_outage() {
    let fake = Fake::start(&[4096]);
    let mut source = fake.source(7_000_000.0);
    let setup = |gain: &str| Setup {
        steps: Vec::new(),
        antenna: Some("Antenna A".into()),
        gain: gain.into(),
        ppm: 0.0,
        settings: Some("rfnotch_ctrl=true".into()),
        ..Setup::default()
    };
    source.set_up(&setup("auto"));
    read_samples(&mut source, 500);
    let sent = |n: usize| -> Vec<String> {
        (0..n).map(|_| fake.commands.recv_timeout(Duration::from_secs(2)).expect("a command")).collect()
    };
    let all = ["antenna:Antenna A", "settings:rfnotch_ctrl=true", "rf_gain:auto", "ppm:0", "samp_rate:250000"];
    assert_eq!(sent(6)[..5], all);
    source.set_up(&setup("RFGR=2,IFGR=30"));
    source.set_up(&setup("RFGR=2,IFGR=30"));
    source.tune(7_100_000.0, RATE).expect("tunes");
    assert_eq!(sent(3), ["rf_gain:RFGR=2,IFGR=30", "samp_rate:250000", "center_freq:7100000"]);
    fake.cut.fetch_add(1, SeqCst);
    while source.read().is_ok() {}
    let back = Instant::now();
    while source.read().is_err() {
        assert!(back.elapsed() < Duration::from_secs(5));
    }
    assert_eq!(sent(3)[2], "rf_gain:RFGR=2,IFGR=30");
}

/// Every sample is whole and from the right band, and none is missing.
fn assert_clean(samples: &[Iq], khz: f32) {
    for (i, s) in samples.iter().enumerate() {
        assert_eq!(*s, Iq::new(khz, samples[0].im - i as f32), "sample {i}");
    }
}

fn read_samples(source: &mut ConnectorSource, count: usize) -> (IqChunk, Vec<Iq>) {
    let first = source.read().expect("samples");
    let (mut all, mut next) = (first.samples.clone(), first.first + first.samples.len() as u64);
    while all.len() < count {
        let c = source.read().expect("samples");
        assert_eq!((c.epoch, c.first), (first.epoch, next));
        next += c.samples.len() as u64;
        all.extend(c.samples);
    }
    (first, all)
}

#[test]
fn stays_aligned_however_tcp_splits_the_stream() {
    for splits in [&[1][..], &[7, 9, 1, 3], &[4], &[5, 1441, 2, 63], &[4001]] {
        let fake = Fake::start(splits);
        let mut source = fake.source(7_150_000.0);
        let (first, all) = read_samples(&mut source, 20_000);
        assert_eq!((first.epoch.id, first.first, first.epoch.rate), (0, 0, RATE));
        assert_clean(&all, 7150.0);
        // About 60 ms at the start were thrown away.
        assert!(all[0].im < -0.06 * RATE as f32 * 0.9, "{}", all[0].im);
    }
}

#[test]
fn a_retune_starts_a_clean_new_epoch() {
    let fake = Fake::start(&[13, 4099]);
    let mut source = fake.source(7_150_000.0);
    read_samples(&mut source, 5000);
    // Let a backlog of the old band build up.
    thread::sleep(Duration::from_millis(200));
    source.tune(14_175_000.0, RATE).expect("accepted");
    let (first, all) = read_samples(&mut source, 20_000);
    assert_eq!((first.epoch.id, first.first, first.epoch.center_hz), (1, 0, 14_175_000.0));
    assert_clean(&all, 14_175.0);
    let sent: Vec<_> = fake.commands.try_iter().collect();
    assert_eq!(sent, ["samp_rate:250000", "center_freq:7150000", "samp_rate:250000", "center_freq:14175000"]);

    for (center, rate) in [(f64::NAN, RATE), (-1.0, RATE), (7e6, 0), (7e6, u32::MAX)] {
        assert!(matches!(source.tune(center, rate), Err(SourceError::Unsupported(_))));
    }
    assert_eq!(source.read().expect("undisturbed").epoch.id, 1);
}

#[test]
fn an_outage_leaves_a_gap_of_the_right_length() {
    let fake = Fake::start(&[11]);
    let mut source = fake.source(7_150_000.0);
    let started = Instant::now();
    let (before, _) = read_samples(&mut source, 5000);
    fake.cut.fetch_add(1, SeqCst);
    let mut end = 0;
    loop {
        match source.read() {
            Ok(c) => end = c.first + c.samples.len() as u64,
            Err(SourceError::Lost(_)) => break,
            Err(e) => panic!("{e}"),
        }
    }
    let after = loop {
        match source.read() {
            Ok(c) => break c,
            Err(SourceError::Lost(_)) => assert!(started.elapsed() < Duration::from_secs(5), "never came back"),
            Err(e) => panic!("{e}"),
        }
    };
    assert_eq!(after.epoch, before.epoch);
    assert!(after.first > end + u64::from(RATE) / 5, "{} after {end}", after.first);
    assert!(after.first as f64 / f64::from(RATE) <= started.elapsed().as_secs_f64());
    // The restarted program was told the band again.
    assert_eq!(fake.commands.try_iter().filter(|c| c == "center_freq:7150000").count(), 2);
}

fn wait_for(radio: &Radio, limit: Duration, wanted: impl Fn(&Health) -> bool) -> Duration {
    let start = Instant::now();
    while !wanted(&radio.state().health) {
        assert!(start.elapsed() < limit, "still {:?} after {limit:?}", radio.state());
        thread::sleep(Duration::from_millis(5));
    }
    start.elapsed()
}

#[test]
fn the_radio_reports_a_stall_reconnects_and_tunes() {
    let second = Duration::from_secs(1);
    let fake = Fake::start(&[4099]);
    let writer = HistoryWriter::new(64 << 20);
    let mut reader = writer.history().reader();
    let radio = Radio::spawn(fake.source(7_150_000.0), writer).expect("starts");
    wait_for(&radio, second, |h| *h == Health::Running);

    fake.silent.store(true, SeqCst);
    let noticed = wait_for(&radio, 2 * second, |h| *h == Health::Lost);
    assert!(noticed > second, "{noticed:?} is too jumpy");
    let last = radio.state().last_sample.expect("had samples");
    assert!(last.elapsed().expect("in the past") >= second);
    // Then it gives the connection up by itself and tries again.
    wait_for(&radio, 3 * second, |h| matches!(h, Health::Reconnecting(_)));
    fake.silent.store(false, SeqCst);
    wait_for(&radio, 2 * second, |h| *h == Health::Running);

    // A band change made during an outage holds once the radio is back.
    fake.cut.fetch_add(1, SeqCst);
    wait_for(&radio, second, |h| matches!(h, Health::Reconnecting(_)));
    radio.tune(14_175_000.0, RATE).expect("remembered");
    assert!(matches!(radio.tune(0.0, RATE), Err(SourceError::Unsupported(_))));
    let start = Instant::now();
    while radio.state().epoch.is_none_or(|e| e.id != 1) {
        assert!(start.elapsed() < 3 * second, "{:?}", radio.state());
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(second / 10);
    drop(radio);

    // The history tells the same story: samples, a gap, more, then the new band.
    let (mut story, mut out) = (Vec::new(), Vec::new());
    loop {
        let event = match reader.read(&mut out, second) {
            Read::Samples { epoch, .. } => format!("epoch {}", epoch.id),
            Read::Gap(_) => "gap".into(),
            Read::Closed => break,
            Read::Waiting => panic!("the writer is gone"),
        };
        if story.last() != Some(&event) {
            story.push(event);
        }
    }
    assert_eq!(story, ["epoch 0", "gap", "epoch 0", "epoch 1"]);
}

#[test]
fn nobody_there_is_reported_not_fatal() {
    let nobody = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).expect("free port");
    let source = ConnectorSource::new(nobody, nobody, 7e6, RATE).expect("valid band");
    let radio = Radio::spawn(source, HistoryWriter::new(1 << 20)).expect("starts");
    wait_for(&radio, Duration::from_secs(1), |h| matches!(h, Health::Reconnecting(_)));
    assert_eq!(radio.state().last_sample, None);
}
