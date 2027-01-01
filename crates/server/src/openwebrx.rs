//! Reads the radios and profiles out of an OpenWebRX or OpenWebRX+ `settings.json`.
//! Nothing else in that file is looked at: it also holds passwords.

use crate::{
    plan,
    radios::{Device, Kind, Profile, Radios},
};
use cq_proto::Mode;
use serde_json::{Map, Value};

/// Radios as they would be after the import, and what to tell the owner about it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadiosImport"))]
pub struct Import {
    pub radios: Radios,
    pub notes: Vec<String>,
}

/// Merge what the file holds into the radios there are. A radio of the same kind
/// gets the new bands; others are added switched off.
pub fn import(text: &str, have: &Radios) -> Result<Import, String> {
    let file: Value = serde_json::from_str(text).map_err(|_| "That is not a settings.json file.")?;
    let sdrs = file.get("sdrs").and_then(Value::as_object).ok_or("There are no radios in that file.")?;
    let (mut radios, mut notes) = (have.clone(), Vec::new());
    for sdr in sdrs.values().filter_map(Value::as_object) {
        let kind = match text_of(sdr, "type") {
            "sdrplay" => Kind::Sdrplay,
            "rtl_sdr" | "rtl_sdr_soapy" | "rtl_tcp" => Kind::RtlSdr,
            "airspy" => Kind::Airspy,
            "airspyhf" => Kind::AirspyHf,
            "hackrf" => Kind::HackRf,
            "lime_sdr" => Kind::LimeSdr,
            "pluto_sdr" => Kind::PlutoSdr,
            _ => Kind::Other,
        };
        let name = tidy(text_of(sdr, "name"), "Radio");
        let known = radios.radios.iter().position(|r| r.kind == kind && kind != Kind::Other);
        let index = known.unwrap_or_else(|| {
            let id = radios.new_id(&name);
            let filters = (yes(sdr, "rf_notch"), yes(sdr, "dab_notch"));
            radios.radios.push(Device {
                id,
                name: name.clone(),
                kind,
                on: false,
                antenna: None,
                gain: gain(sdr, kind),
                ppm: number(sdr, "ppm").unwrap_or(0.0),
                block_fm: filters.0,
                block_dab: filters.1,
                bias_tee: false,
                stick: None,
                runs: None,
                rest: Vec::new(),
                bands: Vec::new(),
            });
            notes.push(format!("{name} is added, switched off."));
            radios.radios.len() - 1
        });
        let antenna = text_of(sdr, "antenna");
        if radios.radios[index].antenna.is_none() && !antenna.is_empty() {
            radios.radios[index].antenna = Some(antenna.into());
        }
        let (mut added, mut there, mut lost) = (0, 0, Vec::new());
        let profiles = sdr.get("profiles").and_then(Value::as_object).into_iter().flat_map(Map::values);
        let mut profiles: Vec<_> = profiles.filter_map(Value::as_object).collect();
        profiles.sort_by(|a, b| {
            let center = |p| number(p, "center_freq").unwrap_or(0.0);
            center(a).total_cmp(&center(b))
        });
        for profile in profiles {
            match band(profile, kind, yes(sdr, "services"), &radios) {
                Some(b)
                    if radios.radios[index].bands.iter().any(|o| o.center_hz == b.center_hz && o.rate == b.rate) =>
                {
                    there += 1;
                }
                Some(b) => {
                    radios.radios[index].bands.push(b);
                    added += 1;
                }
                None => lost.push(tidy(text_of(profile, "name"), "one without a name")),
            }
        }
        let onto = &radios.radios[index].name;
        notes.push(format!("{added} new {} for {onto}.", if added == 1 { "band" } else { "bands" }));
        if there > 0 {
            notes.push(format!("{there} already there, left as {}.", if there == 1 { "it is" } else { "they are" }));
        }
        if !lost.is_empty() {
            notes.push(format!("Left out, because this radio can't do them: {}.", lost.join(", ")));
        }
    }
    if radios.radios.iter().flat_map(|r| &r.bands).any(is_aircraft) {
        notes.push("Aircraft at 1090 MHz is only for you until aircraft can be decoded here.".into());
    }
    radios.check().map_err(|e| format!("That file can't be used: {e:#}."))?;
    Ok(Import { radios, notes })
}

fn band(p: &Map<String, Value>, kind: Kind, services: bool, radios: &Radios) -> Option<Profile> {
    let center_hz = number(p, "center_freq")?;
    let rate = number(p, "samp_rate").filter(|r| (1.0..1e9).contains(r))? as u32 / 100 * 100;
    if !kind.takes(rate) || !kind.covers(center_hz) {
        return None;
    }
    let reach = f64::from(rate) * cq_proto::usable_part(rate);
    let low_hz = ((center_hz - reach) / 1000.0).ceil().max(1.0) * 1000.0;
    let high_hz = ((center_hz + reach) / 1000.0).floor() * 1000.0;
    let name = tidy(text_of(p, "name"), "Band");
    let mut band = Profile {
        id: radios.new_id(&name),
        name,
        low_hz,
        high_hz,
        center_hz,
        rate,
        owner_only: false,
        opens_with: None,
        gain: gain(p, kind),
        segments: Some(plan::parts(low_hz, high_hz)),
        background: if services { plan::dials_in(low_hz, high_hz) } else { Vec::new() },
        recorders: Vec::new(),
    };
    band.owner_only = is_aircraft(&band);
    let start = number(p, "start_freq").filter(|hz| (low_hz..=high_hz).contains(hz));
    band.opens_with = start.zip(mode(text_of(p, "start_mod")));
    Some(band)
}

fn is_aircraft(band: &Profile) -> bool {
    band.center_hz == 1_090_000_000.0
}

/// Only what people listen to; a band that began with a text mode opens on its strongest signals.
fn mode(name: &str) -> Option<Mode> {
    Some(match name {
        "usb" => Mode::Usb,
        "lsb" => Mode::Lsb,
        "cw" => Mode::Cw,
        "am" => Mode::Am,
        "sam" => Mode::Sam,
        "nfm" => Mode::Fm,
        "wfm" => Mode::Wfm,
        _ => return None,
    })
}

/// Decibels become a part of 50. The others have scales of their own in several
/// steps, so there it stays automatic.
fn gain(from: &Map<String, Value>, kind: Kind) -> Option<u8> {
    let db = number(from, "rf_gain").filter(|_| matches!(kind, Kind::RtlSdr | Kind::Other))?;
    Some((db * 2.0).clamp(0.0, 100.0) as u8)
}

/// Some numbers in that file are written as text.
fn number(from: &Map<String, Value>, key: &str) -> Option<f64> {
    let value = from.get(key)?;
    value.as_f64().or_else(|| value.as_str()?.trim().parse().ok()).filter(|n| n.is_finite())
}

fn text_of<'a>(from: &'a Map<String, Value>, key: &str) -> &'a str {
    from.get(key).and_then(Value::as_str).unwrap_or("")
}

fn yes(from: &Map<String, Value>, key: &str) -> bool {
    from.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// "40m" becomes "40 m", like the names here.
fn tidy(name: &str, otherwise: &str) -> String {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
    let unit = name.trim_start_matches(|c: char| c.is_ascii_digit());
    match &name[..name.len() - unit.len()] {
        _ if name.is_empty() => otherwise.into(),
        digits if !digits.is_empty() && matches!(unit, "m" | "cm") => format!("{digits} {unit}"),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"{"receiver_name": "x", "aprs_igate_password": "secret", "sdrs": {
        "a": {"name": "Play", "type": "sdrplay", "antenna": "Antenna B", "services": true, "profiles": {
            "1": {"name": "80m", "center_freq": 3750000, "samp_rate": 500000, "start_freq": 3817000, "start_mod": "lsb"},
            "2": {"name": "15m", "center_freq": 21225000, "samp_rate": "500000", "start_freq": 21220000, "start_mod": "usb"},
            "3": {"name": "Planes", "center_freq": 1090000000, "samp_rate": 4000000, "start_mod": "nfm"},
            "4": {"name": "Too fast", "center_freq": 100000000, "samp_rate": 20000000},
            "5": {"name": "No numbers", "center_freq": null}}},
        "b": {"name": "Stick", "type": "rtl_sdr", "enabled": false, "rf_gain": 20, "profiles": {
            "1": {"name": "FM", "center_freq": 92400000, "samp_rate": 2000000, "start_freq": 92500000, "start_mod": "wfm"}}},
        "c": 7}}"#;

    #[test]
    fn brings_in_what_is_new_and_nothing_secret() {
        let have = Radios::default();
        let before = have.radios[0].bands.len();
        let Import { radios, notes } = import(FILE, &have).expect("imports");
        assert_eq!(radios.radios.len(), 2);
        let play = &radios.radios[0];
        assert_eq!((play.bands.len(), play.on), (before + 2, true));
        assert_eq!(&play.bands[..before], &have.radios[0].bands[..]);
        let fifteen = play.band("15m").expect("new");
        assert_eq!((&*fifteen.name, fifteen.low_hz, fifteen.high_hz), ("15 m", 20_980_000.0, 21_470_000.0));
        assert_eq!(fifteen.opens_with, Some((21_220_000.0, Mode::Usb)));
        assert_eq!(fifteen.background.len(), 3);
        assert!(play.band("planes").expect("new").owner_only);
        let stick = &radios.radios[1];
        assert_eq!((stick.on, stick.gain, stick.bands[0].background.len()), (false, Some(40), 0));
        let notes = notes.join(" ");
        assert!(notes.contains("No numbers, Too fast") && !notes.contains("secret"), "{notes}");
        // A second time there is nothing new.
        let again = import(FILE, &radios).expect("imports");
        assert_eq!(again.radios, radios);
    }

    #[test]
    fn other_radios_keep_their_kind() {
        let file = r#"{"sdrs": {"a": {"name": "HF", "type": "airspyhf", "rf_gain": 12, "profiles": {
            "1": {"name": "40m", "center_freq": 7150000, "samp_rate": 768000},
            "2": {"name": "Between", "center_freq": 45000000, "samp_rate": 768000}}}}}"#;
        let Import { radios, notes } = import(file, &Radios::default()).expect("imports");
        let new = &radios.radios[1];
        assert_eq!((new.kind, new.bands.len(), new.gain, new.on), (Kind::AirspyHf, 1, None, false));
        assert!(notes.join(" ").contains("can't do them: Between"), "{notes:?}");
    }

    #[test]
    fn strange_files_are_refused_kindly() {
        for text in ["", "[]", "{}", r#"{"sdrs": 3}"#] {
            assert!(import(text, &Radios::default()).is_err(), "{text}");
        }
        let name = "\\n".repeat(90);
        let odd = format!(r#"{{"sdrs": {{"a": {{"name": "{name}", "type": "airspy", "profiles": []}}}}}}"#);
        assert_eq!(import(&odd, &Radios::default()).expect("fine").radios.radios[1].name, "Radio");
    }
}
