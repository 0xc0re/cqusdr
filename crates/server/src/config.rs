//! Settings from `DIR/config.toml`, written with the defaults on first run.

use crate::{links, radios::Profile, voices::Net};
use anyhow::{Context, ensure};
use serde::Deserialize;
use std::{
    fs,
    io::ErrorKind,
    net::{IpAddr, SocketAddr},
    path::Path,
};

const DEFAULTS: &str = include_str!("default-config.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub station: String,
    pub trusted_proxies: Vec<IpAddr>,
    pub origins: Vec<String>,
    pub limits: Limits,
    /// Only for settings from before there was `radios.toml`, which takes them over.
    #[serde(default)]
    pub bands: Vec<Profile>,
    /// Where a whisper.cpp server listens, for captions.
    #[serde(default)]
    pub speech: Option<SocketAddr>,
    #[serde(default)]
    pub nets: Vec<Net>,
    /// Whether listeners can write to each other.
    #[serde(default = "yes")]
    pub chat: bool,
    /// Room for pictures and recordings. The oldest go first; 0 keeps nothing new.
    #[serde(default = "gallery_gb")]
    pub gallery_gb: f64,
    /// Ports for other programs on the owner's network. Off unless set.
    #[serde(default)]
    pub links: links::Settings,
    /// Whoever sends this as a bearer token may read `/metrics`. Off without one.
    #[serde(default)]
    pub metrics_token: Option<String>,
}

fn yes() -> bool {
    true
}
fn gallery_gb() -> f64 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub listeners: usize,
    pub listeners_per_address: usize,
    /// Per listener, on the band that is on now.
    pub receivers: u8,
    pub owner_receivers: u8,
    pub receivers_total: usize,
    pub receivers_per_address: usize,
    /// Percent of one processor core.
    #[serde(default = "receiver_load")]
    pub receiver_load: u32,
    #[serde(default = "receiver_load_per_address")]
    pub receiver_load_per_address: u32,
    pub messages_per_second: u32,
    /// Engines besides the live one.
    pub playheads: usize,
    pub playheads_per_address: usize,
    pub decoders: usize,
    #[serde(default = "decoders_per_address")]
    pub decoders_per_address: usize,
}

// For settings written before these existed.
fn receiver_load() -> u32 {
    40
}
fn receiver_load_per_address() -> u32 {
    10
}
fn decoders_per_address() -> usize {
    6
}

impl Config {
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let path = dir.join("config.toml");
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                fs::write(&path, DEFAULTS).with_context(|| format!("cannot write {}", path.display()))?;
                DEFAULTS.into()
            }
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        Self::parse(&text).with_context(|| format!("mistake in {}", path.display()))
    }

    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let config: Self = toml::from_str(text)?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> anyhow::Result<()> {
        ensure!(
            self.speech.is_none_or(|s| s.ip().is_loopback()),
            "speech must be on this machine: what is said on the air is sent there"
        );
        self.links.check()?;
        for net in &self.nets {
            ensure!(net.starts_min.is_none_or(|m| m < 24 * 60), "net {}: starts_min must be below 1440", net.name);
            ensure!(net.days.iter().all(|d| (1..=7).contains(d)), "net {}: days are 1 to 7", net.name);
        }
        ensure!((0.0..=100_000.0).contains(&self.gallery_gb), "gallery_gb must be 0 or more");
        ensure!(
            self.metrics_token.as_ref().is_none_or(|t| t.len() >= 16 && t.bytes().all(|b| b.is_ascii_graphic())),
            "metrics_token must be at least 16 letters and digits, so that nobody can guess it"
        );
        ensure!(self.limits.messages_per_second > 0, "messages_per_second must be at least 1");
        ensure!((1..=90).contains(&self.limits.receiver_load), "receiver_load must be 1 to 90 percent");
        Ok(())
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::parse(DEFAULTS).expect("the built-in settings are checked by a test")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_settings_are_valid() {
        assert_eq!(Config::default().limits.receivers, 4);
    }

    #[test]
    fn mistakes_are_reported() {
        assert!(Config::parse(&DEFAULTS.replace("decoders", "decoder")).is_err());
        assert!(Config::parse(&DEFAULTS.replace("receiver_load = 40", "receiver_load = 100")).is_err());
        assert!(Config::parse(&DEFAULTS.replace("gallery_gb = 1.0", "gallery_gb = nan")).is_err());
        assert!(Config::parse(&DEFAULTS.replace("chat = true", "metrics_token = \"short\"")).is_err());
    }

    #[test]
    fn links_are_off_until_switched_on() {
        assert_eq!(Config::default().links, links::Settings::default());
        let on = |lines: &str| Config::parse(&DEFAULTS.replace("[links]", &format!("[links]\n{lines}")));
        let links = on("control = \"127.0.0.1:4532\"\nsound = true").expect("valid").links;
        assert!(links.control.is_some() && links.raw.is_none() && links.sound);
        assert!(on("control = \"127.0.0.1:4532\"\nraw = \"127.0.0.1:4532\"").is_err());
        assert!(on("control = \"4532\"").is_err());
        // The examples in the file work as they are.
        let shown: String = DEFAULTS
            .lines()
            .map(|l| {
                l.strip_prefix("# ")
                    .filter(|l| ["control =", "raw =", "sound ="].iter().any(|k| l.starts_with(k)))
                    .unwrap_or(l)
                    .to_owned()
                    + "\n"
            })
            .collect();
        let links = Config::parse(&shown).expect("valid").links;
        assert!(
            links.control.is_some_and(|at| at.ip().is_loopback()) && links.raw.is_some_and(|at| at.ip().is_loopback())
        );
    }

    #[test]
    fn older_settings_get_the_newer_limits() {
        let newer = ["receiver_load", "decoders_per_address", "gallery_gb", "[links]"];
        let older: Vec<&str> = DEFAULTS.lines().filter(|l| !newer.iter().any(|n| l.starts_with(n))).collect();
        let old = Config::parse(&older.join("\n")).expect("still valid");
        assert_eq!(old.gallery_gb, Config::default().gallery_gb);
        let (old, new) = (old.limits, Config::default().limits);
        assert_eq!(
            (old.receiver_load, old.receiver_load_per_address, old.decoders_per_address),
            (new.receiver_load, new.receiver_load_per_address, new.decoders_per_address)
        );
    }
}
