//! Frequencies the owner saved for everyone. Listeners keep their own in their browser.

use crate::files;
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, fs, io::ErrorKind, path::Path};

const FILE: &str = "bookmarks.json";
pub const MOST: usize = 3000;
pub const LONGEST_NAME: usize = 60;
const HIGHEST_HZ: f64 = 10e9;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bookmark {
    pub name: String,
    pub freq_hz: f64,
    /// As the page calls it: "LSB", "FT8".
    pub mode: String,
    /// How far from the station it is sent, for repeaters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub km: Option<u16>,
}

/// The page's name for what OpenWebRX calls a modulation. What can't be received yet is left out.
const MODES: &[(&str, &str)] = &[
    ("am", "AM"),
    ("sam", "SAM"),
    ("usb", "USB"),
    ("usbd", "USB"),
    ("lsb", "LSB"),
    ("lsbd", "LSB"),
    ("cw", "CW"),
    ("cwdecoder", "CW"),
    ("cwskimmer", "Morse, all"),
    ("nfm", "FM"),
    ("wfm", "WFM"),
    ("bpsk31", "PSK31"),
    ("bpsk63", "PSK63"),
    ("rtty170", "RTTY"),
    ("rtty450", "RTTY 450"),
    ("rtty85", "RTTY 85"),
    ("rttyskimmer", "RTTY, all"),
    ("ft8", "FT8"),
    ("ft4", "FT4"),
    ("wspr", "WSPR"),
    ("jt65", "JT65"),
    ("jt9", "JT9"),
    ("fst4", "FST4"),
    ("fst4w", "FST4W"),
    ("q65", "Q65"),
    ("msk144", "MSK144"),
    ("packet", "APRS"),
    ("hfdl", "HFDL"),
    ("vdl2", "VDL2"),
    ("acars", "ACARS"),
    ("adsb", "ADS-B"),
    ("ism", "Sensors"),
    ("dmr", "DMR"),
    ("dstar", "D-Star"),
    ("ysf", "Fusion"),
    ("nxdn", "NXDN"),
    ("p25", "P25"),
    ("m17", "M17"),
    ("freedv", "FreeDV"),
    ("radeu", "RADE"),
    ("radel", "RADE"),
    ("tetra", "TETRA"),
    ("js8", "JS8"),
    ("navtex", "NAVTEX"),
    ("sitorb", "SITOR-B"),
    ("dsc", "DSC"),
    ("meshtastic", "Meshtastic"),
    ("meshcore", "MeshCore"),
    ("lorawan", "LoRaWAN"),
    ("loraaprs", "LoRa APRS"),
    ("meshcom", "MeshCom"),
    ("fanet", "FANET"),
    ("ais", "Ships"),
    ("meteor-lrpt", "Meteor"),
    ("elektro-lrit", "Elektro"),
    ("wmbus", "Meters"),
    ("zvei", "Tone calls"),
    ("selcall", "Tone calls"),
    ("eas", "Alerts"),
    ("rds", "Station names"),
    ("uat", "UAT"),
    ("", "Packet"),
    ("rs41", "Balloon RS41"),
    ("dfm9", "Balloon DFM"),
    ("dfm17", "Balloon DFM"),
    ("m10", "Balloon M10"),
    ("m20", "Balloon M20"),
    ("mts01", "Balloon MTS01"),
    ("hdr", "HD Radio"),
    ("", "HD Radio 2"),
    ("", "HD Radio 3"),
    ("", "HD Radio 4"),
    ("drm", "DRM"),
    ("dab", "DAB"),
    ("sstv", "SSTV"),
    ("fax", "Weather fax"),
];

impl Bookmark {
    pub fn check(&self) -> anyhow::Result<()> {
        let short =
            |s: &str, most: usize| !s.trim().is_empty() && s.chars().count() <= most && !s.contains(char::is_control);
        ensure!(short(&self.name, LONGEST_NAME), "a name needs 1 to {LONGEST_NAME} letters");
        ensure!(self.freq_hz > 0.0 && self.freq_hz <= HIGHEST_HZ, "{} has an impossible frequency", self.name);
        ensure!(MODES.iter().any(|(_, m)| *m == self.mode), "{} has an unknown mode", self.name);
        Ok(())
    }
}

pub fn check(all: &[Bookmark]) -> anyhow::Result<()> {
    ensure!(all.len() <= MOST, "there can be {MOST} bookmarks");
    all.iter().try_for_each(Bookmark::check)
}

pub fn open(dir: &Path) -> anyhow::Result<Vec<Bookmark>> {
    let path = dir.join(FILE);
    let text = match fs::read(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let mistake = || format!("mistake in {}", path.display());
    let all: Vec<Bookmark> = serde_json::from_slice(&text).with_context(mistake)?;
    check(&all).with_context(mistake)?;
    Ok(all)
}

pub fn save(dir: &Path, all: &[Bookmark]) -> anyhow::Result<()> {
    files::replace(dir, FILE, &serde_json::to_vec_pretty(all)?)
}

/// Adds what an OpenWebRX `bookmarks.json` holds. Returns how many were new and
/// how many are in a mode that can't be received here.
pub fn import(text: &str, have: &mut Vec<Bookmark>) -> Result<(usize, usize), String> {
    const NOT_ONE: &str = "That is not a bookmarks.json file.";
    let file: Value = serde_json::from_str(text).map_err(|_| NOT_ONE)?;
    let (mut new, mut left_out) = (0, 0);
    let mut known: HashSet<(u64, String)> = have.iter().map(|b| (b.freq_hz as u64, b.name.clone())).collect();
    for one in file.as_array().ok_or(NOT_ONE)? {
        let name: String = one["name"].as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).collect();
        let name: String = name.trim().chars().take(LONGEST_NAME).collect();
        let modulation = one["modulation"].as_str().unwrap_or_default();
        let mode = MODES.iter().find(|(theirs, _)| !theirs.is_empty() && *theirs == modulation).map(|(_, ours)| *ours);
        let (Some(freq_hz), Some(mode)) = (one["frequency"].as_f64(), mode) else {
            left_out += 1;
            continue;
        };
        let bookmark = Bookmark { name, freq_hz, mode: mode.into(), km: None };
        if bookmark.check().is_err() {
            left_out += 1;
        } else if known.insert((freq_hz as u64, bookmark.name.clone())) {
            have.push(bookmark);
            new += 1;
        }
    }
    check(have).map_err(|e| e.to_string())?;
    Ok((new, left_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_survive_a_restart() {
        let dir = tempfile::tempdir().expect("a folder");
        assert_eq!(open(dir.path()).expect("none yet"), []);
        let all = [Bookmark { name: "A net".into(), freq_hz: 7.2e6, mode: "LSB".into(), km: None }];
        save(dir.path(), &all).expect("written");
        assert_eq!(open(dir.path()).expect("read"), all);
        fs::write(dir.path().join(FILE), "[{}]").expect("written");
        assert!(open(dir.path()).is_err());
    }

    #[test]
    fn imports_what_can_be_received() {
        let text = r#"[{"name": "Tower", "frequency": 118000000, "modulation": "am"},
            {"name": "Fax", "frequency": 8500000, "modulation": "nonsense"}, {"name": "", "frequency": 1, "modulation": "am"},
            {"name": "Tower", "frequency": 118000000, "modulation": "am"}, {"name": "No mode", "frequency": 1000000}, 5]"#;
        let mut all = Vec::new();
        assert_eq!(import(text, &mut all), Ok((1, 4)));
        assert_eq!(all, [Bookmark { name: "Tower".into(), freq_hz: 118e6, mode: "AM".into(), km: None }]);
        assert!(import("{}", &mut all).is_err() && import("", &mut all).is_err());
    }

    #[test]
    fn mistakes_are_refused() {
        let good = Bookmark { name: "x".into(), freq_hz: 1e6, mode: "AM".into(), km: None };
        assert!(check(std::slice::from_ref(&good)).is_ok());
        for bad in [
            Bookmark { name: " ".into(), ..good.clone() },
            Bookmark { name: "x".repeat(61), ..good.clone() },
            Bookmark { name: "a\nb".into(), ..good.clone() },
            Bookmark { freq_hz: f64::NAN, ..good.clone() },
            Bookmark { mode: "<b>".into(), ..good },
        ] {
            assert!(check(&[bad]).is_err());
        }
    }
}
