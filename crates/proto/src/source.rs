//! Where the raw signal comes from: a recording or a radio.

use crate::types::{Epoch, Iq};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("the radio stopped sending: {0}")]
    Lost(String),
    #[error("the recording ended")]
    Ended,
    #[error("not supported: {0}")]
    Unsupported(String),
}

/// A run of samples that belong together. `first` counts samples in `epoch`; it
/// jumps ahead when samples were lost, and what follows is then a fresh start.
#[derive(Debug, Clone)]
pub struct IqChunk {
    pub epoch: Epoch,
    pub first: u64,
    pub samples: Vec<Iq>,
}

/// How an RTL-SDR stick gets below 24 MHz, where its tuner ends. The usual stick doesn't.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Stick {
    /// RTL-SDR Blog V4: its driver library does it by itself.
    V4,
    /// The antenna goes past the tuner, as in the RTL-SDR Blog V3: direct sampling, Q input.
    Direct,
    /// A device before the stick moves everything up by so many hertz.
    Upconverter(#[cfg_attr(feature = "types", ts(as = "crate::types::Hz"))] f64),
}

/// Where the stick has to be for the station to hear a frequency.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StickPlace {
    pub hz: f64,
    /// Past the tuner, so gain does nothing.
    pub direct: bool,
}

impl Stick {
    /// What the tuner of a stick covers.
    pub const TUNER_HZ: (f64, f64) = (24e6, 1.766e9);
    /// Upconverters are made for what is below this. From here on the stick is tuned as if there were none.
    pub const CONVERTED_BELOW_HZ: f64 = 60e6;
    /// By how much an upconverter may move: all it moves has to end up within the tuner.
    pub const OFFSETS_HZ: (f64, f64) = (24e6, 1.7e9);

    /// The lowest and highest center the station can ask for.
    pub fn covers(stick: Option<Self>) -> (f64, f64) {
        let (low, high) = Self::TUNER_HZ;
        let low = match stick {
            None => low,
            Some(Self::V4 | Self::Direct) => 500e3,
            Some(Self::Upconverter(_)) => 1e3,
        };
        (low, high)
    }

    pub fn place(stick: Option<Self>, center_hz: f64) -> StickPlace {
        match stick {
            Some(Self::Upconverter(offset)) if center_hz < Self::CONVERTED_BELOW_HZ => {
                StickPlace { hz: center_hz + offset, direct: false }
            }
            Some(Self::Direct) => StickPlace { hz: center_hz, direct: center_hz < Self::TUNER_HZ.0 },
            _ => StickPlace { hz: center_hz, direct: false },
        }
    }
}

/// How the radio itself is set, in its driver's words. No value has a line break.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Setup {
    pub antenna: Option<String>,
    /// "auto", decibels, or a value for each stage.
    pub gain: String,
    /// Instead of `gain`, settings from the least sensitive to the most, among
    /// which the source finds the right one by itself.
    pub steps: Vec<String>,
    pub ppm: f64,
    /// Further settings, as `name=value,name=value`.
    pub settings: Option<String>,
    /// For RTL-SDR sticks that hear below 24 MHz.
    pub stick: Option<Stick>,
    /// Voltage on the antenna socket of an RTL-SDR stick.
    pub bias_tee: bool,
}

/// A blocking source, driven by one dedicated thread. [`SourceError::Lost`] from
/// `read` means "ask again, I am reconnecting"; the other errors are final.
pub trait IqSource: Send {
    /// Move to another band. The next chunk carries a new epoch.
    fn tune(&mut self, center_hz: f64, rate: u32) -> Result<(), SourceError>;

    /// Set gain, antenna and filters. A recording has none.
    fn set_up(&mut self, _: &Setup) {}

    /// Wait for the next samples, in real time, but a few seconds at most.
    fn read(&mut self) -> Result<IqChunk, SourceError>;
}
