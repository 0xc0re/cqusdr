//! Text decoders, and the host for outside decoder programs.
//!
//! ```
//! use cq_decoders::{create, registry, unavailable};
//!
//! for info in registry() {
//!     println!("{}: {:?}, {:?}", info.name, info.input, unavailable(info.id));
//! }
//! let decoder = create("psk31", 14_070_150.0).expect("always there");
//! assert_eq!(decoder.info().id, "psk31");
//! ```
//!
//! The text modes want raw signal ([`Input::Iq`]) centered on the signal
//! itself: the middle between the two tones for RTTY. FT8, FT4 and WSPR want
//! upper sideband audio, with the usual dial frequency as the tuned frequency.

mod acars;
mod aircraft;
mod ais;
mod alerts;
mod clock;
pub mod dab;
mod filter;
mod history;
pub mod host;
mod morse;
mod outside;
mod packet;
mod picture;
mod psk;
mod rds;
pub mod recorder;
mod rtty;
mod skim;
mod speech;
#[cfg(test)]
mod testkit;
mod text;
mod tones;
pub mod voice;
mod wsjt;

pub use host::{Health, ProcessDecoder, RawLines, fails, health, use_folder};
pub use outside::aprs_packet;
pub use speech::{
    Given as GivenSpeech, Named as NamedSpeech, give_server as give_speech_server, given_server as given_speech_server,
    set_server as set_speech_server,
};
pub use wsjt::Programs;

use cq_proto::{Decoder, DecoderInfo, Epoch, Input, Mode, privacy::Topic};
use rtty::{Alphabet, Code, Meaning, Rtty};
use std::sync::{PoisonError, RwLock};
use text::TextDecoder;
use wsjt::Kind;

/// Samples per second for the text modes and pictures. Others have a rate of their own.
const RATE: u32 = 12_000;

const fn text_mode(id: &'static str, name: &'static str, about: &'static str) -> DecoderInfo {
    DecoderInfo { id, name, about, topic: Topic::HamContact, input: Input::Iq { rate: RATE } }
}

const fn slot_mode(
    id: &'static str,
    name: &'static str,
    about: &'static str,
    low_hz: f32,
    high_hz: f32,
) -> DecoderInfo {
    let input = Input::Audio { mode: Mode::Usb, rate: RATE, low_hz, high_hz };
    DecoderInfo { id, name, about, topic: Topic::HamContact, input }
}

static PSK31: DecoderInfo =
    text_mode("psk31", "PSK31", "Typed conversations between amateurs, in a very narrow signal");
static PSK63: DecoderInfo = text_mode("psk63", "PSK63", "Like PSK31 but twice as fast");
static RTTY: DecoderInfo =
    text_mode("rtty", "RTTY", "Radio teletype as amateurs send it, 45 baud with tones 170 Hz apart");
static RTTY450: DecoderInfo = text_mode("rtty450", "RTTY 450", "Radio teletype, 50 baud with tones 450 Hz apart");
static RTTY85: DecoderInfo = text_mode("rtty85", "RTTY 85", "Radio teletype, 50 baud with tones 85 Hz apart");
static MORSE: DecoderInfo = text_mode("morse", "Morse", "Morse code, 5 to 45 words per minute");
static FT8: DecoderInfo = slot_mode(
    "ft8",
    "FT8",
    "Short automatic messages every 15 seconds, readable far below the noise",
    100.0,
    wsjt::JT9_HIGH_HZ,
);
static FT4: DecoderInfo =
    slot_mode("ft4", "FT4", "Like FT8 but twice as fast, used in contests", 100.0, wsjt::JT9_HIGH_HZ);
static WSPR: DecoderInfo =
    slot_mode("wspr", "WSPR", "Tiny beacons that show how far weak signals reach", 1300.0, 1700.0);

static JT65: DecoderInfo =
    slot_mode("jt65", "JT65", "Slow contacts over the longest distances", 100.0, wsjt::JT9_HIGH_HZ);
static JT9: DecoderInfo = slot_mode("jt9", "JT9", "Like JT65 in a tenth of the space", 100.0, wsjt::JT9_HIGH_HZ);
static FST4: DecoderInfo = slot_mode("fst4", "FST4", "Slow contacts on the lowest bands", 100.0, wsjt::JT9_HIGH_HZ);
static FST4W: DecoderInfo = slot_mode("fst4w", "FST4W", "Tiny beacons on the lowest bands", 1200.0, 1800.0);
static Q65: DecoderInfo =
    slot_mode("q65", "Q65", "Contacts by way of the moon and scattered signals", 100.0, wsjt::JT9_HIGH_HZ);

/// Listens to a voice receiver, so whoever opens it puts the receiver's own
/// mode and filter in place of these.
static CAPTIONS: DecoderInfo = DecoderInfo {
    id: "captions",
    name: "Captions",
    about: "What a voice says, written down on this machine",
    topic: Topic::PrivateSpeech,
    input: Input::Audio { mode: Mode::Usb, rate: speech::RATE, low_hz: 100.0, high_hz: 2800.0 },
};

static SSTV: DecoderInfo = text_mode("sstv", "SSTV", "Photos that amateurs send each other, line by line");
static FAX: DecoderInfo = DecoderInfo {
    id: "fax",
    name: "Weather fax",
    about: "Weather charts for ships, line by line",
    topic: Topic::PublicService,
    input: Input::Iq { rate: RATE },
};

const fn at_sea(id: &'static str, name: &'static str, about: &'static str) -> DecoderInfo {
    DecoderInfo { id, name, about, topic: Topic::PublicService, input: Input::Iq { rate: RATE } }
}

static NAVTEX: DecoderInfo = at_sea("navtex", "NAVTEX", "Warnings and weather for ships near the coast");
static SITORB: DecoderInfo = at_sea("sitorb", "SITOR-B", "The same kind of teletype on other frequencies");
static DSC: DecoderInfo = at_sea("dsc", "DSC", "Ships and coast stations calling each other");
static TONES: DecoderInfo = DecoderInfo {
    id: "tones",
    name: "Tone calls",
    about: "Tones that call one radio (ZVEI, CCIR, EEA), and telephone keys",
    topic: Topic::Neighborhood,
    input: Input::Audio { mode: Mode::Fm, rate: tones::RATE, low_hz: -6000.0, high_hz: 6000.0 },
};
static JS8: DecoderInfo = slot_mode("js8", "JS8", "Typed conversations as robust as FT8", 100.0, wsjt::JT9_HIGH_HZ);
static ALERTS: DecoderInfo = DecoderInfo {
    id: "alerts",
    name: "Alerts",
    about: "Storm and emergency warnings from weather radio",
    topic: Topic::PublicService,
    input: Input::Audio { mode: Mode::Fm, rate: alerts::RATE, low_hz: -6000.0, high_hz: 6000.0 },
};

const fn packets(id: &'static str, name: &'static str, about: &'static str, input: Input) -> DecoderInfo {
    DecoderInfo { id, name, about, topic: Topic::PositionReport, input }
}

static APRS: DecoderInfo = packets(
    "aprs",
    "APRS",
    "Places, weather and short messages from amateurs",
    Input::Audio { mode: Mode::Fm, rate: packet::RATE, low_hz: -6500.0, high_hz: 6500.0 },
);
static PACKET: DecoderInfo = packets(
    "packet",
    "Packet",
    "The same on shortwave, much slower",
    Input::Audio { mode: Mode::Usb, rate: packet::RATE, low_hz: 1000.0, high_hz: 2400.0 },
);

static AIS: DecoderInfo =
    packets("ais", "Ships", "Where ships are, how fast and where to", Input::Iq { rate: ais::RATE });
static RDS: DecoderInfo = DecoderInfo {
    id: "rds",
    name: "Station names",
    about: "What an FM station calls itself and what it is playing",
    topic: Topic::PublicService,
    input: Input::Iq { rate: rds::RATE },
};
static ACARS: DecoderInfo = DecoderInfo {
    id: "acars",
    name: "ACARS",
    about: "Short messages between airliners and their company",
    topic: Topic::Aircraft,
    input: Input::Audio { mode: Mode::Am, rate: acars::RATE, low_hz: -5000.0, high_hz: 5000.0 },
};
static ADSB: DecoderInfo = DecoderInfo {
    id: "adsb",
    name: "ADS-B",
    about: "Where aircraft are, how high and how fast",
    topic: Topic::Aircraft,
    input: Input::Iq { rate: aircraft::RATE },
};

const fn skimmer(id: &'static str, name: &'static str, about: &'static str) -> DecoderInfo {
    DecoderInfo { id, name, about, topic: Topic::HamContact, input: Input::Iq { rate: skim::RATE } }
}

static CWSKIM: DecoderInfo = skimmer("cwskim", "Morse, all at once", "Every Morse signal within 20 kHz, side by side");
static RTTYSKIM: DecoderInfo =
    skimmer("rttyskim", "RTTY, all at once", "Every teletype signal within 20 kHz, side by side");

static OWN: [&DecoderInfo; 31] = [
    &PSK31, &PSK63, &RTTY, &RTTY450, &RTTY85, &MORSE, &CWSKIM, &RTTYSKIM, &FT8, &FT4, &WSPR, &JT65, &JT9, &FST4,
    &FST4W, &Q65, &SSTV, &FAX, &NAVTEX, &SITORB, &DSC, &TONES, &JS8, &ALERTS, &APRS, &PACKET, &AIS, &RDS, &ACARS,
    &ADSB, &CAPTIONS,
];

fn all() -> impl Iterator<Item = &'static DecoderInfo> {
    OWN.into_iter().chain(outside::ALL.iter().map(|o| &o.info))
}

fn outside(id: &str) -> Option<&'static outside::Outside> {
    outside::ALL.iter().find(|o| o.info.id == id)
}

static PROGRAMS: RwLock<Option<Programs>> = RwLock::new(None);

/// Say where the outside programs are. Decoders already running keep theirs.
pub fn set_programs(programs: Programs) {
    *PROGRAMS.write().unwrap_or_else(PoisonError::into_inner) = Some(programs);
}

fn programs() -> Programs {
    PROGRAMS.read().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default()
}

/// Every decoder there is, including those whose program is missing here.
pub fn registry() -> Vec<DecoderInfo> {
    all().cloned().collect()
}

fn kind(id: &str) -> Option<Kind> {
    match id {
        "ft8" => Some(Kind::Ft8),
        "ft4" => Some(Kind::Ft4),
        "wspr" => Some(Kind::Wspr),
        "jt65" => Some(Kind::Jt65),
        "jt9" => Some(Kind::Jt9),
        "fst4" => Some(Kind::Fst4),
        "fst4w" => Some(Kind::Fst4w),
        "q65" => Some(Kind::Q65),
        "js8" => Some(Kind::Js8),
        _ => None,
    }
}

/// Whether it keeps a program running for as long as it is open, which then
/// needs a moment to end.
pub fn keeps_program(id: &str) -> bool {
    outside(id).is_some()
}

/// Why a decoder cannot be used here, in words for the listener. None when it can.
pub fn unavailable(id: &str) -> Option<String> {
    if !all().any(|info| info.id == id) {
        return Some(format!("there is no decoder called {id}"));
    }
    if id == CAPTIONS.id {
        return speech::unavailable();
    }
    if let Some(outside) = outside(id) {
        return outside.program().err();
    }
    kind(id)?.program(&programs()).err()
}

/// A decoder for a live signal. None when there is no such decoder or its
/// program is missing; [`unavailable`] tells which.
///
/// FT8, FT4 and WSPR then take the time from the wall clock at the first
/// samples. Use [`create_in`] when the epoch is known, and always for replays.
pub fn create(id: &str, freq_hz: f64) -> Option<Box<dyn Decoder>> {
    open(id, freq_hz, None)
}

/// The same, with exact times. When the band changes, make a new decoder.
pub fn create_in(id: &str, freq_hz: f64, epoch: Epoch) -> Option<Box<dyn Decoder>> {
    open(id, freq_hz, Some(epoch))
}

/// The same, and what an outside program prints also goes to `raw` as it is.
pub fn create_telling(id: &str, freq_hz: f64, epoch: Epoch, raw: RawLines) -> Option<Box<dyn Decoder>> {
    match outside(id) {
        Some(outside) => Some(Box::new(outside.open(freq_hz, Some(epoch)).ok()?.telling(raw))),
        None if [APRS.id, PACKET.id].contains(&id) => {
            let info = if id == APRS.id { &APRS } else { &PACKET };
            Some(Box::new(packet::Packets::new(info, freq_hz, Some(epoch.rate)).telling(raw)))
        }
        None if id == ADSB.id => Some(Box::new(aircraft::Aircraft::new(&ADSB, freq_hz, Some(epoch.rate)).telling(raw))),
        None => create_in(id, freq_hz, epoch),
    }
}

const HAM_RTTY: rtty::Settings =
    rtty::Settings { baud: 45.45, shift_hz: 170.0, reach_hz: 25.0, code: Code::Baudot(Alphabet::Ham) };

fn open(id: &str, freq_hz: f64, epoch: Option<Epoch>) -> Option<Box<dyn Decoder>> {
    let info = all().find(|info| info.id == id)?;
    let raw_rate = epoch.map(|e| e.rate);
    let psk = |baud: f32, reach_hz: f32| {
        let factor = (RATE as f32 / baud) as usize / psk::PER_BIT;
        let engine = psk::Psk::new(baud, reach_hz);
        Box::new(TextDecoder::new(info, freq_hz, raw_rate, factor, baud + reach_hz + 10.0, engine))
    };
    let rtty = |baud: f32, shift_hz: f32, code: Code| {
        let settings = rtty::Settings { baud, shift_hz, reach_hz: 25.0, code };
        let factor = (RATE as f32 / rtty::RATE) as usize;
        let cutoff_hz = shift_hz / 2.0 + 80.0;
        Box::new(TextDecoder::new(info, freq_hz, raw_rate, factor, cutoff_hz, Rtty::new(settings)))
    };
    Some(match id {
        "psk31" => psk(31.25, 20.0),
        "psk63" => psk(62.5, 30.0),
        "rtty" => rtty(45.45, 170.0, Code::Baudot(Alphabet::Ham)),
        "rtty450" => rtty(50.0, 450.0, Code::Baudot(Alphabet::International)),
        "rtty85" => rtty(50.0, 85.0, Code::Baudot(Alphabet::International)),
        "navtex" | "sitorb" => rtty(100.0, 170.0, Code::Twice(Meaning::Letters)),
        "dsc" => rtty(100.0, 170.0, Code::Twice(Meaning::Calls)),
        "morse" => {
            let factor = (RATE as f32 / morse::RATE) as usize;
            Box::new(TextDecoder::new(info, freq_hz, raw_rate, factor, 250.0, morse::Morse::new(150.0)))
        }
        "cwskim" => {
            let engine = || Box::new(morse::Morse::new(35.0)) as Box<dyn text::Engine>;
            let kind = skim::Kind { engine, half_shift_hz: 0.0, cutoff_hz: 250.0, own_hz: 35.0, steady_hz: 1.0 };
            Box::new(skim::Skimmer::new(info, freq_hz, raw_rate, kind))
        }
        "rttyskim" => {
            let engine = || Box::new(Rtty::new(HAM_RTTY)) as Box<dyn text::Engine>;
            let kind =
                skim::Kind { engine, half_shift_hz: 85.0, cutoff_hz: 165.0, own_hz: 25.5, steady_hz: f32::INFINITY };
            Box::new(skim::Skimmer::new(info, freq_hz, raw_rate, kind))
        }
        "tones" => Box::new(tones::Tones::new(info, freq_hz, raw_rate)),
        "alerts" => Box::new(alerts::Alerts::new(info, freq_hz, raw_rate)),
        "acars" => Box::new(acars::Acars::new(info, freq_hz, raw_rate)),
        "aprs" | "packet" => Box::new(packet::Packets::new(info, freq_hz, raw_rate)),
        "ais" => Box::new(ais::Ships::new(info, freq_hz, raw_rate)),
        "rds" => Box::new(rds::Rds::new(info, freq_hz, raw_rate)),
        "adsb" => Box::new(aircraft::Aircraft::new(info, freq_hz, raw_rate)),
        "sstv" => Box::new(picture::PictureDecoder::new(info, freq_hz, raw_rate, picture::Sstv::default())),
        "fax" => Box::new(picture::PictureDecoder::new(info, freq_hz, raw_rate, picture::Fax::default())),
        "captions" => Box::new(speech::Captions::new(info, freq_hz, epoch?)?),
        _ => match outside(id).map_or_else(
            || kind(id).map(|k| k.open(info, freq_hz, epoch, &programs())),
            |o| Some(o.open(freq_hz, epoch)),
        )? {
            Ok(decoder) => Box::new(decoder),
            Err(why) => {
                tracing::warn!(decoder = id, "{why}");
                return None;
            }
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_decoder_opens_or_says_why() {
        for info in registry() {
            match create(info.id, 7_000_000.0) {
                Some(decoder) => assert_eq!(decoder.info(), &info),
                None => assert!(
                    unavailable(info.id).is_some_and(|why| why.contains("not installed") || why.contains("no speech")),
                    "{}",
                    info.id
                ),
            }
        }
        assert!(create("nonsense", 1.0).is_none());
        assert!(unavailable("nonsense").is_some());
        assert!(unavailable("morse").is_none());
    }
}
