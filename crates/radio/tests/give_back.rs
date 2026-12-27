//! What the system gets back when the history becomes shorter. Alone in its process, or
//! other tests would be counted too.

use cq_proto::{At, Epoch, Iq, IqChunk};
use cq_radio::{Gap, History, HistoryWriter, Place, Read};
use std::time::Duration;

const MB: usize = 1 << 20;
/// Pieces of the history lie together in lumps, and only a whole one can go. The oldest
/// and the newest that are left may each be alone in theirs.
const LUMP: usize = 33 * MB;
const ROOM: usize = 8 * MB;
/// Samples in one piece, as they come over a connection.
const SIZES: [usize; 5] = [1008, 4096, 2016, 8192, 1344];
const EPOCH: Epoch = Epoch { id: 0, center_hz: 7e6, rate: 500_000, started_ms: 0 };

fn resident() -> usize {
    let pages = std::fs::read_to_string("/proc/self/statm").expect("Linux");
    pages.split(' ').nth(1).and_then(|n| n.parse::<usize>().ok()).expect("a number") * 4096
}

fn sample(n: u64) -> Iq {
    Iq::new((n % 30_011) as f32 / 32768.0, -((n % 20_011) as f32) / 32768.0)
}

struct Station {
    writer: HistoryWriter,
    history: History,
    next: u64,
}

impl Station {
    fn new(bytes: usize) -> Self {
        let writer = HistoryWriter::new(bytes);
        Self { history: writer.history(), writer, next: 0 }
    }

    fn receive(&mut self, bytes: usize) {
        let end = self.next + bytes as u64 / 4;
        while self.next < end {
            let len = SIZES[(self.next / 7 % 5) as usize] as u64;
            let samples = (self.next..self.next + len).map(sample).collect();
            self.writer.write(&IqChunk { epoch: EPOCH, first: self.next, samples });
            self.next += len;
        }
    }

    fn held(&self) -> usize {
        self.history.held().expect("has samples").bytes
    }
}

#[test]
fn a_shorter_history_gives_its_memory_back() {
    let before = resident();
    let taken = |what: &str| {
        let taken = resident().saturating_sub(before);
        println!("{what}: {} MB", taken / MB);
        taken
    };
    // A thread of its own, as in the server, where memory comes from another place.
    std::thread::scope(|threads| {
        threads.spawn(|| {
            let mut station = Station::new(300 * MB);
            // Freeing something large teaches the allocator to keep what is smaller.
            drop(vec![1u8; 31 * MB]);
            for round in 0..2 {
                station.receive(350 * MB);
                assert!(station.held() > 299 * MB);
                let full = taken("300 MB kept");
                assert!((299 * MB..300 * MB + ROOM).contains(&full), "round {round}");

                let mut back = station.history.reader();
                let old = At { epoch: 0, sample: station.next - 50 * MB as u64 };
                back.seek(old).expect("held");
                station.history.resize(50 * MB);
                assert!(taken("50 MB kept") < 50 * MB + 2 * LUMP + ROOM, "round {round}");

                // Whoever was there stands at the oldest, and hears what was received.
                let mut out = Vec::new();
                let Read::Gap(Gap { resume: Place { sample: oldest, .. } }) = back.read(&mut out, Duration::ZERO)
                else {
                    panic!("it is still there")
                };
                assert!(oldest > old.sample);
                assert!(matches!(back.read(&mut out, Duration::ZERO), Read::Samples { first, .. } if first == oldest));
                assert!(out.iter().zip(oldest..).all(|(s, n)| *s == sample(n)));

                // Once all of it is newer, it lies closer together.
                station.receive(75 * MB);
                station.history.give_back();
                assert!(taken("a while later") < 50 * MB + LUMP + ROOM, "round {round}");
                station.history.resize(300 * MB);
            }
            drop(station);
            assert!(taken("the radio is gone") < ROOM);
        });
    });
}
