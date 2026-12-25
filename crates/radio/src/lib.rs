//! Radio sources and the time machine.
//!
//! A source ([`FileSource`] or [`ConnectorSource`]) is driven by [`Radio`] on
//! its own thread, which writes everything into the history. All consumers,
//! live or replaying, read from the history with their own [`Reader`].

mod connector;
mod file;
mod history;
mod radio;
mod steer;

pub use connector::ConnectorSource;
pub use file::{FileSource, Options, Pace, band_from_name};
pub use history::{BLOCK_SAMPLES, Gap, Held, History, HistoryWriter, Place, Read, Reader, Spare};
pub use radio::{Health, Radio, State};

use std::time::{SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
