//! What the time machine really takes from the system, which its own count can't tell.
//! Alone in its process, or other tests would be counted too.

use cq_proto::{Epoch, Iq, IqChunk};
use cq_radio::HistoryWriter;

const MB: usize = 1 << 20;
/// Samples in one piece, as they come over a connection.
const SIZES: [usize; 5] = [1008, 4096, 2016, 8192, 1344];

fn taken() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").expect("Linux");
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:")).expect("there");
    line.split_whitespace().next().and_then(|n| n.parse::<usize>().ok()).expect("a number") * 1024
}

/// Radio comes in pieces of all sizes, whose memory is free again a moment later. The
/// history once lay between the holes that left, and took a sixth more than it should.
#[test]
fn the_history_takes_no_more_than_it_says() {
    let budget = 200 * MB;
    // A thread of its own, as in the server, where memory comes from another place.
    let writes = std::thread::spawn(move || {
        let mut writer = HistoryWriter::new(budget);
        let epoch = Epoch { id: 0, center_hz: 7e6, rate: 500_000, started_ms: 0 };
        let before = taken();
        let (mut first, mut dice) = (0u64, 7u64);
        while first * 4 < 3 * budget as u64 {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let samples = vec![Iq::new(0.1, 0.2); SIZES[(dice >> 33) as usize % SIZES.len()]];
            let len = samples.len() as u64;
            writer.write(&IqChunk { epoch, first, samples });
            first += len;
        }
        let held = writer.history().held().expect("has samples").bytes;
        (held, taken() - before)
    });
    let (held, took) = writes.join().expect("no crash");
    assert!(held > budget - MB && held <= budget, "{} MB held", held / MB);
    assert!(took < held + held / 20, "{} MB taken for {} MB", took / MB, held / MB);
}
