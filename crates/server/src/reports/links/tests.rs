//! Against stand-ins on this machine. Nothing here may reach the real sites.

use super::*;
use cq_proto::{At, Payload, privacy::Topic};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
};

const EPOCH: Epoch = Epoch { id: 1, center_hz: 7e6, rate: 1000, started_ms: 1_000_000 };
const PATIENCE: Duration = Duration::from_secs(10);

/// Everything goes to these ports here, whatever is switched on.
fn sites(aprs: u16, sondehub: u16) -> Sites {
    Sites {
        aprs: ("127.0.0.1".into(), aprs),
        sondehub: ("127.0.0.1".into(), sondehub),
        balloons_every: Duration::from_millis(50),
        first_wait: Duration::from_millis(50),
    }
}

fn there() -> (TcpListener, u16) {
    let there = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = there.local_addr().expect("an address").port();
    (there, port)
}

fn accept(there: &TcpListener) -> TcpStream {
    let (stream, _) = there.accept().expect("connects");
    stream.set_read_timeout(Some(PATIENCE)).expect("set");
    stream
}

fn started(sites: Sites, station: Station, secrets: Secrets) -> Arc<Reports> {
    // An example call sign, which belongs to nobody.
    let station = Station { call: "K1ABC".into(), grid: "FN42ll".into(), ..station };
    let reports = Reports::to(sites, station.tidy().expect("valid"), secrets, true);
    reports.start().expect("starts");
    reports
}

fn until(what: impl Fn() -> bool) {
    let begun = Instant::now();
    while !what() {
        assert!(begun.elapsed() < PATIENCE, "it never happened");
        thread::sleep(Duration::from_millis(5));
    }
}

fn line(from: &mut impl BufRead) -> String {
    let mut line = String::new();
    from.read_line(&mut line).expect("a line");
    line
}

fn hear(reports: &Arc<Reports>, packet: &str) {
    reports.raw_lines("aprs", 144.39e6).expect("wanted")(format!("[0.2] {packet}").as_bytes());
}

#[test]
fn packets_reach_the_network_once_and_only_when_it_knows_us() {
    let (there, port) = there();
    let reports = started(sites(port, 9), Station { aprs: true, ..Station::default() }, Secrets::default());
    let mut stream = accept(&there);
    let mut from = BufReader::new(stream.try_clone().expect("a copy"));
    let hello = line(&mut from);
    assert!(hello.starts_with("user K1ABC-10 pass ") && hello.contains(" vers cqusdr "), "{hello}");
    hear(&reports, "W9XYZ>APRS,WIDE1-1*:>one");
    hear(&reports, "W9XYZ>APRS,WIDE2-1*:>one");
    hear(&reports, "W9XYZ>APRS,NOGATE:>secret");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(lock(&reports.inner).links.aprs.sent, 0, "nothing before the server agrees");
    stream.write_all(b"# test 1.0\r\n# logresp K1ABC-10 verified, server TEST\r\n").expect("written");
    assert_eq!(line(&mut from), "W9XYZ>APRS,WIDE1-1*,qAO,K1ABC-10:>one\r\n");
    hear(&reports, "W9XYZ>APRS:>two");
    assert_eq!(line(&mut from), "W9XYZ>APRS,qAO,K1ABC-10:>two\r\n");
    until(|| lock(&reports.inner).links.aprs.sent == 2);

    // It comes back after the server went away.
    drop((stream, from));
    let stream = accept(&there);
    let mut from = BufReader::new(stream);
    assert_eq!(line(&mut from), hello);

    // Switched off, the connection ends, and nothing more is kept.
    let off = Station { aprs: false, ..reports.station() };
    reports.change(off);
    assert_eq!(line(&mut from), "", "it ends");
    hear(&reports, "W9XYZ>APRS:>three");
    assert!(lock(&reports.inner).links.packets.is_empty());
}

#[test]
fn a_wrong_passcode_is_shown_and_sends_nothing() {
    let (there, port) = there();
    let secrets = Secrets { aprs_passcode: "1".into(), ..Secrets::default() };
    let reports = started(sites(port, 9), Station { aprs: true, ..Station::default() }, secrets);
    hear(&reports, "W9XYZ>APRS:>one");
    let mut stream = accept(&there);
    let mut from = BufReader::new(stream.try_clone().expect("a copy"));
    assert!(line(&mut from).contains(" pass 1 "));
    stream.write_all(b"# logresp K1ABC-10 unverified, server TEST\r\n").expect("written");
    assert_eq!(line(&mut from), "");
    until(|| reports.describe()["aprs"]["trouble"].as_str().is_some_and(|t| t.contains("passcode")));
    let told = reports.describe().to_string();
    assert!(told.contains(r#""aprs_passcode":true"#) && !told.contains(r#":"1""#), "{told}");
}

/// Reads a request and answers it.
fn answer(there: &TcpListener, status: &str) -> (String, Value) {
    let mut stream = accept(there);
    let mut from = BufReader::new(stream.try_clone().expect("a copy"));
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        head += &line(&mut from);
    }
    let length = head.split("Content-Length: ").nth(1).and_then(|l| l.lines().next()?.parse().ok()).expect("a length");
    let mut body = vec![0; length];
    from.read_exact(&mut body).expect("a body");
    stream.write_all(format!("HTTP/1.1 {status}\r\n\r\nwell").as_bytes()).expect("answered");
    (head, serde_json::from_slice(&body).expect("json"))
}

#[test]
fn balloons_are_told_again_after_trouble_but_not_when_refused() {
    let (there, port) = there();
    let reports = started(sites(9, port), Station { sondehub: true, ..Station::default() }, Secrets::default());
    let raw = reports.raw_lines("rs41", 404e6).expect("wanted");
    let frame = |n: u32| {
        let at = crate::dates::Date::of(now_ms()).iso();
        format!(
            r#"{{"type": "RS41", "frame": {n}, "id": "X0000001", "datetime": "{at}", "lat": 42.8, "lon": -71.3, "alt": 12000.4}}"#
        )
    };
    raw(frame(1).as_bytes());
    raw(b"nonsense");
    let (head, one) = answer(&there, "503 Busy");
    assert!(head.starts_with("PUT /sondes/telemetry HTTP/1.0\r\n") && head.contains("\r\nDate: "), "{head}");
    assert_eq!((&one[0]["uploader_callsign"], &one[0]["frame"]), (&"K1ABC".into(), &1.into()));
    assert_eq!(one[0]["uploader_position"], serde_json::json!([42.479, -71.042, 0.0]));
    assert_eq!(answer(&there, "200 OK").1, one, "the same again");
    until(|| reports.describe()["sondehub"]["sent"] == 1);
    raw(frame(2).as_bytes());
    assert_eq!(answer(&there, "400 No").1[0]["frame"], 2);
    until(|| reports.describe()["sondehub"]["trouble"] == REFUSED);
    raw(frame(3).as_bytes());
    let (_, three) = answer(&there, "200 OK");
    assert_eq!((three.as_array().map(Vec::len), &three[0]["frame"]), (Some(1), &3.into()), "not the refused one");
}

fn item(topic: Topic, text: &str) -> Decoded {
    let payload = Payload::Message { text: text.into(), from: None, to: None, position: None };
    let at = At { epoch: 1, sample: 5000 };
    Decoded { decoder: "test".into(), at, freq_hz: 7e6, snr_db: None, drift: None, topic, payload }
}

/// The next packet of any kind: its first byte and what follows its length.
fn packet(from: &mut impl Read) -> (u8, Vec<u8>) {
    let mut byte = || {
        let mut one = [0];
        from.read_exact(&mut one).expect("a byte");
        one[0]
    };
    let (kind, mut length, mut shift) = (byte(), 0, 0);
    loop {
        let more = byte();
        length |= usize::from(more & 127) << shift;
        shift += 7;
        if more < 128 {
            break;
        }
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body).expect("a body");
    (kind, body)
}

fn owners_broker(port: u16) -> Station {
    Station {
        mqtt: true,
        mqtt_host: "127.0.0.1".into(),
        mqtt_port: port,
        mqtt_user: "me".into(),
        mqtt_prefix: "home/radio".into(),
        mqtt_topics: vec![Topic::HamContact],
        ..Station::default()
    }
}

#[test]
fn the_broker_gets_what_the_owner_allows_and_never_speech() {
    let (there, port) = there();
    let secrets = Secrets { mqtt_password: "pw".into(), ..Secrets::default() };
    let reports = started(sites(9, 9), owners_broker(port), secrets);
    for topic in [Topic::PrivateSpeech, Topic::AmateurSpeech, Topic::PublicSpeech, Topic::Aircraft, Topic::HamContact] {
        reports.heard(&item(topic, "one"), 7e6, &EPOCH);
    }
    let mut stream = accept(&there);
    let (kind, hello) = packet(&mut stream);
    assert!(kind == 0x10 && hello.starts_with(b"\0\x04MQTT\x04\xC2") && hello.ends_with(b"\0\x02me\0\x02pw"));
    stream.write_all(&[0x20, 2, 0, 0]).expect("welcomed");
    let (kind, first) = packet(&mut stream);
    let name = b"\0\x1Bhome/radio/ham_contact/test";
    assert!(kind == 0x30 && first.starts_with(name), "{}", String::from_utf8_lossy(&first));
    let says: Value = serde_json::from_slice(&first[name.len()..]).expect("json");
    assert_eq!((&says["time_ms"], &says["payload"]["text"]), (&1_005_000.into(), &"one".into()));
    until(|| reports.describe()["mqtt"]["sent"] == 1);
    assert!(!reports.describe().to_string().contains("pw"));
    reports.change(Station { mqtt: false, ..reports.station() });
    assert_eq!(packet(&mut stream).0, 0xE0, "it says goodbye");
}

#[test]
fn a_refusal_is_explained() {
    let (there, port) = there();
    let reports = started(sites(9, 9), owners_broker(port), Secrets::default());
    let mut stream = accept(&there);
    packet(&mut stream);
    stream.write_all(&[0x20, 2, 0, 5]).expect("refused");
    until(|| reports.describe()["mqtt"]["trouble"].as_str().is_some_and(|t| t.contains("password")));
}

#[test]
fn sites_that_are_down_or_stuck_hold_nobody_up() {
    // One that lets us in and then neither reads nor speaks, and two that are not there.
    let (stuck, port) = there();
    let all = Station { aprs: true, sondehub: true, ..owners_broker(port) };
    let reports = started(sites(9, 9), all, Secrets::default());
    let _stream = accept(&stuck);
    let raw = reports.raw_lines("aprs", 144.39e6).expect("wanted");
    let begun = Instant::now();
    for n in 0..5000 {
        reports.heard(&item(Topic::HamContact, "again"), 7e6, &EPOCH);
        raw(format!("[0] W9XYZ>APRS:>{n}").as_bytes());
    }
    assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
    let inner = lock(&reports.inner);
    assert!(inner.links.items.len() <= MOST_ITEMS && inner.links.packets.len() <= MOST_PACKETS);
    assert!(inner.links.said.len() <= MOST_SAID);
}

#[test]
fn every_try_waits_longer_than_the_last() {
    let (there, port) = there();
    let slower = Sites { first_wait: Duration::from_millis(300), ..sites(9, 9) };
    let _reports = started(slower, owners_broker(port), Secrets::default());
    let mut tries = Vec::new();
    for _ in 0..4 {
        drop(accept(&there));
        tries.push(Instant::now());
    }
    let waits: Vec<_> = tries.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(waits[0] >= Duration::from_millis(280) && waits[1] >= Duration::from_millis(580), "{waits:?}");
    assert!(waits[2] >= Duration::from_millis(1180), "{waits:?}");
}

#[test]
fn a_recording_is_never_passed_on() {
    let all = Station { aprs: true, sondehub: true, call: "K1ABC".into(), grid: "FN42".into(), ..owners_broker(9) };
    let reports = Reports::to(sites(9, 9), all, Secrets::default(), false);
    assert!(reports.raw_lines("aprs", 144.39e6).is_none() && reports.raw_lines("rs41", 404e6).is_none());
    reports.heard(&item(Topic::HamContact, "one"), 7e6, &EPOCH);
    assert!(lock(&reports.inner).links.items.is_empty());
}

#[test]
fn an_old_packet_stays_here() {
    let mut links = Links::default();
    let now = Instant::now();
    links.packet(b"W9XYZ>APRS,qAO,K1ABC-10:>one\r\n".to_vec(), now);
    links.packet(b"W9XYZ>APRS,qAO,K1ABC-10:>two\r\n".to_vec(), now + FRESH);
    assert!(links.next_packet(now + FRESH).is_some_and(|l| l.ends_with(b":>two\r\n")));
    assert!(links.next_packet(now + FRESH).is_none());
}

/// Real packets, sent by Dire Wolf's own generator.
/// `CQ_SAMPLES/reports/packets.wav` is made as its SOURCES.txt says.
#[test]
fn packets_made_by_dire_wolf() {
    let Some(folder) = std::env::var_os("CQ_SAMPLES") else {
        println!("skipped: CQ_SAMPLES is not set");
        return;
    };
    let Ok(file) = std::fs::read(std::path::Path::new(&folder).join("reports/packets.wav")) else {
        println!("skipped: there is no reports/packets.wav");
        return;
    };
    let (there, port) = there();
    let reports = started(sites(port, 9), Station { aprs: true, ..Station::default() }, Secrets::default());
    let mut stream = accept(&there);
    let mut from = BufReader::new(stream.try_clone().expect("a copy"));
    line(&mut from);
    stream.write_all(b"# logresp K1ABC-10 verified, server TEST\r\n").expect("written");

    let raw = reports.raw_lines("aprs", 144.39e6).expect("wanted");
    let epoch = Epoch { rate: 12_000, ..EPOCH };
    let mut decoder = cq_decoders::create_telling("aprs", 144.39e6, epoch, raw).expect("starts");
    // From 48 kHz to 12.
    let sound = file[44..]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|four| four.as_chunks().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 131_072.0).sum());
    let sound: Vec<f32> = sound.chain([0.0; 12_000]).collect();
    let mut found = Vec::new();
    for (n, block) in (0..).zip(sound.chunks(240)) {
        decoder.push(cq_proto::Samples::Audio(block), At { epoch: 1, sample: n * 240 }, &mut found);
    }
    assert_eq!(
        line(&mut from),
        "W9XYZ-9>APRS,WIDE1-1,WIDE2-1,qAO,K1ABC-10:!4903.50N/07201.75W>first, with a space \r\n"
    );
    assert_eq!(line(&mut from), "W2XYZ>APRS,W9XYZ*,qAO,K1ABC-10:>inside another\r\n");
    assert_eq!(line(&mut from), "W9XYZ>APRS,qAO,K1ABC-10:>last\r\n");
    until(|| lock(&reports.inner).links.aprs.sent == 3);
}

#[test]
fn only_a_connection_that_worked_shortens_the_wait() {
    let long = HEALTHY * 2;
    assert!(is_healthy(true, long));
    assert!(!is_healthy(false, long), "silent for two minutes");
    assert!(!is_healthy(true, Duration::from_secs(1)), "thrown out at once, again and again");
}

#[test]
fn nothing_waits_for_a_site_for_more_than_a_day() {
    let all = Station { aprs: true, sondehub: true, ..owners_broker(9) };
    let reports = Reports::to(sites(9, 9), all, Secrets::default(), true);
    reports.heard(&item(Topic::HamContact, "one"), 7e6, &EPOCH);
    reports.raw_lines("aprs", 144.39e6).expect("wanted")(b"[0] W9XYZ>APRS:>one");
    let left = || {
        let links = &lock(&reports.inner).links;
        (links.items.len(), links.packets.len(), links.said.len())
    };
    assert_eq!(left(), (1, 1, 1));
    reports.tidy(Instant::now() + STALE - Duration::from_secs(60));
    assert_eq!(left(), (1, 0, 0), "the owner's broker gets what it missed in a day");
    reports.tidy(Instant::now() + STALE);
    assert_eq!(left(), (0, 0, 0));
}
