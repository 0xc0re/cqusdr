//! The signal path, from raw radio samples to sound, spectrum and signal list.
//!
//! One [`Channelizer`] per playhead turns raw samples into [`Block`]s of
//! frequency bins. Everything else reads those blocks: a [`Channel`] per
//! receiver, [`AudioTap`] and [`IqTap`] for decoders, [`Spectrum`] per view and
//! one [`Finder`]. Blocks are shared, so the big transform is paid for once.
//!
//! Sound of the same signal from several places is lined up by [`lineup`] and
//! [`follow`], judged by [`clearness`], put together by [`blend`] and made
//! pleasant by [`finish`].

pub mod adpcm;
mod bandplan;
pub mod blend;
mod channel;
mod channelizer;
pub mod clearness;
mod close_up;
mod comb;
mod demod;
mod extract;
mod fft;
mod filter;
mod finder;
pub mod finish;
pub mod follow;
mod gauge;
pub mod lineup;
mod listen;
mod spectrum;
mod stereo;
mod traces;

pub use channel::{AudioTap, Channel, cost_us};
pub use channelizer::{Block, Channelizer};
pub use close_up::CloseUp;
pub use extract::{IqTap, ShiftedIq};
pub use finder::Finder;
pub use spectrum::Spectrum;
pub use traces::Traces;

/// Blocks per second, whatever the sample rate.
pub const BLOCKS_PER_SECOND: u32 = 50;
/// Audio pitch of a Morse signal that is tuned exactly.
pub const CW_PITCH_HZ: f64 = 500.0;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DspError {
    #[error("sample rate {0} is not supported (it must be a multiple of 100, from 24000 to 20000000)")]
    BadRate(u32),
    #[error("output rate {0} is not supported (it must be a multiple of 100 that fits the capture)")]
    BadOutputRate(u32),
    #[error("receiver settings are out of range")]
    BadSpec,
    #[error("{0} Hz is outside the part of the band being received")]
    OutOfBand(f64),
    #[error("view is out of range")]
    BadView,
}
