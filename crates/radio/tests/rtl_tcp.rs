//! `ConnectorSource` against a made-up `rtl_tcp`.

use cq_proto::{IqSource, SourceError, source::Setup};
use cq_radio::ConnectorSource;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener},
    sync::mpsc::{Receiver, channel},
    thread,
    time::{Duration, Instant},
};

/// Sends 130 for I and 0 for Q, an odd number of bytes at a time, and passes on the commands it gets.
fn stick(greeting: &'static [u8]) -> (SocketAddr, Receiver<(u8, i32)>) {
    let listen = TcpListener::bind("127.0.0.1:0").expect("a port");
    let (at, (tell, told)) = (listen.local_addr().expect("bound"), channel());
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
            let _ = stream.write_all(greeting);
            let mut n = 0;
            loop {
                let bytes: Vec<u8> = (n..n + 4999).map(|n| if n % 2 == 0 { 130 } else { 0 }).collect();
                n += 4999;
                if stream.write_all(&bytes).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
    });
    (at, told)
}

#[test]
fn reads_a_stick_and_sets_it() {
    let (at, told) = stick(b"RTL0\0\0\0\x05\0\0\0\x1d");
    let mut source = ConnectorSource::rtl_tcp(at, 146e6, 2_400_000).expect("covered");
    source.set_up(&Setup { gain: "20.5".into(), ppm: -3.0, ..Setup::default() });
    let mut heard = 0;
    while heard < 50_000 {
        let chunk = source.read().expect("samples");
        heard += chunk.samples.len();
        assert!(chunk.samples.iter().all(|z| (z.re - 2.5 / 127.5).abs() < 1e-6 && z.im == -1.0), "I and Q swapped");
    }
    source.tune(162.4e6, 1_024_000).expect("covered");
    let end = Instant::now() + Duration::from_secs(2);
    let mut got = Vec::new();
    while Instant::now() < end && !got.contains(&(1, 162_400_000)) {
        got.extend(told.recv_timeout(Duration::from_millis(100)));
    }
    assert_eq!(got, [(3, 1), (4, 205), (5, -3), (2, 2_400_000), (1, 146_000_000), (2, 1_024_000), (1, 162_400_000)]);
}

#[test]
fn refuses_what_it_cannot_do() {
    let (at, _told) = stick(b"SSH-2.0-hello");
    assert!(ConnectorSource::rtl_tcp(at, 7e6, 2_400_000).is_err(), "too low");
    assert!(ConnectorSource::rtl_tcp(at, 146e6, 500_000).is_err(), "too slow");
    let mut source = ConnectorSource::rtl_tcp(at, 146e6, 2_400_000).expect("covered");
    assert!(matches!(source.read(), Err(SourceError::Lost(why)) if why.contains("no rtl_tcp")));
}

/// Sends this byte at so many samples a second. `None` greets and then sends nothing.
fn paced(rate: Option<u32>, byte: u8) -> SocketAddr {
    let listen = TcpListener::bind("127.0.0.1:0").expect("a port");
    let at = listen.local_addr().expect("bound");
    thread::spawn(move || {
        for mut stream in listen.incoming().flatten() {
            let _ = stream.write_all(b"RTL0\0\0\0\x05\0\0\0\x1d");
            let (began, mut sent) = (Instant::now(), 0);
            loop {
                // What waited before somebody listened comes at once, as from a real one.
                let due = rate.map_or(0, |r| ((began.elapsed().as_secs_f64() + 0.4) * f64::from(r)) as usize);
                if stream.write_all(&vec![byte; (due - sent) * 2]).is_err() {
                    break;
                }
                sent = due;
                thread::sleep(Duration::from_millis(10));
            }
        }
    });
    at
}

fn measured(at: SocketAddr, rate: u32, time: Duration) -> Result<cq_radio::Measured, String> {
    ConnectorSource::rtl_tcp(at, 146e6, rate).expect("covered").measure(time)
}

#[test]
fn measures_what_really_comes() {
    let time = Duration::from_secs(2);
    let good = measured(paced(Some(1_024_000), 130), 1_024_000, time).expect("samples");
    assert!((good.rate() / 1_024_000.0 - 1.0).abs() < 0.02, "{good:?}: {}", good.rate());
    assert_eq!(good.full, 0);
    // A tenth is lost on the way. The source itself would fill that up.
    let less = measured(paced(Some(921_600), 255), 1_024_000, time).expect("samples");
    assert!((less.rate() / 921_600.0 - 1.0).abs() < 0.02, "{less:?}: {}", less.rate());
    assert_eq!(less.full_share(), 1.0);
    // So few that it never comes to an end by counting them.
    let few = measured(paced(Some(20), 130), 1_024_000, time).expect("samples");
    assert!(few.rate() < 100.0, "{few:?}");
}

#[test]
fn a_radio_that_cannot_be_measured_says_why() {
    let time = Duration::from_secs(2);
    let why = |at| measured(at, 1_024_000, time).expect_err("nothing comes");
    assert_eq!(why(paced(None, 0)), "no samples for 3 seconds at 1024000 per second");
    let taken = TcpListener::bind("127.0.0.1:0").expect("a port");
    let at = taken.local_addr().expect("bound");
    assert!(why(at).contains("another one may be using it"));
    drop(taken);
    let refused = why(at);
    assert!(refused.contains(&at.to_string()) && refused.contains("refused"), "{refused}");
}
