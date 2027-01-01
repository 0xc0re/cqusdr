//! What is sent where in each part of the world: the amateur bands with their
//! parts, shortwave broadcasting, CB, and where text modes are used. Bands the
//! owner sets up are filled in from here.
//!
//! The Americas are as this station's own bands have been since the first version.
//! The other two follow, each part beginning where the plan first lets it in:
//! - IARU Region 1 HF band plan, in force since 16 October 2020 (`hf_r1_bandplan.pdf`),
//!   and the IARU Region 1 VHF Handbook 10.03 of 2026, both on iaru-r1.org.
//! - IARU Region 3 band plans, document R3-004 rev. 2 of November 2024, on iaru-r3.org.
//! - Shortwave broadcasting: the ITU's "Frequency Bands allocated to Terrestrial
//!   Broadcasting Services", on itu.int.

use crate::place::Place;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// The three regions of the Radio Regulations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Region {
    /// Region 2.
    #[default]
    Americas,
    /// Region 1: Europe, Africa, the Middle East, and Asia from Turkey over
    /// Kazakhstan and Mongolia to Russia's east.
    EuropeAfrica,
    /// Region 3: the rest of Asia, Australia and the Pacific.
    AsiaOceania,
}

impl Region {
    /// How FM broadcasters there raise the treble, in microseconds.
    pub fn treble_us(self) -> u32 {
        if self == Self::Americas { 75 } else { 50 }
    }
}

/// Where this station is. One server is one station, and much that asks what a
/// frequency is for knows nothing else of the station.
static HERE: AtomicU8 = AtomicU8::new(Region::Americas as u8);

pub fn settle_in(region: Region) {
    HERE.store(region as u8, Relaxed);
}

pub fn here() -> Region {
    match HERE.load(Relaxed) {
        r if r == Region::EuropeAfrica as u8 => Region::EuropeAfrica,
        r if r == Region::AsiaOceania as u8 => Region::AsiaOceania,
        _ => Region::Americas,
    }
}

/// In kHz: lower edge, then where each named part begins, then the upper edge.
type Stretch = (f64, &'static [(f64, &'static str)], f64);

const AMERICAS: &[Stretch] = &[
    (1800.0, &[(1800.0, "Morse"), (1838.0, "Data"), (1843.0, "Voice")], 2000.0),
    (3500.0, &[(3500.0, "Morse"), (3570.0, "Data"), (3600.0, "Voice")], 4000.0),
    (5330.0, &[(5330.0, "Voice")], 5407.0),
    (7000.0, &[(7000.0, "Morse"), (7070.0, "Data"), (7125.0, "Voice")], 7300.0),
    (10_100.0, &[(10_100.0, "Morse"), (10_130.0, "Data")], 10_150.0),
    (14_000.0, &[(14_000.0, "Morse"), (14_070.0, "Data"), (14_150.0, "Voice")], 14_350.0),
    (18_068.0, &[(18_068.0, "Morse"), (18_095.0, "Data"), (18_110.0, "Voice")], 18_168.0),
    (21_000.0, &[(21_000.0, "Morse"), (21_070.0, "Data"), (21_200.0, "Voice")], 21_450.0),
    (24_890.0, &[(24_890.0, "Morse"), (24_910.0, "Data"), (24_930.0, "Voice")], 24_990.0),
    (28_000.0, &[(28_000.0, "Morse"), (28_070.0, "Data"), (28_300.0, "Voice"), (29_500.0, "FM")], 29_700.0),
    (50_000.0, &[(50_000.0, "Morse"), (50_100.0, "Voice"), (50_300.0, "Data"), (51_000.0, "FM")], 54_000.0),
    (144_000.0, &[(144_000.0, "Weak signal"), (144_300.0, "FM")], 148_000.0),
];

const EUROPE_AFRICA: &[Stretch] = &[
    (1810.0, &[(1810.0, "Morse"), (1838.0, "Data"), (1843.0, "Voice")], 2000.0),
    (3500.0, &[(3500.0, "Morse"), (3570.0, "Data"), (3600.0, "Voice")], 3800.0),
    (5351.5, &[(5351.5, "Morse"), (5354.0, "Voice"), (5366.0, "Weak signal")], 5366.5),
    (7000.0, &[(7000.0, "Morse"), (7040.0, "Data"), (7053.0, "Voice")], 7200.0),
    (10_100.0, &[(10_100.0, "Morse"), (10_130.0, "Data")], 10_150.0),
    (14_000.0, &[(14_000.0, "Morse"), (14_070.0, "Data"), (14_101.0, "Voice")], 14_350.0),
    (18_068.0, &[(18_068.0, "Morse"), (18_095.0, "Data"), (18_111.0, "Voice")], 18_168.0),
    (21_000.0, &[(21_000.0, "Morse"), (21_070.0, "Data"), (21_151.0, "Voice")], 21_450.0),
    (24_890.0, &[(24_890.0, "Morse"), (24_915.0, "Data"), (24_931.0, "Voice")], 24_990.0),
    (
        28_000.0,
        &[
            (28_000.0, "Morse"),
            (28_070.0, "Data"),
            (28_190.0, "Beacons"),
            (28_225.0, "Voice"),
            (29_300.0, "Satellites"),
            (29_510.0, "FM"),
        ],
        29_700.0,
    ),
    (
        50_000.0,
        &[(50_000.0, "Morse"), (50_100.0, "Voice"), (50_300.0, "Data"), (50_400.0, "Beacons"), (50_500.0, "FM")],
        52_000.0,
    ),
    (
        144_000.0,
        &[
            (144_000.0, "Weak signal"),
            (144_400.0, "Beacons"),
            (144_500.0, "Data"),
            (144_975.0, "FM"),
            (145_794.0, "Satellites"),
        ],
        146_000.0,
    ),
    (
        430_000.0,
        &[
            (430_000.0, "FM"),
            (432_000.0, "Weak signal"),
            (432_400.0, "Beacons"),
            (432_500.0, "Data"),
            (433_000.0, "FM"),
            (435_000.0, "Satellites"),
            (438_000.0, "FM"),
        ],
        440_000.0,
    ),
];

const ASIA_OCEANIA: &[Stretch] = &[
    (1800.0, &[(1800.0, "Morse"), (1830.0, "Data"), (1840.0, "Voice")], 2000.0),
    (3500.0, &[(3500.0, "Morse"), (3535.0, "Voice")], 3900.0),
    (5351.5, &[(5351.5, "Morse"), (5354.0, "Voice"), (5366.0, "Weak signal")], 5366.5),
    (7000.0, &[(7000.0, "Morse"), (7030.0, "Voice")], 7200.0),
    (10_100.0, &[(10_100.0, "Morse"), (10_130.0, "Data")], 10_150.0),
    (14_000.0, &[(14_000.0, "Morse"), (14_070.0, "Data"), (14_112.0, "Voice")], 14_350.0),
    (18_068.0, &[(18_068.0, "Morse"), (18_095.0, "Data"), (18_110.0, "Voice")], 18_168.0),
    (21_000.0, &[(21_000.0, "Morse"), (21_070.0, "Data"), (21_150.0, "Voice")], 21_450.0),
    (24_890.0, &[(24_890.0, "Morse"), (24_915.0, "Data"), (24_930.0, "Voice")], 24_990.0),
    (
        28_000.0,
        &[
            (28_000.0, "Morse"),
            (28_070.0, "Data"),
            (28_190.0, "Beacons"),
            (28_225.0, "Voice"),
            (29_300.0, "Satellites"),
            (29_510.0, "FM"),
        ],
        29_700.0,
    ),
    (50_000.0, &[(50_000.0, "Morse"), (50_100.0, "Voice"), (50_500.0, "FM")], 54_000.0),
    (
        144_000.0,
        &[(144_000.0, "Weak signal"), (144_035.0, "FM"), (145_800.0, "Satellites"), (146_000.0, "FM")],
        148_000.0,
    ),
    (
        430_000.0,
        &[
            (430_000.0, "FM"),
            (431_900.0, "Weak signal"),
            (432_240.0, "FM"),
            (435_000.0, "Satellites"),
            (438_000.0, "FM"),
        ],
        440_000.0,
    ),
];

/// Shortwave broadcasting everywhere, in kHz. Up to 5060 only in the tropics.
const BROADCAST: &[(f64, f64)] = &[
    (2300.0, 2495.0),
    (3200.0, 3400.0),
    (4750.0, 4995.0),
    (5005.0, 5060.0),
    (5900.0, 6200.0),
    (7300.0, 7400.0),
    (9400.0, 9900.0),
    (11_600.0, 12_100.0),
    (13_570.0, 13_870.0),
    (15_100.0, 15_800.0),
    (17_480.0, 17_900.0),
    (18_900.0, 19_020.0),
    (21_450.0, 21_850.0),
    (25_670.0, 26_100.0),
];
/// The 40 channels most countries share, by their outer edges.
const CITIZENS: (f64, f64) = (26_960.0, 27_410.0);

/// Where each text decoder is used in the Americas, as dial frequencies in kHz.
const DIALS: &[(&str, &[f64])] = &[
    (
        "ft8",
        &[
            1840.0, 3573.0, 5357.0, 7074.0, 10_136.0, 14_074.0, 18_100.0, 21_074.0, 24_915.0, 28_074.0, 50_313.0,
            144_174.0,
        ],
    ),
    ("ft4", &[3575.0, 7047.5, 10_140.0, 14_080.0, 18_104.0, 21_140.0, 24_919.0, 28_180.0, 50_318.0, 144_170.0]),
    (
        "wspr",
        &[1836.6, 3568.6, 7038.6, 10_138.7, 14_095.6, 18_104.6, 21_094.6, 24_924.6, 28_124.6, 50_293.0, 144_489.0],
    ),
    ("jt65", &[1838.0, 3570.0, 7076.0, 10_138.0, 14_076.0, 18_102.0, 21_076.0, 24_917.0, 28_076.0, 50_276.0]),
    ("jt9", &[1839.0, 3572.0, 7078.0, 10_140.0, 14_078.0, 18_104.0, 21_078.0, 24_919.0, 28_078.0, 50_312.0]),
    ("fst4", &[1839.0]),
    ("fst4w", &[1836.8]),
    ("q65", &[50_275.0, 144_116.0]),
    ("msk144", &[50_260.0, 144_150.0]),
    // Each reads 10 kHz to both sides. Side by side, because what two of them hear is told twice.
    (
        "cwskim",
        &[
            1810.0, 1830.0, 3510.0, 3530.0, 3550.0, 7010.0, 7030.0, 7050.0, 10_110.0, 10_130.0, 14_010.0, 14_030.0,
            14_050.0, 18_078.0, 21_010.0, 21_030.0, 21_050.0, 24_900.0, 28_010.0, 28_030.0, 28_050.0, 50_010.0,
            50_030.0, 50_050.0,
        ],
    ),
    // These read 2 kHz to both sides, up to where FT8 begins on most bands.
    ("pskskim", PSK),
    ("psk63skim", PSK),
    ("rttyskim", &[3590.0, 7090.0, 14_090.0, 21_090.0, 28_090.0]),
    // Shortwave Radiogram, a broadcast in words: WRMI and WINB send its tones 1.5 kHz above
    // their carriers, half an hour at a time (swradiogram.net, December 2026). Amateurs have no one place for
    // MFSK, DominoEX, THOR, MT63, Throb or Hellschreiber, so those have no dial.
    ("mfsk32", &[7781.5, 9266.5, 9456.5, 9956.5, 15_771.5]),
    (
        "hfdl",
        &[
            6559.0, 6661.0, 8912.0, 8927.0, 8936.0, 8942.0, 8957.0, 10_027.0, 10_081.0, 10_084.0, 11_306.0, 11_312.0,
            11_327.0, 11_348.0, 11_384.0, 13_276.0, 13_303.0, 13_312.0, 13_315.0, 13_321.0, 17_901.0, 17_919.0,
            17_928.0, 17_934.0, 17_967.0, 21_928.0, 21_931.0, 21_934.0, 21_937.0, 21_949.0,
        ],
    ),
    ("acars", &[130_025.0, 130_425.0, 130_450.0, 131_125.0, 131_550.0, 131_725.0]),
    ("vdl2", &[136_650.0, 136_800.0, 136_975.0]),
    ("adsb", &[1_090_000.0]),
    ("uat", &[978_000.0]),
    ("sstv", &[3845.0, 7171.0, 14_230.0, 21_340.0, 28_680.0]),
    // Dials are 1.9 kHz below the published frequencies: Boston, New Orleans, Point Reyes, Kodiak.
    (
        "fax",
        &[
            4233.1, 6338.6, 9108.1, 12_748.1, 4316.0, 8502.0, 12_788.0, 17_144.5, 4344.1, 8680.1, 12_784.1, 17_149.3,
            2052.1, 4296.1, 8457.1, 12_410.6,
        ],
    ),
    ("alerts", &[162_400.0, 162_425.0, 162_450.0, 162_475.0, 162_500.0, 162_525.0, 162_550.0]),
    ("js8", &[1842.0, 3578.0, 7078.0, 10_130.0, 14_078.0, 18_104.0, 21_078.0, 24_922.0, 28_078.0]),
    // Where contacts begin by agreement, by the middle of the signal; from the list of
    // the Olivia group. Other sizes and Contestia are met wherever people move to.
    ("olivia8_250", &[1827.0, 3583.0, 7040.0, 7073.0, 10_143.0, 14_073.0, 18_099.0, 21_073.0, 24_923.0, 28_123.0]),
    ("olivia16_1000", &[10_144.0, 14_107.5]),
    ("olivia32_1000", &[14_107.5]),
    // Dials 1.5 kHz below the same places.
    ("rsid", &[1825.5, 3581.5, 7038.5, 7071.5, 10_141.5, 14_071.5, 14_106.0, 18_097.5, 21_071.5, 24_921.5, 28_121.5]),
    ("navtex", &[490.0, 518.0, 4209.5]),
    ("sitorb", &[4210.0, 6314.0, 8416.5, 12_579.0, 16_806.5]),
    ("dsc", &[2187.5, 4207.5, 6312.0, 8414.5, 12_577.0, 16_804.5]),
    ("meshtastic", &[906_875.0]),
    ("meshcore", &[910_525.0]),
    ("fanet", &[868_200.0, 920_800.0]),
    ("loraaprs", &[433_775.0]),
    ("meshcom", &[433_175.0]),
    ("ais", &[161_975.0, 162_025.0]),
    ("meteor", &[137_100.0, 137_900.0]),
    ("elektro", &[1_691_000.0]),
    ("aprs", &[144_390.0]),
    // Dials are 1.7 kHz below the middle of the two tones, which APRS has at 10149.3.
    ("packet", &[10_147.6, 14_101.6]),
    ("ism", &[433_920.0, 915_000.0]),
];
const PSK: &[f64] = &[1838.0, 3582.0, 7072.0, 10_142.0, 14_072.0, 18_098.0, 21_072.0, 24_922.0, 28_122.0, 50_292.0];
const PSK_EUROPE_AFRICA: &[f64] =
    &[1838.0, 3582.0, 7042.0, 10_142.0, 14_072.0, 18_098.0, 21_072.0, 24_922.0, 28_122.0, 50_292.0];
/// What is different elsewhere. An empty list: not used there, or not known.
///
/// HFDL is from the network's own table, version 52, as dumphfdl carries it, for
/// the ground stations of each region. Charts are from the "Worldwide Marine
/// Radiofacsimile Broadcast Schedules" of the US weather service, March 2025,
/// again with dials 1.9 kHz below them.
const DIALS_EUROPE_AFRICA: &[(&str, &[f64])] = &[
    ("olivia8_250", &[1839.0, 3583.0, 7040.0, 7073.0, 10_143.0, 14_073.0, 18_099.0, 21_073.0, 24_923.0, 28_123.0]),
    ("rsid", &[1837.5, 3581.5, 7038.5, 7071.5, 10_141.5, 14_071.5, 14_106.0, 18_097.5, 21_071.5, 24_921.5, 28_121.5]),
    (
        "wspr",
        &[
            1836.6, 3568.6, 5364.7, 7038.6, 10_138.7, 14_095.6, 18_104.6, 21_094.6, 24_924.6, 28_124.6, 50_293.0,
            144_489.0,
        ],
    ),
    ("msk144", &[50_260.0, 144_360.0]),
    // The band at 160 m begins at 1810 there.
    (
        "cwskim",
        &[
            1820.0, 3510.0, 3530.0, 3550.0, 7010.0, 7030.0, 10_110.0, 10_130.0, 14_010.0, 14_030.0, 14_050.0, 18_078.0,
            21_010.0, 21_030.0, 21_050.0, 24_900.0, 28_010.0, 28_030.0, 28_050.0, 50_010.0, 50_030.0, 50_050.0,
        ],
    ),
    ("pskskim", PSK_EUROPE_AFRICA),
    ("psk63skim", PSK_EUROPE_AFRICA),
    ("rttyskim", &[3590.0, 7045.0, 14_090.0, 21_090.0, 28_090.0]),
    (
        "hfdl",
        &[
            2998.0, 3455.0, 3900.0, 4681.0, 5529.0, 5547.0, 5622.0, 5720.0, 6529.0, 6532.0, 6596.0, 6712.0, 8834.0,
            8843.0, 8885.0, 8886.0, 8942.0, 8948.0, 8977.0, 10_030.0, 10_081.0, 10_087.0, 11_184.0, 11_321.0, 11_348.0,
            11_384.0, 13_303.0, 13_312.0, 13_321.0, 15_025.0, 17_912.0, 17_922.0, 17_928.0, 17_967.0, 17_985.0,
            21_949.0, 21_955.0, 21_982.0, 21_990.0,
        ],
    ),
    ("acars", &[131_525.0, 131_550.0, 131_725.0, 131_825.0]),
    ("vdl2", &[136_725.0, 136_775.0, 136_875.0, 136_975.0]),
    ("uat", &[]),
    ("sstv", &[3735.0, 7165.0, 14_230.0, 21_340.0, 28_680.0]),
    // Northwood, Pinneberg, Athens and Murmansk.
    ("fax", &[2616.6, 4608.1, 8038.1, 11_084.6, 3853.1, 7878.1, 13_880.6, 4479.1, 8103.1, 6443.6, 7906.9, 10_128.1]),
    ("alerts", &[]),
    ("meshtastic", &[869_525.0]),
    ("meshcore", &[869_618.0]),
    ("aprs", &[144_800.0]),
    ("ism", &[433_920.0, 868_300.0]),
];
const DIALS_ASIA_OCEANIA: &[(&str, &[f64])] = &[
    ("olivia8_250", &[1839.0, 3583.0, 7040.0, 7073.0, 10_143.0, 14_073.0, 18_099.0, 21_073.0, 24_923.0, 28_123.0]),
    ("rsid", &[1837.5, 3581.5, 7038.5, 7071.5, 10_141.5, 14_071.5, 14_106.0, 18_097.5, 21_071.5, 24_921.5, 28_121.5]),
    (
        "hfdl",
        &[
            2941.0, 5451.0, 5502.0, 5583.0, 5655.0, 6535.0, 6619.0, 6652.0, 8825.0, 8921.0, 8927.0, 8939.0, 10_060.0,
            10_066.0, 10_084.0, 11_306.0, 13_270.0, 13_312.0, 13_342.0, 13_351.0, 17_916.0, 17_919.0, 17_928.0,
            17_958.0, 21_928.0, 21_931.0, 21_949.0,
        ],
    ),
    ("acars", &[131_450.0, 131_550.0]),
    ("vdl2", &[136_975.0]),
    ("uat", &[]),
    ("sstv", &[3735.0, 3845.0, 7165.0, 14_230.0, 21_340.0, 28_680.0]),
    // Tokyo, Seoul, Charleville and Wiluna.
    (
        "fax",
        &[
            3620.6, 7793.1, 13_986.6, 3583.1, 5855.6, 7431.6, 9163.1, 13_568.1, 2626.1, 5098.1, 11_028.1, 13_918.1,
            20_467.1, 5753.1, 7533.1, 10_553.1, 15_613.1, 18_058.1,
        ],
    ),
    ("alerts", &[]),
    ("meshtastic", &[919_875.0]),
    ("meshcore", &[]),
    // South-East Asia, China with Taiwan, Australia, and what the plan suggests to the others.
    ("aprs", &[144_390.0, 144_640.0, 144_800.0, 145_175.0]),
    ("ism", &[433_920.0]),
];
/// The ones an imported band gets when it was decoding before.
const COMMON: [&str; 3] = ["ft8", "ft4", "wspr"];
/// A dial's signals lie up to this far above it.
const DIAL_WIDTH: f64 = 3000.0;

impl Region {
    fn amateur(self) -> &'static [Stretch] {
        match self {
            Region::Americas => AMERICAS,
            Region::EuropeAfrica => EUROPE_AFRICA,
            Region::AsiaOceania => ASIA_OCEANIA,
        }
    }

    /// Shortwave broadcasting here, in kHz.
    fn broadcast(self) -> impl Iterator<Item = (f64, f64)> {
        let more: &[(f64, f64)] = match self {
            Region::Americas => &[],
            Region::EuropeAfrica => &[(3950.0, 4000.0), (7200.0, 7300.0), (7400.0, 7450.0)],
            Region::AsiaOceania => &[(3900.0, 4000.0), (7200.0, 7300.0), (7400.0, 7450.0)],
        };
        BROADCAST.iter().chain(more).copied()
    }

    /// The edges of the amateur band this is in, in Hz.
    pub fn band_around(self, hz: f64) -> Option<(f64, f64)> {
        let khz = hz / 1000.0;
        self.amateur().iter().find(|(low, _, high)| (*low..*high).contains(&khz)).map(|b| (b.0 * 1000.0, b.2 * 1000.0))
    }

    /// The named parts of a stretch of band, by their lower edge. What lies
    /// between known bands is "Other". Empty when there is nothing known in it.
    pub fn parts(self, low_hz: f64, high_hz: f64) -> Vec<(f64, String)> {
        let inside = |low: f64, high: f64| high * 1000.0 > low_hz && low * 1000.0 < high_hz;
        let ham: Vec<_> = self.amateur().iter().filter(|b| inside(b.0, b.2)).collect();
        // (from, name, to) in kHz.
        let mut known: Vec<(f64, &str, f64)> = Vec::new();
        for (_, names, high) in &ham {
            for (i, (from, name)) in names.iter().enumerate() {
                known.push((*from, name, names.get(i + 1).map_or(*high, |n| n.0)));
            }
        }
        // Around an amateur band in the Americas everything else has always been "Other".
        if ham.is_empty() || self != Region::Americas {
            known.extend(self.broadcast().map(|(low, high)| (low, "Broadcast", high)));
            known.push((CITIZENS.0, "CB", CITIZENS.1));
        }
        known.retain(|(from, _, to)| inside(*from, *to));
        known.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut parts: Vec<(f64, String)> = Vec::new();
        let mut covered = low_hz;
        for (from, name, to) in known {
            if from * 1000.0 > covered {
                parts.push((covered, "Other".into()));
            }
            // Broadcasting is listed in pieces that lie side by side.
            if parts.last().is_none_or(|(_, last)| last != name) {
                parts.push(((from * 1000.0).max(low_hz), name.into()));
            }
            covered = to * 1000.0;
        }
        if !parts.is_empty() && covered < high_hz {
            parts.push((covered, "Other".into()));
        }
        parts
    }

    /// Whether only amateurs send within `reach_hz` of here.
    pub fn is_amateur(self, hz: f64, reach_hz: f64) -> bool {
        let higher: &[(f64, f64)] = match self {
            Region::Americas => &[(222e6, 225e6), (420e6, 450e6), (902e6, 928e6), (1240e6, 1300e6)],
            _ => &[(1240e6, 1300e6)],
        };
        // Other services have this in many countries there, Japan and China among them.
        if self == Region::AsiaOceania && hz + reach_hz > 146e6 && hz - reach_hz < 148e6 {
            return false;
        }
        let ham = self.amateur().iter().map(|(low, _, high)| (low * 1000.0, high * 1000.0));
        ham.chain(higher.iter().copied()).any(|(low, high)| low + reach_hz <= hz && hz <= high - reach_hz)
    }

    /// Every decoder that can always run, with each frequency it is used on.
    pub fn dials(self) -> impl Iterator<Item = (String, f64)> {
        let own = match self {
            Region::Americas => &[],
            Region::EuropeAfrica => DIALS_EUROPE_AFRICA,
            Region::AsiaOceania => DIALS_ASIA_OCEANIA,
        };
        DIALS.iter().flat_map(move |usual| {
            let (id, khz) = own.iter().find(|(id, _)| *id == usual.0).unwrap_or(usual);
            khz.iter().map(|k| ((*id).to_owned(), (k * 1000.0).round()))
        })
    }

    /// Guessed from the lines and the list of countries in number 5.2 and the
    /// following of the Radio Regulations. Near a border it may be wrong.
    pub fn around(place: Place) -> Self {
        let Place { lat, lon } = place;
        let at = |lat, lon| Place { lat, lon }.on_globe();
        // Which side of the great circle from `a` to `b` this place is on.
        let left_of = |a: [f64; 3], b: [f64; 3]| {
            let p = place.on_globe();
            let cross = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
            cross.iter().zip(p).map(|(c, p)| c * p).sum::<f64>() > 0.0
        };
        // Line B, in the Atlantic, from north to south.
        let east_of_b = match lat {
            72.0.. => lon > -10.0,
            40.0.. => left_of(at(72.0, -10.0), at(40.0, -50.0)),
            -10.0.. => left_of(at(40.0, -50.0), at(-10.0, -20.0)),
            _ => lon > -20.0,
        };
        if lon < 40.0 && lon > -60.0 && east_of_b {
            return Region::EuropeAfrica;
        }
        // Line A, through the Middle East.
        let west_of_a = match lat {
            40.0.. => lon < 40.0,
            23.44.. => !left_of(at(40.0, 40.0), at(23.44, 60.0)),
            _ => lon < 60.0,
        };
        if (0.0..180.0).contains(&lon) && (west_of_a || lat > southern_edge(lon)) {
            return Region::EuropeAfrica;
        }
        // Russia reaches past the date line.
        if lon < -169.0 && lat > 64.0 {
            return Region::EuropeAfrica;
        }
        // Line C, in the Pacific.
        let east_of_c = match lat {
            50.0.. => !(0.0..167.0).contains(&lon),
            10.0.. => left_of(at(50.0, 165.0), at(10.0, -170.0)),
            _ => lon > -120.0 && lon < 0.0,
        };
        if east_of_c { Region::Americas } else { Region::AsiaOceania }
    }
}

/// Where the countries of Region 1 in Asia end in the south, in steps: from this
/// longitude on, north of this latitude. Turkey, the Caucasus, Central Asia,
/// Mongolia and Russia.
fn southern_edge(lon: f64) -> f64 {
    const STEPS: [(f64, f64); 21] = [
        (40.0, 37.0),
        (44.5, 38.9),
        (54.0, 37.3),
        (61.0, 36.0),
        (66.0, 37.0),
        (70.0, 37.3),
        (75.0, 40.6),
        (80.0, 45.2),
        (87.0, 48.5),
        (90.0, 45.0),
        (97.0, 42.6),
        (105.0, 43.7),
        (112.0, 45.5),
        (116.0, 49.9),
        (120.0, 53.6),
        (127.0, 49.6),
        (131.0, 42.5),
        (139.3, 45.7),
        (150.0, 46.0),
        (155.0, 50.0),
        (170.0, 54.0),
    ];
    STEPS.iter().rev().find(|(from, _)| lon >= *from).map_or(90.0, |s| s.1)
}

/// The named parts of a stretch of band where this station is.
pub fn parts(low_hz: f64, high_hz: f64) -> Vec<(f64, String)> {
    here().parts(low_hz, high_hz)
}

/// Whether this whole stretch is for talk that anyone may listen in on: the
/// amateur bands and CB. Not 900 MHz, which old cordless phones use too.
pub fn is_open_talk(low_hz: f64, high_hz: f64) -> bool {
    let (middle, reach) = ((low_hz + high_hz) / 2.0, (high_hz - low_hz) / 2.0);
    let citizens = low_hz >= CITIZENS.0 * 1000.0 && high_hz <= CITIZENS.1 * 1000.0;
    citizens || middle < 450e6 && is_amateur(middle, reach)
}

/// Whether only amateurs send within `reach_hz` of here, where this station is.
pub fn is_amateur(hz: f64, reach_hz: f64) -> bool {
    here().is_amateur(hz, reach_hz)
}

/// Every decoder that can always run, with each frequency it is used on.
pub fn dials() -> impl Iterator<Item = (String, f64)> {
    here().dials()
}

pub fn usual(decoder: &str) -> Vec<f64> {
    dials().filter(|(id, _)| id == decoder).map(|(_, hz)| hz).collect()
}

pub fn dials_in(low_hz: f64, high_hz: f64) -> Vec<(String, f64)> {
    let common = |id: &str| COMMON.contains(&id);
    dials().filter(|(id, hz)| common(id) && *hz >= low_hz && hz + DIAL_WIDTH <= high_hz).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_view_of_40_meters_names_what_is_around_it() {
        let names: Vec<_> = parts(6_905_000.0, 7_395_000.0).into_iter().map(|(hz, n)| (hz / 1000.0, n)).collect();
        let want = [(6905.0, "Other"), (7000.0, "Morse"), (7070.0, "Data"), (7125.0, "Voice"), (7300.0, "Other")];
        assert_eq!(names, want.map(|(k, n)| (k, n.to_owned())));
        assert_eq!(parts(7_100_000.0, 7_200_000.0)[0], (7_100_000.0, "Data".into()));
        assert!(parts(162e6, 163e6).is_empty());
    }

    #[test]
    fn amateur_only_when_all_of_it_is() {
        assert!(is_amateur(443e6, 6250.0) && is_amateur(146.52e6, 6250.0));
        for hz in [450.003e6, 449.996e6, 462e6, 148.001e6, 419.999e6] {
            assert!(!is_amateur(hz, 6250.0), "{hz}");
        }
    }

    #[test]
    fn talk_that_is_open_to_all() {
        assert!(is_open_talk(7.2e6, 7.203e6) && is_open_talk(27.18e6, 27.19e6) && is_open_talk(443e6, 443.0125e6));
        for (low, high) in
            [(7.299e6, 7.302e6), (462.55e6, 462.56e6), (902.5e6, 902.51e6), (27.4e6, 27.42e6), (155e6, 155.01e6)]
        {
            assert!(!is_open_talk(low, high), "{low}");
        }
    }

    #[test]
    fn the_settings_page_can_name_every_one() {
        let page = cq_web::asset("decode-page.js").expect("a file of the page").plain;
        let page = String::from_utf8_lossy(&page);
        for (id, _) in DIALS {
            assert!(page.contains(&format!(" {id}: '")), "{id} is missing in DECODERS");
        }
    }

    /// A dial and what is heard with it are not the same place.
    #[test]
    fn packet_is_listened_for_where_it_is_sent() {
        let info = cq_decoders::registry().into_iter().find(|d| d.id == "packet").expect("listed");
        let cq_proto::Input::Audio { low_hz, high_hz, .. } = info.input else { panic!("not sound") };
        let middle = f64::from(low_hz + high_hz) / 2.0;
        let heard: Vec<f64> = usual("packet").iter().map(|dial| dial + middle).collect();
        assert_eq!(heard, [10_149_300.0, 14_103_300.0]);
        assert!(heard.iter().all(|hz| is_amateur(*hz, 700.0)));
    }

    #[test]
    fn only_dials_that_fit() {
        let ids: Vec<_> = dials_in(7_000_000.0, 7_076_000.0).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["ft4", "wspr"]);
    }

    #[test]
    fn elsewhere_the_parts_differ() {
        let names = |region: Region, low: f64, high: f64| -> Vec<(f64, String)> {
            region.parts(low * 1000.0, high * 1000.0).into_iter().map(|(hz, n)| (hz / 1000.0, n)).collect()
        };
        let own = |all: &[(f64, &str)]| -> Vec<(f64, String)> { all.iter().map(|(k, n)| (*k, (*n).into())).collect() };
        assert_eq!(
            names(Region::EuropeAfrica, 6905.0, 7495.0),
            own(&[
                (6905.0, "Other"),
                (7000.0, "Morse"),
                (7040.0, "Data"),
                (7053.0, "Voice"),
                (7200.0, "Broadcast"),
                (7450.0, "Other")
            ])
        );
        assert_eq!(names(Region::AsiaOceania, 7030.0, 7200.0), own(&[(7030.0, "Voice")]));
        for region in [Region::Americas, Region::EuropeAfrica, Region::AsiaOceania] {
            assert_eq!(
                names(region, 5800.0, 6300.0),
                own(&[(5800.0, "Other"), (5900.0, "Broadcast"), (6200.0, "Other")])
            );
            assert_eq!(names(region, 27_000.0, 27_400.0), own(&[(27_000.0, "CB")]));
            assert_eq!(names(region, 162_000.0, 163_000.0), []);
        }
    }

    #[test]
    fn every_table_is_in_order_and_every_dial_is_possible() {
        for region in [Region::Americas, Region::EuropeAfrica, Region::AsiaOceania] {
            let mut last = 0.0;
            for (low, names, high) in region.amateur() {
                assert!(*low >= last && low < high && names[0].0 == *low, "{region:?} {low}");
                assert!(names.is_sorted_by(|a, b| a.0 < b.0) && names.iter().all(|n| n.0 < *high), "{region:?} {low}");
                last = *high;
            }
            // Amateur modes stay inside the amateur bands.
            for (id, hz) in region.dials().filter(|(id, _)| {
                ["ft8", "ft4", "wspr", "js8", "sstv", "aprs", "olivia8_250", "rsid", "cwskim", "pskskim"]
                    .contains(&&**id)
            }) {
                let ham = region.band_around(hz).is_some_and(|(_, high)| hz + 1000.0 < high);
                assert!(ham, "{region:?} {id} {hz}");
            }
        }
        for (id, _) in DIALS_EUROPE_AFRICA.iter().chain(DIALS_ASIA_OCEANIA) {
            assert!(DIALS.iter().any(|(known, _)| known == id), "{id}");
        }
    }

    #[test]
    fn skimmers_lie_side_by_side() {
        for region in [Region::Americas, Region::EuropeAfrica, Region::AsiaOceania] {
            for (id, reach) in [("cwskim", 10_000.0), ("rttyskim", 10_000.0), ("pskskim", 2000.0)] {
                let all: Vec<f64> = region.dials().filter(|(d, _)| d == id).map(|(_, hz)| hz).collect();
                assert!(all.is_sorted_by(|a, b| a + 2.0 * reach <= *b), "{region:?} {id}");
                assert!(all.iter().all(|hz| region.is_amateur(*hz, reach)), "{region:?} {id}");
            }
        }
    }

    /// What is told to everyone depends on this.
    #[test]
    fn amateurs_have_less_elsewhere() {
        use Region::{Americas, AsiaOceania, EuropeAfrica};
        let who = |hz: f64| [Americas, EuropeAfrica, AsiaOceania].map(|r| r.is_amateur(hz, 6250.0));
        assert_eq!(who(146.52e6), [true, false, false]);
        assert_eq!(who(145.5e6), [true, true, true]);
        assert_eq!(who(445e6), [true, false, false]);
        assert_eq!(who(433.5e6), [true, true, true]);
        assert_eq!(who(223e6), [true, false, false]);
        assert_eq!(who(7.25e6), [true, false, false]);
        assert_eq!(who(3.95e6), [true, false, false]);
        assert_eq!(who(3.85e6), [true, false, true]);
    }

    #[test]
    fn regions_are_guessed_from_the_place() {
        assert_eq!((Region::Americas.treble_us(), Region::AsiaOceania.treble_us()), (75, 50));
        use Region::{Americas, AsiaOceania, EuropeAfrica};
        let places = [
            ("New York", 40.7, -74.0, Americas),
            ("Anchorage", 61.2, -149.9, Americas),
            ("Honolulu", 21.3, -157.9, Americas),
            ("Buenos Aires", -34.6, -58.4, Americas),
            ("Recife", -8.0, -34.9, Americas),
            ("Nuuk", 64.2, -51.7, Americas),
            ("Adak", 51.9, -176.6, Americas),
            ("Reykjavik", 64.1, -21.9, EuropeAfrica),
            ("Azores", 37.7, -25.7, EuropeAfrica),
            ("Lisbon", 38.7, -9.1, EuropeAfrica),
            ("Cape Town", -33.9, 18.4, EuropeAfrica),
            ("Dubai", 25.2, 55.3, EuropeAfrica),
            ("Baghdad", 33.3, 44.4, EuropeAfrica),
            ("Tbilisi", 41.7, 44.8, EuropeAfrica),
            ("Almaty", 43.2, 76.9, EuropeAfrica),
            ("Tashkent", 41.3, 69.2, EuropeAfrica),
            ("Novosibirsk", 55.0, 82.9, EuropeAfrica),
            ("Ulaanbaatar", 47.9, 106.9, EuropeAfrica),
            ("Vladivostok", 43.1, 131.9, EuropeAfrica),
            ("Anadyr", 64.7, 177.5, EuropeAfrica),
            ("Mauritius", -20.2, 57.5, EuropeAfrica),
            ("Tehran", 35.7, 51.4, AsiaOceania),
            ("Karachi", 24.9, 67.0, AsiaOceania),
            ("Delhi", 28.6, 77.2, AsiaOceania),
            ("Urumqi", 43.8, 87.6, AsiaOceania),
            ("Beijing", 39.9, 116.4, AsiaOceania),
            ("Harbin", 45.8, 126.5, AsiaOceania),
            ("Sapporo", 43.1, 141.4, AsiaOceania),
            ("Tokyo", 35.7, 139.7, AsiaOceania),
            ("Guam", 13.5, 144.8, AsiaOceania),
            ("Sydney", -33.9, 151.2, AsiaOceania),
            ("Auckland", -36.8, 174.8, AsiaOceania),
            ("Tahiti", -17.5, -149.6, AsiaOceania),
        ];
        for (name, lat, lon, region) in places {
            assert_eq!(Region::around(Place { lat, lon }), region, "{name}");
        }
    }
}
