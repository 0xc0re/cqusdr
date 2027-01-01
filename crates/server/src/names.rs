//! What is known by name on a frequency: the owner's bookmarks, and shortwave
//! stations from a program guide in the form OpenWebRX keeps (from eibispace.de).

use crate::{bookmarks::Bookmark, files, lock};
use anyhow::Context;
use cq_proto::{Mode, Signal};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::ErrorKind,
    path::Path,
    sync::{Arc, Mutex},
};

const FILE: &str = "guide.json";
const MOST: usize = 30_000;
/// The widest stretch and the most programs in one answer.
const WIDEST_HZ: f64 = 10e6;
const MOST_SHOWN: usize = 500;
const NEAR_HZ: f64 = 1000.0;
const LONGEST: usize = 60;

/// One program: who sends when, for whom.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "GuideProgram"))]
pub struct Program {
    pub name: String,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    pub freq_hz: f64,
    /// Minutes after midnight UTC. Ends before it starts when it goes on past midnight.
    pub from: u16,
    pub to: u16,
    /// Bit 0 for Monday.
    pub days: u8,
    pub mode: String,
    pub language: String,
    pub target: String,
}

#[derive(Default)]
pub struct Names {
    /// Shared, so that nobody who looks something up holds up the radio.
    guide: Mutex<Arc<Vec<Program>>>,
    marks: Mutex<Vec<Bookmark>>,
}

impl Program {
    fn is_on(&self, now: Now) -> bool {
        let today = |day: u8| self.days >> day & 1 == 1;
        if self.from < self.to {
            today(now.day) && (self.from..self.to).contains(&now.minute)
        } else {
            today(now.day) && now.minute >= self.from || today((now.day + 6) % 7) && now.minute < self.to
        }
    }

    /// Most stations heard here are aimed here.
    fn likely(&self) -> bool {
        ["America", "United States", "Canada", "World"].iter().any(|t| self.target.contains(t))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    /// 0 for Monday.
    day: u8,
    minute: u16,
}

impl Now {
    pub fn at(ms: u64) -> Self {
        let minutes = ms / 60_000;
        // 1 January 1970 was a Thursday.
        Self { day: ((minutes / 1440 + 3) % 7) as u8, minute: (minutes % 1440) as u16 }
    }
}

impl Names {
    pub fn open(dir: &Path, marks: Vec<Bookmark>) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        let guide = match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).with_context(|| format!("mistake in {}", path.display()))?,
            Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        Ok(Self { guide: Mutex::new(Arc::new(guide)), marks: Mutex::new(marks) })
    }

    pub fn set_marks(&self, marks: Vec<Bookmark>) {
        *lock(&self.marks) = marks;
    }

    /// Replace the guide. Returns how many programs it has now.
    pub fn import(&self, dir: &Path, text: &str) -> Result<usize, String> {
        const NOT_ONE: &str = "That is not a shortwave guide such as OpenWebRX+ keeps in eibi.json.";
        let file: Value = serde_json::from_str(text).map_err(|_| NOT_ONE)?;
        let guide: Vec<Program> = file.as_array().ok_or(NOT_ONE)?.iter().filter_map(program).take(MOST).collect();
        if guide.is_empty() {
            return Err(NOT_ONE.into());
        }
        let text = serde_json::to_vec(&guide).map_err(|e| e.to_string())?;
        files::replace(dir, FILE, &text).map_err(|e| {
            tracing::error!("cannot keep the guide: {e:#}");
            "The server could not write it to its disk."
        })?;
        let count = guide.len();
        *lock(&self.guide) = Arc::new(guide);
        Ok(count)
    }

    /// What is on now between these frequencies, one entry for each station and
    /// frequency. Anyone may ask, so not for more than a wide band at a time.
    pub fn on_now(&self, low_hz: f64, high_hz: f64, ms: u64) -> Vec<Program> {
        // Also false for what is no number.
        if !(high_hz > low_hz && high_hz - low_hz <= WIDEST_HZ) {
            return Vec::new();
        }
        let now = Now::at(ms);
        let guide = lock(&self.guide).clone();
        let mut on: Vec<Program> =
            guide.iter().filter(|p| (low_hz..=high_hz).contains(&p.freq_hz) && p.is_on(now)).cloned().collect();
        on.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz).then(b.likely().cmp(&a.likely())).then(a.name.cmp(&b.name)));
        on.dedup_by(|a, b| a.freq_hz == b.freq_hz && a.name == b.name);
        on.truncate(MOST_SHOWN);
        on
    }

    /// Say who the signals are, where that is known.
    pub fn label(&self, signals: &mut [Signal], ms: u64) {
        let now = Now::at(ms);
        let guide = lock(&self.guide).clone();
        let marks = lock(&self.marks);
        for s in signals.iter_mut().filter(|s| s.name.is_none()) {
            let near = |hz: f64, most: f64| (hz - s.freq_hz).abs() <= most;
            let mark = marks
                .iter()
                .filter(|b| near(b.freq_hz, 300.0))
                .min_by(|a, b| (a.freq_hz - s.freq_hz).abs().total_cmp(&(b.freq_hz - s.freq_hz).abs()));
            if let Some(mark) = mark {
                s.name = Some(mark.name.clone());
            } else if s.mode == Some(Mode::Am) {
                let on: Vec<&Program> = guide.iter().filter(|p| near(p.freq_hz, NEAR_HZ) && p.is_on(now)).collect();
                // With several on one frequency, name one only if it alone is meant for here.
                let mut likely = on.iter().filter(|p| p.likely()).map(|p| &p.name).collect::<Vec<_>>();
                likely.dedup();
                let name = match (&on[..], &likely[..]) {
                    ([only], _) => Some(&only.name),
                    (_, [one]) => Some(*one),
                    _ => None,
                };
                if let Some(name) = name {
                    s.name = Some(name.clone());
                    s.why.push("in the shortwave guide for this hour".into());
                }
            }
        }
    }
}

fn program(v: &Value) -> Option<Program> {
    let text = |key: &str| -> String {
        let clean = v[key].as_str().unwrap_or_default().chars().filter(|c| !c.is_control());
        clean.take(LONGEST).collect::<String>().trim().to_owned()
    };
    let time = |key: &str| {
        let t = v[key].as_u64().filter(|t| *t <= 2400 && t % 100 < 60)?;
        Some((t / 100 * 60 + t % 100) as u16)
    };
    let mut days = 0;
    for digit in v["days"].as_str()?.bytes().filter(|b| (b'1'..=b'7').contains(b)) {
        days |= 1 << (digit - b'1');
    }
    let freq_hz = v["freq"].as_f64().filter(|f| (1e4..=30e6).contains(f))?;
    let mode = match v["mode"].as_str()? {
        "am" => "AM",
        "usb" => "USB",
        "lsb" => "LSB",
        "cw" => "CW",
        "drm" => "DRM",
        "fax" => "Weather fax",
        "hfdl" => "HFDL",
        "rtty450" => "RTTY 450",
        _ => return None,
    };
    let (name, mode) = (text("name"), mode.to_owned());
    let good = !name.is_empty() && days != 0;
    good.then_some(Program {
        name,
        freq_hz,
        from: time("time1")?,
        to: time("time2")?,
        days,
        mode,
        language: text("lang"),
        target: text("tgt"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600_000;
    /// Monday 5 January 1970, midnight.
    const MONDAY: u64 = 4 * 24 * HOUR;

    fn names() -> (tempfile::TempDir, Names) {
        let dir = tempfile::tempdir().expect("a folder");
        let names = Names::open(dir.path(), Vec::new()).expect("opens");
        let text = r#"[
            {"freq": 9500000, "mode": "am", "time1": 2300, "time2": 100, "days": "1......", "name": "Late", "lang": "English", "tgt": "North America"},
            {"freq": 9500000, "mode": "am", "time1": 0, "time2": 2400, "days": "1234567", "name": "Always", "lang": "", "tgt": "Far East"},
            {"freq": 9700000, "mode": "drm", "time1": 1200, "time2": 1300, "days": "1234567", "name": "Digital", "lang": "", "tgt": ""},
            {"freq": 9800000, "mode": "am", "time1": 1261, "time2": 5, "days": "1", "name": "Bad time"},
            {"freq": 9800000, "mode": "am", "time1": 0, "time2": 5, "days": "xxxxxxx", "name": "No day"}, 7]"#;
        assert_eq!(names.import(dir.path(), text), Ok(3));
        (dir, names)
    }

    #[test]
    fn knows_the_day_and_the_hour() {
        let (dir, names) = names();
        let on = |ms| names.on_now(9e6, 10e6, ms).into_iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(on(MONDAY + 22 * HOUR), ["Always"]);
        assert_eq!(on(MONDAY + 23 * HOUR), ["Late", "Always"]);
        assert_eq!(on(MONDAY + 24 * HOUR), ["Late", "Always"], "past midnight");
        assert_eq!(on(MONDAY + 25 * HOUR), ["Always"]);
        assert_eq!(on(MONDAY + 47 * HOUR), ["Always"], "only on Mondays");
        assert_eq!(on(MONDAY + 12 * HOUR), ["Always", "Digital"]);
        let again = Names::open(dir.path(), Vec::new()).expect("opens");
        assert_eq!(again.on_now(9e6, 10e6, MONDAY).len(), 1);
        assert!(names.import(dir.path(), "[]").is_err() && names.import(dir.path(), "{").is_err());
        assert_eq!(on(MONDAY).len(), 1, "a bad file changes nothing");
        for (low, high) in [(0.0, 1e12), (f64::NAN, 1e7), (1e7, 9e6), (0.0, f64::INFINITY)] {
            assert!(names.on_now(low, high, MONDAY).is_empty(), "{low} {high}");
        }
    }

    #[test]
    fn names_only_what_is_likely() {
        let (_dir, names) = names();
        let signal = |freq_hz, mode| Signal {
            freq_hz,
            low_hz: 0.0,
            high_hz: 1.0,
            snr_db: 9.0,
            mode: Some(mode),
            decoder: None,
            name: None,
            why: vec![],
        };
        let mark =
            Bookmark { name: "My net".into(), freq_hz: 7.2e6, mode: "LSB".into(), km: None, folder: None, note: None };
        names.set_marks(vec![mark]);
        let named = |ms| {
            let mut all = [signal(9_500_100.0, Mode::Am), signal(9_500_000.0, Mode::Usb), signal(7.2e6, Mode::Lsb)];
            names.label(&mut all, ms);
            all.map(|s| s.name.unwrap_or_default())
        };
        assert_eq!(named(MONDAY + 5 * HOUR), ["Always", "", "My net"]);
        assert_eq!(named(MONDAY + 23 * HOUR), ["Late", "", "My net"], "the one meant for here");
    }
}
