use super::*;
use crate::testkit::Rng;
use cq_proto::{Iq, Payload};
use std::{f32::consts::TAU, path::Path};

/// How a sender is off.
#[derive(Clone, Copy)]
struct Faults {
    off_hz: f32,
    /// 1 is what the specification asks for.
    swing: f32,
    /// The last bit before the flag.
    last: bool,
}

const NONE: Faults = Faults { off_hz: 0.0, swing: 1.0, last: true };

/// A place told by a ship under way.
fn message(sender: u32) -> Vec<u8> {
    let mut out = vec![1 << 2];
    out.extend((sender << 2).to_be_bytes());
    // 12.3 knots at 50 degrees north, 0.03 east.
    out.extend([0x00, 0x07, 0xB0, 0x00, 0x23, 0x28, 0x1C, 0x9C, 0x38, 0x03, 0x84, 0x00, 0x00, 0x00, 0x00, 0x00]);
    out
}

/// A burst of strength 1, with some of the bits turned around.
fn burst(message: &[u8], faults: Faults, wrong: &[usize]) -> Vec<Iq> {
    const PER_BIT: usize = 5;
    let sum = message.iter().fold(0xFFFFu16, |sum, b| {
        (0..8).fold(sum ^ u16::from(*b), |s, _| if s & 1 == 1 { s >> 1 ^ 0x8408 } else { s >> 1 })
    });
    let flag = || (0..8).map(|i| 0x7E >> i & 1 == 1);
    let mut bits: Vec<bool> = (0..24).map(|n| (n % 2 == 1) == faults.last).chain(flag()).collect();
    let mut ones = 0;
    for byte in message.iter().copied().chain((!sum).to_le_bytes()) {
        for i in 0..8 {
            let bit = byte >> i & 1 == 1;
            bits.push(bit);
            ones = if bit { ones + 1 } else { 0 };
            if ones == 5 {
                bits.push(false);
                ones = 0;
            }
        }
    }
    bits.extend(flag());
    wrong.iter().for_each(|n| bits[*n] = !bits[*n]);
    let mut level = 1.0;
    let levels: Vec<f32> = bits
        .iter()
        .flat_map(|bit| {
            level = if *bit { level } else { -level };
            [level; PER_BIT]
        })
        .collect();
    let mut phase = 1.0;
    (0..levels.len() as i32)
        .map(|n| {
            let weight = |k: i32| (-(k as f32 / 1.65).powi(2) / 2.0).exp();
            let at = |k: i32| levels.get((n + k).max(0) as usize).copied().unwrap_or(0.0);
            let swing: f32 =
                (-7..=7).map(|k| at(k) * weight(k)).sum::<f32>() / (-7..=7).map(weight).sum::<f32>() * faults.swing;
            phase = (phase + TAU * (faults.off_hz + 2400.0 * swing) / RATE as f32) % TAU;
            Iq::from_polar(1.0, phase)
        })
        .collect()
}

/// With silence around, and noise of this strength over all of it.
fn on_air(bursts: &[Vec<Iq>], noise: f32, rng: &mut Rng) -> Vec<Iq> {
    let mut out = vec![Iq::default(); 1000];
    for burst in bursts {
        out.extend(burst);
        out.extend([Iq::default(); 300]);
    }
    out.resize(out.len() + RATE as usize / 2, Iq::default());
    out.iter_mut().for_each(|z| *z = *z * 0.05 + rng.noise() * 0.05 * noise);
    out
}

fn found(iq: &[Iq]) -> Vec<Vec<u8>> {
    let (mut bursts, mut out) = (Bursts::new(), Vec::new());
    iq.chunks(960).for_each(|block| bursts.hear(block, |_, message| out.push(message)));
    out
}

fn told(iq: &[Iq]) -> Vec<Decoded> {
    let info = crate::all().find(|i| i.id == "ais").expect("it is listed");
    let mut decoder = Ships::new(info, 161.975e6, Some(RATE));
    let mut out = Vec::new();
    for (n, block) in (0..).zip(iq.chunks(960)) {
        decoder.push(Samples::Iq(block), At { epoch: 1, sample: n * 960 }, &mut out);
    }
    out
}

#[test]
fn a_ship_tells_where_it_is_and_when() {
    let mut rng = Rng(1);
    let told = told(&on_air(&[burst(&message(211_000_001), NONE, &[])], 0.1, &mut rng));
    let [one] = &told[..] else { panic!("{} messages", told.len()) };
    let Payload::Message { text, from, position: Some(at), .. } = &one.payload else { panic!("{:?}", one.payload) };
    assert!(text.starts_with("Ship 211000001: 12.3 knots"), "{text}");
    assert_eq!(from.as_deref(), Some("Ship 211000001"));
    assert!((at.lat - 50.0).abs() < 0.01 && (at.lon - 0.03).abs() < 0.01, "{at:?}");
    // The alternating bits begin at 1000; how many of them were sent is not known.
    assert!((1000..1100).contains(&one.at.sample), "{}", one.at.sample);
}

#[test]
fn senders_may_be_off() {
    let mut rng = Rng(2);
    for off_hz in [-1500.0, -700.0, 0.0, 700.0, 1500.0] {
        for swing in [0.85, 1.0, 1.25] {
            for last in [false, true] {
                let sent = message(211_000_001);
                let air = on_air(&[burst(&sent, Faults { off_hz, swing, last }, &[])], 0.25, &mut rng);
                assert_eq!(found(&air), [sent], "{off_hz} {swing} {last}");
            }
        }
    }
}

/// Noise as strong as the ships over all the station gives, so 7 dB of energy in each bit.
#[test]
fn weak_ships_are_heard() {
    let mut rng = Rng(3);
    let sent: Vec<_> = (0..100).map(|n| message(211_000_000 + n)).collect();
    let bursts: Vec<_> = (0i16..)
        .zip(&sent)
        .map(|(n, m)| {
            let off_hz = f32::from(n % 11 - 5) * 100.0;
            burst(m, Faults { off_hz, last: n % 2 == 0, ..NONE }, &[])
        })
        .collect();
    let found = found(&on_air(&bursts, 1.0, &mut rng));
    println!("{} of 100", found.len());
    assert!(found.len() >= 80, "{}", found.len());
    assert!(found.iter().all(|m| sent.contains(m)));
}

#[test]
fn noise_says_nothing() {
    let mut rng = Rng(4);
    let mut bursts = Bursts::new();
    for _ in 0..300 {
        let noise: Vec<Iq> = (0..RATE / 5).map(|_| rng.noise() * 0.1).collect();
        bursts.hear(&noise, |_, message| panic!("{message:?}"));
    }
}

#[test]
fn damaged_and_hostile_signals_are_left_out() {
    let mut rng = Rng(5);
    let sent = message(211_000_001);
    let bad = burst(&sent, NONE, &(60..100).step_by(3).collect::<Vec<_>>());
    assert!(found(&on_air(&[bad], 0.1, &mut rng)).is_empty());
    // Cut off anywhere, nothing may go wrong.
    let whole = burst(&sent, NONE, &[]);
    for end in (0..whole.len()).step_by(97) {
        assert!(found(&on_air(&[whole[..end].to_vec()], 0.0, &mut rng)).len() <= 1);
    }
    for odd in [f32::NAN, f32::INFINITY, 1e30] {
        let mut air = vec![Iq::new(odd, odd); 5000];
        air.extend(on_air(std::slice::from_ref(&whole), 0.1, &mut rng));
        assert_eq!(found(&air), [&sent[..]], "{odd}");
    }
}

#[test]
fn the_shortest_and_the_longest_are_read() {
    let mut rng = Rng(6);
    for (kind, len) in [(10u8, 9), (15, 11), (5, 53), (8, 5), (14, 126), (6, 126), (26, 133)] {
        let mut sent: Vec<u8> = (0..len).map(|_| (rng.unit() * 256.0) as u8).collect();
        sent[0] = kind << 2;
        // Full of ones, so that as many zeros as can be are stuffed in.
        sent[5..len / 2 + 3].fill(0xFF);
        sent[1..5].copy_from_slice(&(211_000_001u32 << 2).to_be_bytes());
        assert_eq!(found(&on_air(&[burst(&sent, NONE, &[])], 0.2, &mut rng)), [sent], "kind {kind}");
    }
}

/// Right checksums say nothing about what is inside.
#[test]
fn hostile_messages_do_no_harm() {
    let mut rng = Rng(7);
    let mut fleet = Fleet::default();
    for n in 0..200_000usize {
        let mut sent: Vec<u8> = (0..n % 134).map(|_| (rng.unit() * 256.0) as u8).collect();
        if let Some(first) = sent.first_mut() {
            *first = (n % 28) as u8 * 4;
        }
        let Some(reply) = fleet.read(&sent) else { continue };
        let Payload::Message { text, position, .. } = reply.payload else { panic!("a message") };
        assert!(text.len() < 80 && text.bytes().all(|b| (b' '..127).contains(&b)), "{text:?}");
        assert!(position.is_none_or(|p| p.lat.abs() <= 90.0 && p.lon.abs() <= 180.0));
    }
}

#[test]
fn a_gap_joins_nothing_and_the_next_ship_has_its_time() {
    let mut rng = Rng(8);
    let air = on_air(&[burst(&message(211_000_001), NONE, &[])], 0.1, &mut rng);
    let info = crate::all().find(|i| i.id == "ais").expect("it is listed");
    let mut decoder = Ships::new(info, 161.975e6, Some(RATE));
    let mut out = Vec::new();
    // Samples are missing from the middle of the first.
    decoder.push(Samples::Iq(&air[..1700]), At { epoch: 1, sample: 0 }, &mut out);
    decoder.push(Samples::Iq(&air[1800..]), At { epoch: 1, sample: 100_000 }, &mut out);
    assert!(out.is_empty());
    decoder.push(Samples::Iq(&air), At { epoch: 1, sample: 500_000 }, &mut out);
    let [one] = &out[..] else { panic!("{} messages", out.len()) };
    assert!((501_000..501_100).contains(&one.at.sample), "{}", one.at.sample);
}

/// Real ships, and made bursts: weaker and weaker, off their frequency, and in slots taken
/// twice. Dire Wolf 1.7 finds the number that stands here with a filter for the channel
/// before it. This station gave it none, and then it found fewer: 3,612 of the real ones.
#[test]
fn as_many_as_dire_wolf() {
    let Some(folder) = std::env::var_os("CQ_SAMPLES") else {
        println!("skipped: CQ_SAMPLES is not set");
        return;
    };
    for (file, dire_wolf) in [
        ("pictures/ais-161975kHz-48k.cs16", 12),
        ("text/ais/sdrplay-161975kHz-48k.cs16", 23),
        ("text/ais/sdrangel-161975kHz-48k.cs16", 2119),
        ("text/ais/sdrangel-162025kHz-48k.cs16", 2221),
        ("text/ais/made-rising-48k.cs16", 351),
        ("text/ais/made-offsets-48k.cs16", 276),
        ("text/ais/made-busy-48k.cs16", 371),
    ] {
        let Ok(bytes) = std::fs::read(Path::new(&folder).join(file)) else {
            println!("skipped: there is no {file}");
            continue;
        };
        let part = |b: &[u8]| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0;
        let mut iq: Vec<Iq> = bytes.as_chunks::<4>().0.iter().map(|b| Iq::new(part(&b[..2]), part(&b[2..]))).collect();
        // The last is told once what could belong to it has passed.
        iq.resize(iq.len() + RATE as usize / 2, Iq::default());
        let found = found(&iq).len();
        println!("{file}: {found}, Dire Wolf {dire_wolf}");
        assert!(found >= dire_wolf, "{file}: {found} of {dire_wolf}");
    }
}
