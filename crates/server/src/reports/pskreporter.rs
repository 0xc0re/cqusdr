//! The packets pskreporter.info takes, described at
//! <https://pskreporter.info/pskdev.html>: a list of fields, then the reports.

use super::{Spot, station::Station};

pub const HOST: &str = "report.pskreporter.info";
pub const PORT: u16 = 4739;
/// Fits into one packet on any network.
pub const MOST: usize = 40;

const OWN_FIELDS: u16 = 0x9992;
const SPOT_FIELDS: u16 = 0x9993;
/// The number of the organization these fields belong to.
const THEIRS: u32 = 30_351;
/// Read by a program, not typed in by a person.
const AUTOMATIC: u8 = 1;

/// `sequence` counts the reports sent before. `describe` adds the list of fields.
pub fn packet(station: &Station, spots: &[Spot], now_s: u32, sequence: u32, sender: u32, describe: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for part in [0x000A_0000, now_s, sequence, sender] {
        out.extend(u32::to_be_bytes(part));
    }
    if describe {
        // Call sign, locator and software, all of any length.
        let fields = [(2, 0xFFFF), (4, 0xFFFF), (8, 0xFFFF)].map(theirs);
        // The extra 1 says that the first field names the station.
        set(&mut out, 3, &[&template(OWN_FIELDS, 3), &1_u16.to_be_bytes(), &fields.concat()]);
        // Call sign, frequency, strength, distortion, mode, source, locator, time.
        let fields = [(1, 0xFFFF), (5, 4), (6, 1), (7, 1), (10, 0xFFFF), (11, 1), (3, 0xFFFF)].map(theirs);
        let time = [0, 150, 0, 4];
        set(&mut out, 2, &[&template(SPOT_FIELDS, 8), &fields.concat(), &time]);
    }
    let software = concat!("cqusdr ", env!("CARGO_PKG_VERSION"));
    set(&mut out, OWN_FIELDS, &[&text(&station.call), &text(&station.grid), &text(software)]);
    let records: Vec<u8> = spots.iter().flat_map(record).collect();
    set(&mut out, SPOT_FIELDS, &[&records]);
    let length = (out.len() as u16).to_be_bytes();
    out[2..4].copy_from_slice(&length);
    out
}

fn record(spot: &Spot) -> Vec<u8> {
    let mut out = text(&spot.call);
    out.extend((spot.freq_hz as u32).to_be_bytes());
    out.extend([spot.snr_db as u8, 0]);
    out.extend(text(spot.mode));
    out.push(AUTOMATIC);
    out.extend(text(spot.grid.as_deref().unwrap_or_default()));
    out.extend(((spot.at_ms / 1000) as u32).to_be_bytes());
    out
}

fn template(id: u16, fields: u16) -> [u8; 4] {
    let ([a, b], [c, d]) = (id.to_be_bytes(), fields.to_be_bytes());
    [a, b, c, d]
}

fn theirs((field, length): (u16, u16)) -> [u8; 8] {
    let ([a, b], [c, d]) = ((0x8000 | field).to_be_bytes(), length.to_be_bytes());
    let [e, f, g, h] = THEIRS.to_be_bytes();
    [a, b, c, d, e, f, g, h]
}

fn text(s: &str) -> Vec<u8> {
    let bytes = &s.as_bytes()[..s.len().min(254)];
    [&[bytes.len() as u8], bytes].concat()
}

/// Everything is in sets: number, length, content, and zeros up to a multiple of four.
fn set(out: &mut Vec<u8>, id: u16, parts: &[&[u8]]) {
    let content = parts.concat();
    let length = (4 + content.len()).next_multiple_of(4);
    out.extend(id.to_be_bytes());
    out.extend((length as u16).to_be_bytes());
    out.extend(&content);
    out.extend(std::iter::repeat_n(0, length - 4 - content.len()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02X}")).collect()
    }

    #[test]
    fn a_packet_byte_by_byte() {
        let station = Station {
            call: "K1ABC".into(),
            grid: "FN42".into(),
            pskreporter: true,
            wsprnet: false,
            ..Station::default()
        };
        let spot = Spot {
            call: "W9XYZ".into(),
            grid: Some("EN37".into()),
            freq_hz: 14_075_234.0,
            snr_db: -12,
            mode: "FT8",
            at_ms: 1_200_960_104_500,
            power_dbm: None,
        };
        let one = packet(&station, std::slice::from_ref(&spot), 1_200_960_114, 7, 0x0102_0304, true);
        let software = concat!("cqusdr ", env!("CARGO_PKG_VERSION"));
        let own = format!("054B3141424304464E3432{:02X}{}", software.len(), hex(software.as_bytes()));
        assert_eq!(hex(&one[..16]), format!("000A{:04X}47953272 00000007 01020304", one.len()).replace(' ', ""));
        // The two lists of fields have the lengths the description gives.
        assert_eq!(hex(&one[16..28]), "000300249992000300018002");
        assert_eq!(hex(&one[52..60]), "0002004499930008");
        assert_eq!(hex(&one[52 + 64..52 + 68]), "00960004");
        assert!(hex(&one).contains(&own), "{}", hex(&one));
        let record = "05573958595A 00D6C562 F4 00 03465438 01 04454E3337 47953268".replace(' ', "");
        assert!(hex(&one).contains(&record), "{}", hex(&one));
        assert_eq!(one.len() % 4, 0);
        let many = packet(&station, &vec![spot; MOST], 0, 0, 0, true);
        assert!(many.len() < 1400, "{}", many.len());
    }
}
