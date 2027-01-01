//! Whose words may be shown to visitors: those of nets, broadcasts, weather
//! radio, and of amateurs and CB, which anyone may hear by law. Everything else
//! said on the air is private until proven public, so a mistake here hides too
//! much rather than too little.
//!
//! What counts is what the filter lets through, not the frequency tuned to: a
//! filter pushed aside hears the conversation next door.

use crate::{lock, plan};
use cq_decoders::voice;
use cq_proto::{Decoded, Epoch, Input, Mode, Payload, RxSpec, privacy::Topic};
use serde::{Deserialize, Serialize};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};

pub const CAPTIONS: &str = "captions";

/// Bands only broadcasters use, in hertz. Those they share with amateurs, such
/// as 7.2 to 7.3 MHz, are left out.
const BROADCAST: [(f64, f64); 11] = [
    (530e3, 1705e3),
    (5.9e6, 6.2e6),
    (7.3e6, 7.45e6),
    (9.4e6, 9.9e6),
    (11.6e6, 12.1e6),
    (13.57e6, 13.87e6),
    (15.1e6, 15.8e6),
    (17.48e6, 17.9e6),
    (18.9e6, 19.02e6),
    (21.45e6, 21.85e6),
    (25.67e6, 26.1e6),
];
/// The seven NOAA weather channels with their full width.
const WEATHER: (f64, f64) = (162.39e6, 162.56e6);
const BROADCAST_FM: (f64, f64) = (87.4e6, 108.1e6);
const DIGITAL_RADIO: (f64, f64) = (174e6, 240e6);
const WEEK_MIN: u64 = 7 * 24 * 60;

/// A net everyone may read along with. Without a time it is always public.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct Net {
    pub name: String,
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    pub freq_hz: f64,
    /// Nets move a little when someone else is on their frequency.
    #[serde(default = "within_hz")]
    #[cfg_attr(test, ts(as = "cq_proto::types::Hz"))]
    pub within_hz: f64,
    /// Without one, what amateurs use at that frequency.
    #[serde(default)]
    pub mode: Option<Mode>,
    /// Start in minutes after midnight UTC, and how long it lasts.
    #[serde(default)]
    pub starts_min: Option<u32>,
    #[serde(default = "minutes")]
    pub minutes: u32,
    /// Days of the week in UTC, 1 for Monday. Empty means every day.
    #[serde(default)]
    pub days: Vec<u8>,
}

pub(crate) fn within_hz() -> f64 {
    500.0
}
pub(crate) fn minutes() -> u32 {
    60
}

/// What a receiver lets through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub freq_hz: f64,
    pub mode: Mode,
    pub low_hz: f32,
    pub high_hz: f32,
}

impl Heard {
    /// Digital sound is always made from the same stretch, whatever filter was asked for.
    fn new(freq_hz: f64, mode: Mode, low_hz: f32, high_hz: f32) -> Self {
        let (low_hz, high_hz) = voice::diet(mode, freq_hz).map_or((low_hz, high_hz), |d| {
            let from = d.center_hz - freq_hz;
            ((from + d.low_hz) as f32, (from + d.high_hz) as f32)
        });
        Self { freq_hz, mode, low_hz, high_hz }
    }

    /// What a decoder is fed, if that is sound.
    pub fn by(freq_hz: f64, input: &Input) -> Option<Self> {
        let Input::Audio { mode, low_hz, high_hz, .. } = *input else { return None };
        Some(Self::new(freq_hz, mode, low_hz, high_hz))
    }

    fn is_open_talk(&self) -> bool {
        plan::is_open_talk(self.freq_hz + f64::from(self.low_hz), self.freq_hz + f64::from(self.high_hz))
    }

    fn is_within(&self, (low, high): (f64, f64)) -> bool {
        self.freq_hz + f64::from(self.low_hz) >= low && self.freq_hz + f64::from(self.high_hz) <= high
    }
}

impl From<&RxSpec> for Heard {
    fn from(s: &RxSpec) -> Self {
        Self::new(s.freq_hz, s.mode, s.low_hz, s.high_hz)
    }
}

impl Net {
    fn mode(&self) -> Mode {
        let usual = match self.freq_hz {
            f if (5.3e6..5.41e6).contains(&f) => Mode::Usb,
            f if f < 10e6 => Mode::Lsb,
            f if f < 30e6 => Mode::Usb,
            _ => Mode::Fm,
        };
        self.mode.unwrap_or(usual)
    }

    /// Nothing but the net's own signal, on its own side of the frequency.
    fn is_heard_alone(&self, heard: &Heard) -> bool {
        let (low, high) = match self.mode() {
            Mode::Lsb => (-3100.0, 50.0),
            Mode::Usb => (-50.0, 3100.0),
            Mode::Cw => (-300.0, 300.0),
            Mode::Am | Mode::Sam => (-5000.0, 5000.0),
            Mode::Fm => (-8000.0, 8000.0),
            _ => return false,
        };
        heard.mode == self.mode()
            && (heard.freq_hz - self.freq_hz).abs() <= self.within_hz
            && heard.low_hz >= low
            && heard.high_hz <= high
    }

    fn is_on(&self, ms: u64) -> bool {
        let Some(starts) = self.starts_min else { return true };
        // 1 January 1970 was a Thursday.
        let now = (ms / 60_000 + 3 * 24 * 60) % WEEK_MIN;
        (1..=7u8).filter(|day| self.days.is_empty() || self.days.contains(day)).any(|day| {
            let start = u64::from(day - 1) * 24 * 60 + u64::from(starts);
            (now + WEEK_MIN - start % WEEK_MIN) % WEEK_MIN < u64::from(self.minutes)
        })
    }
}

#[derive(Debug, Default)]
pub struct Voices {
    nets: Mutex<Vec<Net>>,
    /// The owner keeps the words of amateurs to themselves.
    kept: AtomicBool,
}

impl Voices {
    pub fn new(nets: Vec<Net>) -> Self {
        Self { nets: Mutex::new(nets), kept: AtomicBool::new(false) }
    }

    pub fn set_nets(&self, nets: Vec<Net>) {
        *lock(&self.nets) = nets;
    }

    pub fn keep_amateurs(&self, kept: bool) {
        self.kept.store(kept, Relaxed);
    }

    /// Whether a visitor may read along here now.
    pub fn may_read(&self, heard: &Heard, ms: u64) -> bool {
        self.is_public(heard, ms) || !self.kept.load(Relaxed) && heard.is_open_talk()
    }

    pub fn is_public(&self, heard: &Heard, ms: u64) -> bool {
        let broadcast = match heard.mode {
            Mode::Am | Mode::Sam => BROADCAST.into_iter().any(|band| heard.is_within(band)),
            Mode::Wfm => heard.is_within(BROADCAST_FM),
            hd if hd.is_hd_radio() => heard.is_within(BROADCAST_FM),
            Mode::Drm => BROADCAST.into_iter().any(|band| heard.is_within(band)),
            Mode::Dab => heard.is_within(DIGITAL_RADIO),
            Mode::Fm => heard.is_within(WEATHER),
            _ => false,
        };
        broadcast || lock(&self.nets).iter().any(|n| n.is_heard_alone(heard) && n.is_on(ms))
    }

    /// Captions arrive marked private. Release those of public voices.
    pub fn label(&self, item: &mut Decoded, heard: &Heard, epoch: &Epoch) {
        let captions = item.decoder == CAPTIONS && matches!(item.payload, Payload::Words { .. });
        if !captions {
            return;
        }
        let ms = epoch.time_ms(item.at.sample);
        if self.is_public(heard, ms) {
            item.topic = Topic::PublicSpeech;
        } else if self.may_read(heard, ms) {
            item.topic = Topic::AmateurSpeech;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60_000;
    /// Thursday 24 December 2026, 00:00 UTC.
    const THURSDAY: u64 = 1_798_070_400_000;

    fn net(starts_min: Option<u32>, days: Vec<u8>) -> Voices {
        let name = "Test net".into();
        let net = Net { name, freq_hz: 3_905_000.0, within_hz: 500.0, mode: None, starts_min, minutes: 60, days };
        Voices::new(vec![net])
    }
    fn hears(freq_hz: f64, mode: Mode) -> Heard {
        Heard::from(&RxSpec::new(freq_hz, mode))
    }

    #[test]
    fn amateurs_can_be_read_unless_the_owner_keeps_them() {
        let voices = Voices::default();
        let epoch = Epoch { id: 1, center_hz: 7.2e6, rate: 1000, started_ms: 0 };
        let label = |hz, mode| {
            let payload = Payload::Words { words: vec![], draft: false };
            let at = cq_proto::At { epoch: 1, sample: 0 };
            let topic = Topic::PrivateSpeech;
            let decoder = CAPTIONS.into();
            let mut item = Decoded { decoder, at, freq_hz: hz, snr_db: None, drift: None, topic, payload };
            voices.label(&mut item, &hears(hz, mode), &epoch);
            item.topic
        };
        assert_eq!(label(7.2e6, Mode::Lsb), Topic::AmateurSpeech);
        assert_eq!(label(146.52e6, Mode::Fm), Topic::AmateurSpeech);
        assert_eq!(label(98e6, Mode::Wfm), Topic::PublicSpeech);
        // Business and police, and a filter that reaches out of the amateur band.
        for (hz, mode) in [(462.55e6, Mode::Fm), (155e6, Mode::Fm), (7.2999e6, Mode::Usb), (462.55e6, Mode::Nxdn)] {
            assert_eq!(label(hz, mode), Topic::PrivateSpeech, "{hz}");
        }
        voices.keep_amateurs(true);
        assert_eq!(label(7.2e6, Mode::Lsb), Topic::PrivateSpeech);
        assert!(!voices.may_read(&hears(7.2e6, Mode::Lsb), 0));
    }

    #[test]
    fn a_filter_pushed_aside_does_not_hide_what_a_program_hears() {
        let voices = Voices::default();
        let narrow = |freq_hz, mode| RxSpec { low_hz: 4000.0, high_hz: 4500.0, ..RxSpec::new(freq_hz, mode) };
        // Just below a broadcast band: this filter lies inside it, the program's stretch does not.
        assert!(!voices.is_public(&(&narrow(9.3965e6, Mode::Drm)).into(), 0));
        assert!(voices.is_public(&(&narrow(9.5e6, Mode::Drm)).into(), 0));
        assert!(!voices.is_public(&(&narrow(87.45e6, Mode::Hd1)).into(), 0));
        assert!(voices.is_public(&(&narrow(202.5e6, Mode::Dab)).into(), 0));
        assert!(!voices.is_public(&(&narrow(146e6, Mode::Dab)).into(), 0));
        assert!(!voices.is_public(&(&narrow(462e6, Mode::Dmr)).into(), 0));
    }

    #[test]
    fn conversations_are_private_and_broadcasts_are_not() {
        let public = |hz, mode| Voices::default().is_public(&hears(hz, mode), 0);
        assert!(!public(7_200_000.0, Mode::Lsb));
        assert!(!public(7_250_000.0, Mode::Am), "amateurs use AM here too");
        assert!(!public(146_920_000.0, Mode::Fm));
        assert!(!public(9_600_000.0, Mode::Usb));
        assert!(public(9_600_000.0, Mode::Am));
        assert!(public(7_305_000.0, Mode::Am));
        assert!(public(98_000_000.0, Mode::Wfm));
        for channel in 0..7 {
            assert!(public(162_400_000.0 + 25_000.0 * f64::from(channel), Mode::Fm));
        }
    }

    #[test]
    fn a_filter_pushed_aside_hears_private_talk() {
        let v = net(None, vec![]);
        let at_net = hears(3_905_000.0, Mode::Lsb);
        assert!(v.is_public(&at_net, 0));
        for (low_hz, high_hz) in [(-5900.0, -3000.0), (200.0, 2900.0), (-6000.0, 0.0)] {
            assert!(!v.is_public(&Heard { low_hz, high_hz, ..at_net }, 0), "{low_hz} to {high_hz}");
        }
        assert!(!v.is_public(&hears(3_905_000.0, Mode::Usb), 0), "the neighbor above");
        assert!(!v.is_public(&hears(3_905_000.0, Mode::Am), 0));
        // Tuned to a broadcast, listening to the amateurs below it.
        let below = Heard { low_hz: -12_000.0, high_hz: -2000.0, ..hears(7_301_000.0, Mode::Am) };
        assert!(!v.is_public(&below, 0));
        assert!(!v.is_public(&hears(162_395_000.0, Mode::Fm), 0));
    }

    #[test]
    fn a_net_is_public_only_while_it_is_on() {
        let v = net(Some(23 * 60 + 30), vec![4]);
        let on = |ms| v.is_public(&hears(3_905_300.0, Mode::Lsb), ms);
        assert!(!on(THURSDAY + 23 * 60 * MIN));
        assert!(on(THURSDAY + (23 * 60 + 30) * MIN));
        assert!(on(THURSDAY + (24 * 60 + 29) * MIN), "past midnight");
        assert!(!on(THURSDAY + (24 * 60 + 30) * MIN));
        assert!(!on(THURSDAY - 30 * MIN), "that was Wednesday");
        assert!(!v.is_public(&hears(3_906_000.0, Mode::Lsb), THURSDAY + (23 * 60 + 40) * MIN));
        let sunday = net(Some(23 * 60 + 30), vec![7]);
        assert!(sunday.is_public(&hears(3_905_000.0, Mode::Lsb), THURSDAY + (4 * 24 * 60 + 10) * MIN), "into Monday");
    }
}
