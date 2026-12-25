//! Real memory use. Alone in its file so no other test shares the process.

use cq_proto::{Epoch, Iq, IqChunk};
use cq_radio::HistoryWriter;

const MB: usize = 1 << 20;

fn resident() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").expect("Linux");
    let line = status.lines().find(|l| l.starts_with("VmRSS")).expect("VmRSS");
    let kb: usize = line.split_whitespace().nth(1).and_then(|n| n.parse().ok()).expect("a number");
    kb * 1024
}

#[test]
fn memory_grows_gradually_and_stays_within_the_budget() {
    let before = resident();
    let mut writer = HistoryWriter::new(200 * MB);
    let grown = |label: &str| {
        let used = resident().saturating_sub(before);
        println!("{label}: {} MB", used / MB);
        used
    };
    assert!(grown("empty") < 5 * MB);
    // Two bands taking turns, 700 MB in all.
    let samples = vec![Iq::new(0.25, -0.25); 50_000];
    for i in 0..3500u64 {
        let (id, n) = ((i / 500) as u32, i % 500);
        let epoch = Epoch { id, center_hz: 7e6, rate: 500_000 + id, started_ms: 0 };
        writer.write(&IqChunk { epoch, first: n * 50_000, samples: samples.clone() });
        if i == 249 {
            assert!(grown("after 50 MB") < 60 * MB);
        }
    }
    let used = grown("after 700 MB");
    let held = writer.history().held().expect("has samples");
    assert!(held.bytes <= 200 * MB && held.bytes > 199 * MB, "{}", held.bytes);
    assert!(used < 205 * MB, "{used}");
}
