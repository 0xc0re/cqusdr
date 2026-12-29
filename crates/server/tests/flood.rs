//! Two days of decoding in some seconds, far more of it than there ever is, and what the
//! server holds and writes afterwards. Alone in its process, or other tests would be counted.

use cq_proto::{
    At, Decoded, Epoch, Payload,
    decoder::{Position, Word},
    privacy::Topic,
};
use cq_server::{
    bands::{Bands, News},
    gallery::{Gallery, Item, Kind},
    heard::Heard,
    memory::Memory,
    metrics::memory_bytes,
    reports::{Reports, station::Station},
};
use std::{fs, path::Path, sync::Arc, time::Instant};

const RATE: u32 = 1000;
const MODES: [&str; 12] =
    ["ft8", "ft4", "wspr", "js8", "aprs", "ais", "adsb", "vdl2", "rs41", "sensors", "voice", "msk144"];

fn item(n: u64, epoch: u32, started_ms: u64, now_ms: u64) -> Decoded {
    let at = At { epoch, sample: (now_ms - started_ms) * u64::from(RATE) / 1000 };
    let hz = 7e6 + (n * 7919 % 300_000) as f64;
    let call = format!("K{}{:05X}", n % 10, n * 31 % 0xF_FFFF);
    let place = Position { lat: (n % 90) as f64, lon: (n % 180) as f64, radius_km: 9.0, altitude_ft: None };
    let word = |k: u64| Word { at, text: format!(" word{}", n * k % 1000), sure: 0.9, pause: 0.0 };
    let (decoder, topic, payload) = match n % 4 {
        0 => ("captions", Topic::PublicSpeech, Payload::Words { words: (1..12).map(word).collect(), draft: false }),
        1 => ("cwskim", Topic::HamContact, Payload::Stream { text: "TEST ".into() }),
        _ => {
            let text = format!("CQ {call} number {n}");
            let message = Payload::Message { text, from: Some(call), to: None, position: Some(place) };
            (MODES[(n / 4 % 12) as usize], Topic::HamContact, message)
        }
    };
    Decoded { decoder: decoder.into(), at, freq_hz: hz, snr_db: Some(-9.0), drift: None, topic, payload }
}

fn size_of(dir: &Path) -> u64 {
    fs::read_dir(dir).expect("there").map(|e| e.expect("fine").metadata().map_or(0, |m| m.len())).sum()
}

#[test]
fn a_flood_of_every_kind_takes_no_more_room_the_longer_it_lasts() {
    let dir = tempfile::tempdir().expect("a folder");
    let (gallery_dir, heard_dir) = (dir.path().join("gallery"), dir.path().join("heard"));
    let started_ms = cq_server::hub::now_ms();
    let epoch = |id| Epoch { id, center_hz: 7.15e6, rate: RATE, started_ms };
    let heard = Arc::new(Heard::open(&heard_dir, true).expect("opens"));
    let bands = Arc::new(Bands::new(Vec::new(), epoch(1), News::default()));
    let memory = Memory::with_log(heard.clone(), bands);
    // Everything is switched on and nothing is ever started, so nothing leaves this computer.
    let all = Station {
        call: "N0CALL".into(),
        grid: "FN42".into(),
        pskreporter: true,
        wsprnet: true,
        aprs: true,
        sondehub: true,
        mqtt: true,
        mqtt_topics: vec![Topic::HamContact, Topic::PublicSpeech],
        ..Station::default()
    };
    let reports = Reports::new(all, Default::default(), true);
    let packets = reports.raw_lines("aprs", 144.39e6).expect("wanted");
    let gallery = Gallery::open(&gallery_dir, 2_000_000).expect("opens").for_days(30);

    let began = Instant::now();
    let mut took = Vec::new();
    for part in 0..6u64 {
        for n in part * 60_000..(part + 1) * 60_000 {
            // Half a second later each time.
            let now_ms = started_ms + n * 500;
            let item = item(n, 1, started_ms, now_ms);
            memory.keep(&item, RATE);
            reports.heard(&item, 7e6, &epoch(1));
            packets(format!("[0] W9XYZ>APRS:>{n}").as_bytes());
            if n % 1000 == 0 {
                // What the server does by itself, more often.
                memory.forget_before(At { epoch: 1, sample: item.at.sample.saturating_sub(1500 * u64::from(RATE)) });
                heard.close();
                reports.tidy(Instant::now());
            }
            if n % 200 == 0 {
                let picture = Item {
                    id: 0,
                    kind: if n % 400 == 0 { Kind::Picture } else { Kind::Recording },
                    decoder: "sstv".into(),
                    freq_hz: 14.23e6,
                    mode: None,
                    at_ms: now_ms,
                    seconds: 60.0,
                    width: 320,
                    height: 240,
                    bytes: 0,
                    topic: Topic::HamContact,
                    asked: n % 3 == 0,
                    hidden: false,
                };
                assert!(gallery.add(picture, &[7; 10_000]));
                gallery.tidy(now_ms);
            }
        }
        took.push((memory_bytes().expect("Linux") >> 20, size_of(&heard_dir) >> 10, size_of(&gallery_dir) >> 10));
        println!(
            "{:?} after {:?}: MB of memory, kB of who was heard, kB of pictures",
            took[took.len() - 1],
            began.elapsed()
        );
    }
    let (half, end) = (took[2], took[5]);
    assert!(end.0 <= half.0 + 20, "{took:?}");
    assert!(end.1 < 8 << 10 && end.2 <= 2_200, "{took:?}");
    // A month without anything new, and all of it is gone.
    gallery.tidy(started_ms + 60 * 24 * 60 * 60 * 1000);
    assert_eq!((gallery.used(), size_of(&gallery_dir)), (0, 0));
}
