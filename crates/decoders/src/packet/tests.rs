use super::*;
use cq_proto::Payload;
use std::{
    f32::consts::TAU,
    path::Path,
    sync::{Arc, Mutex},
};

/// An address as it is sent. `used` marks a relay that has passed the packet on.
fn address(name: &str, number: u8, used: bool) -> [u8; 7] {
    let mut out = [b' ' << 1; 7];
    out.iter_mut().zip(name.bytes()).for_each(|(o, b)| *o = b << 1);
    out[6] = 0x60 | number << 1 | u8::from(used) << 7;
    out
}

fn packet(kind: &[u8], words: &str) -> Vec<u8> {
    let mut out = [address("APRS", 0, true), address("K1ABC", 9, false), address("W9XYZ", 1, true)].concat();
    out[20] |= 1;
    out.extend(kind);
    out.extend(words.bytes());
    out
}

/// The two tones of a packet, with some of the levels turned around.
fn sound(packet: &[u8], kind: &Kind, high: f32, wrong: &[usize]) -> Vec<f32> {
    let sum = packet.iter().fold(0xFFFFu16, |sum, b| {
        (0..8).fold(sum ^ u16::from(*b), |s, _| if s & 1 == 1 { s >> 1 ^ 0x8408 } else { s >> 1 })
    });
    let flag = |n| (0..n).flat_map(|_| (0..8).map(|i| 0x7E >> i & 1 == 1));
    let mut bits: Vec<bool> = flag(30).collect();
    let mut ones = 0;
    for byte in packet.iter().copied().chain((!sum).to_le_bytes()) {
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
    bits.extend(flag(3));
    let (mut level, mut phase, mut out, mut time) = (true, 0.0f32, vec![0.0; 600], 0.0f32);
    for (n, bit) in bits.into_iter().enumerate() {
        level = level == bit;
        let sent = level != wrong.contains(&n);
        time += RATE as f32 / kind.baud;
        while time >= 1.0 {
            time -= 1.0;
            phase = (phase + TAU * if sent { kind.low_hz } else { kind.high_hz } / RATE as f32) % TAU;
            out.push(phase.sin() * if sent { 0.3 } else { 0.3 * high });
        }
    }
    out.resize(out.len() + 1200, 0.0);
    out
}

/// What is told, and what may be passed on.
fn read(id: &str, sound: &[f32]) -> (Vec<String>, Vec<Vec<u8>>) {
    let info = crate::all().find(|i| i.id == id).expect("it is listed");
    let raw = Arc::new(Mutex::new(Vec::new()));
    let keep = raw.clone();
    let mut decoder = Packets::new(info, 144.39e6, Some(RATE))
        .telling(Arc::new(move |line: &[u8]| keep.lock().expect("one thread").push(line.to_vec())));
    let mut out = Vec::new();
    for (n, block) in (0..).zip(sound.chunks(240)) {
        decoder.push(Samples::Audio(block), At { epoch: 1, sample: n * 240 }, &mut out);
    }
    let text = |d: Decoded| match d.payload {
        Payload::Message { text, .. } => text,
        other => panic!("not a message: {other:?}"),
    };
    let raw = raw.lock().expect("one thread").clone();
    (out.into_iter().map(text).collect(), raw)
}

const APRS: &[u8] = &[0x03, 0xF0];

#[test]
fn both_speeds_are_read_whatever_the_radio_does_to_the_tones() {
    let sent = packet(APRS, "!4903.50N/07201.75W>on the way\u{1c}");
    for (id, kind) in [("aprs", &FAST), ("packet", &SLOW)] {
        for high in [0.3, 1.0, 3.0] {
            let (told, raw) = read(id, &sound(&sent, kind, high, &[]));
            assert_eq!(told, ["K1ABC-9: on the way"], "{id} {high}");
            assert_eq!(raw, [b"[0] K1ABC-9>APRS,W9XYZ-1*:!4903.50N/07201.75W>on the way<0x1c>"]);
        }
    }
}

#[test]
fn the_same_twice_in_a_row_is_two() {
    let one = sound(&packet(APRS, ">hello"), &FAST, 1.0, &[]);
    assert_eq!(read("aprs", &[one.clone(), one].concat()).0.len(), 2);
}

/// Conversations between two stations, and what other systems send.
#[test]
fn only_aprs_may_be_passed_on() {
    for kind in [&[0x00, 0xF0], &[0x22, 0xF0], &[0x03, 0xCF], &[0x03, 0xCC]] {
        let (told, raw) = read("aprs", &sound(&packet(kind, "for you alone"), &FAST, 1.0, &[]));
        assert_eq!(told, ["K1ABC-9: for you alone"], "{kind:?}");
        assert!(raw.is_empty(), "{kind:?}");
    }
    // Asks for the next one; there are no words in it.
    assert!(read("aprs", &sound(&packet(&[0x11], ""), &FAST, 1.0, &[])).0.is_empty());
}

#[test]
fn damaged_packets_are_left_out() {
    let sent = packet(APRS, ">a little longer, so that there is room for it");
    assert!(read("aprs", &sound(&sent, &FAST, 1.0, &(300..340).step_by(3).collect::<Vec<_>>())).0.is_empty());
    // Cut off anywhere, and with nonsense around it, nothing may go wrong.
    let whole = sound(&sent, &FAST, 1.0, &[]);
    for end in (0..whole.len()).step_by(997) {
        assert!(read("aprs", &whole[..end]).0.len() <= 1);
    }
    for odd in [f32::NAN, f32::INFINITY, 1e30] {
        let mut sound = vec![odd; 50];
        sound.extend(vec![0.0; 50]);
        sound.extend(&whole);
        assert_eq!(read("aprs", &sound).0.len(), 1, "{odd}");
    }
}

/// Real traffic of WA8LMF's test disc, and packets among more and more noise. Dire Wolf
/// 1.7, set as this station had it, finds the number that stands here.
#[test]
fn as_many_as_dire_wolf() {
    let Some(folder) = std::env::var_os("CQ_SAMPLES") else {
        println!("skipped: CQ_SAMPLES is not set");
        return;
    };
    for (id, file, dire_wolf) in [
        ("aprs", "busy-10min", 418),
        ("aprs", "drive-test", 107),
        ("aprs", "bursts", 100),
        ("aprs", "rising-noise-1200", 145),
        ("packet", "rising-noise-300", 140),
    ] {
        let Ok(bytes) = std::fs::read(Path::new(&folder).join(format!("text/tnc/{file}-12k.s16"))) else {
            println!("skipped: there is no text/tnc/{file}-12k.s16");
            continue;
        };
        let sound: Vec<f32> = bytes.as_chunks().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
        let found = read(id, &sound).0.len();
        println!("{file}: {found}, Dire Wolf {dire_wolf}");
        assert!(found >= dire_wolf, "{file}: {found} of {dire_wolf}");
    }
}
