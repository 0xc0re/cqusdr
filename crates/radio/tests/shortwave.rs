//! RTL-SDR sticks below 24 MHz, against a made-up `rtl_tcp` that writes down what it is told.

use cq_proto::{
    IqSource,
    source::{Setup, Stick},
};
use cq_radio::ConnectorSource;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering::SeqCst},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

const RATE: u32 = 1_024_000;
const SAMPLES: (u8, i32) = (2, RATE as i32);

struct Fake {
    at: SocketAddr,
    told: Receiver<(u8, i32)>,
    /// Goes up to end the connection.
    cut: Arc<AtomicU32>,
}

impl Fake {
    fn start() -> Self {
        let listen = TcpListener::bind("127.0.0.1:0").expect("a port");
        let (at, (tell, told)) = (listen.local_addr().expect("bound"), channel());
        let cut = Arc::new(AtomicU32::new(0));
        let cuts = cut.clone();
        thread::spawn(move || {
            for mut stream in listen.incoming().flatten() {
                let (tell, mut from) = (tell.clone(), stream.try_clone().expect("clones"));
                thread::spawn(move || {
                    let mut command = [0; 5];
                    while from.read_exact(&mut command).is_ok() {
                        let [number, a, b, c, d] = command;
                        let _ = tell.send((number, i32::from_be_bytes([a, b, c, d])));
                    }
                });
                let now = cuts.load(SeqCst);
                let _ = stream.write_all(b"RTL0\0\0\0\x05\0\0\0\x1d");
                while cuts.load(SeqCst) == now && stream.write_all(&[130; 20_480]).is_ok() {
                    thread::sleep(Duration::from_millis(10));
                }
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        });
        Self { at, told, cut }
    }

    fn source(&self, stick: Option<Stick>, center_hz: f64) -> ConnectorSource {
        ConnectorSource::stick(self.at, stick, center_hz, RATE).expect("covered")
    }

    /// All it was told until now.
    fn told(&self) -> Vec<(u8, i32)> {
        let mut all = Vec::new();
        while let Ok(one) = self.told.recv_timeout(Duration::from_millis(300)) {
            all.push(one);
        }
        all
    }

    fn lose(&self, source: &mut ConnectorSource) {
        self.cut.fetch_add(1, SeqCst);
        while source.read().is_ok() {}
        let since = Instant::now();
        while source.read().is_err() {
            assert!(since.elapsed() < Duration::from_secs(5), "it comes back");
        }
    }
}

fn setup(stick: Option<Stick>, gain: &str) -> Setup {
    Setup { gain: gain.into(), stick, ..Setup::default() }
}

/// On 2 m with its gain set.
fn on_2m(fake: &Fake, stick: Option<Stick>, setup: &Setup) -> ConnectorSource {
    let mut source = fake.source(stick, 146e6);
    source.set_up(setup);
    source.read().expect("samples");
    source
}

#[test]
fn direct_sampling_goes_on_and_off_with_the_band() {
    let (fake, direct) = (Fake::start(), Some(Stick::Direct));
    let mut source = on_2m(&fake, direct, &setup(direct, "20.5"));
    assert_eq!(fake.told(), [(9, 0), (3, 1), (4, 205), (5, 0), SAMPLES, (1, 146_000_000)]);
    source.tune(7.15e6, RATE).expect("covered");
    // Gain does nothing there, so it is kept for later.
    source.set_up(&setup(direct, "30"));
    assert_eq!(fake.told(), [(9, 2), SAMPLES, (1, 7_150_000)]);
    source.tune(14.2e6, RATE).expect("covered");
    assert_eq!(fake.told(), [SAMPLES, (1, 14_200_000)]);
    // The tuner has forgotten its gain when it comes back.
    source.tune(146e6, RATE).expect("covered");
    assert_eq!(fake.told(), [(9, 0), SAMPLES, (1, 146_000_000), (3, 1), (4, 300)]);
}

#[test]
fn a_connection_that_comes_back_finds_the_stick_where_it_should_be() {
    let (fake, direct) = (Fake::start(), Some(Stick::Direct));
    let mut source = on_2m(&fake, direct, &setup(direct, "20.5"));
    source.tune(7.15e6, RATE).expect("covered");
    fake.told();
    fake.lose(&mut source);
    assert_eq!(fake.told(), [(9, 2), (5, 0), SAMPLES, (1, 7_150_000)]);
    // The band changes while the connection is down.
    fake.cut.fetch_add(1, SeqCst);
    while source.read().is_ok() {}
    source.tune(146e6, RATE).expect("remembered");
    while source.read().is_err() {}
    assert_eq!(fake.told(), [(9, 0), (3, 1), (4, 205), (5, 0), SAMPLES, (1, 146_000_000)]);
    // rtl_tcp goes on without us, so it is left as others expect it.
    source.tune(7.15e6, RATE).expect("covered");
    source.read().expect("samples");
    fake.told();
    drop(source);
    assert_eq!(fake.told(), [(9, 0)]);
}

#[test]
fn automatic_gain_rests_during_direct_sampling() {
    let (fake, direct) = (Fake::start(), Some(Stick::Direct));
    let steps: Vec<String> = (0..=20).map(|n| format!("{n}")).collect();
    let mut source = fake.source(direct, 7.15e6);
    source.set_up(&Setup { steps, stick: direct, ..Setup::default() });
    // So weak that it would be turned up again and again.
    let until = Instant::now() + Duration::from_secs(4);
    while Instant::now() < until {
        source.read().expect("samples");
    }
    assert_eq!(fake.told(), [(9, 2), (5, 0), SAMPLES, (1, 7_150_000)]);
    source.tune(146e6, RATE).expect("covered");
    assert_eq!(fake.told(), [(9, 0), SAMPLES, (1, 146_000_000), (3, 1), (4, 150)]);
}

#[test]
fn an_upconverter_is_only_seen_by_the_stick() {
    let (fake, up) = (Fake::start(), Some(Stick::Upconverter(125_000_250.0)));
    let mut source = on_2m(&fake, up, &setup(up, "20.5"));
    assert_eq!(fake.told().last(), Some(&(1, 146_000_000)));
    source.tune(7.15e6, RATE).expect("covered");
    assert_eq!(fake.told(), [SAMPLES, (1, 132_150_250)]);
    assert_eq!(source.read().expect("samples").epoch.center_hz, 7.15e6);
    source.tune(50.3e6, RATE).expect("covered");
    assert_eq!(fake.told(), [SAMPLES, (1, 175_300_250)]);
    fake.lose(&mut source);
    assert_eq!(fake.told().last(), Some(&(1, 175_300_250)));
}

#[test]
fn another_choice_counts_at_once() {
    let fake = Fake::start();
    let mut source = fake.source(Some(Stick::V4), 7.15e6);
    source.set_up(&setup(Some(Stick::V4), "20.5"));
    let first = source.read().expect("samples").epoch.id;
    assert_eq!(fake.told().last(), Some(&(1, 7_150_000)));
    source.set_up(&setup(Some(Stick::Direct), "20.5"));
    assert_eq!(fake.told(), [(9, 2), SAMPLES, (1, 7_150_000)]);
    assert!(source.read().expect("samples").epoch.id > first, "what comes now is another signal");
    source.set_up(&setup(Some(Stick::Upconverter(125e6)), "20.5"));
    assert_eq!(fake.told(), [(9, 0), SAMPLES, (1, 132_150_000), (3, 1), (4, 205)]);
}

#[test]
fn the_bias_tee_is_named_only_once_it_was_on() {
    let fake = Fake::start();
    let (off, on) = (setup(None, "20.5"), Setup { bias_tee: true, ..setup(None, "20.5") });
    let mut source = on_2m(&fake, None, &off);
    assert!(fake.told().iter().all(|(number, _)| ![9, 14].contains(number)), "as before");
    source.set_up(&on);
    source.set_up(&on);
    assert_eq!(fake.told(), [(14, 1)]);
    fake.lose(&mut source);
    assert!(fake.told().contains(&(14, 1)));
    // Switched off while the connection is down.
    fake.cut.fetch_add(1, SeqCst);
    while source.read().is_ok() {}
    source.set_up(&off);
    while source.read().is_err() {}
    assert!(fake.told().contains(&(14, 0)));
    source.set_up(&on);
    fake.told();
    drop(source);
    assert_eq!(fake.told(), [(14, 0)]);
}

#[test]
fn each_stick_has_its_limits() {
    let at = Fake::start().at;
    let ok = |stick, hz| ConnectorSource::stick(at, stick, hz, RATE).is_ok();
    for stick in [Some(Stick::V4), Some(Stick::Direct)] {
        assert!(ok(stick, 500e3) && ok(stick, 1.766e9) && !ok(stick, 499e3) && !ok(stick, f64::NAN));
    }
    assert!(!ok(None, 23.9e6) && ok(None, 24e6));
    assert!(ok(Some(Stick::Upconverter(125e6)), 1e3) && !ok(Some(Stick::Upconverter(125e6)), 0.0));
}

#[test]
fn a_stick_that_became_a_usual_one_during_an_outage_leaves_direct_sampling() {
    let (fake, direct) = (Fake::start(), Some(Stick::Direct));
    let mut source = fake.source(direct, 7.15e6);
    source.set_up(&setup(direct, "20.5"));
    source.read().expect("samples");
    fake.told();
    fake.cut.fetch_add(1, SeqCst);
    while source.read().is_ok() {}
    source.set_up(&setup(None, "20.5"));
    source.tune(146e6, RATE).expect("remembered");
    while source.read().is_err() {}
    assert_eq!(fake.told(), [(9, 0), (3, 1), (4, 205), (5, 0), SAMPLES, (1, 146_000_000)]);
}

#[test]
fn voltage_that_was_switched_off_is_switched_off_again_after_an_outage() {
    let fake = Fake::start();
    let (off, on) = (setup(None, "20.5"), Setup { bias_tee: true, ..setup(None, "20.5") });
    let mut source = on_2m(&fake, None, &on);
    source.set_up(&off);
    fake.told();
    // The connection may have ended before the command got there.
    fake.lose(&mut source);
    assert!(fake.told().contains(&(14, 0)));
}

#[test]
fn a_measurement_leaves_neither_voltage_nor_direct_sampling() {
    let (fake, direct) = (Fake::start(), Some(Stick::Direct));
    let mut source = fake.source(direct, 7.15e6);
    source.set_up(&Setup { bias_tee: true, ..setup(direct, "20.5") });
    source.measure(Duration::from_millis(200)).expect("samples");
    assert!(fake.told().contains(&(14, 1)));
    drop(source);
    assert_eq!(fake.told(), [(9, 0), (14, 0)]);
}
