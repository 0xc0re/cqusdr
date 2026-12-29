//! All that we say to a KiwiSDR, and what it says.

use super::super::{End, Limit, Refusal, Tuning, clean, line::NAME};
use cq_proto::Mode;
use std::{borrow::Cow, time::Duration};

pub const AUTH: &str = "SET auth t=kiwi p=";
pub const KEEPALIVE: &str = "SET keepalive";

/// More in one message are not looked at.
const MOST_WORDS: usize = 200;
/// Its frames have some 512.
const MOST_SAMPLES: usize = 4096;
/// Of a reason, in bytes on the line. Only 80 letters of it are shown.
const LONGEST_REASON: usize = 2000;

const TWO_CHANNELS: u8 = 0x08;
const COMPRESSED: u8 = 0x10;
const AFRESH: u8 = 0x20;
const LITTLE: u8 = 0x80;

/// Asks for sound, once it told its rate. The tuning is the last, since then it begins.
pub fn begin(audio_rate: f64, tuning: &Tuning) -> [String; 5] {
    [
        format!("SET AR OK in={audio_rate} out=44100"),
        format!("SET ident_user={NAME}"),
        "SET compression=0".into(),
        "SET agc=1 hang=0 thresh=-100 slope=6 decay=1000 manGain=50".into(),
        tune(tuning),
    ]
}

pub fn tune(tuning: &Tuning) -> String {
    let modulation = match tuning.mode {
        Mode::Lsb => "lsb",
        Mode::Am => "am",
        Mode::Sam => "sam",
        _ => "usb",
    };
    let [low, high] = [tuning.low_hz, tuning.high_hz].map(|hz| hz.round() as i32);
    format!("SET mod={modulation} low_cut={low} high_cut={high} freq={:.3}", tuning.freq_hz / 1000.0)
}

/// One frame.
#[derive(Debug, PartialEq)]
pub enum Said<'a> {
    Words(Cow<'a, str>),
    Sound(Piece<'a>),
    /// Sound in this form, that we didn't ask for.
    Unasked(&'static str),
    /// Of a kind that we don't use.
    Other,
    /// Nothing that a KiwiSDR sends.
    Odd,
}

/// A piece of sound.
#[derive(Debug, PartialEq)]
pub struct Piece<'a> {
    pub number: u32,
    /// It began anew before this.
    pub afresh: bool,
    little: bool,
    bytes: &'a [u8],
}

impl Piece<'_> {
    pub fn count(&self) -> usize {
        self.bytes.len() / 2
    }

    /// Full scale is 1.0.
    pub fn samples(&self) -> impl Iterator<Item = f32> {
        let read = if self.little { i16::from_le_bytes } else { i16::from_be_bytes };
        self.bytes.as_chunks::<2>().0.iter().map(move |two| f32::from(read(*two)) / 32768.0)
    }
}

/// Text and bytes look the same from here.
pub fn read(frame: &[u8]) -> Said<'_> {
    match frame {
        [b'M', b'S', b'G', b' ', words @ ..] => Said::Words(String::from_utf8_lossy(words)),
        [b'S', b'N', b'D', flags, a, b, c, d, _, _, bytes @ ..] => {
            if flags & (TWO_CHANNELS | COMPRESSED) != 0 {
                return Said::Unasked(if flags & COMPRESSED != 0 { "compressed" } else { "two-channel" });
            }
            if bytes.is_empty() || bytes.len() % 2 == 1 || bytes.len() > 2 * MOST_SAMPLES {
                return Said::Odd;
            }
            let number = u32::from_le_bytes([*a, *b, *c, *d]);
            Said::Sound(Piece { number, afresh: flags & AFRESH != 0, little: flags & LITTLE != 0, bytes })
        }
        [b'S', b'N', b'D', ..] => Said::Odd,
        [a, b, c, ..] if [a, b, c].iter().all(|l| l.is_ascii_uppercase() || **l == b'/') => Said::Other,
        _ => Said::Odd,
    }
}

/// The names in a message with what stands behind each, still encoded.
pub fn words(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let parts = text.split(|c: char| c.is_ascii_whitespace() || c == '\0').filter(|part| !part.is_empty());
    parts.take(MOST_WORDS).map(|part| part.split_once('=').unwrap_or((part, "")))
}

/// If this word ends it: what that means before the first sound, and after it. `reason` is
/// what it gave for being switched off, still encoded.
pub fn over(name: &str, value: &str, reason: &str) -> Option<(Refusal, End)> {
    Some(match (name, value) {
        ("too_busy" | "exclusive_use", _) => (Refusal::Backoff(String::new()), End::NoPlace),
        // The password was good, or none is needed.
        ("badp", "0") => return None,
        ("badp", "5") => (Refusal::SameAddress, End::HungUp),
        ("badp", "1") | ("password_timeout", _) => (Refusal::Password, End::HungUp),
        // Whatever else it means may be over in a minute, so it is no reason to stay away for hours.
        ("badp", code) => (Refusal::Code(clean(&format!("badp={code}"))), End::HungUp),
        ("down", _) => (Refusal::Off(plain(reason)), End::HungUp),
        ("wb_only", _) => (Refusal::Off(String::new()), End::HungUp),
        // It comes over the websocket, so there is no HTTP status.
        ("redirect", _) => (Refusal::Redirect(0), End::HungUp),
        ("ip_limit", _) => (Refusal::DayUsed, End::DayUsed),
        ("inactivity_timeout", _) => (Refusal::Backoff(String::new()), End::TimeUp(minutes(value))),
        _ => return None,
    })
}

/// How long it lets anyone stay who changes nothing.
fn minutes(value: &str) -> Limit {
    match value.parse::<u32>() {
        Ok(minutes @ 1..=100_000) => Limit::Site(Duration::from_secs(60 * u64::from(minutes))),
        _ => Limit::Sent(String::new()),
    }
}

/// Percent-encoded words of the site, made harmless.
fn plain(encoded: &str) -> String {
    let mut bytes = encoded.bytes().take(LONGEST_REASON);
    let mut all = Vec::new();
    while let Some(byte) = bytes.next() {
        let mut rest = bytes.clone();
        let mut digit = || rest.next().and_then(|b| char::from(b).to_digit(16));
        match (byte, digit(), digit()) {
            (b'%', Some(high), Some(low)) => {
                all.push((high * 16 + low) as u8);
                bytes = rest;
            }
            _ => all.push(byte),
        }
    }
    clean(&String::from_utf8_lossy(&all))
}

/// The names that came before the first sound, for the log: nothing here has met a live
/// receiver when it was written. Never what stands behind them, which may be about people.
#[derive(Default)]
pub struct Names(Vec<String>);

impl Names {
    /// The name, if it is a new one that may be shown.
    pub fn note(&mut self, name: &str) -> Option<&str> {
        let good = (1..=40).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !good || self.0.len() >= MOST_WORDS || self.0.iter().any(|known| known == name) {
            return None;
        }
        self.0.push(name.into());
        self.0.last().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(flags: u8, bytes: &[u8]) -> Vec<u8> {
        [b"SND", &[flags, 4, 3, 0, 0, 0xff, 0xff][..], bytes].concat()
    }

    #[test]
    fn sound_byte_by_byte() {
        for (flags, bytes) in [(0, [0x40, 0, 0x80, 0]), (0x80, [0, 0x40, 0, 0x80])] {
            let frame = sound(flags, &bytes);
            let Said::Sound(piece) = read(&frame) else { panic!("sound") };
            assert_eq!((piece.number, piece.afresh, piece.count()), (0x304, false, 2));
            assert_eq!(piece.samples().collect::<Vec<_>>(), [0.5, -1.0]);
        }
        // Too loud there, or a quiet channel: still sound.
        assert!(matches!(read(&sound(0x02 | 0x40 | 0x20, &[0, 0])), Said::Sound(piece) if piece.afresh));
        for (unasked, form) in [(0x08, "two-channel"), (0x10, "compressed"), (0x98, "compressed")] {
            assert_eq!(read(&sound(unasked, &[0; 20])), Said::Unasked(form));
        }
        assert!(matches!(read(&sound(0, &[0; 8192])), Said::Sound(_)));
        for bytes in [&[][..], &[0], &[0; 1023], &[0; 8194]] {
            assert_eq!(read(&sound(0, bytes)), Said::Odd, "{}", bytes.len());
        }
        assert_eq!(read(&sound(0, &[])[..9]), Said::Odd);
    }

    #[test]
    fn other_frames() {
        assert_eq!(read(b"MSG a=1"), Said::Words("a=1".into()));
        assert_eq!(read(b"W/F \x01\x02"), Said::Other);
        assert_eq!(read(b"EXT something"), Said::Other);
        for odd in [&b""[..], b"SN", b"what?", &[0xff; 20]] {
            assert_eq!(read(odd), Said::Odd);
        }
    }

    #[test]
    fn words_are_few_and_may_stand_alone() {
        let all: Vec<_> = words("a=1  b=x%20y=z c =d\0").collect();
        assert_eq!(all, [("a", "1"), ("b", "x%20y=z"), ("c", ""), ("", "d")]);
        assert_eq!(words(&"a=1 ".repeat(1000)).count(), 200);
    }

    #[test]
    fn a_reason_is_decoded_and_harmless() {
        assert_eq!(plain("Back%20at%2010%3a00"), "Back at 10:00");
        assert_eq!(plain("100%"), "100%");
        assert_eq!(plain("%zz%4"), "%zz%4");
        assert_eq!(plain("a%0d%0a%e2%80%aeb%ff"), "a b\u{fffd}");
        assert_eq!(plain(&"%41".repeat(100_000)).len(), 80);
    }

    #[test]
    fn a_name_is_noted_once_and_only_if_it_is_one() {
        let mut names = Names::default();
        assert_eq!(names.note("audio_rate"), Some("audio_rate"));
        assert_eq!(names.note("audio_rate"), None);
        for bad in ["", "a b", "a\nb", "<b>", "caf\u{e9}", &"a".repeat(41)] {
            assert_eq!(names.note(bad), None, "{bad}");
        }
        assert_eq!((0..1000).filter(|n| names.note(&format!("n{n}")).is_some()).count(), 199);
    }

    #[test]
    fn tuning_in_its_words() {
        let tuning = Tuning { freq_hz: 7_185_120.4, mode: Mode::Lsb, low_hz: -2800.4, high_hz: -0.3 };
        assert_eq!(tune(&tuning), "SET mod=lsb low_cut=-2800 high_cut=0 freq=7185.120");
        let tuning = Tuning { freq_hz: 10_000_000.0, mode: Mode::Sam, low_hz: -4000.6, high_hz: 4000.6 };
        assert_eq!(tune(&tuning), "SET mod=sam low_cut=-4001 high_cut=4001 freq=10000.000");
    }
}
