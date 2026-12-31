//! FT8, FT4, WSPR and their relatives through the WSJT-X programs `jt9` and `wsprd`.

mod message;

pub(crate) use message::payload as message;

use crate::host::{Feed, ProcessDecoder, Program, ROOM, Read, Reply, find_program};
use cq_proto::{DecoderInfo, Epoch, decoder::Payload};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Where the programs are: a name to look up in PATH, or a full path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Programs {
    pub jt9: PathBuf,
    pub wsprd: PathBuf,
    /// Our own `programs/js8.py`.
    pub js8: PathBuf,
}

impl Default for Programs {
    fn default() -> Self {
        Self { jt9: "jt9".into(), wsprd: "wsprd".into(), js8: "js8-text".into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ft8,
    Ft4,
    Wspr,
    Jt65,
    Jt9,
    Fst4,
    Fst4w,
    Q65,
    Js8,
}

/// Highest audio frequency handed to `jt9`; must match the passband in the registry.
pub const JT9_HIGH_HZ: f32 = 4000.0;
/// Both FT modes start sending this long after the slot begins.
const FT_START_S: f32 = 0.5;
/// WSPR and the slower modes start a full second after; both programs report times relative to these.
const WSPR_START_S: f32 = 1.0;

impl Kind {
    /// The program for this mode, or why it cannot be used.
    pub fn program(self, programs: &Programs) -> Result<PathBuf, String> {
        find_program(self.name(programs))
    }

    /// What that program is looked for by.
    pub fn name(self, programs: &Programs) -> &Path {
        match self {
            Kind::Wspr => &programs.wsprd,
            Kind::Js8 => &programs.js8,
            _ => &programs.jt9,
        }
    }

    pub fn open(
        self,
        info: &'static DecoderInfo,
        freq_hz: f64,
        epoch: Option<Epoch>,
        programs: &Programs,
    ) -> Result<ProcessDecoder, String> {
        let path = self.program(programs)?;
        let (args, seconds, limit): (&[&str], f32, u64) = match self {
            Kind::Ft8 => (&["-8", "-p", "15"], 15.0, 30),
            Kind::Ft4 => (&["-5", "-p", "7"], 7.5, 20),
            // Told 0 for the tuned frequency, it reports offsets from it.
            Kind::Wspr => (&["-f", "0", "-C", "5000"], 120.0, 110),
            Kind::Jt65 => (&["-6", "-p", "60"], 60.0, 55),
            Kind::Jt9 => (&["-9", "-p", "60"], 60.0, 55),
            Kind::Fst4 => (&["-7", "-p", "60"], 60.0, 55),
            Kind::Fst4w => (&["-W", "-p", "120", "-F", "200"], 120.0, 110),
            Kind::Js8 => (&[], 15.0, 30),
            Kind::Q65 => (&["-3", "-p", "60", "-b", "A"], 60.0, 55),
        };
        let mut args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        if !matches!(self, Kind::Wspr | Kind::Js8) {
            // Deepest search; do not spend time planning the transforms.
            args.extend(["-d", "3", "-w", "0", "-H"].map(str::to_owned));
            args.push(format!("{JT9_HIGH_HZ:.0}"));
        }
        let program = Program { path, args, files: &[], time_limit: Some(Duration::from_secs(limit)), room: ROOM };
        let feed = Feed::Slots {
            every: Duration::from_secs_f32(seconds),
            name: if seconds == 60.0 || self == Kind::Fst4w { minute_name } else { file_name },
        };
        let read = Read::Lines(match self {
            Kind::Wspr => read_wsprd,
            Kind::Js8 => read_js8,
            Kind::Ft8 | Kind::Ft4 => |line| read_jt9(line, FT_START_S),
            Kind::Fst4w => read_fst4w,
            Kind::Jt65 => read_jt65,
            _ => |line| read_jt9(line, WSPR_START_S),
        });
        Ok(ProcessDecoder::new(info, freq_hz, epoch, program, feed, read))
    }
}

/// Both programs take the time from the end of the name.
fn file_name(start_ms: u64) -> String {
    let s = start_ms / 1000 % 86_400;
    format!("{:02}{:02}{:02}.wav", s / 3600, s / 60 % 60, s % 60)
}

/// For slots of a minute and more, `jt9` wants a date it doesn't use.
fn minute_name(start_ms: u64) -> String {
    let m = start_ms / 60_000 % 1440;
    format!("000000_{:02}{:02}.wav", m / 60, m % 60)
}

/// `054715 -12  0.3 1234 ~  CQ K1ABC FN42`
fn read_jt9(line: &str, start_s: f32) -> Option<Reply> {
    let (time, rest) = word(line)?;
    if time.len() < 4 || !time.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (snr, rest) = word(rest)?;
    let (delay, rest) = word(rest)?;
    let (offset, rest) = word(rest)?;
    let (_mode, rest) = word(rest)?;
    // Behind the message there may be marks: "?" for a doubtful one, "a1" for
    // one found by assuming part of it. Doubtful ones are guesses.
    let mut text = rest.trim();
    let mut doubtful = false;
    while let Some((before, mark)) = text.rsplit_once(' ') {
        let assumed = mark.strip_prefix('a').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        // Q65 says "q3" for one put together from several tries.
        let together = mark.strip_prefix('q').is_some_and(|n| n.len() < 3 && n.bytes().all(|b| b.is_ascii_digit()));
        if mark != "?" && !assumed && !together {
            break;
        }
        doubtful |= mark == "?";
        text = before.trim_end();
    }
    if doubtful {
        return None;
    }
    Some(Reply {
        seconds: Some(start_s + delay.parse::<f32>().ok()?),
        offset_hz: offset.parse().ok()?,
        snr_db: Some(snr.parse().ok()?),
        drift: None,
        payload: message::payload(text)?,
    })
}

/// `0550 -21  0.3   0.001512  0  K1ABC FN42 37` with the frequency in megahertz.
fn read_wsprd(line: &str) -> Option<Reply> {
    let (_time, rest) = word(line)?;
    let (snr, rest) = word(rest)?;
    let (delay, rest) = word(rest)?;
    let (mhz, rest) = word(rest)?;
    let (drift, rest) = word(rest)?;
    let text = rest.split_whitespace().collect::<Vec<_>>().join(" ");
    let payload = beacon(text)?;
    Some(Reply {
        seconds: Some(WSPR_START_S + delay.parse::<f32>().ok()?),
        offset_hz: (mhz.parse::<f64>().ok()? * 1e6) as f32,
        snr_db: Some(snr.parse().ok()?),
        drift: drift.parse().ok(),
        payload,
    })
}

/// The least that `jt9` prints for JT65, which it can't read below about -25 dB. What it
/// says is this weak is made of other signals, such as FT8 next door: nine in a day on the
/// air, each from somebody who was never heard before or after.
const JT65_FLOOR_DB: f32 = -30.0;

fn read_jt65(line: &str) -> Option<Reply> {
    read_jt9(line, WSPR_START_S).filter(|r| r.snr_db.is_some_and(|snr| snr > JT65_FLOOR_DB))
}

/// FST4W is printed like FST4 but sends what WSPR sends.
fn read_fst4w(line: &str) -> Option<Reply> {
    let reply = read_jt9(line, WSPR_START_S)?;
    let Payload::Message { text, .. } = reply.payload else { return None };
    Some(Reply { payload: beacon(text)?, ..reply })
}

/// `K1ABC FN42 37`: who, where and the power sent, in decibels over a milliwatt.
fn beacon(text: String) -> Option<Payload> {
    let words: Vec<&str> = text.split(' ').collect();
    // Its three kinds of message all have the call sign first and the power last.
    let from = words.first().and_then(|w| message::call(w))?;
    let power: u32 = words.last()?.parse().ok()?;
    if words.len() < 2 || words.len() > 3 || power > 60 {
        return None;
    }
    // Reading it as a call to everyone gives the sender and the place.
    let heard = match words[..] {
        [_, grid, _] => message::payload(&format!("CQ {from} {grid}"))?,
        _ => message::payload(&format!("CQ {from}"))?,
    };
    let Payload::Message { from, to, position, .. } = heard else { return None };
    Some(Payload::Message { text, from, to, position })
}

/// `184500 -12 0.3 1234 + K1ABC: W9XYZ SNR -05`
fn read_js8(line: &str) -> Option<Reply> {
    let mut parts = line.splitn(6, ' ');
    let (_time, snr, delay, offset) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let (_begins, text) = (parts.next()?, parts.next()?.trim());
    if text.is_empty() || text.len() > 100 || text.chars().any(char::is_control) {
        return None;
    }
    let from = text.split_once(':').and_then(|(name, _)| message::call(name.trim()));
    Some(Reply {
        seconds: Some(FT_START_S + delay.parse::<f32>().ok()?),
        offset_hz: offset.parse().ok()?,
        snr_db: Some(snr.parse().ok()?),
        drift: None,
        payload: Payload::Message { text: text.to_owned(), from, to: None, position: None },
    })
}

fn word(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    let end = line.find(char::is_whitespace).unwrap_or(line.len());
    (end > 0).then(|| line.split_at(end))
}

#[cfg(test)]
mod tests;
