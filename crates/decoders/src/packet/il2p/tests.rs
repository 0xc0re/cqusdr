use super::{repair::*, *};
use crate::testkit::Rng;

fn scrambled(bytes: &[u8]) -> Vec<u8> {
    let mut before = [true; 9];
    let bits: Vec<bool> = bits(bytes)
        .into_iter()
        .map(|bit| {
            let sent = bit ^ before[3] ^ before[8];
            before.rotate_right(1);
            before[0] = sent;
            sent
        })
        .collect();
    bits.chunks(8).map(|c| c.iter().fold(0, |sum, b| sum << 1 | u8::from(*b))).collect()
}

/// The first is sent first.
pub fn bits(bytes: &[u8]) -> Vec<bool> {
    bytes.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1 == 1)).collect()
}

/// With what is needed to put wrong bytes right.
fn block(plain: &[u8], added: usize) -> Vec<u8> {
    let mut divisor = vec![1u8];
    for n in 0..added {
        let mut next = divisor.clone();
        next.push(0);
        divisor.iter().enumerate().for_each(|(i, d)| next[i + 1] ^= times(*d, power(n)));
        divisor = next;
    }
    let mut out = scrambled(plain);
    let len = out.len();
    out.resize(len + added, 0);
    let mut rest = out.clone();
    for i in 0..len {
        let first = rest[i];
        divisor.iter().enumerate().for_each(|(k, d)| rest[i + k] ^= times(*d, first));
    }
    out[len..].copy_from_slice(&rest[len..]);
    out
}

/// The header that takes the place of the first bytes, and how many. Not for all that
/// could be sent this way.
fn short_header(packet: &[u8]) -> Option<([u8; HEADER], usize)> {
    let kind = packet[14];
    let same = |i: usize| i > 13 || packet[i] & 1 == u8::from(i == 13);
    if !(0..14).all(same) {
        return None;
    }
    let command = packet[6] >> 7;
    let (pid, control, alone) = match kind {
        k if k & 1 == 0 => (*packet.get(15)?, (k >> 4 & 1) << 6 | (k >> 5) << 3 | k >> 1 & 7, false),
        k if k & 3 == 1 => (0, (k >> 4 & 1) << 6 | (k >> 5) << 3 | command << 2 | k >> 2 & 3, false),
        k => {
            let code = [0x2F, 0x43, 0x0F, 0x63, 0x87, 0x03, 0xAF, 0xE3].iter().position(|c| *c == k & 0xEF)? as u8;
            let pid = if code == 5 { *packet.get(15)? } else { 1 };
            (pid, (k >> 4 & 1) << 6 | code << 3 | command << 2, code == 5)
        }
    };
    let (pid, taken) = match pid {
        0 | 1 => (pid, 15),
        0xF0 => (15, 16),
        0xCC..=0xCF => (pid - 0xC1, 16),
        _ => return None,
    };
    let count = packet.len() - taken;
    let mut out = [0; HEADER];
    for i in 0..6 {
        out[i] = (packet[i] >> 1) - b' ';
        out[i + 6] = (packet[i + 7] >> 1) - b' ';
    }
    out[12] = (packet[6] >> 1 & 15) << 4 | packet[13] >> 1 & 15;
    out[0] |= u8::from(alone) << 6;
    (0..4).for_each(|i| out[1 + i] |= (pid >> (3 - i) & 1) << 6);
    (0..7).for_each(|i| out[5 + i] |= (control >> (6 - i) & 1) << 6);
    out[1] |= 0x80;
    (0..10).for_each(|i| out[2 + i] |= ((count >> (9 - i) & 1) as u8) << 7);
    Some((out, taken))
}

/// Everything after the start.
pub fn encoded(packet: &[u8], short: bool, sum: bool) -> Vec<u8> {
    let (header, taken) = short_header(packet).filter(|_| short).unwrap_or_else(|| {
        let mut out = [0; HEADER];
        (0..10).for_each(|i| out[2 + i] |= ((packet.len() >> (9 - i) & 1) as u8) << 7);
        (out, 0)
    });
    let mut out = block(&header, HEADER_ADDED);
    let mut rest = &packet[taken..];
    let blocks = rest.len().div_ceil(BLOCK);
    for left in (1..=blocks).rev() {
        let (now, later) = rest.split_at(rest.len().div_ceil(left));
        out.extend(block(now, ADDED));
        rest = later;
    }
    if sum {
        let sum = checksum(packet);
        out.extend([12, 8, 4, 0].map(|by| with_parity((sum >> by & 15) as u8)));
    }
    out
}

/// As it is sent, from the first of the alternating bits.
pub fn sent(packet: &[u8], short: bool, sum: bool) -> Vec<bool> {
    [bits(&[0x55; 12]), bits(&START.to_be_bytes()[1..]), bits(&encoded(packet, short, sum))].concat()
}

fn heard(bits: &[bool]) -> Vec<Vec<u8>> {
    let mut listener = Il2p::default();
    // Whatever comes after a packet without a checksum.
    let after = (0..40).map(|n| n % 3 == 0);
    bits.iter().copied().chain(after).filter_map(|b| listener.hear(b)).collect()
}

fn hex(text: &str) -> Vec<u8> {
    text.split_whitespace().map(|b| u8::from_str_radix(b, 16).expect("two digits")).collect()
}

/// A packet as it is on APRS, with so many bytes after the front.
pub fn packet(len: usize, rng: &mut Rng) -> Vec<u8> {
    let mut out = hex("82 A0 A4 A6 40 40 60 96 62 82 84 86 40 F3 03 F0");
    out.extend((0..len).map(|_| (rng.unit() * 95.0) as u8 + b' '));
    out
}

/// The three packets printed in the specification: AX.25 and what is sent for it.
#[test]
fn the_examples_of_the_specification() {
    for (plain, air) in [
        ("96 82 64 88 8A AE E4 96 96 68 90 8A 94 6F 81", "26 57 4D 57 F1 D2 A8 F0 6A F2 7B AD 23 BD C0 7F 00 1D 2B"),
        ("86 A2 40 40 40 40 60 96 96 68 90 8A 94 FF 03 F0", "6A EA 9C C2 01 11 FC 14 1F DA 6E F2 53 91 BD 47 6C 54 54"),
        (
            "96 82 64 88 8A AE E4 96 96 68 90 8A 94 65 B8 CF 30 31 32 33 34 35 36 37 38",
            "26 13 6D 02 8C FE FB E8 AA 94 2D 6A 34 43 35 3C 69 9F 0C 75 5A 38 A1 7F A5 DA D8 F6 EA \
             57 37 3D B1 2A B0 DE 44 A8 20 D0 1D 5A 2B 38",
        ),
    ] {
        let (plain, air) = (hex(plain), hex(air));
        let mut both = bits(&START.to_be_bytes()[1..]);
        both.extend(bits(&air));
        assert_eq!(heard(&both), std::slice::from_ref(&plain));
        assert_eq!(encoded(&plain, true, true), air);
        // The checksum is a match, and not only let through.
        let tail = air[air.len() - TAIL..].iter().fold(0, |sum, b| sum << 4 | u16::from(nibble(*b)));
        assert_eq!(tail, checksum(&plain));
    }
}

/// Both tables of the specification for the four bits of a checksum.
#[test]
fn the_tables_of_the_specification() {
    let sent = hex("0 71 62 13 54 25 36 47 38 49 5a 2b 6c 1d 0e 7f");
    assert_eq!((0..16).map(with_parity).collect::<Vec<_>>(), sent);
    for (n, code) in (0..).zip(sent) {
        assert!((0..8).all(|bit| nibble(code ^ 1 << bit) == n));
    }
}

#[test]
fn every_length_and_both_headers_with_and_without_a_checksum() {
    let mut rng = Rng(1);
    for len in (0..12).chain([238, 239, 240, 477, 478, 479, 700, 1000, 1007]) {
        let one = packet(len, &mut rng);
        for (short, sum) in [(false, false), (false, true), (true, false), (true, true)] {
            let bits = sent(&one, short, sum);
            assert_eq!(heard(&bits), std::slice::from_ref(&one), "{len} {short} {sum}");
            let swapped: Vec<bool> = bits.iter().map(|b| !b).collect();
            assert_eq!(heard(&swapped), std::slice::from_ref(&one), "{len} swapped");
        }
    }
}

#[test]
fn any_bit_of_the_start_and_eight_bytes_of_a_block_may_be_wrong() {
    let mut rng = Rng(2);
    let one = packet(100, &mut rng);
    let good = sent(&one, true, true);
    for at in 96..120 {
        let mut bits = good.clone();
        bits[at] ^= true;
        assert_eq!(heard(&bits), std::slice::from_ref(&one), "{at}");
        // Two are too many.
        bits[96 + (at - 95) % 24] ^= true;
        assert!(heard(&bits).is_empty(), "{at}");
    }
    let blocks = 120 + (HEADER + HEADER_ADDED) * 8;
    for wrong in 1..=9 {
        let mut bits = good.clone();
        bits[125] ^= true;
        (0..wrong).for_each(|n| (0..8).step_by(3).for_each(|i| bits[blocks + n * 13 * 8 + i] ^= true));
        assert_eq!(heard(&bits).len(), usize::from(wrong <= 8), "{wrong}");
    }
}

#[test]
fn one_after_another_without_a_pause() {
    let mut rng = Rng(3);
    let packets = [packet(20, &mut rng), packet(300, &mut rng), packet(0, &mut rng)];
    for sum in [false, true] {
        let bits: Vec<bool> = packets
            .iter()
            .enumerate()
            .flat_map(|(n, p)| sent(p, n != 1, sum).split_off(if n == 0 { 0 } else { 96 }))
            .collect();
        assert_eq!(heard(&bits), packets);
    }
}

/// Every amount of wrong bytes, and that more of them seldom pass for fewer.
#[test]
fn wrong_bytes_are_put_right() {
    let mut rng = Rng(4);
    for added in [2, 16] {
        let mut passed = 0;
        for n in 0..4000 {
            let len = 1 + (rng.unit() * 238.0) as usize;
            let plain: Vec<u8> = (0..len).map(|_| (rng.unit() * 256.0) as u8).collect();
            let good = block(&plain, added);
            let wrong = n % (added / 2 + 2);
            let mut bad = good.clone();
            let mut places = std::collections::BTreeSet::new();
            while places.len() < wrong {
                places.insert((rng.unit() * bad.len() as f32) as usize);
            }
            places.iter().for_each(|i| bad[*i] ^= 1 + (rng.unit() * 255.0) as u8);
            let done = repair(&mut bad, added);
            if wrong <= added / 2 {
                assert_eq!((done, &bad), (Some(wrong), &good));
            } else {
                passed += usize::from(done.is_some());
            }
        }
        println!("{added} added: {passed} with one too many passed");
        assert!(added == 2 || passed == 0);
    }
    // Nothing that can't be a block does any harm.
    for len in [0, 1, 2, 300] {
        assert_eq!(repair(&mut vec![0; len], 2), None);
    }
}

/// Wrong bits all over, as many as make a packet hopeless. What is read must be right.
#[test]
fn a_damaged_packet_is_never_another_one() {
    let mut rng = Rng(5);
    for sum in [false, true] {
        for (one_in, least) in [(1000.0, 1900), (300.0, 1800), (100.0, 1000), (50.0, 0), (25.0, 0)] {
            let (mut right, mut wrong) = (0, 0);
            for _ in 0..2000 {
                let one = packet(60, &mut rng);
                let mut bits = sent(&one, true, sum);
                bits.iter_mut().for_each(|b| *b ^= rng.unit() * one_in < 1.0);
                for got in heard(&bits) {
                    if got == one { right += 1 } else { wrong += 1 }
                }
            }
            println!("checksum {sum}, one bit in {one_in}: {right} of 2000, {wrong} wrong");
            assert!(right >= least, "{right}");
            assert_eq!(wrong, 0);
        }
    }
}

/// 200 million bits, nearly two days at 1200 a second, or an hour for all the receivers that
/// listen side by side. AX.25 is not in it.
#[test]
fn noise_is_no_packet() {
    let mut listener = Il2p::default();
    let (mut rng, mut starts, mut found) = (Rng(6), 0, 0);
    let clock = std::time::Instant::now();
    let mut at_once = 0;
    for _ in 0..200_000_000 / 24 {
        let word = (rng.unit() * (1 << 24) as f32) as u32;
        for i in 0..24 {
            let before = listener.begun.len();
            found += usize::from(listener.hear(word >> i & 1 == 1).is_some());
            starts += usize::from(listener.begun.len() > before);
            at_once = at_once.max(listener.begun.len());
        }
    }
    println!("{starts} looked like a start, {at_once} at once, {found} packets, in {:?}", clock.elapsed());
    assert!(starts > 500 && at_once < MOST_AT_ONCE);
    assert_eq!(found, 0);
}

/// Sound blocks with nonsense in them, damaged, cut off, and one inside the other.
#[test]
fn nothing_a_stranger_sends_does_harm() {
    let mut rng = Rng(9);
    let mut listener = Il2p::default();
    let (mut told, mut longest) = (0, 0);
    for round in 0..20_000 {
        let mut header: [u8; HEADER] = std::array::from_fn(|_| (rng.unit() * 256.0) as u8);
        match round % 4 {
            0 => {}
            // Of the kind without names.
            1 => header = std::array::from_fn(|i| if i == 1 || i == 12 { 0 } else { header[i] & 0x80 }),
            // Names that could be real, and any kind and length.
            _ => {
                header[..12].iter_mut().for_each(|b| *b = *b & 0xC0 | (0x21 + (*b & 15)));
                header[1] |= 0x80;
            }
        }
        let mut left = (2..12).fold(0, |sum, i| sum << 1 | usize::from(header[i] >> 7));
        let mut air = [START.to_be_bytes()[1..].to_vec(), block(&header, HEADER_ADDED)].concat();
        for more in (1..=left.div_ceil(BLOCK)).rev() {
            let mut plain: Vec<u8> = (0..left.div_ceil(more)).map(|_| (rng.unit() * 256.0) as u8).collect();
            left -= plain.len();
            if round % 4 == 1 && plain.len() >= 16 {
                plain[..14].copy_from_slice(&packet(0, &mut rng)[..14]);
            }
            air.extend(block(&plain, ADDED));
        }
        let mut air = bits(&air);
        if round % 5 == 0 {
            air.iter_mut().for_each(|b| *b ^= rng.unit() < 0.01);
        }
        if round % 7 == 0 {
            air.truncate((rng.unit() * air.len() as f32) as usize);
        }
        air.extend((0..(rng.unit() * 60.0) as usize).map(|_| rng.unit() < 0.5));
        for bit in air {
            if let Some(packet) = listener.hear(bit) {
                (told, longest) = (told + 1, longest.max(packet.len()));
                let _ = crate::packet::frame::line(&packet);
            }
            let held: usize = listener.begun.iter().map(|b| b.packet.capacity() + b.block.capacity()).sum();
            assert!(listener.begun.len() <= MOST_AT_ONCE && held < 10_000, "{held}");
        }
    }
    println!("{told} packets, the longest of {longest} bytes");
    assert!(told > 1000 && longest <= 1023 + 16);
}
