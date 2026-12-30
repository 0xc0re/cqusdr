//! The list of codes, as published with the description of RSID. It has 164 for
//! Olivia 8/125, but fldigi sends 163, so both are here.

/// How one of the two groups of four bits spreads over the code word. The code
/// is linear: the higher group does the same one place earlier.
const SPREAD: [u8; 13] = [8, 10, 9, 10, 1, 8, 2, 11, 9, 2, 3, 11, 1];

/// Multiplies in the field of 16 numbers, modulo x^4 + x^3 + 1.
const fn times(a: u8, b: u8) -> u8 {
    let (mut a, mut result, mut n) = (a, 0, 0);
    while n < 4 {
        if b >> n & 1 == 1 {
            result ^= a;
        }
        a = if a & 8 == 0 { a << 1 } else { a << 1 ^ 0b1_1001 };
        n += 1;
    }
    result
}

/// The 15 tones of a code, four bits each, the first in the highest place.
pub fn word(code: u8) -> u64 {
    let mut tones = [0; 15];
    for (n, spread) in SPREAD.into_iter().enumerate() {
        tones[n + 1] ^= times(code >> 4, spread);
        tones[n + 2] ^= times(code & 15, spread);
    }
    tones.into_iter().fold(0, |word, tone| word << 4 | u64::from(tone))
}

#[rustfmt::skip]
pub const ALL: &[(u8, &str)] = &[
    (1, "PSK31"), (2, "PSK63"), (3, "QPSK63"), (4, "BPSK125"), (5, "QPSK125"), (7, "PSKFEC31"), (8, "PSK10"),
    (9, "MT63-500 long interleave"), (10, "MT63-500 short interleave"), (11, "MT63-500 very short interleave"),
    (12, "MT63-1000 long interleave"), (13, "MT63-1000 short interleave"), (14, "MT63-1000 very short interleave"),
    (15, "MT63-2000 long interleave"), (17, "MT63-2000 short interleave"), (18, "MT63-2000 very short interleave"),
    (19, "PSKAM10"), (20, "PSKAM31"), (21, "PSKAM50"), (22, "PSK63F"), (23, "PSK220F"), (24, "CHIP64"),
    (25, "CHIP128"), (26, "Morse"), (27, "CCW OOK 12"), (28, "CCW OOK 24"), (29, "CCW OOK 48"), (30, "CCW FSK 12"),
    (31, "CCW FSK 24"), (33, "CCW FSK 48"), (34, "PACTOR 1 FEC"), (35, "Packet 300"), (36, "Packet 1200"),
    (37, "RTTY ASCII 7"), (38, "RTTY ASCII 8"), (39, "RTTY 45"), (40, "RTTY 50"), (41, "RTTY 75"), (42, "AMTOR FEC"),
    (43, "Throb 1"), (44, "Throb 2"), (45, "Throb 4"), (46, "ThrobX 1"), (47, "ThrobX 2"), (49, "Contestia 8/250"),
    (50, "Contestia 16/500"), (51, "Contestia 32/1000"), (52, "Contestia 8/500"), (53, "Contestia 16/1000"),
    (54, "Contestia 4/500"), (55, "Contestia 4/250"), (56, "Voice"), (57, "MFSK 16"), (60, "MFSK 8"),
    (61, "RTTYM 8/250"), (62, "RTTYM 16/500"), (63, "RTTYM 32/1000"), (65, "RTTYM 8/500"), (66, "RTTYM 16/1000"),
    (67, "RTTYM 4/500"), (68, "RTTYM 4/250"), (69, "Olivia 8/250"), (70, "Olivia 16/500"), (71, "Olivia 32/1000"),
    (72, "Olivia 8/500"), (73, "Olivia 16/1000"), (74, "Olivia 4/500"), (75, "Olivia 4/250"), (76, "PAX"),
    (77, "PAX2"), (78, "DOMINOF"), (79, "Fax"), (81, "SSTV"), (84, "DominoEX 4"), (85, "DominoEX 5"),
    (86, "DominoEX 8"), (87, "DominoEX 11"), (88, "DominoEX 16"), (90, "DominoEX 22"), (92, "DominoEX 4 FEC"),
    (93, "DominoEX 5 FEC"), (97, "DominoEX 8 FEC"), (98, "DominoEX 11 FEC"), (99, "DominoEX 16 FEC"),
    (101, "DominoEX 22 FEC"), (104, "Feld Hell"), (105, "PSK Hell"), (106, "Hell 80"), (107, "FM Hell 105"),
    (108, "FM Hell 245"), (110, "QPSK31"), (113, "Packet 110"), (114, "141A"), (116, "Olivia 8/1000"),
    (117, "Contestia 8/1000"), (119, "RTTYM 8/1000"), (123, "DTMF"), (125, "ALE400"), (126, "BPSK250"),
    (127, "QPSK250"), (131, "FDMDV"), (132, "JT65 A"), (134, "JT65 B"), (135, "JT65 C"), (136, "THOR 4"),
    (137, "THOR 8"), (138, "THOR 16"), (139, "THOR 5"), (143, "THOR 11"), (145, "THOR 22"), (146, "ThrobX 4"),
    (147, "MFSK 32"), (148, "MFSK 11"), (152, "MFSK 22"), (153, "Call sign"), (155, "Packet PSK 1200"),
    (156, "Packet PSK 250"), (159, "Packet PSK 63"), (163, "Olivia 8/125"), (164, "Olivia 8/125"), (169, "Contestia 8/125"),
    (170, "RTTYM 8/125"), (172, "188-110A 8N1"), (173, "BPSK500"), (183, "PSK125R"), (186, "PSK250R"),
    (187, "PSK500R"),
];
