//! Where the raw signal comes from: a recording or a radio.

use crate::types::{Epoch, Iq};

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
