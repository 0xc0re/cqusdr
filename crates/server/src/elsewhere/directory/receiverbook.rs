//! The list of Receiverbook, for OpenWebRX: the page of its map, which has them in a script.
//! It doesn't say which bands they hear, so it is asked for those of one band.

use super::{Entry, reading};
use crate::elsewhere::list::Kind;
use serde_json::Value;

/// Older ones may be the original OpenWebRX, which speaks differently.
const OLDEST: [u32; 3] = [1, 2, 3];

/// What the site calls the bands, from and to in kHz. The first that fits counts. Those of
/// the amateurs are as wide as anywhere in the world.
const BANDS: [(&str, f64, f64); 39] = [
    ("2190m", 135.7, 137.8),
    ("630m", 472.0, 479.0),
    ("160m", 1800.0, 2000.0),
    ("80m", 3500.0, 4000.0),
    ("60m", 5250.0, 5450.0),
    ("40m", 7000.0, 7300.0),
    ("30m", 10_100.0, 10_150.0),
    ("20m", 14_000.0, 14_350.0),
    ("17m", 18_068.0, 18_168.0),
    ("15m", 21_000.0, 21_450.0),
    ("12m", 24_890.0, 24_990.0),
    ("10m", 28_000.0, 29_700.0),
    ("6m", 50_000.0, 54_000.0),
    ("4m", 69_900.0, 70_500.0),
    ("2m", 144_000.0, 148_000.0),
    ("70cm", 420_000.0, 450_000.0),
    ("23cm", 1_240_000.0, 1_300_000.0),
    ("120mbroadcast", 2300.0, 2495.0),
    ("90mbroadcast", 3200.0, 3400.0),
    ("75mbroadcast", 3900.0, 4000.0),
    ("60mbroadcast", 4750.0, 5060.0),
    ("49mbroadcast", 5900.0, 6200.0),
    ("41mbroadcast", 7200.0, 7450.0),
    ("31mbroadcast", 9400.0, 9900.0),
    ("25mbroadcast", 11_600.0, 12_100.0),
    ("22mbroadcast", 13_570.0, 13_870.0),
    ("19mbroadcast", 15_100.0, 15_830.0),
    ("16mbroadcast", 17_480.0, 17_900.0),
    ("15mbroadcast", 18_900.0, 19_020.0),
    ("13mbroadcast", 21_450.0, 21_850.0),
    ("11mbroadcast", 25_670.0, 26_100.0),
    ("fmbroadcast", 87_500.0, 108_000.0),
    ("11mcb", 26_965.0, 27_405.0),
    ("fr-vlf", 0.0, 30.0),
    ("fr-lf", 30.0, 300.0),
    ("fr-mf", 300.0, 3000.0),
    ("fr-hf", 3000.0, 30_000.0),
    ("fr-vhf", 30_000.0, 300_000.0),
    ("fr-uhf", 300_000.0, 3_000_000.0),
];

/// The one this frequency is in, up to 3 GHz.
pub fn band(hz: f64) -> Option<&'static str> {
    BANDS.iter().find(|(_, low, high)| (low * 1e3..=high * 1e3).contains(&hz)).map(|(name, ..)| *name)
}

/// The same name out of our own table.
pub fn known(band: &str) -> Option<&'static str> {
    BANDS.iter().map(|(name, ..)| *name).find(|name| *name == band)
}

pub fn read(text: &str) -> Option<Vec<Entry>> {
    reading::read(text, "var receivers", site)
}

fn site(site: &Value) -> Option<Vec<Entry>> {
    let at = |n: usize| site["location"]["coordinates"][n].as_f64();
    let (lon, lat) = (at(0)?, at(1)?);
    let all = site["receivers"].as_array()?;
    if !reading::is_somewhere((lat, lon)) {
        return None;
    }
    let one = |receiver: &Value| {
        let text = |name: &str| receiver[name].as_str();
        if text("type")? != "OpenWebRX" || version(text("version")?)? < OLDEST {
            return None;
        }
        let names = [text("label").unwrap_or_default(), site["label"].as_str().unwrap_or_default()];
        let place = reading::place(Kind::OpenWebRx, &reading::address(text("url")?)?, &names);
        Some(Entry { place, lat, lon, note: String::new(), free: None, most: None, hears: None })
    };
    Some(all.iter().filter_map(one).collect())
}

/// `1.2.124-ABC` is 1, 2 and 124.
fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.trim().splitn(3, '.').map(|part| {
        let digits = part.split(|c: char| !c.is_ascii_digit()).next().unwrap_or_default();
        digits.parse().ok()
    });
    Some([parts.next()??, parts.next()??, parts.next().unwrap_or(Some(0))?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_band_is_called_as_they_call_it() {
        for (hz, name) in [
            (3.75e6, "80m"),
            (3.95e6, "80m"),
            (7.15e6, "40m"),
            (7.4e6, "41mbroadcast"),
            (5.0e6, "60mbroadcast"),
            (14.2e6, "20m"),
            (27.2e6, "11mcb"),
            (52e6, "6m"),
            (98e6, "fmbroadcast"),
            (146e6, "2m"),
            (137e3, "2190m"),
            (10.0, "fr-vlf"),
            (60e3, "fr-lf"),
            (1e6, "fr-mf"),
            (6.7e6, "fr-hf"),
            (120e6, "fr-vhf"),
            (1.09e9, "fr-uhf"),
            (3e9, "fr-uhf"),
        ] {
            assert_eq!(band(hz), Some(name), "{hz}");
            assert_eq!(known(name), Some(name));
        }
        assert_eq!((band(3.1e9), band(f64::NAN), known("40m&type=kiwisdr")), (None, None, None));
        let plain = |name: &str| name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        assert!(BANDS.iter().all(|(name, low, high)| plain(name) && low < high));
    }

    fn page(sites: Value) -> String {
        format!("<html><script>\nvar receivers = {sites};\nvar other = [1];</script>")
    }

    fn one(receiver: Value) -> Value {
        json!({ "label": "The site", "location": { "coordinates": [-81.6, 41.2], "type": "Point" }, "receivers": [receiver] })
    }

    fn good() -> Value {
        json!({ "label": "Meadow Hill", "type": "OpenWebRX", "version": "1.2.134", "url": "https://hill.receiver.example/" })
    }

    fn with(name: &str, value: Value) -> Value {
        let mut receiver = good();
        receiver[name] = value;
        one(receiver)
    }

    #[test]
    fn those_we_can_speak_to_are_taken() {
        let entries = read(&page(json!([one(good())]))).expect("a list");
        let [Entry { place, lat, lon, note, free: None, most: None, hears: None }] = entries.as_slice() else {
            panic!("{entries:?}")
        };
        assert_eq!(
            (*lat, *lon, note.as_str(), place.name.as_str()),
            (41.2, -81.6, "", "Meadow Hill"),
            "longitude first"
        );
        assert_eq!(
            (place.kind, place.address().expect("good").link().as_str()),
            (Kind::OpenWebRx, "https://hill.receiver.example/")
        );
        for (name, value, is_taken) in [
            ("type", json!("KiwiSDR"), false),
            ("type", json!("WebSDR"), false),
            ("version", json!("1.2.3"), true),
            ("version", json!("1.2.2"), false),
            ("version", json!("1.1.99"), false),
            ("version", json!("0.21.0-dev"), false),
            ("version", json!("1.3.0-dev"), true),
            ("version", json!("1.2.124-ABC"), true),
            ("version", json!("1.3"), true),
            ("version", json!("1.99999999999.1"), false),
            ("version", json!("new"), false),
            ("version", json!(null), false),
            ("url", json!("https://hill.receiver.example/sdr/"), false),
            ("url", json!("http://10.0.0.1:8073/"), false),
            ("url", json!(5), false),
        ] {
            let entries = read(&page(json!([with(name, value.clone())]))).expect("still a list");
            assert_eq!(entries.len(), usize::from(is_taken), "{name} {value}");
        }
        let unnamed = read(&page(json!([with("label", json!(" "))]))).expect("a list");
        assert_eq!(unnamed[0].place.name, "The site");
    }

    #[test]
    fn a_bad_one_spoils_nothing() {
        let nowhere = json!({ "label": "x", "location": { "coordinates": [0, 0] }, "receivers": [good()] });
        let far = json!({ "label": "x", "location": { "coordinates": [1000, 1] }, "receivers": [good()] });
        let words = json!({ "label": "x", "location": { "coordinates": ["1", "2"] }, "receivers": [good()] });
        let bad = [json!(5), json!(null), json!([]), json!({}), nowhere, far, words];
        let mut deep = json!(1);
        for _ in 0..100 {
            deep = json!([[deep]]);
        }
        let all = json!([bad[0], bad[1], bad[2], bad[3], bad[4], bad[5], bad[6], deep, one(good())]);
        assert_eq!(read(&page(all)).expect("a list").len(), 1);
        assert_eq!(read(&page(json!(bad))), None, "nothing of it can be read");
        assert_eq!(read(&page(json!([]))), Some(Vec::new()));
        assert_eq!(read("<html>Down for maintenance</html>"), None);
        let whole = page(json!([one(good())]));
        assert_eq!(read(&whole[..whole.find("]}]").expect("its end") + 2]), None, "cut");
    }
}
