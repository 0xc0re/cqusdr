//! The plug-in interface. Adding a mode means implementing [`Decoder`] and
//! registering it. Where it is used is in the server's `plan.rs`, and its name in
//! the settings in `web/decode-page.ts`.

use crate::{
    privacy::Topic,
    types::{At, Iq, Mode},
};
use serde::{Deserialize, Serialize};

/// What a decoder wants to be fed. The host does the tuning and filtering.
/// Decoders always get the clean signal, never one treated for listening.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    /// Demodulated audio at `rate`. The tuned frequency is the usual dial frequency.
    Audio { mode: Mode, rate: u32, low_hz: f32, high_hz: f32 },
    /// Raw signal centered on the tuned frequency, which is the signal itself.
    Iq { rate: u32 },
}

#[derive(Debug, Clone, Copy)]
pub enum Samples<'a> {
    Audio(&'a [f32]),
    Iq(&'a [Iq]),
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecoderInfo {
    /// Short id used in messages: "psk31".
    pub id: &'static str,
    pub name: &'static str,
    /// Plain description for the Modes window.
    pub about: &'static str,
    pub topic: Topic,
    pub input: Input,
}

/// One result. `at` is when it was sent, so it can be placed on the waterfall
/// and found again in the time machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Decoded {
    pub decoder: String,
    pub at: At,
    #[cfg_attr(feature = "types", ts(as = "crate::types::Hz"))]
    pub freq_hz: f64,
    pub snr_db: Option<f32>,
    /// How far its frequency moved while it was sent, in hertz, if measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "types", ts(optional, as = "Option<crate::types::Hz>"))]
    pub drift: Option<f32>,
    pub topic: Topic,
    pub payload: Payload,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Payload {
    /// Characters to append, from Morse, PSK31 and other streams.
    Stream { text: String },
    /// One complete message.
    Message {
        text: String,
        from: Option<String>,
        to: Option<String>,
        /// Only a position that was really received or a grid square.
        position: Option<Position>,
    },
    /// Words from speech, each with how sure the recognizer is (0 to 1).
    /// A draft is what was understood so far of a sentence that is still going
    /// on; the next words for the same frequency replace it.
    Words {
        words: Vec<Word>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        draft: bool,
    },
    /// One line of a picture, 8 bits per channel. In Hellschreiber (decoders
    /// whose names begin with hell) it is a column, from the top to the bottom.
    Picture { id: u32, width: u16, line: u16, rgb: Vec<u8> },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Position {
    pub lat: f64,
    pub lon: f64,
    /// Rough size of the area it stands for, in kilometers (0 for exact).
    pub radius_km: f32,
    pub altitude_ft: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct Word {
    pub at: At,
    pub text: String,
    pub sure: f32,
    /// Seconds without speech right before it, as measured in the sound, or 0
    /// where no pause was noticed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pause: f32,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde asks for a reference
fn is_zero(seconds: &f32) -> bool {
    *seconds == 0.0
}

/// A running decoder for one frequency. Called from a worker thread; it may
/// take its time but must not block on the network.
pub trait Decoder: Send {
    fn info(&self) -> &DecoderInfo;

    /// Take samples that follow directly on the last call. `at` is the position
    /// of the first one. Append results to `out`.
    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>);

    /// Forget everything: the listener retuned or jumped in time.
    fn reset(&mut self);
}
