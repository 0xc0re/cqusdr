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

/// The station itself among the places of [`ServerMsg::Elsewhere`]. No place on the
/// owner's list can have this id.
pub const OURS: &str = "ours";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClientMsg {
    /// First message. The owner's session comes from a cookie, never from here.
    Hello {
        protocol: u16,
    },
    Open {
        id: RxId,
        spec: RxSpec,
        #[cfg_attr(feature = "types", ts(optional = nullable))]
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
        #[cfg_attr(feature = "types", ts(as = "crate::types::Hz"))]
        low_hz: f64,
        #[cfg_attr(feature = "types", ts(as = "crate::types::Hz"))]
        high_hz: f64,
        columns: u16,
    },
    /// Fine traces of these places, for the rows in Conversations, at this listener's playhead.
    /// Each one takes the place of the last, and none ends it. The answer is frames of
    /// [`crate::frame::Kind::Trace`] with this `serial`.
    Traces {
        serial: u32,
        /// At most [`MOST_TRACES`].
        spots: Vec<TraceSpot>,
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
    /// well while it is on a band only for the owner, or without the right to move it.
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
    /// Take a line away. Only for the owner, and helpers who have the right to.
    Unsay {
        line: u32,
    },
    /// Hear one receiver from other places as well. Only for those whose features have
    /// "elsewhere". Sent again to change something: another `play` or `only` goes on with
    /// the connections there are, and only places that are new are connected to.
    Elsewhere {
        id: RxId,
        /// Ids from the owner's list, never addresses. None ends it.
        places: Vec<String>,
        play: Play,
        /// Hear just this one for now, [`OURS`] or one of `places`, whatever `play` says.
        #[serde(default)]
        #[cfg_attr(feature = "types", ts(optional = nullable))]
        only: Option<String>,
        /// Someone pressed "Still listening", so the time until it ends by itself starts
        /// again. A page never says this on its own.
        #[serde(default)]
        #[cfg_attr(feature = "types", ts(optional = nullable))]
        still_here: bool,
    },
}

/// As many as [`ClientMsg::Traces`] may ask for at once.
pub const MOST_TRACES: usize = 32;

/// One place to draw a trace of.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(deny_unknown_fields)]
pub struct TraceSpot {
    /// The middle of it.
    #[cfg_attr(feature = "types", ts(as = "crate::types::Hz"))]
    pub freq_hz: f64,
    /// All of it, from edge to edge: 50 to 4000.
    #[cfg_attr(feature = "types", ts(as = "crate::types::Hz"))]
    pub width_hz: f32,
}

/// What to make of a receiver's sound from several places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Play {
    /// Ours on the left and the clearest other place on the right.
    Beside,
    /// Whichever is clearest at the moment.
    #[default]
    Best,
    /// All that are clear enough, lined up and put together.
    Blend,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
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
        /// helper, "may:band", "may:chat", "may:bookmarks" and "may:listeners" for what a
        /// helper may do, "elsewhere" on a station that can listen from other places, for the owner
        /// and for visitors if the owner lets them, and "without:KIND" for each kind of digital voice that can't be
        /// heard here.
        features: Vec<String>,
        /// Text decoders this listener may open, including those that can't run here.
        decoders: Vec<DecoderOffer>,
    },
    /// The parts to show are others now, such as when the owner switches the chat
    /// off, or gives a helper a right or takes it away. A page that doesn't know this goes on with those of its welcome.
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
    /// How listening from elsewhere goes for one receiver. Comes on every change, and at
    /// most twice a second.
    Elsewhere {
        id: RxId,
        /// None when it is off, or has just ended.
        play: Option<Play>,
        /// The one place that is heard for now, as asked for.
        only: Option<String>,
        /// Why it ended, or why something else is heard than was asked for.
        why: Option<String>,
        /// How long the sound is held back so that all places can be lined up. It is this
        /// much behind the playhead without being a replay.
        late_ms: u32,
        /// It ends in this many seconds unless someone says that they are still there.
        /// None while that is a long time off.
        ends_in_s: Option<u32>,
        /// Ours first, then in the order they were asked for. Empty when it is off.
        places: Vec<PlaceNow>,
    },
    Error {
        about: Option<RxId>,
        message: String,
    },
}

/// One place in [`ServerMsg::Elsewhere`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct PlaceNow {
    /// [`OURS`], or its id on the owner's list.
    pub id: String,
    /// What the owner calls it.
    pub name: String,
    pub state: PlaceState,
    /// More about the state, in words for the listener. May quote the other site.
    pub why: Option<String>,
    /// How far speech stands above the noise, in dB, by the same measure for all places.
    /// None until somebody spoke.
    pub clear_db: Option<f32>,
    /// Its part of what is heard now, from 0 to 1.
    pub share: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum PlaceState {
    Connecting,
    /// Its sound comes, but nothing has shown yet how late it is. That takes someone who
    /// is heard at both places.
    LiningUp,
    /// Lined up with ours. Ours always is.
    Ready,
    /// It works, but what it receives now doesn't have our frequency. We left.
    OtherBand,
    /// It has no room for one more. We don't ask again by ourselves.
    Busy,
    /// It doesn't want us, or may not be asked. We don't ask again by ourselves.
    Refused,
    /// We leave it alone for a while before asking, or asking again. `why` says how long.
    Waiting,
    /// It can't be reached, or the connection ended.
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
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
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct DecoderOffer {
    pub id: String,
    pub name: String,
    pub about: String,
    /// Where it is commonly used, as dial frequencies in hertz.
    #[cfg_attr(feature = "types", ts(as = "Vec<crate::types::Hz>"))]
    pub usual: Vec<f64>,
    /// Why it can't be used on this station, if it can't.
    pub unavailable: Option<String>,
}

/// People listening to the same thing. Says nothing about who they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
pub struct TunedSpot {
    #[cfg_attr(feature = "types", ts(as = "crate::types::Hz"))]
    pub freq_hz: f64,
    pub mode: Mode,
    /// The text decoder they opened, if any.
    pub decoder: Option<String>,
    pub count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "types", derive(ts_rs::TS))]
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

    #[test]
    fn asking_for_other_places_survives_the_trip() {
        let whole = ClientMsg::Elsewhere {
            id: 2,
            places: vec!["hill".into(), "coast".into()],
            play: Play::Blend,
            only: Some(OURS.into()),
            still_here: true,
        };
        let text = serde_json::to_string(&whole).expect("serializes");
        assert_eq!(serde_json::from_str::<ClientMsg>(&text).expect("parses"), whole);
        // The least a page has to say.
        let least = r#"{"type":"elsewhere","id":2,"places":[],"play":"best"}"#;
        let off = ClientMsg::Elsewhere { id: 2, places: vec![], play: Play::Best, only: None, still_here: false };
        assert_eq!(serde_json::from_str::<ClientMsg>(least).expect("parses"), off);
        for bad in [
            r#"{"type":"elsewhere","id":2,"places":[],"play":"loudest"}"#,
            r#"{"type":"elsewhere","id":2,"places":"hill","play":"best"}"#,
            r#"{"type":"elsewhere","id":2,"places":[],"play":"best","host":"receiver.example"}"#,
        ] {
            assert!(serde_json::from_str::<ClientMsg>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn how_other_places_do_survives_the_trip() {
        use PlaceState::*;
        let states = [Connecting, LiningUp, Ready, OtherBand, Busy, Refused, Waiting, Gone];
        let place = |state| PlaceNow {
            id: "hill".into(),
            name: "The hill".into(),
            state,
            why: Some("It is on another band now.".into()),
            clear_db: None,
            share: 0.0,
        };
        let message = ServerMsg::Elsewhere {
            id: 2,
            play: Some(Play::Beside),
            only: None,
            why: None,
            late_ms: 1800,
            ends_in_s: Some(300),
            places: states.map(place).into(),
        };
        let json = serde_json::to_value(&message).expect("serializes");
        assert_eq!((&json["type"], &json["play"]), (&"elsewhere".into(), &"beside".into()));
        let named: Vec<_> = json["places"].as_array().expect("a list").iter().map(|p| p["state"].clone()).collect();
        let names = ["connecting", "lining_up", "ready", "other_band", "busy", "refused", "waiting", "gone"];
        assert_eq!(named, names);
        assert_eq!(serde_json::from_value::<ServerMsg>(json).expect("parses"), message);
    }
}
