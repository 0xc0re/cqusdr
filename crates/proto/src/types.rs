//! Plain data used everywhere. All frequencies are in hertz.

use serde::{Deserialize, Serialize};

/// How TypeScript names a frequency, or a part of the spectrum, in hertz. Any plain number can
/// become one, but none in kilohertz that is marked as such.
#[cfg(feature = "types")]
#[derive(ts_rs::TS)]
#[ts(type = "number & { readonly unit?: 'Hz' }")]
pub struct Hz;

/// One received sample of the raw radio signal.
pub type Iq = num_complex::Complex32;

/// A place in the raw signal, counted in samples since its [`Epoch`] began. This
/// is the only clock the parts share: spectrum, audio, text and the time machine
/// all refer to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct At {
    /// A new, higher number each time the band (center or sample rate) changes. No
    /// two radios share one.
    pub epoch: u32,
    pub sample: u64,
}

/// How far from the center a capture is clean, as a part of its sample rate.
/// Measured on recordings from the RSP1a: up to 500 kS/s the noise is level to
/// the very edge, at 2 MS/s and more it falls off beyond 0.4.
pub fn usable_part(rate: u32) -> f64 {
    if rate <= 500_000 { 0.49 } else { 0.4 }
}

/// A stretch of time in which center frequency and sample rate stay the same.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Epoch {
    pub id: u32,
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub center_hz: f64,
    pub rate: u32,
    /// Milliseconds since 1970 at sample zero.
    pub started_ms: u64,
}

impl Epoch {
    pub fn time_ms(&self, sample: u64) -> u64 {
        self.started_ms + (sample as f64 * 1000.0 / f64::from(self.rate)) as u64
    }

    /// The part of the capture that is clean enough to show and listen to.
    pub fn usable_hz(&self) -> (f64, f64) {
        let half = f64::from(self.rate) * usable_part(self.rate);
        (self.center_hz - half, self.center_hz + half)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Usb,
    Lsb,
    /// Tuned to the tone itself, which is heard at 500 Hz.
    Cw,
    Am,
    /// AM locked to its carrier, which survives fading.
    Sam,
    Fm,
    Wfm,
    // Digital voice. An outside program turns these into speech.
    Dmr,
    Dstar,
    Ysf,
    Nxdn,
    P25,
    M17,
    FreeDv,
    Rade,
    /// NORA V2.
    Nora,
    /// NORA V1, which is another signal.
    Nora1,
    Mondrian,
    Tetra,
    // Digital broadcasts, made audible the same way. HD Radio has up to four
    // programs on one station.
    Hd1,
    Hd2,
    Hd3,
    Hd4,
    Drm,
    /// The place inside a block picks one of its programs.
    Dab,
}

impl Mode {
    pub fn is_hd_radio(self) -> bool {
        matches!(self, Mode::Hd1 | Mode::Hd2 | Mode::Hd3 | Mode::Hd4)
    }

    /// Sound sent as numbers, which only an outside program can read.
    pub fn is_digital(self) -> bool {
        self.is_hd_radio()
            || matches!(
                self,
                Mode::Dmr
                    | Mode::Dstar
                    | Mode::Ysf
                    | Mode::Nxdn
                    | Mode::P25
                    | Mode::M17
                    | Mode::FreeDv
                    | Mode::Rade
                    | Mode::Nora
                    | Mode::Nora1
                    | Mode::Mondrian
                    | Mode::Tetra
                    | Mode::Drm
                    | Mode::Dab
            )
    }

    /// Starting passband, as offsets from the tuned frequency.
    pub fn default_passband(self) -> (f32, f32) {
        match self {
            Mode::Usb => (100.0, 2800.0),
            Mode::Lsb => (-2800.0, -100.0),
            Mode::Cw => (-200.0, 200.0),
            Mode::Am | Mode::Sam => (-4500.0, 4500.0),
            Mode::Fm => (-6000.0, 6000.0),
            Mode::Wfm => (-90_000.0, 90_000.0),
            Mode::Dmr | Mode::Dstar | Mode::Ysf | Mode::Nxdn | Mode::P25 | Mode::M17 => (-6250.0, 6250.0),
            Mode::FreeDv | Mode::Rade | Mode::Nora | Mode::Nora1 | Mode::Mondrian => (200.0, 2800.0),
            Mode::Tetra => (-12_500.0, 12_500.0),
            Mode::Hd1 | Mode::Hd2 | Mode::Hd3 | Mode::Hd4 => (-200_000.0, 200_000.0),
            Mode::Drm => (-5000.0, 5000.0),
            Mode::Dab => (-12_000.0, 12_000.0),
        }
    }

    pub fn audio_rate(self) -> u32 {
        match self {
            Mode::Wfm => 48_000,
            hd if hd.is_hd_radio() => 44_100,
            Mode::Drm | Mode::Dab => 48_000,
            Mode::Rade | Mode::Nora | Mode::Nora1 | Mode::Mondrian => 16_000,
            digital if digital.is_digital() => 8000,
            _ => 12_000,
        }
    }

    /// Widest passband a listener may ask for.
    pub fn max_width(self) -> f32 {
        match self {
            Mode::Usb | Mode::Lsb => 6000.0,
            Mode::Cw => 2000.0,
            Mode::Am | Mode::Sam => 12_000.0,
            Mode::Fm => 25_000.0,
            Mode::Wfm => 220_000.0,
            Mode::Dmr | Mode::Dstar | Mode::Ysf | Mode::Nxdn | Mode::P25 | Mode::M17 => 12_500.0,
            Mode::FreeDv | Mode::Rade | Mode::Nora | Mode::Nora1 | Mode::Mondrian => 6000.0,
            Mode::Tetra => 25_000.0,
            Mode::Hd1 | Mode::Hd2 | Mode::Hd3 | Mode::Hd4 => 400_000.0,
            Mode::Drm => 20_000.0,
            Mode::Dab => 24_000.0,
        }
    }
}

/// How much help the listener wants. Percentages, 0 to 100. All zero with
/// `whistle` off is exactly what was received.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Clarity {
    pub noise: u8,
    pub tone: u8,
    pub level: u8,
    pub whistle: bool,
}

impl Clarity {
    pub const RAW: Clarity = Clarity { noise: 0, tone: 0, level: 0, whistle: false };
}

/// Everything that decides what a receiver sounds like. Two listeners with
/// equal specs at the same playhead share one receiver.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct RxSpec {
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub freq_hz: f64,
    pub mode: Mode,
    /// Passband edges as offsets from `freq_hz`; `low < high`.
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub low_hz: f32,
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub high_hz: f32,
    /// Silence the gaps between transmissions.
    pub quiet_gaps: bool,
    pub clarity: Clarity,
    /// Both channels of broadcast FM, while the station has them and the line carries
    /// them. Pages from before there were two don't say it and get one.
    #[serde(default)]
    pub stereo: bool,
}

impl RxSpec {
    pub fn new(freq_hz: f64, mode: Mode) -> Self {
        let (low_hz, high_hz) = mode.default_passband();
        Self { freq_hz, mode, low_hz, high_hz, quiet_gaps: mode == Mode::Fm, clarity: Clarity::RAW, stereo: false }
    }

    /// Whether both sound the same but for the second channel, which a receiver can have
    /// for some of its listeners and leave out for others.
    pub fn is_like(&self, other: &Self) -> bool {
        Self { stereo: other.stereo, ..*self } == *other
    }

    /// Reject anything a hostile client could send: NaN, inverted or huge filters.
    pub fn is_valid(&self) -> bool {
        self.freq_hz.is_finite()
            && self.freq_hz > 0.0
            && self.low_hz.is_finite()
            && self.high_hz.is_finite()
            && self.high_hz - self.low_hz >= 50.0
            && self.high_hz - self.low_hz <= self.mode.max_width()
            && self.low_hz.abs().max(self.high_hz.abs()) <= self.mode.max_width()
            && self.clarity.noise <= 100
            && self.clarity.tone <= 100
            && self.clarity.level <= 100
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Band {
    pub id: String,
    pub name: String,
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub low_hz: f64,
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub high_hz: f64,
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub center_hz: f64,
    pub rate: u32,
    /// Named parts of the band, such as "Morse", by their lower edge.
    #[cfg_attr(feature = "types", ts(as = "Vec<(Hz, String)>"))]
    pub segments: Vec<(f64, String)>,
    /// What to open on a first visit. Up to the browser when empty.
    #[cfg_attr(feature = "types", ts(as = "Option<(Hz, Mode)>"))]
    pub opens_with: Option<(f64, Mode)>,
    /// Visitors can't ask for it.
    pub owner_only: bool,
    /// A radio is there now, so whoever picks it gets it at once and moves nobody.
    #[serde(default)]
    pub on: bool,
}

/// What the server thinks a signal on the waterfall is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Signal {
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub freq_hz: f64,
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub low_hz: f32,
    #[cfg_attr(feature = "types", ts(as = "Hz"))]
    pub high_hz: f32,
    /// Strength above the noise, in dB.
    pub snr_db: f32,
    pub mode: Option<Mode>,
    /// Decoder to open with it, if any ("ft8", "psk31").
    pub decoder: Option<String>,
    /// A known name, such as a net or broadcaster.
    pub name: Option<String>,
    /// Short reasons, shown to the listener ("in the voice section").
    pub why: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_specs_are_valid() {
        for m in [
            Mode::Usb,
            Mode::Lsb,
            Mode::Cw,
            Mode::Am,
            Mode::Sam,
            Mode::Fm,
            Mode::Wfm,
            Mode::Dmr,
            Mode::M17,
            Mode::FreeDv,
            Mode::Hd1,
            Mode::Drm,
            Mode::Dab,
        ] {
            assert!(RxSpec::new(7_200_000.0, m).is_valid(), "{m:?}");
        }
    }

    #[test]
    fn pages_and_servers_from_before_stereo_understand_each_other() {
        let spec = RxSpec { stereo: true, ..RxSpec::new(98e6, Mode::Wfm) };
        let mut old = serde_json::to_value(spec).expect("serializes");
        assert_eq!(serde_json::from_value::<RxSpec>(old.clone()).expect("parses"), spec);
        old.as_object_mut().expect("a map").remove("stereo");
        let read: RxSpec = serde_json::from_value(old).expect("parses");
        assert!(!read.stereo && read.is_like(&spec) && !read.is_like(&RxSpec::new(98.1e6, Mode::Wfm)));
        // An older server skips what it doesn't know.
        assert!(serde_json::from_str::<Clarity>(r#"{"noise":0,"tone":0,"level":0,"whistle":false,"new":1}"#).is_ok());
    }

    #[test]
    fn hostile_specs_are_rejected() {
        let good = RxSpec::new(7_200_000.0, Mode::Lsb);
        assert!(!RxSpec { freq_hz: f64::NAN, ..good }.is_valid());
        assert!(!RxSpec { low_hz: 100.0, high_hz: -100.0, ..good }.is_valid());
        assert!(!RxSpec { low_hz: -1.0e9, ..good }.is_valid());
        assert!(!RxSpec { clarity: Clarity { noise: 255, ..Clarity::RAW }, ..good }.is_valid());
    }
}
