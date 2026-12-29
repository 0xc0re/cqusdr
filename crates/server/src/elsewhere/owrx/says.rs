//! What such a site says, and all that we ever say to it.

use super::super::{Tuning, clean};
use cq_dsp::lineup::RATE;
use cq_proto::Mode;
use serde::Deserialize;
use serde_json::json;
use std::borrow::Cow;

/// Names of bands that are kept. No site has so many.
const MOST_NAMES: usize = 500;

/// Something in it that concerns us.
#[derive(Debug, PartialEq)]
pub enum Said {
    /// It is an OpenWebRX and lets us in.
    Hello,
    Config(Config),
    /// How many seconds anyone may stay.
    Stay(f64),
    /// Its bands: what they are called inside, and for people.
    Names(Vec<Named>),
    /// Whether it knows SAM.
    HasSam(bool),
    Backoff(String),
    Other,
}

/// What its radio does. It may tell only a part, and the rest stays as it was.
#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Config {
    pub center_freq: Option<f64>,
    pub samp_rate: Option<f64>,
    pub sdr_id: Option<String>,
    pub profile_id: Option<String>,
    pub audio_compression: Option<String>,
    session_timeout: Option<f64>,
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize)]
struct Kind<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
}

#[derive(Deserialize)]
struct Value<T> {
    value: T,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Details {
    session_timeout: Option<f64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Known {
    modulation: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Reason {
    reason: String,
}

/// None if it makes no sense.
pub fn read(text: &str) -> Option<Said> {
    if let Some(hello) = text.strip_prefix("CLIENT DE SERVER") {
        return hello.split_whitespace().any(|w| w == "server=openwebrx").then_some(Said::Hello);
    }
    let kind: Kind<'_> = serde_json::from_str(text).ok()?;
    Some(match &*kind.kind {
        "config" => Said::Config(value(text)?),
        "receiver_details" => value::<Details>(text)?.session_timeout.map_or(Said::Other, Said::Stay),
        "profiles" => {
            let mut names: Vec<Named> = value(text)?;
            names.truncate(MOST_NAMES);
            names.iter_mut().for_each(|n| n.name = clean(&n.name));
            Said::Names(names)
        }
        "modes" => Said::HasSam(value::<Vec<Known>>(text)?.iter().any(|m| m.modulation == "sam")),
        // Whatever its reason looks like, it is one.
        "backoff" => Said::Backoff(clean(&serde_json::from_str::<Reason>(text).unwrap_or_default().reason)),
        _ => Said::Other,
    })
}

fn value<'a, T: Deserialize<'a>>(text: &'a str) -> Option<T> {
    serde_json::from_str::<Value<T>>(text).ok().map(|v| v.value)
}

impl Config {
    pub fn stay(&self) -> Option<f64> {
        self.session_timeout
    }
}

pub fn hello() -> String {
    format!("SERVER DE CLIENT client={} type=receiver", super::NAME)
}

pub fn rates() -> String {
    json!({ "type": "connectionproperties", "params": { "output_rate": RATE, "hd_output_rate": 4 * RATE } }).to_string()
}

pub fn start() -> String {
    json!({ "type": "dspcontrol", "action": "start" }).to_string()
}

/// Our own part of what its radio receives; the radio stays where it is. Its squelch is
/// open all the way, or it would send nothing in the pauses.
pub fn tune(center_hz: f64, tuning: &Tuning, has_sam: bool) -> String {
    let modulation = match tuning.mode {
        Mode::Usb => "usb",
        Mode::Lsb => "lsb",
        Mode::Sam if has_sam => "sam",
        _ => "am",
    };
    json!({ "type": "dspcontrol", "params": {
        "offset_freq": (tuning.freq_hz - center_hz).round() as i64,
        "mod": modulation,
        "low_cut": tuning.low_hz.round() as i64,
        "high_cut": tuning.high_hz.round() as i64,
        "squelch_level": -150,
    }})
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_site_says() {
        assert_eq!(read("CLIENT DE SERVER server=openwebrx version=v1.2.108"), Some(Said::Hello));
        for other in ["CLIENT DE SERVER server=other", "HELLO", "", "{", "[]", "3", r#"{"type":5}"#, r#"{"value":{}}"#]
        {
            assert_eq!(read(other), None, "{other}");
        }
        let config = |text: &str| match read(&format!(r#"{{"type":"config","value":{text}}}"#)) {
            Some(Said::Config(config)) => Some(config),
            _ => None,
        };
        let part = config(r#"{"center_freq":7100000,"new":[1,{"a":null}],"sdr_id":null}"#).expect("a part");
        assert_eq!(part, Config { center_freq: Some(7_100_000.0), ..Config::default() });
        assert_eq!(config("{}"), Some(Config::default()));
        assert_eq!(config(r#"{"center_freq":"7100000"}"#), None);
        assert_eq!(config(r#"{"center_freq":1e999}"#), None);
        assert_eq!(read(r#"{"type":"receiver_details","value":{"session_timeout":600}}"#), Some(Said::Stay(600.0)));
        assert_eq!(read(r#"{"type":"receiver_details","value":{"receiver_name":"x"}}"#), Some(Said::Other));
        assert_eq!(read(r#"{"type":"smeter","value":1e-9}"#), Some(Said::Other));
        assert_eq!(read(r#"{"type":"modes","value":[{"modulation":"usb"},{"type":"x"}]}"#), Some(Said::HasSam(false)));
        assert_eq!(read(r#"{"type":"modes","value":[{"modulation":"sam"}]}"#), Some(Said::HasSam(true)));
        assert_eq!(
            read(r#"{"type":"backoff","reason":"Too many\n users\u202e"}"#),
            Some(Said::Backoff("Too many users".into()))
        );
        assert_eq!(read(r#"{"type":"backoff","reason":[1]}"#), Some(Said::Backoff(String::new())));
        let deep = format!(r#"{{"type":"config","value":{}"#, "[".repeat(200_000));
        assert_eq!(read(&deep), None);
    }

    #[test]
    fn the_modes_and_edges_as_it_wants_them() {
        let params = |mode, has_sam| {
            let tuning = Tuning { freq_hz: 7_200_000.4, mode, low_hz: -2800.4, high_hz: -100.0 };
            let text: serde_json::Value = serde_json::from_str(&tune(7_250_000.0, &tuning, has_sam)).expect("json");
            text["params"].clone()
        };
        let lsb =
            json!({ "offset_freq": -50_000, "mod": "lsb", "low_cut": -2800, "high_cut": -100, "squelch_level": -150 });
        assert_eq!(params(Mode::Lsb, false), lsb);
        let mods = [(Mode::Usb, true), (Mode::Am, true), (Mode::Sam, true), (Mode::Sam, false)];
        assert_eq!(mods.map(|(mode, sam)| params(mode, sam)["mod"].clone()), ["usb", "am", "sam", "am"]);
    }
}
