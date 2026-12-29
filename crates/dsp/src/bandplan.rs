//! What is usually found where. Used as a hint, never as proof. Region 2 (Americas).

use cq_proto::Mode;

/// Where many send narrow tones at once: the dial frequency in kHz, what they
/// send, and the part above the dial, in Hz, that nobody else uses.
const TONES: [(f64, &str, f64, f64); 27] = [
    (1840.0, "ft8", 200.0, 2900.0),
    (3573.0, "ft8", 200.0, 2900.0),
    (5357.0, "ft8", 200.0, 2900.0),
    (7074.0, "ft8", 200.0, 2900.0),
    (10_136.0, "ft8", 200.0, 2900.0),
    (14_074.0, "ft8", 200.0, 2900.0),
    (18_100.0, "ft8", 200.0, 2900.0),
    (21_074.0, "ft8", 200.0, 2900.0),
    (24_915.0, "ft8", 200.0, 2900.0),
    (28_074.0, "ft8", 200.0, 2900.0),
    (50_313.0, "ft8", 200.0, 2900.0),
    (144_174.0, "ft8", 200.0, 2900.0),
    (3575.0, "ft4", 1000.0, 2900.0),
    (7047.5, "ft4", 200.0, 2900.0),
    (10_140.0, "ft4", 400.0, 2900.0),
    (14_080.0, "ft4", 1000.0, 2900.0),
    (18_104.0, "ft4", 200.0, 1900.0),
    (21_140.0, "ft4", 200.0, 2900.0),
    (24_919.0, "ft4", 200.0, 2900.0),
    (28_180.0, "ft4", 200.0, 2900.0),
    (50_318.0, "ft4", 200.0, 2900.0),
    (3578.0, "js8", 200.0, 2900.0),
    (7078.0, "js8", 200.0, 2900.0),
    (14_078.0, "js8", 200.0, 1900.0),
    (21_078.0, "js8", 200.0, 2900.0),
    (24_922.0, "js8", 200.0, 2500.0),
    (28_078.0, "js8", 200.0, 2900.0),
];

/// WSPR beacons fill 200 Hz that begin 1.4 kHz above these dial frequencies in kHz.
const BEACONS_KHZ: [f64; 9] = [1836.6, 3568.6, 7038.6, 10_138.7, 14_095.6, 18_104.6, 21_094.6, 24_924.6, 28_124.6];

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

/// The channel a broadcaster this close must be on, if there is one: every 5 kHz
/// on shortwave, and on medium wave every 10 kHz in the Americas and 9 elsewhere.
pub fn broadcast_channel(hz: f64) -> Option<f64> {
    let steps: &[f64] = if hz < 1_710_000.0 { &[10_000.0, 9_000.0] } else { &[5_000.0] };
    steps.iter().map(|step| (hz / step).round() * step).find(|channel| (hz - channel).abs() < 60.0)
}

/// Whether amateurs share this place, where a lone carrier may be anybody's.
pub fn is_ham(hz: f64) -> bool {
    HAM_KHZ.iter().any(|b| (b.0..b.3).contains(&(hz / 1000.0)))
}

/// Where an aircraft or its controller is tuned to. Transmitters are a little
/// off, and channels are 25 kHz apart, or a third of that in Europe.
pub fn aircraft_channel(hz: f64) -> f64 {
    let near = |step: f64| (hz / step).round() * step;
    let (wide, narrow) = (near(25_000.0), near(25_000.0 / 3.0));
    if (hz - wide).abs() < 1500.0 {
        wide
    } else if (hz - narrow).abs() < 1000.0 {
        (narrow / 100.0).round() * 100.0
    } else {
        near(100.0)
    }
}

/// Where two-way radio is tuned to, from a measurement a little off.
pub fn two_way_channel(hz: f64) -> f64 {
    let near = |step: f64, from: f64| ((hz - from) / step).round() * step + from;
    // Radios anybody may use in Europe.
    if (446_000_000.0..446_200_000.0).contains(&hz) {
        return near(12_500.0, 6_250.0);
    }
    let whole = near(5000.0, 0.0);
    if (hz - whole).abs() < 1200.0 { whole } else { near(2500.0, 0.0) }
}

/// Dials where many send narrow tones at once.
pub fn ft8_dials(low_hz: f64, high_hz: f64) -> impl Iterator<Item = f64> {
    TONES.iter().map(|t| t.0 * 1000.0).filter(move |f| *f > low_hz && *f + 3000.0 < high_hz)
}

/// What is sent on such a dial, and in which part above it, in Hz.
pub fn tones_at(dial_hz: f64) -> Option<(&'static str, f64, f64)> {
    TONES.iter().find(|t| (t.0 * 1000.0 - dial_hz).abs() < 1.0).map(|t| (t.1, t.2, t.3))
}

/// Whether beacons are sent here, which look like a very slow Morse.
pub fn is_beacon(hz: f64) -> bool {
    BEACONS_KHZ.iter().any(|dial| (1380.0..1620.0).contains(&(hz - dial * 1000.0)))
}

/// A channel with one use only.
pub struct Fixed {
    pub hz: f64,
    pub decoder: &'static str,
    pub mode: Mode,
    /// This far to each side it is filled when somebody sends.
    pub filled_hz: f64,
}

const fn fixed(khz: f64, decoder: &'static str, mode: Mode, filled_hz: f64) -> Fixed {
    Fixed { hz: khz * 1000.0, decoder, mode, filled_hz }
}

/// Data channels. What is sent there is short and would pass for something else.
const FIXED: [Fixed; 26] = [
    fixed(144_390.0, "aprs", Mode::Fm, 4000.0),
    fixed(144_800.0, "aprs", Mode::Fm, 4000.0),
    fixed(161_975.0, "ais", Mode::Fm, 5000.0),
    fixed(162_025.0, "ais", Mode::Fm, 5000.0),
    fixed(130_025.0, "acars", Mode::Am, 2500.0),
    fixed(130_425.0, "acars", Mode::Am, 2500.0),
    fixed(130_450.0, "acars", Mode::Am, 2500.0),
    fixed(131_125.0, "acars", Mode::Am, 2500.0),
    fixed(131_525.0, "acars", Mode::Am, 2500.0),
    fixed(131_550.0, "acars", Mode::Am, 2500.0),
    fixed(131_725.0, "acars", Mode::Am, 2500.0),
    fixed(131_825.0, "acars", Mode::Am, 2500.0),
    fixed(136_650.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_675.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_700.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_725.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_750.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_775.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_800.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_825.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_850.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_875.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_900.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_925.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_950.0, "vdl2", Mode::Fm, 5000.0),
    fixed(136_975.0, "vdl2", Mode::Fm, 5000.0),
];

pub fn fixed_channels(low_hz: f64, high_hz: f64) -> impl Iterator<Item = &'static Fixed> {
    FIXED.iter().filter(move |c| c.hz - 12_500.0 > low_hz && c.hz + 12_500.0 < high_hz)
}

/// The data channel that something found here belongs to.
pub fn fixed_at(hz: f64) -> Option<&'static Fixed> {
    FIXED.iter().find(|c| (c.hz - hz).abs() < 2500.0)
}
