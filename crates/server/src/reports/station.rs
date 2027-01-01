//! Who runs this station and what it may tell others. Kept in `DIR/station.toml`,
//! and what nobody else may know in `DIR/station-secrets.toml`.

use super::mqtt::TOPICS;
use crate::{files, place::Place, plan::Region};
use anyhow::{Context, ensure};
use cq_proto::privacy::Topic;
use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::Path};

const FILE: &str = "station.toml";
const SECRETS: &str = "station-secrets.toml";
pub const LONGEST_NAME: usize = 40;
pub const LONGEST_ABOUT: usize = 140;
const NOTE: &str = "# Written by the settings page. Stop the server before changing it by hand.\n\n";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "StationSettings"))]
#[serde(deny_unknown_fields, default)]
pub struct Station {
    /// What visitors see it called. Empty for the name in `config.toml`.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub name: String,
    /// A sentence for visitors, below that. Empty for the usual one.
    #[serde(skip_serializing_if = "String::is_empty")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub about: String,
    /// The owner's call sign, or empty.
    pub call: String,
    /// Where the station is, as a grid square of four or six characters.
    pub grid: String,
    /// Tell pskreporter.info which stations are heard.
    pub pskreporter: bool,
    /// Tell wsprnet.org which beacons are heard.
    pub wsprnet: bool,
    /// Pass APRS packets that are heard on to the APRS-IS network.
    pub aprs: bool,
    /// Tell sondehub.org where weather balloons are.
    pub sondehub: bool,
    /// Show at hamdv.rfcake.com where the owner listens to NORA and Mondrian, and whom they hear.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub hamdv: bool,
    /// Send what is decoded to a broker of the owner's own.
    pub mqtt: bool,
    pub mqtt_host: String,
    pub mqtt_port: u16,
    pub mqtt_user: String,
    /// Every message's name there begins with this.
    pub mqtt_prefix: String,
    /// The kinds of messages that go there.
    pub mqtt_topics: Vec<Topic>,
    /// Captions of amateurs and CB only for the owner.
    pub keep_captions: bool,
    /// Keep nothing of who was heard in the last day.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub forget_heard: bool,
    /// Visitors change the band at once instead of asking the others.
    pub open_bands: bool,
    /// Which band plan applies. Guessed from the grid square when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub region: Option<Region>,
}

impl Station {
    /// Whether both report the same things as the same station. What visitors
    /// read on the page is no part of a report.
    pub fn reports_like(&self, other: &Self) -> bool {
        let shown = |s: &Self| Self { name: other.name.clone(), about: other.about.clone(), ..s.clone() };
        shown(self) == *other
    }

    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let mistake = || format!("mistake in {}", path.display());
        let station: Self = toml::from_str(&text).with_context(mistake)?;
        station.tidy().with_context(mistake)
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        files::replace(dir, FILE, format!("{NOTE}{}", toml::to_string(self)?).as_bytes())
    }

    pub fn place(&self) -> Option<Place> {
        Place::of_grid(&self.grid)
    }

    pub fn region(&self) -> Region {
        self.region.unwrap_or_else(|| self.guess())
    }

    /// The region the grid square is in, or the Americas, as before there was a choice.
    pub fn guess(&self) -> Region {
        self.place().map_or_else(Region::default, Region::around)
    }

    /// Written the usual way, or what is wrong with it, in words for the owner.
    pub fn tidy(mut self) -> anyhow::Result<Self> {
        self.name = one_line(&self.name);
        self.about = one_line(&self.about);
        for (words, most, what) in [(&self.name, LONGEST_NAME, "name"), (&self.about, LONGEST_ABOUT, "sentence")] {
            ensure!(words.chars().count() <= most, "the {what} can have {most} letters at most");
            ensure!(!words.contains(is_odd), "the {what} has signs in it that can't be shown");
        }
        self.call = self.call.trim().to_uppercase();
        self.grid = self.grid.trim().to_uppercase();
        ensure!(self.call.is_empty() || is_call(&self.call), "that doesn't look like a call sign");
        ensure!(self.grid.is_empty() || is_grid(&self.grid), "a grid square looks like FN42 or FN42ab");
        if self.grid.len() == 6 {
            self.grid = format!("{}{}", &self.grid[..4], self.grid[4..].to_lowercase());
        }
        let known = !self.call.is_empty() && !self.grid.is_empty();
        let public = self.pskreporter || self.wsprnet || self.aprs || self.sondehub || self.hamdv;
        ensure!(known || !public, "reports need a call sign and a grid square");
        ensure!(
            !self.aprs || self.call.len() <= 6 && !self.call.contains('/'),
            "APRS needs a plain call sign of up to six characters, without a slash"
        );
        self.tidy_mqtt()?;
        Ok(self)
    }

    fn tidy_mqtt(&mut self) -> anyhow::Result<()> {
        self.mqtt_host = self.mqtt_host.trim().to_owned();
        self.mqtt_user = self.mqtt_user.trim().to_owned();
        self.mqtt_prefix = self.mqtt_prefix.trim().trim_matches('/').to_owned();
        if self.mqtt_port == 0 {
            self.mqtt_port = 1883;
        }
        if self.mqtt_prefix.is_empty() {
            self.mqtt_prefix = "cqusdr".into();
        }
        let host = |b: u8| b.is_ascii_alphanumeric() || b"-_.:".contains(&b);
        ensure!(
            self.mqtt_host.len() <= 253 && self.mqtt_host.bytes().all(host),
            "the broker's address looks like 192.168.1.5 or broker.lan, without a port"
        );
        ensure!(!self.mqtt || !self.mqtt_host.is_empty(), "say where the MQTT broker is first");
        ensure!(is_short(&self.mqtt_user), "that user name can't be used");
        ensure!(
            self.mqtt_prefix.len() <= 64 && !self.mqtt_prefix.contains(|c: char| c.is_control() || "+#$".contains(c)),
            "messages can't begin with that; try a plain word"
        );
        self.mqtt_topics = TOPICS.into_iter().filter(|t| self.mqtt_topics.contains(t)).collect();
        Ok(())
    }
}

fn one_line(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Marks that can't be seen, or that turn the direction of all the writing after them.
fn is_odd(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn is_short(s: &str) -> bool {
    s.len() <= 128 && !s.contains(char::is_control)
}

/// What the owner typed in that is never shown again, not even to them.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Secrets {
    /// Empty for the one that belongs to the call sign.
    pub aprs_passcode: String,
    pub mqtt_password: String,
}

/// New secrets. What is left out stays, and what is empty is forgotten.
#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct NewSecrets {
    #[cfg_attr(test, ts(optional = nullable))]
    aprs_passcode: Option<String>,
    #[cfg_attr(test, ts(optional = nullable))]
    mqtt_password: Option<String>,
}

impl Secrets {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(SECRETS);
        match fs::read_to_string(&path) {
            // The mistake itself is not shown, because the log would then hold the secret.
            Ok(text) => toml::from_str(&text).ok().with_context(|| format!("mistake in {}", path.display())),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        files::replace(dir, SECRETS, format!("{NOTE}{}", toml::to_string(self)?).as_bytes())
    }

    pub fn with(mut self, new: NewSecrets) -> anyhow::Result<Self> {
        if let Some(code) = new.aprs_passcode {
            self.aprs_passcode = code.trim().to_owned();
        }
        if let Some(password) = new.mqtt_password {
            self.mqtt_password = password;
        }
        let digits = self.aprs_passcode.bytes().all(|b| b.is_ascii_digit());
        let small = self.aprs_passcode.is_empty() || self.aprs_passcode.parse::<u16>().is_ok_and(|n| n < 0x8000);
        ensure!(digits && small, "a passcode is a number of up to five digits");
        ensure!(is_short(&self.mqtt_password), "that password can't be used");
        Ok(self)
    }

    /// Which ones there are.
    pub fn known(&self) -> KnownSecrets {
        KnownSecrets { aprs_passcode: !self.aprs_passcode.is_empty(), mqtt_password: !self.mqtt_password.is_empty() }
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct KnownSecrets {
    aprs_passcode: bool,
    mqtt_password: bool,
}

fn is_call(call: &str) -> bool {
    let bytes = call.as_bytes();
    (3..=12).contains(&call.len())
        && bytes.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'/')
        && bytes.iter().any(u8::is_ascii_digit)
        && bytes.iter().any(u8::is_ascii_uppercase)
        && !call.starts_with('/')
        && !call.ends_with('/')
}

pub fn is_grid(grid: &str) -> bool {
    let b = grid.as_bytes();
    let pair = |i: usize, low: u8, high: u8| b[i..i + 2].iter().all(|x| (low..=high).contains(&x.to_ascii_uppercase()));
    matches!(b.len(), 4 | 6) && pair(0, b'A', b'R') && pair(2, b'0', b'9') && (b.len() == 4 || pair(4, b'A', b'X'))
}

/// The middle of a grid square: latitude and longitude.
pub fn middle(grid: &str) -> Option<(f64, f64)> {
    if !is_grid(grid) {
        return None;
    }
    let b = grid.to_ascii_uppercase().into_bytes();
    let at = |i: usize, from: u8| f64::from(b[i] - from);
    let (mut lon, mut lat) = (at(0, b'A') * 20.0 + at(2, b'0') * 2.0, at(1, b'A') * 10.0 + at(3, b'0'));
    if b.len() == 6 {
        lon += at(4, b'A') / 12.0 + 1.0 / 24.0;
        lat += at(5, b'A') / 24.0 + 1.0 / 48.0;
    } else {
        lon += 1.0;
        lat += 0.5;
    }
    let round = |v: f64| (v * 1000.0).round() / 1000.0;
    Some((round(lat - 90.0), round(lon - 180.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_brokers_settings_are_tidied() {
        let with = |host: &str, prefix: &str| {
            let (mqtt_host, mqtt_prefix) = (host.into(), prefix.into());
            let mqtt_topics = vec![Topic::Aircraft, Topic::PrivateSpeech, Topic::HamContact, Topic::Aircraft];
            Station { mqtt: true, mqtt_host, mqtt_prefix, mqtt_topics, ..Station::default() }.tidy()
        };
        let good = with(" broker.lan ", "/home/radio/").expect("valid");
        assert_eq!(
            (good.mqtt_host.as_str(), good.mqtt_port, good.mqtt_prefix.as_str()),
            ("broker.lan", 1883, "home/radio")
        );
        assert_eq!(good.mqtt_topics, [Topic::HamContact, Topic::Aircraft], "no speech");
        assert_eq!(with("::1", "").expect("valid").mqtt_prefix, "cqusdr");
        for (host, prefix) in [("", "x"), ("a b", "x"), ("mqtt://x", "x"), ("x", "a/#"), ("x", "$SYS")] {
            assert!(with(host, prefix).is_err(), "{host} {prefix}");
        }
    }

    #[test]
    fn aprs_needs_a_plain_call_sign() {
        let aprs =
            |call: &str| Station { call: call.into(), grid: "FN42".into(), aprs: true, ..Station::default() }.tidy();
        assert!(aprs("K1ABC").is_ok() && aprs("PJ4/K1ABC").is_err() && aprs("K1ABCDE").is_err());
    }

    #[test]
    fn secrets_are_for_the_owner_alone() {
        let dir = tempfile::tempdir().expect("a folder");
        let new = |s: &str| serde_json::from_str::<NewSecrets>(s).expect("json");
        let one = Secrets::default().with(new(r#"{"mqtt_password": "a \"b"}"#)).expect("valid");
        let two = one.with(new(r#"{"aprs_passcode": " 123 "}"#)).expect("valid");
        two.save(dir.path()).expect("written");
        assert!(Secrets::open(dir.path()).expect("read") == two && two.mqtt_password == "a \"b");
        let mode = fs::metadata(dir.path().join(SECRETS)).expect("there").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(two.clone().with(new(r#"{"mqtt_password": ""}"#)).expect("valid").mqtt_password, "");
        for bad in ["-1", "x", "99999"] {
            let new = NewSecrets { aprs_passcode: Some(bad.into()), mqtt_password: None };
            assert!(two.clone().with(new).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_middle_of_a_square() {
        assert_eq!(middle("FN42"), Some((42.5, -71.0)));
        assert_eq!(middle("FN42ll"), Some((42.479, -71.042)));
        assert_eq!(middle("no"), None);
    }

    fn station(call: &str, grid: &str, pskreporter: bool) -> anyhow::Result<Station> {
        Station { call: call.into(), grid: grid.into(), pskreporter, ..Station::default() }.tidy()
    }

    // Example call signs, which belong to nobody.
    #[test]
    fn is_tidied_and_survives_a_restart() {
        let dir = tempfile::tempdir().expect("a folder");
        assert_eq!(Station::open(dir.path()).expect("none yet"), Station::default());
        let good = station(" k1abc ", "fn42LL", true).expect("valid");
        assert_eq!((good.call.as_str(), good.grid.as_str()), ("K1ABC", "FN42ll"));
        good.save(dir.path()).expect("written");
        assert_eq!(Station::open(dir.path()).expect("read"), good);
    }

    #[test]
    fn its_name_and_sentence_are_bounded_and_one_line() {
        let with = |name: &str, about: &str| {
            Station { name: name.into(), about: about.into(), ..Station::default() }.tidy().map(|s| (s.name, s.about))
        };
        assert_eq!(
            with(" Hill\n top ", "A  wire. \"<b>\"").expect("valid"),
            ("Hill top".into(), "A wire. \"<b>\"".into())
        );
        assert!(with(&"é".repeat(LONGEST_NAME), &"é".repeat(LONGEST_ABOUT)).is_ok());
        for (name, about) in [
            ("x".repeat(LONGEST_NAME + 1), String::new()),
            (String::new(), "x".repeat(LONGEST_ABOUT + 1)),
            ("a\u{202e}b".into(), String::new()),
            (String::new(), "a\0b".into()),
        ] {
            assert!(with(&name, &about).is_err(), "{name:?} {about:?}");
        }
    }

    #[test]
    fn the_region_is_guessed_until_it_is_chosen() {
        let region = |grid| station("", grid, false).expect("valid").region();
        assert_eq!(
            [region(""), region("FN42"), region("JO62")],
            [Region::Americas, Region::Americas, Region::EuropeAfrica]
        );
        let dir = tempfile::tempdir().expect("a folder");
        let chosen = Station { region: Some(Region::AsiaOceania), ..station("", "JO62", false).expect("valid") };
        chosen.save(dir.path()).expect("written");
        assert_eq!(Station::open(dir.path()).expect("read").region(), Region::AsiaOceania);
    }

    #[test]
    fn mistakes_are_explained() {
        for (call, grid) in [("K1", "FN42"), ("HELLO", "FN42"), ("K1ABC\n", "ZZ99"), ("K1&B", "FN42"), ("K1ABC", "é9")]
        {
            assert!(station(call, grid, false).is_err(), "{call} {grid}");
        }
        assert!(station("", "", true).expect_err("no call").to_string().contains("need a call sign"));
        assert!(station("", "", false).is_ok());
    }
}
