//! JSON messages on the websocket at `/ws`. Spectrum and audio use [`crate::frame`].
//!
//! The owner signs in with `POST /api/sign-in` and out with `POST /api/sign-out`,
//! then connects again.

use crate::{
    decoder::Decoded,
    privacy::Role,
    types::{At, Band, Epoch, Mode, RxSpec, Signal},
};
use serde::{Deserialize, Serialize};

/// Chosen by the browser, unique within its connection.
pub type RxId = u32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClientMsg {
    /// First message. The owner's session comes from a cookie, never from here.
    Hello {
        protocol: u16,
    },
    Open {
        id: RxId,
        spec: RxSpec,
        decoder: Option<String>,
    },
    /// Also ends a replay, even with the same settings as before.
    Change {
        id: RxId,
        spec: RxSpec,
    },
    Close {
        id: RxId,
    },
    /// Which part of the band to draw, and how many columns.
    View {
        low_hz: f64,
        high_hz: f64,
        columns: u16,
    },
    /// Move this listener's playhead. 0 is live. Affects nobody else.
    Seek {
        seconds_ago: f32,
    },
    Pause {
        on: bool,
    },
    /// Replay the last seconds of one receiver, then catch up.
    Again {
        id: RxId,
        seconds: f32,
    },
    /// Opens at once when a radio is there already or one is free. Otherwise the
    /// owner and helpers move it, and visitors do too if the owner lets anyone
    /// change the band. If not, the listeners of that radio vote. Helpers ask as
    /// well while it is on a band only for the owner.
    AskBand {
        band: String,
    },
    Vote {
        ask: u32,
        yes: bool,
    },
    Search {
        query: String,
    },
    /// Something for everyone who listens, under whatever name they like.
    Say {
        name: String,
        text: String,
    },
    /// Take a line away. Only for the owner and helpers.
    Unsay {
        line: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Welcome {
        protocol: u16,
        /// Which build of the page this server carries. A page that sees it change is old.
        page: String,
        role: Role,
        station: String,
        bands: Vec<Band>,
        band: String,
        epoch: Epoch,
        max_receivers: u8,
        /// How far back the time machine reaches right now.
        history_s: u32,
        listeners: u32,
        /// Parts of the page to show that not every station has: "search", "world",
        /// "captions", "digital", "chat", "gallery", "open_bands", "helper" for a
        /// helper, and "without:KIND" for each kind of digital voice that can't be
        /// heard here.
        features: Vec<String>,
        /// Text decoders this listener may open, including those that can't run here.
        decoders: Vec<DecoderOffer>,
    },
    /// The parts to show are others now, such as when the owner switches the chat
    /// off. A page that doesn't know this goes on with those of its welcome.
    Features {
        features: Vec<String>,
    },
    /// The bands this listener can choose have changed, or which of them are on.
    Bands {
        bands: Vec<Band>,
    },
    /// This listener is on another band now, because their radio moved or because
    /// they went to another one. Receivers outside the new band are paused, not lost.
    BandChanged {
        band: String,
        epoch: Epoch,
        by: String,
    },
    /// Receiver is running. `audio` names the stream in audio frames. Sent again
    /// with a new stream when a change alters the audio rate.
    Opened {
        id: RxId,
        audio: u32,
        audio_rate: u32,
    },
    /// The receiver is gone, or `Open` was refused.
    Closed {
        id: RxId,
        why: String,
    },
    /// Where the other listeners on this band are, when that changes.
    Tuned {
        spots: Vec<TunedSpot>,
    },
    /// How strong each running receiver's signal is, a few times a second.
    Levels {
        levels: Vec<Level>,
    },
    /// What the server can see on the band, refreshed about once a second.
    Signals {
        at: At,
        signals: Vec<Signal>,
    },
    /// Already filtered for this listener's role. `id` is empty for background decoding.
    Decoded {
        id: Option<RxId>,
        item: Decoded,
    },
    /// Messages from before this listener came, oldest first.
    Earlier {
        items: Vec<Decoded>,
    },
    /// Why a voice receiver gets no captions.
    NoCaptions {
        id: RxId,
        why: String,
    },
    /// Voice activity per ten seconds, 0 to 255, oldest first, for the timeline.
    Activity {
        from: At,
        step_samples: u32,
        levels: Vec<u8>,
    },
    /// How far back the time machine reaches now. Comes every second whatever
    /// else happens, so a longer silence means the connection is dead.
    History {
        seconds: u32,
    },
    Results {
        query: String,
        hits: Vec<Decoded>,
    },
    BandAsked {
        ask: u32,
        band: String,
        by: String,
        seconds: u8,
    },
    BandAnswer {
        ask: u32,
        moved: bool,
        yes: u32,
        no: u32,
    },
    Listeners {
        count: u32,
    },
    /// What listeners wrote. The latest lines on arrival, then each new one.
    Said {
        lines: Vec<ChatLine>,
    },
    Unsaid {
        line: u32,
    },
    Playhead {
        at: At,
        live: bool,
        paused: bool,
    },
    Error {
        about: Option<RxId>,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLine {
    pub id: u32,
    pub name: String,
    pub text: String,
    pub at_ms: u64,
    /// Really written by the owner, whatever the name says.
    pub owner: bool,
}

/// A text decoder for the Modes window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecoderOffer {
    pub id: String,
    pub name: String,
    pub about: String,
    /// Where it is commonly used, as dial frequencies in hertz.
    pub usual: Vec<f64>,
    /// Why it can't be used on this station, if it can't.
    pub unavailable: Option<String>,
}

/// People listening to the same thing. Says nothing about who they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunedSpot {
    pub freq_hz: f64,
    pub mode: Mode,
    /// The text decoder they opened, if any.
    pub decoder: Option<String>,
    pub count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub id: RxId,
    /// Strength in the passband above the noise, in dB.
    pub snr_db: f32,
    /// Someone is transmitting, by the same measure that silences quiet gaps.
    pub active: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Mode;

    #[test]
    fn messages_look_the_way_the_browser_expects() {
        let m = ClientMsg::Open { id: 3, spec: RxSpec::new(3_909_000.0, Mode::Lsb), decoder: None };
        let j = serde_json::to_value(&m).expect("serializes");
        assert_eq!(j["type"], "open");
        assert_eq!(j["spec"]["mode"], "lsb");
        assert_eq!(serde_json::from_value::<ClientMsg>(j).expect("parses"), m);
    }

    #[test]
    fn unknown_fields_and_types_are_refused() {
        assert!(serde_json::from_str::<ClientMsg>(r#"{"type":"hello","protocol":1,"role":"owner"}"#).is_err());
        assert!(serde_json::from_str::<ClientMsg>(r#"{"type":"format_disk"}"#).is_err());
    }
}
