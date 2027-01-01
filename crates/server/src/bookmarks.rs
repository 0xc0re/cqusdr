//! Frequencies the owner saved for everyone. Listeners keep their own in their browser.

use crate::files;
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, fs, io::ErrorKind, path::Path};

const FILE: &str = "bookmarks.json";
pub const MOST: usize = 3000;
pub const LONGEST_NAME: usize = 60;
const LONGEST_FOLDER: usize = 30;
const LONGEST_NOTE: usize = 200;
const MOST_FOLDERS: usize = 50;
const HIGHEST_HZ: f64 = 10e9;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Bookmark {
    pub name: String,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    pub freq_hz: f64,
    /// As the page calls it: "LSB", "FT8".
    pub mode: String,
    /// How far from the station it is sent, for repeaters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub km: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub note: Option<String>,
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
    ("", "PSK125"),
    ("", "Olivia 8/250"),
    ("", "Olivia 8/500"),
    ("", "Olivia 16/500"),
    ("", "Olivia 16/1000"),
    ("", "Olivia 32/1000"),
    ("", "Contestia 8/250"),
    ("", "Contestia 8/500"),
    ("", "Contestia 16/500"),
    ("", "Contestia 16/1000"),
    ("", "Contestia 32/1000"),
    ("", "RSID"),
    ("", "MFSK16"),
    ("", "MFSK32"),
    ("", "DominoEX 8"),
    ("", "DominoEX 11"),
    ("", "DominoEX 16"),
    ("", "DominoEX 22"),
    ("", "THOR 16"),
    ("", "QPSK31"),
    ("", "QPSK63"),
    ("", "QPSK125"),
    ("", "MT63-500"),
    ("", "MT63-1000"),
    ("", "MT63-2000"),
    ("", "Throb 1"),
    ("", "Throb 2"),
    ("", "Throb 4"),
    ("", "ThrobX 1"),
    ("", "ThrobX 2"),
    ("", "ThrobX 4"),
    ("", "Feld Hell"),
    ("", "FM Hell 105"),
    ("", "FM Hell 245"),
    ("", "Hell 80"),
    ("", "PSK31, all"),
    ("", "PSK63, all"),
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
    ("", "NORA V2"),
    ("", "NORA V1"),
    ("", "Mondrian"),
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
    /// Whether it is the same one, whatever else is written about it.
    pub fn is(&self, other: &Self) -> bool {
        self.freq_hz == other.freq_hz && self.mode == other.mode && self.name == other.name
    }

    pub fn check(&self) -> anyhow::Result<()> {
        let short =
            |s: &str, most: usize| !s.trim().is_empty() && s.chars().count() <= most && !s.contains(char::is_control);
        ensure!(short(&self.name, LONGEST_NAME), "a name needs 1 to {LONGEST_NAME} letters");
        if let Some(folder) = &self.folder {
            ensure!(short(folder, LONGEST_FOLDER), "the folder of {} needs 1 to {LONGEST_FOLDER} letters", self.name);
        }
        if let Some(note) = &self.note {
            ensure!(short(note, LONGEST_NOTE), "the note of {} needs 1 to {LONGEST_NOTE} letters", self.name);
        }
        ensure!(self.freq_hz > 0.0 && self.freq_hz <= HIGHEST_HZ, "{} has an impossible frequency", self.name);
        ensure!(MODES.iter().any(|(_, m)| *m == self.mode), "{} has an unknown mode", self.name);
        Ok(())
    }
}

pub fn check(all: &[Bookmark]) -> anyhow::Result<()> {
    ensure!(all.len() <= MOST, "there can be {MOST} bookmarks");
    let folders: HashSet<&str> = all.iter().filter_map(|b| b.folder.as_deref()).collect();
    ensure!(folders.len() <= MOST_FOLDERS, "there can be {MOST_FOLDERS} folders");
    all.iter().try_for_each(Bookmark::check)
}

/// An order that says nothing about how they are kept: repeaters from a file lie there by their distance from the
/// station, and that is nobody else's business. No two are the same in all three.
pub fn in_public_order(all: &mut [Bookmark]) {
    all.sort_by(|a, b| {
        a.freq_hz.total_cmp(&b.freq_hz).then_with(|| a.name.cmp(&b.name)).then_with(|| a.mode.cmp(&b.mode))
    });
}

/// What one page wants changed. It says so for each, so that two open pages can't undo each other's work.
#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "BookmarksChange"))]
#[serde(deny_unknown_fields)]
pub struct Change {
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    pub add: Vec<Bookmark>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    remove: Vec<Bookmark>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    edit: Vec<Edit>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "BookmarkEdit"))]
#[serde(deny_unknown_fields)]
struct Edit {
    was: Bookmark,
    now: Bookmark,
}

impl Change {
    /// Gives back what became different. The error is the name of one that isn't as this page knew it any more.
    pub fn apply(self, all: &mut Vec<Bookmark>) -> Result<Done, String> {
        let Self { mut add, remove, edit } = self;
        let (mut done, before) = (Done::default(), all.clone());
        for Edit { was, mut now } in edit {
            let known = |b: &Bookmark| b.is(&was) && b.folder == was.folder && b.note == was.note;
            let Some(at) = all.iter().position(known) else { return Err(was.name) };
            // A page may know the distance only roughly, or not at all.
            now.km = all[at].km;
            let old = std::mem::replace(&mut all[at], now.clone());
            if old.name != now.name {
                done.changed.push(format!("{} changed to {}", old.name, now.name));
            } else if old != now {
                done.changed.push(format!("{} changed", now.name));
            }
            let mut n = 0;
            all.retain(|b| {
                n += 1;
                let stays = n == at + 1 || !b.is(&now);
                if !stays {
                    done.removed.push(b.name.clone());
                }
                stays
            });
        }
        // Pages from before there were folders and notes don't send them.
        for b in &mut add {
            let old = all.iter().find(|old| old.is(b));
            if let Some(old) = old {
                b.folder = b.folder.take().or_else(|| old.folder.clone());
                b.note = b.note.take().or_else(|| old.note.clone());
            }
            match old {
                None => done.added.push(b.name.clone()),
                Some(old) if old != b => done.changed.push(format!("{} changed", b.name)),
                Some(_) => {}
            }
        }
        all.retain(|b| {
            let again = add.iter().any(|other| b.is(other));
            let goes = remove.iter().any(|other| b.is(other));
            if goes && !again {
                done.removed.push(b.name.clone());
            }
            !goes && !again
        });
        all.extend(add);
        let is_as_before = before.len() == all.len() && {
            let (mut old, mut new) = (before, all.clone());
            in_public_order(&mut old);
            in_public_order(&mut new);
            old == new
        };
        Ok(if is_as_before { Done::default() } else { done })
    }
}

/// What a [`Change`] really did: names of those that were there, or are now.
#[derive(Debug, Default, PartialEq)]
pub struct Done {
    added: Vec<String>,
    changed: Vec<String>,
    removed: Vec<String>,
}

impl Done {
    /// For the owner to read of a helper. Nothing if nothing is different.
    pub fn words(&self) -> Option<String> {
        let some = |all: &[String], what: &str| match all {
            [] => None,
            [one] => Some(format!("{one}{what}")),
            more => Some(format!("{}{}", more.len(), if what.is_empty() { " changed" } else { what })),
        };
        let parts = [some(&self.added, " added"), some(&self.changed, ""), some(&self.removed, " removed")];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        (!parts.is_empty()).then(|| format!("Bookmarks for everyone: {}", parts.join(", ")))
    }
}

/// Words from a file as they may be shown, or none.
fn tidy(words: &Value, most: usize) -> Option<String> {
    let clean: String = words.as_str()?.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let short: String = clean.trim().chars().take(most).collect();
    (!short.is_empty()).then(|| short.trim_end().into())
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
        let note = tidy(&one["description"], LONGEST_NOTE);
        let bookmark = Bookmark { name, freq_hz, mode: mode.into(), km: None, folder: None, note };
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

    fn mark(name: &str, freq_hz: f64, mode: &str) -> Bookmark {
        Bookmark { name: name.into(), freq_hz, mode: mode.into(), km: None, folder: None, note: None }
    }

    fn filed(folder: &str, note: &str) -> Bookmark {
        Bookmark { folder: Some(folder.into()), note: Some(note.into()), ..mark("A net", 7.2e6, "LSB") }
    }

    #[test]
    fn every_mode_of_the_page_can_be_kept() {
        let page = cq_web::asset("modes.js").expect("a file of the page").plain;
        let page = String::from_utf8_lossy(&page);
        let (_, page) = page.split_once("const TABLE").expect("the list");
        let (page, _) = page.split_once("\n}").expect("its end");
        let names: Vec<_> = page
            .lines()
            .filter_map(|line| Some(line.strip_prefix("  ")?.split_once(": { mode:")?.0.trim_matches('\'')))
            .collect();
        assert!(names.len() > 60);
        for name in names {
            assert!(MODES.iter().any(|(_, ours)| *ours == name), "{name}");
        }
    }

    #[test]
    fn they_survive_a_restart() {
        let dir = tempfile::tempdir().expect("a folder");
        assert_eq!(open(dir.path()).expect("none yet"), []);
        let all = [mark("Old one", 7.2e6, "LSB"), filed("Nets", "Sundays")];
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
        assert_eq!(all, [mark("Tower", 118e6, "AM")]);
        assert!(import("{}", &mut all).is_err() && import("", &mut all).is_err());
    }

    #[test]
    fn the_public_order_tells_nothing_about_the_distance() {
        let near_first =
            [mark("R", 147e6, "FM"), mark("R", 147e6, "DMR"), mark("A", 147e6, "FM"), mark("R", 146e6, "FM")];
        let mut one = near_first.to_vec();
        let mut other: Vec<_> = near_first.into_iter().rev().collect();
        in_public_order(&mut one);
        in_public_order(&mut other);
        assert_eq!(one, other);
    }

    #[test]
    fn mistakes_are_refused() {
        let good = mark("x", 1e6, "AM");
        assert!(check(std::slice::from_ref(&good)).is_ok());
        for bad in [
            Bookmark { name: " ".into(), ..good.clone() },
            Bookmark { name: "x".repeat(61), ..good.clone() },
            Bookmark { name: "a\nb".into(), ..good.clone() },
            Bookmark { freq_hz: f64::NAN, ..good.clone() },
            Bookmark { folder: Some(String::new()), ..good.clone() },
            Bookmark { folder: Some("x".repeat(31)), ..good.clone() },
            Bookmark { note: Some("x".repeat(201)), ..good.clone() },
            Bookmark { note: Some("a\u{7}b".into()), ..good.clone() },
            Bookmark { mode: "<b>".into(), ..good.clone() },
        ] {
            assert!(check(&[bad]).is_err());
        }
        let many =
            |n: usize| (0..n).map(|i| Bookmark { folder: Some(i.to_string()), ..good.clone() }).collect::<Vec<_>>();
        assert!(check(&many(MOST_FOLDERS)).is_ok() && check(&many(MOST_FOLDERS + 1)).is_err());
    }

    #[test]
    fn a_description_becomes_a_note() {
        let long = "y".repeat(300);
        let text = format!(
            r#"[{{"name": "A", "frequency": 1000000, "modulation": "am", "description": " two\nlines "}},
            {{"name": "B", "frequency": 1000000, "modulation": "am", "description": "{long}"}},
            {{"name": "C", "frequency": 1000000, "modulation": "am", "description": 7}}]"#
        );
        let mut all = Vec::new();
        assert_eq!(import(&text, &mut all), Ok((3, 0)));
        let lengths: Vec<_> = all.iter().map(|b| b.note.as_ref().map(String::len)).collect();
        assert_eq!((all[0].note.as_deref(), lengths), (Some("two lines"), vec![Some(9), Some(LONGEST_NOTE), None]));
    }

    #[test]
    fn two_pages_can_change_them() {
        let change = |text: String| serde_json::from_str::<Change>(&text).expect("a change");
        let words = |b: &Bookmark| serde_json::to_string(b).expect("words");
        let edit = |was: &Bookmark, now: &Bookmark| {
            change(format!(r#"{{"edit": [{{"was": {}, "now": {}}}]}}"#, words(was), words(now)))
        };
        let (plain, nets, late) = (mark("A net", 7.2e6, "LSB"), filed("Nets", "Sundays"), filed("Nets", "Mondays"));
        let mut all = vec![Bookmark { km: Some(7), ..plain.clone() }, mark("Other", 7.1e6, "LSB")];
        assert_eq!(edit(&plain, &nets).apply(&mut all).map(|_| ()), Ok(()));
        assert_eq!(all[0], Bookmark { km: Some(7), ..nets.clone() }, "in its place, as far away as before");
        assert_eq!(edit(&plain, &late).apply(&mut all), Err("A net".into()), "somebody else was first");
        assert_eq!(all[0].note, nets.note);
        // A page that knows no folders adds the same one again.
        assert_eq!(change(format!(r#"{{"add": [{}]}}"#, words(&plain))).apply(&mut all).map(|_| ()), Ok(()));
        assert_eq!((all.len(), &all[1]), (2, &nets));
        // One that becomes the same as another takes its place.
        assert_eq!(edit(&all[0].clone(), &nets).apply(&mut all).map(|_| ()), Ok(()));
        assert_eq!(all, std::slice::from_ref(&nets));
        assert_eq!(change(format!(r#"{{"remove": [{}]}}"#, words(&plain))).apply(&mut all).map(|_| ()), Ok(()));
        assert!(all.is_empty() && edit(&nets, &late).apply(&mut all).is_err());
    }

    #[test]
    fn what_was_done_is_told_from_what_became_different() {
        let words = |change: serde_json::Value, all: &mut Vec<Bookmark>| {
            serde_json::from_value::<Change>(change).expect("a change").apply(all).expect("done").words()
        };
        let (a, b) = (mark("A", 7.2e6, "LSB"), mark("B", 7.2e6, "LSB"));
        let mut all = vec![a.clone(), b.clone()];
        let (there, back) = (serde_json::json!({ "was": a, "now": mark("C", 1e6, "AM") }), mark("C", 1e6, "AM"));
        let back = serde_json::json!({ "was": back, "now": a });
        for nothing in [
            serde_json::json!({ "remove": [mark("made up", 7.2e6, "LSB")] }),
            serde_json::json!({ "add": [b, a] }),
            serde_json::json!({ "add": [a], "remove": [a] }),
            serde_json::json!({ "edit": [there, back] }),
        ] {
            assert_eq!(words(nothing.clone(), &mut all), None, "{nothing}");
        }
        let with_note = Bookmark { note: Some("x".into()), ..a.clone() };
        for (change, wanted) in [
            (serde_json::json!({ "add": [with_note, mark("C", 1e6, "AM")] }), "C added, A changed"),
            (serde_json::json!({ "edit": [{ "was": with_note, "now": b }] }), "A changed to B, B removed"),
            (serde_json::json!({ "remove": [a, b, mark("C", 1e6, "AM")] }), "2 removed"),
        ] {
            assert_eq!(words(change, &mut all), Some(format!("Bookmarks for everyone: {wanted}")));
        }
    }
}
