//! What is usually found where. Used as a hint, never as proof. Region 2 (Americas).

use cq_proto::Mode;

/// Dial frequencies in kHz where FT8 is sent.
const FT8_KHZ: [f64; 10] = [1840.0, 3573.0, 5357.0, 7074.0, 10136.0, 14074.0, 18100.0, 21074.0, 24915.0, 28074.0];

/// Morse and voice parts of the amateur bands, in kHz: lower edge, end of the
/// Morse part, start of the voice part, upper edge.
const HAM_KHZ: [(f64, f64, f64, f64); 10] = [
    (1800.0, 1838.0, 1843.0, 2000.0),
    (3500.0, 3570.0, 3600.0, 4000.0),
    (5330.0, 5330.0, 5330.0, 5407.0),
    (7000.0, 7039.0, 7125.0, 7300.0),
    (10100.0, 10130.0, 10150.0, 10150.0),
    (14000.0, 14070.0, 14150.0, 14350.0),
    (18068.0, 18095.0, 18110.0, 18168.0),
    (21000.0, 21070.0, 21200.0, 21450.0),
    (24890.0, 24910.0, 24930.0, 24990.0),
    (28000.0, 28070.0, 28300.0, 29000.0),
];

const BROADCAST_KHZ: [(f64, f64); 12] = [
    (530.0, 1705.0),
    (4750.0, 5060.0),
    (5900.0, 6200.0),
    (7200.0, 7600.0),
    (9400.0, 9995.0),
    (11600.0, 12100.0),
    (13570.0, 13870.0),
    (15100.0, 15830.0),
    (17480.0, 17900.0),
    (18900.0, 19020.0),
    (21450.0, 21850.0),
    (25670.0, 26100.0),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Morse,
    /// Amateur voice, with the sideband used there.
    Voice(Mode),
    /// The rest of an amateur band.
    Ham,
    Aircraft,
    BroadcastFm,
    TwoWay,
    OtherShortwave,
}

pub fn place(hz: f64) -> Place {
    let khz = hz / 1000.0;
    if khz >= 30_000.0 {
        return match khz {
            88_000.0..108_000.0 => Place::BroadcastFm,
            108_000.0..137_000.0 => Place::Aircraft,
            _ => Place::TwoWay,
        };
    }
    match HAM_KHZ.iter().find(|b| (b.0..b.3).contains(&khz)) {
        Some(b) if khz < b.1 => Place::Morse,
        Some(b) if khz >= b.2 => {
            // The 60 m band is the exception to the 10 MHz rule.
            let upper = khz > 10_000.0 || (5_000.0..6_000.0).contains(&khz);
            Place::Voice(if upper { Mode::Usb } else { Mode::Lsb })
        }
        Some(_) => Place::Ham,
        None => Place::OtherShortwave,
    }
}

pub fn is_broadcast(hz: f64) -> bool {
    BROADCAST_KHZ.iter().any(|b| (b.0..b.1).contains(&(hz / 1000.0)))
}

pub fn ft8_dials(low_hz: f64, high_hz: f64) -> impl Iterator<Item = f64> {
    FT8_KHZ.iter().map(|k| k * 1000.0).filter(move |f| *f > low_hz && *f + 3000.0 < high_hz)
}
