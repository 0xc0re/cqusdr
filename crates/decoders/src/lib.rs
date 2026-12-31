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
mod held;
mod hell;
mod history;
pub mod host;
mod morse;
mod mt63;
mod multitone;
mod olivia;
mod outside;
mod packet;
mod picture;
mod psk;
mod rds;
pub mod recorder;
mod rsid;
mod rtty;
mod skim;
mod speech;
#[cfg(test)]
mod testkit;
mod text;
mod throb;
mod tones;
pub mod voice;
mod wsjt;

pub use host::{Health, ProcessDecoder, RawLines, fails, health, use_folder};
pub use outside::aprs_packet;
pub use speech::{
    Given as GivenSpeech, Named as NamedSpeech, give_server as give_speech_server, given_server as given_speech_server,
    set_server as set_speech_server, try_named as try_named_speech_server, try_server as try_speech_server,
};
pub use wsjt::Programs;

use cq_proto::{Decoder, DecoderInfo, Epoch, Input, Mode, privacy::Topic};
use olivia::{Kind as Blocks, Olivia};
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
static PSK125: DecoderInfo = text_mode("psk125", "PSK125", "Like PSK31 but four times as fast");
static QPSK31: DecoderInfo = text_mode("qpsk31", "QPSK31", "PSK31 with error correction");
static QPSK63: DecoderInfo = text_mode("qpsk63", "QPSK63", "PSK63 with error correction");
static QPSK125: DecoderInfo = text_mode("qpsk125", "QPSK125", "PSK125 with error correction");
static RTTY: DecoderInfo =
    text_mode("rtty", "RTTY", "Radio teletype as amateurs send it, 45 baud with tones 170 Hz apart");
static RTTY450: DecoderInfo = text_mode("rtty450", "RTTY 450", "Radio teletype, 50 baud with tones 450 Hz apart");
static RTTY85: DecoderInfo = text_mode("rtty85", "RTTY 85", "Radio teletype, 50 baud with tones 85 Hz apart");
const fn olivia(id: &'static str, name: &'static str) -> DecoderInfo {
    text_mode(id, name, "Typed conversations that stay readable below the noise: tones/width in Hz")
}

const fn contestia(id: &'static str, name: &'static str) -> DecoderInfo {
    text_mode(id, name, "Like Olivia but twice as fast and in capitals: tones/width in Hz")
}

static OLIVIA8_250: DecoderInfo = olivia("olivia8_250", "Olivia 8/250");
static OLIVIA8_500: DecoderInfo = olivia("olivia8_500", "Olivia 8/500");
static OLIVIA16_500: DecoderInfo = olivia("olivia16_500", "Olivia 16/500");
static OLIVIA16_1000: DecoderInfo = olivia("olivia16_1000", "Olivia 16/1000");
static OLIVIA32_1000: DecoderInfo = olivia("olivia32_1000", "Olivia 32/1000");
static CONTESTIA8_250: DecoderInfo = contestia("contestia8_250", "Contestia 8/250");
static CONTESTIA8_500: DecoderInfo = contestia("contestia8_500", "Contestia 8/500");
static CONTESTIA16_500: DecoderInfo = contestia("contestia16_500", "Contestia 16/500");
static CONTESTIA16_1000: DecoderInfo = contestia("contestia16_1000", "Contestia 16/1000");
static CONTESTIA32_1000: DecoderInfo = contestia("contestia32_1000", "Contestia 32/1000");
/// Hears a whole piece of a band, so it is tuned like FT8.
static RSID: DecoderInfo =
    slot_mode("rsid", "RSID", "Short bursts that say which mode follows and where", 100.0, 3000.0);
static MFSK16: DecoderInfo =
    text_mode("mfsk16", "MFSK16", "Typed conversations with 16 tones and error correction, for long distances");
static MFSK32: DecoderInfo =
    text_mode("mfsk32", "MFSK32", "Like MFSK16 but twice as fast, also used by Shortwave Radiogram");
static DOMINOEX8: DecoderInfo = text_mode("dominoex8", "DominoEX 8", "Like DominoEX 11 but slower, with wider steps");
static DOMINOEX11: DecoderInfo =
    text_mode("dominoex11", "DominoEX 11", "Typed conversations with 18 tones, forgiving of drift and echoes");
static DOMINOEX16: DecoderInfo = text_mode("dominoex16", "DominoEX 16", "Like DominoEX 11 but faster");
static DOMINOEX22: DecoderInfo = text_mode("dominoex22", "DominoEX 22", "Like DominoEX 11 but twice as fast");
static THOR16: DecoderInfo = text_mode("thor16", "THOR 16", "Like DominoEX 16, with error correction");
const fn mt63(id: &'static str, name: &'static str) -> DecoderInfo {
    text_mode(
        id,
        name,
        "Typed text on 64 carriers that survives fading and gaps: width in Hz, short or long interleave",
    )
}

const fn throb(id: &'static str, name: &'static str) -> DecoderInfo {
    text_mode(id, name, "Slow typed conversations in tones that swell and fade: characters per second")
}

static MT63_500: DecoderInfo = mt63("mt63_500", "MT63-500");
static MT63_1000: DecoderInfo = mt63("mt63_1000", "MT63-1000");
static MT63_2000: DecoderInfo = mt63("mt63_2000", "MT63-2000");
static THROB1: DecoderInfo = throb("throb1", "Throb 1");
static THROB2: DecoderInfo = throb("throb2", "Throb 2");
static THROB4: DecoderInfo = throb("throb4", "Throb 4");
static THROBX1: DecoderInfo = throb("throbx1", "ThrobX 1");
static THROBX2: DecoderInfo = throb("throbx2", "ThrobX 2");
static THROBX4: DecoderInfo = throb("throbx4", "ThrobX 4");
static HELLFELD: DecoderInfo = text_mode("hellfeld", "Feld Hell", "Letters sent as a picture and read by eye");
static HELLFM105: DecoderInfo = text_mode("hellfm105", "FM Hell 105", "Like Feld Hell in two tones 55 Hz apart");
static HELLFM245: DecoderInfo = text_mode("hellfm245", "FM Hell 245", "Like Feld Hell in two tones 122.5 Hz apart");
static HELL80: DecoderInfo = text_mode("hell80", "Hell 80", "Like Feld Hell, twice as fast, in two tones 300 Hz apart");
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
static PSKSKIM: DecoderInfo = skimmer("pskskim", "PSK31, all at once", "Every PSK31 signal within 4 kHz, side by side");
static PSK63SKIM: DecoderInfo =
    skimmer("psk63skim", "PSK63, all at once", "Every PSK63 signal within 4 kHz, side by side");

static OWN: [&DecoderInfo; 68] = [
    &PSK31,
    &PSK63,
    &PSK125,
    &QPSK31,
    &QPSK63,
    &QPSK125,
    &PSKSKIM,
    &PSK63SKIM,
    &RTTY,
    &RTTY450,
    &RTTY85,
    &MFSK16,
    &MFSK32,
    &DOMINOEX8,
    &DOMINOEX11,
    &DOMINOEX16,
    &DOMINOEX22,
    &THOR16,
    &MT63_500,
    &MT63_1000,
    &MT63_2000,
    &THROB1,
    &THROB2,
    &THROB4,
    &THROBX1,
    &THROBX2,
    &THROBX4,
    &HELLFELD,
    &HELLFM105,
    &HELLFM245,
    &HELL80,
    &OLIVIA8_250,
    &OLIVIA8_500,
    &OLIVIA16_500,
    &OLIVIA16_1000,
    &OLIVIA32_1000,
    &CONTESTIA8_250,
    &CONTESTIA8_500,
    &CONTESTIA16_500,
    &CONTESTIA16_1000,
    &CONTESTIA32_1000,
    &RSID,
    &MORSE,
    &CWSKIM,
    &RTTYSKIM,
    &FT8,
    &FT4,
    &WSPR,
    &JT65,
    &JT9,
    &FST4,
    &FST4W,
    &Q65,
    &SSTV,
    &FAX,
    &NAVTEX,
    &SITORB,
    &DSC,
    &TONES,
    &JS8,
    &ALERTS,
    &APRS,
    &PACKET,
    &AIS,
    &RDS,
    &ACARS,
    &ADSB,
    &CAPTIONS,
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

/// The program that does its work, by the name it is looked for. None for those that are
/// written here, and for captions, which a server writes.
pub fn program_of(id: &str) -> Option<String> {
    match outside(id) {
        Some(outside) => Some(outside.program.into()),
        None => kind(id).map(|k| k.name(&programs()).display().to_string()),
    }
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

const MORSE_KIND: skim::Kind = skim::Kind {
    engine: || Box::new(morse::Morse::new(35.0)),
    reach_hz: 10_000.0,
    factor: 48,
    baud: 0.0,
    half_shift_hz: 0.0,
    cutoff_hz: 250.0,
    own_hz: 35.0,
    steady_hz: 1.0,
};
const RTTY_KIND: skim::Kind = skim::Kind {
    engine: || Box::new(Rtty::new(HAM_RTTY)),
    half_shift_hz: 85.0,
    cutoff_hz: 165.0,
    own_hz: 25.5,
    steady_hz: f32::INFINITY,
    ..MORSE_KIND
};
/// FT8 begins 2 kHz above the middle of where PSK is used.
const PSK31_KIND: skim::Kind = skim::Kind {
    engine: || Box::new(psk::Psk::new(31.25, 20.0)),
    reach_hz: 2000.0,
    factor: skim::RATE as usize / 500,
    baud: 31.25,
    cutoff_hz: 100.0,
    own_hz: 22.0,
    steady_hz: 3.0,
    ..MORSE_KIND
};
const PSK63_KIND: skim::Kind = skim::Kind {
    engine: || Box::new(psk::Psk::new(62.5, 30.0)),
    factor: skim::RATE as usize / 1000,
    baud: 62.5,
    cutoff_hz: 150.0,
    own_hz: 40.0,
    steady_hz: 5.0,
    ..PSK31_KIND
};

fn open(id: &str, freq_hz: f64, epoch: Option<Epoch>) -> Option<Box<dyn Decoder>> {
    let info = all().find(|info| info.id == id)?;
    let raw_rate = epoch.map(|e| e.rate);
    let psk = |baud: f32, reach_hz: f32, engine: fn(f32, f32) -> psk::Psk| {
        let factor = (RATE as f32 / baud) as usize / psk::PER_BIT;
        let engine = engine(baud, reach_hz);
        Box::new(TextDecoder::new(info, freq_hz, raw_rate, factor, baud + reach_hz + 10.0, engine))
    };
    let rtty = |baud: f32, shift_hz: f32, code: Code| {
        let settings = rtty::Settings { baud, shift_hz, reach_hz: 25.0, code };
        let factor = (RATE as f32 / rtty::RATE) as usize;
        let cutoff_hz = shift_hz / 2.0 + 80.0;
        Box::new(TextDecoder::new(info, freq_hz, raw_rate, factor, cutoff_hz, Rtty::new(settings)))
    };
    let skim = |kind: skim::Kind| Box::new(skim::Skimmer::new(info, freq_hz, raw_rate, kind));
    let olivia = |kind: Blocks, tones: usize, width_hz: f32| {
        let settings = olivia::Settings { kind, tones, width_hz };
        let factor = (RATE as f32 / settings.rate()) as usize;
        let cutoff_hz = width_hz / 2.0 + olivia::REACH_HZ + 20.0;
        Box::new(TextDecoder::new(info, freq_hz, raw_rate, factor, cutoff_hz, Olivia::new(settings)))
    };
    let multitone = |plan: multitone::Plan| {
        let engine = multitone::MultiTone::new(plan);
        Box::new(TextDecoder::new(info, freq_hz, raw_rate, plan.factor, plan.cutoff_hz(), engine))
    };
    let throb = |plan: throb::Plan| {
        Box::new(TextDecoder::new(info, freq_hz, raw_rate, throb::FACTOR, plan.cutoff_hz(), throb::Throb::new(plan)))
    };
    let mt63 = |width_hz: f32| {
        let factor = (RATE as f32 / mt63::Mt63::rate(width_hz)) as usize;
        let (cutoff_hz, engine) = (mt63::Mt63::cutoff_hz(width_hz), mt63::Mt63::new(width_hz));
        Box::new(TextDecoder::new(info, freq_hz, raw_rate, factor, cutoff_hz, engine))
    };
    let hell = |kind: hell::Kind| Box::new(hell::Hell::new(info, freq_hz, raw_rate, kind));
    Some(match id {
        "mt63_500" => mt63(500.0),
        "mt63_1000" => mt63(1000.0),
        "mt63_2000" => mt63(2000.0),
        "throb1" => throb(throb::THROB1),
        "throb2" => throb(throb::THROB2),
        "throb4" => throb(throb::THROB4),
        "throbx1" => throb(throb::THROBX1),
        "throbx2" => throb(throb::THROBX2),
        "throbx4" => throb(throb::THROBX4),
        "hellfeld" => hell(hell::FELD),
        "hellfm105" => hell(hell::FM105),
        "hellfm245" => hell(hell::FM245),
        "hell80" => hell(hell::HELL80),
        "qpsk31" => psk(31.25, 20.0, psk::Psk::quad),
        "qpsk63" => psk(62.5, 30.0, psk::Psk::quad),
        "qpsk125" => psk(125.0, 40.0, psk::Psk::quad),
        "mfsk16" => multitone(multitone::MFSK16),
        "mfsk32" => multitone(multitone::MFSK32),
        "dominoex8" => multitone(multitone::DOMINO8),
        "dominoex11" => multitone(multitone::DOMINO11),
        "dominoex16" => multitone(multitone::DOMINO16),
        "dominoex22" => multitone(multitone::DOMINO22),
        "thor16" => multitone(multitone::THOR16),
        "psk31" => psk(31.25, 20.0, psk::Psk::new),
        "psk63" => psk(62.5, 30.0, psk::Psk::new),
        "psk125" => psk(125.0, 40.0, psk::Psk::new),
        "rtty" => rtty(45.45, 170.0, Code::Baudot(Alphabet::Ham)),
        "rtty450" => rtty(50.0, 450.0, Code::Baudot(Alphabet::International)),
        "rtty85" => rtty(50.0, 85.0, Code::Baudot(Alphabet::International)),
        "olivia8_250" => olivia(Blocks::Olivia, 8, 250.0),
        "olivia8_500" => olivia(Blocks::Olivia, 8, 500.0),
        "olivia16_500" => olivia(Blocks::Olivia, 16, 500.0),
        "olivia16_1000" => olivia(Blocks::Olivia, 16, 1000.0),
        "olivia32_1000" => olivia(Blocks::Olivia, 32, 1000.0),
        "contestia8_250" => olivia(Blocks::Contestia, 8, 250.0),
        "contestia8_500" => olivia(Blocks::Contestia, 8, 500.0),
        "contestia16_500" => olivia(Blocks::Contestia, 16, 500.0),
        "contestia16_1000" => olivia(Blocks::Contestia, 16, 1000.0),
        "contestia32_1000" => olivia(Blocks::Contestia, 32, 1000.0),
        "rsid" => Box::new(rsid::Rsid::new(info, freq_hz, raw_rate)),
        "navtex" | "sitorb" => rtty(100.0, 170.0, Code::Twice(Meaning::Letters)),
        "dsc" => rtty(100.0, 170.0, Code::Twice(Meaning::Calls)),
        "morse" => {
            let factor = (RATE as f32 / morse::RATE) as usize;
            Box::new(TextDecoder::new(info, freq_hz, raw_rate, factor, 250.0, morse::Morse::new(150.0)))
        }
        "cwskim" => skim(MORSE_KIND),
        "rttyskim" => skim(RTTY_KIND),
        "pskskim" => skim(PSK31_KIND),
        "psk63skim" => skim(PSK63_KIND),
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
