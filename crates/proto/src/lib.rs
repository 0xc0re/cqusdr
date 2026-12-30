//! The contract between every part of cqusdr: browser messages, binary frames,
//! radio sources, decoder plug-ins and the rules about who may see what.
//!
//! Change this crate only on `main`, never in a feature branch.

pub mod decoder;
pub mod frame;
pub mod message;
pub mod privacy;
pub mod source;
pub mod types;

pub use decoder::{Decoded, Decoder, DecoderInfo, Input, Payload, Samples};
pub use message::{ClientMsg, MOST_TRACES, ServerMsg, TraceSpot};
pub use privacy::{Role, Visibility};
pub use source::{IqChunk, IqSource, SourceError};
pub use types::*;

/// Bumped whenever a message or frame changes shape.
pub const PROTOCOL_VERSION: u16 = 11;
