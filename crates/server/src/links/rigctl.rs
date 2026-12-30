//! Control of the chosen receiver in the words of Hamlib's `rigctld`, which programs
//! such as WSJT-X, fldigi and loggers know as "Hamlib NET rigctl".
//!
//! One command on each line: a letter or a backslash and a long name. A `+` in front
//! asks for the longer answer that repeats the question, and `;`, `|` or `,` for the
//! same on one line. This radio only receives, and has one tuning knob.

use super::{Chosen, Refused};
use crate::{hub::Hub, limits::Pace};
use cq_proto::{Mode, RxSpec};
use std::{
    fmt::Write as _,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{sleep, timeout},
};

/// No command is nearly as long.
const LONGEST_LINE: usize = 256;
const COMMANDS_PER_SECOND: u32 = 50;
/// Programs ask every few seconds at the least; people type.
const SILENCE: Duration = Duration::from_secs(30 * 60);
const SEND_TIME: Duration = Duration::from_secs(10);

// Hamlib's error numbers.
const OK: i32 = 0;
const INVALID: i32 = -1;
const REJECTED: i32 = -9;
const NOT_AVAILABLE: i32 = -11;

/// Hamlib's names, those first that are told to programs.
const MODES: [(&str, Mode); 7] = [
    ("USB", Mode::Usb),
    ("LSB", Mode::Lsb),
    ("CW", Mode::Cw),
    ("AM", Mode::Am),
    ("AMS", Mode::Sam),
    ("FM", Mode::Fm),
    ("WFM", Mode::Wfm),
];
/// The same as voice here, but programs want to read back what they set.
const DATA_MODES: [(&str, Mode); 3] = [("PKTUSB", Mode::Usb), ("PKTLSB", Mode::Lsb), ("PKTFM", Mode::Fm)];

pub async fn serve(mut stream: TcpStream, hub: Arc<Hub>) {
    let mut pace = Pace::new(COMMANDS_PER_SECOND, Instant::now());
    let (mut waiting, mut knob) = (Vec::new(), Knob::A);
    let mut piece = [0; 512];
    loop {
        let count = match timeout(SILENCE, stream.read(&mut piece)).await {
            Ok(Ok(count)) if count > 0 => count,
            _ => return,
        };
        waiting.extend_from_slice(&piece[..count]);
        while let Some(end) = waiting.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = waiting.drain(..=end).collect();
            // Reading more slowly holds a flood back at its source.
            sleep(pace.wait(Instant::now())).await;
            let Some(command) = understand(&line) else { return };
            let answer = obey(&command, &hub.links, &mut knob);
            if !matches!(timeout(SEND_TIME, stream.write_all(answer.as_bytes())).await, Ok(Ok(())))
                || command.name == "quit"
            {
                return;
            }
        }
        if waiting.len() > LONGEST_LINE {
            return;
        }
    }
}

#[derive(Debug, PartialEq)]
struct Command {
    /// The long name. Empty for a line without one.
    name: String,
    words: Vec<String>,
    /// Between the parts of a longer answer, if that is wanted.
    between: Option<char>,
}

/// None means that whoever sends this speaks another language, such as a web page
/// that a browser was tricked into sending. Its later lines could be commands.
fn understand(line: &[u8]) -> Option<Command> {
    let line = std::str::from_utf8(line).ok().filter(|l| l.len() <= LONGEST_LINE)?.trim();
    if line.contains(" HTTP/") || line.chars().any(|c| c.is_control() && c != '\t') {
        return None;
    }
    let mut rest = line;
    let between = rest.chars().next().filter(|c| "+;|,".contains(*c));
    if between.is_some() {
        rest = rest[1..].trim_start();
    }
    let (name, words) = if let Some(long) = rest.strip_prefix('\\') {
        let end = long.find(char::is_whitespace).unwrap_or(long.len());
        (long[..end].to_owned(), &long[end..])
    } else {
        let letter = rest.chars().next();
        let after = letter.map_or(0, char::len_utf8);
        (letter.map(|c| long_name(c).map_or(c.to_string(), String::from)).unwrap_or_default(), &rest[after..])
    };
    Some(Command {
        name: if name.starts_with('#') { String::new() } else { name },
        words: words.split_whitespace().map(String::from).collect(),
        between: between.map(|c| if c == '+' { '\n' } else { c }),
    })
}

fn long_name(letter: char) -> Option<&'static str> {
    Some(match letter {
        'f' => "get_freq",
        'F' => "set_freq",
        'm' => "get_mode",
        'M' => "set_mode",
        'v' => "get_vfo",
        'V' => "set_vfo",
        's' => "get_split_vfo",
        'S' => "set_split_vfo",
        't' => "get_ptt",
        'T' => "set_ptt",
        '_' => "get_info",
        'q' | 'Q' => "quit",
        _ => return None,
    })
}

/// The receiver as these commands see it.
trait Receiver {
    fn chosen(&self) -> Option<Chosen>;
    fn steer(&self, change: impl FnOnce(&mut Chosen)) -> Result<(), Refused>;
}

impl Receiver for super::Links {
    fn chosen(&self) -> Option<Chosen> {
        self.state.borrow().chosen.clone()
    }
    fn steer(&self, change: impl FnOnce(&mut Chosen)) -> Result<(), Refused> {
        super::Links::steer(self, change)
    }
}

/// Which of a transceiver's two tuning knobs a program has turned to. Hamlib looks at
/// the second one whether there is one or not, so here it shows the same as the first
/// but can't be turned.
#[derive(Clone, Copy, PartialEq)]
enum Knob {
    A,
    B,
}

/// What to send back.
fn obey(command: &Command, receiver: &impl Receiver, knob: &mut Knob) -> String {
    let Command { name, words, between } = command;
    let word = |n: usize| words.get(n).map_or("", String::as_str);
    // Names and values of the answer, or an error number.
    let result: Result<Vec<(&str, String)>, i32> = match name.as_str() {
        "" => return String::new(),
        "quit" => return "RPRT 0\n".into(),
        "dump_state" => return about_the_radio(),
        // Whether every command has to name one of several tuning knobs.
        "chk_vfo" => return "0\n".into(),
        "get_freq" => {
            receiver.chosen().map(|c| vec![("Frequency", format!("{:.0}", c.spec.freq_hz))]).ok_or(NOT_AVAILABLE)
        }
        "set_freq" | "set_mode" if *knob == Knob::B && word(0) != "?" => Err(NOT_AVAILABLE),
        "set_freq" => {
            let hz = if words.len() > 1 { word(1) } else { word(0) };
            match hz.parse::<f64>() {
                Ok(hz) if hz.is_finite() && hz > 0.0 => done(receiver.steer(|c| c.spec.freq_hz = hz)),
                _ => Err(INVALID),
            }
        }
        "get_mode" => receiver
            .chosen()
            .map(|c| {
                vec![("Mode", mode_name(&c).into()), ("Passband", format!("{:.0}", c.spec.high_hz - c.spec.low_hz))]
            })
            .ok_or(NOT_AVAILABLE),
        "set_mode" if word(0) == "?" => {
            let all = MODES.iter().chain(&DATA_MODES).map(|(name, _)| *name).collect::<Vec<_>>().join(" ");
            return format!("{all}\n");
        }
        "set_mode" => match (mode(word(0)), if words.len() > 1 { word(1).parse::<f32>() } else { Ok(0.0) }) {
            (Some((mode, data)), Ok(width)) if width.is_finite() => {
                done(receiver.steer(|c| set_mode(c, word(0), mode, data, width)))
            }
            _ => Err(INVALID),
        },
        "get_vfo" => Ok(vec![("VFO", if *knob == Knob::A { "VFOA" } else { "VFOB" }.into())]),
        "set_vfo" => match word(0) {
            "VFOA" | "Main" | "VFO" => {
                *knob = Knob::A;
                Ok(vec![])
            }
            "VFOB" | "Sub" => {
                *knob = Knob::B;
                Ok(vec![])
            }
            "currVFO" => Ok(vec![]),
            _ => Err(INVALID),
        },
        // Hamlib asks this before it sets a mode.
        "get_lock_mode" => Ok(vec![("Locked", "0".into())]),
        "get_split_vfo" => Ok(vec![("Split", "0".into()), ("TX VFO", "VFOA".into())]),
        "get_ptt" => Ok(vec![("PTT", "0".into())]),
        // Turning off what is never on is fine. There is nothing to send with.
        "set_split_vfo" | "set_ptt" | "set_lock_mode" => match word(0) {
            "0" => Ok(vec![]),
            "" => Err(INVALID),
            _ => Err(NOT_AVAILABLE),
        },
        "get_powerstat" => Ok(vec![("Power Status", "1".into())]),
        "get_info" => Ok(vec![("Info", "cqusdr".into())]),
        _ => Err(NOT_AVAILABLE),
    };
    let sets = name.starts_with("set_");
    let code = result.as_ref().err().copied().unwrap_or(OK);
    let values = result.unwrap_or_default();
    let mut out = String::new();
    if let Some(between) = between {
        let asked: String = words.iter().flat_map(|w| [" ", w.as_str()]).collect();
        let _ = write!(out, "{name}:{asked}{between}");
        for (what, value) in values {
            let _ = write!(out, "{what}: {value}{between}");
        }
        let _ = writeln!(out, "RPRT {code}");
    } else if sets || code != OK {
        let _ = writeln!(out, "RPRT {code}");
    } else {
        for (_, value) in values {
            let _ = writeln!(out, "{value}");
        }
    }
    out
}

fn done(steered: Result<(), Refused>) -> Result<Vec<(&'static str, String)>, i32> {
    match steered {
        Ok(()) => Ok(vec![]),
        Err(Refused::NothingChosen) => Err(NOT_AVAILABLE),
        Err(Refused::Impossible(_) | Refused::Outdated) => Err(REJECTED),
    }
}

fn mode(name: &str) -> Option<(Mode, bool)> {
    let find = |all: &[(&str, Mode)]| all.iter().find(|(n, _)| *n == name).map(|(_, m)| *m);
    match name {
        "CWR" => Some((Mode::Cw, false)),
        "SAM" => Some((Mode::Sam, false)),
        _ => find(&MODES).map(|m| (m, false)).or_else(|| find(&DATA_MODES).map(|m| (m, true))),
    }
}

/// Digital voice has no name there, so it goes by what carries it.
fn mode_name(chosen: &Chosen) -> &'static str {
    let mode = match chosen.spec.mode {
        Mode::FreeDv | Mode::Rade | Mode::Nora | Mode::Nora1 | Mode::Mondrian => Mode::Usb,
        Mode::Drm => Mode::Am,
        hd if hd.is_hd_radio() => Mode::Wfm,
        digital if digital.is_digital() => Mode::Fm,
        plain => plain,
    };
    let data = DATA_MODES.iter().find(|(_, m)| chosen.data && *m == mode);
    data.or(MODES.iter().find(|(_, m)| *m == mode)).map_or("USB", |(name, _)| name)
}

/// A `width` of 0 is what is usual, and less than that leaves it alone.
fn set_mode(chosen: &mut Chosen, name: &str, mode: Mode, data: bool, width: f32) {
    // Programs like to say again what they have just read, which must not end digital voice.
    let same = mode_name(chosen) == name || chosen.spec.mode == mode;
    if !same {
        let usual = RxSpec::new(chosen.spec.freq_hz, mode);
        chosen.spec = RxSpec { clarity: chosen.spec.clarity, ..usual };
    }
    if !chosen.spec.mode.is_digital() {
        chosen.data = data;
        if width > 0.0 || width == 0.0 && same {
            (chosen.spec.low_hz, chosen.spec.high_hz) = passband(chosen.spec.mode, width);
        }
    }
}

/// The edges the page would give a filter of this width.
fn passband(mode: Mode, width: f32) -> (f32, f32) {
    let (low, high) = mode.default_passband();
    if width <= 0.0 {
        return (low, high);
    }
    let width = width.clamp(mode.max_width() / 10.0, mode.max_width() - 100.0);
    match mode {
        Mode::Usb => (low, low + width),
        Mode::Lsb => (high - width, high),
        _ => (-width / 2.0, width / 2.0),
    }
}

/// The answer to `\dump_state`: what Hamlib wants to know of a radio before it talks
/// to it. Line by line: version of this list, model and region; what it receives, what
/// it sends (nothing), each ended by zeros; tuning steps; filters; and then the most
/// it can shift by, preamplifiers, attenuators, and functions, levels and parameters
/// to read and set, of which there are none.
fn about_the_radio() -> String {
    // Hamlib's numbers: AM, CW, USB, LSB, FM, WFM, synchronous AM and the data modes.
    const ALL: u32 = 1 | 1 << 1 | 1 << 2 | 1 << 3 | 1 << 5 | 1 << 6 | 1 << 10 | 1 << 11 | 1 << 12 | 1 << 17;
    let filters = [(1 << 2 | 1 << 3 | 1 << 10 | 1 << 11, 2700), (1 << 1, 400), (1 | 1 << 17, 9000)];
    let more = [(1 << 5 | 1 << 12, 12_000), (1 << 6, 180_000)];
    let mut out = String::from("0\n2\n2\n");
    let _ = writeln!(out, "1000.000000 6000000000.000000 {ALL:#x} -1 -1 0x1 0x1");
    out.push_str("0 0 0 0 0 0 0\n0 0 0 0 0 0 0\n");
    let _ = writeln!(out, "{ALL:#x} 1\n0 0");
    for (modes, width) in filters.iter().chain(&more) {
        let _ = writeln!(out, "{modes:#x} {width}");
    }
    out.push_str("0 0\n0\n0\n0\n0\n0 0 0 0 0 0 0\n0 0 0 0 0 0 0\n");
    out.push_str(&"0x0\n".repeat(6));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct One(RefCell<Option<Chosen>>);

    impl Receiver for One {
        fn chosen(&self) -> Option<Chosen> {
            self.0.borrow().clone()
        }
        fn steer(&self, change: impl FnOnce(&mut Chosen)) -> Result<(), Refused> {
            let mut new = self.chosen().ok_or(Refused::NothingChosen)?;
            change(&mut new);
            if !new.spec.is_valid() || new.spec.freq_hz > 8e6 {
                return Err(Refused::Impossible("no".into()));
            }
            *self.0.borrow_mut() = Some(new);
            Ok(())
        }
    }

    fn receiver(mode: Mode) -> One {
        One(RefCell::new(Some(Chosen {
            id: "receiver".into(),
            spec: RxSpec::new(7_074_000.4, mode),
            data: false,
            radio: 1,
        })))
    }

    fn say(to: &One, line: &str) -> String {
        obey(&understand(line.as_bytes()).expect("understood"), to, &mut Knob::A)
    }

    #[test]
    fn answers_the_way_rigctld_does() {
        let r = receiver(Mode::Usb);
        for (line, answer) in [
            ("f", "7074000\n"),
            ("\\get_freq\r", "7074000\n"),
            ("F 7076500.000000", "RPRT 0\n"),
            ("F VFOA 7076500", "RPRT 0\n"),
            ("F7076500", "RPRT 0\n"),
            ("f", "7076500\n"),
            ("F 14074000", "RPRT -9\n"),
            ("F nan", "RPRT -1\n"),
            ("F -5", "RPRT -1\n"),
            ("F", "RPRT -1\n"),
            ("m", "USB\n2700\n"),
            ("M PKTUSB 0", "RPRT 0\n"),
            ("m", "PKTUSB\n2700\n"),
            ("M LSB 2000", "RPRT 0\n"),
            ("m", "LSB\n2000\n"),
            ("M LSB -1", "RPRT 0\n"),
            ("m", "LSB\n2000\n"),
            ("M CW", "RPRT 0\n"),
            ("m", "CW\n400\n"),
            ("M FOO 100", "RPRT -1\n"),
            ("M USB inf", "RPRT -1\n"),
            ("v", "VFOA\n"),
            ("V VFOA", "RPRT 0\n"),
            ("V VFOX", "RPRT -1\n"),
            ("\\get_lock_mode", "0\n"),
            ("q", "RPRT 0\n"),
            ("s", "0\nVFOA\n"),
            ("S 0 VFOA", "RPRT 0\n"),
            ("t", "0\n"),
            ("T 0", "RPRT 0\n"),
            ("T 1", "RPRT -11\n"),
            ("\\chk_vfo", "0\n"),
            ("l STRENGTH", "RPRT -11\n"),
            ("\\format_disk now", "RPRT -11\n"),
            ("", ""),
            ("# a comment", ""),
        ] {
            assert_eq!(say(&r, line), answer, "{line}");
        }
    }

    #[test]
    fn the_second_knob_shows_the_same_and_turns_nothing() {
        let (r, mut knob) = (receiver(Mode::Usb), Knob::A);
        for (line, answer) in [
            ("V VFOB", "RPRT 0\n"),
            ("v", "VFOB\n"),
            ("f", "7074000\n"),
            ("F 7075000", "RPRT -11\n"),
            ("M LSB 0", "RPRT -11\n"),
            ("V VFOA", "RPRT 0\n"),
            ("F 7075000", "RPRT 0\n"),
        ] {
            assert_eq!(obey(&understand(line.as_bytes()).expect("understood"), &r, &mut knob), answer, "{line}");
        }
    }

    #[test]
    fn longer_answers_repeat_the_question() {
        let r = receiver(Mode::Usb);
        assert_eq!(say(&r, "+f"), "get_freq:\nFrequency: 7074000\nRPRT 0\n");
        assert_eq!(say(&r, "+\\get_mode"), "get_mode:\nMode: USB\nPassband: 2700\nRPRT 0\n");
        assert_eq!(say(&r, ";m"), "get_mode:;Mode: USB;Passband: 2700;RPRT 0\n");
        assert_eq!(say(&r, "+F 7075000"), "set_freq: 7075000\nRPRT 0\n");
        assert_eq!(say(&r, "+s"), "get_split_vfo:\nSplit: 0\nTX VFO: VFOA\nRPRT 0\n");
        assert_eq!(say(&One(RefCell::default()), "+f"), "get_freq:\nRPRT -11\n");
    }

    #[test]
    fn every_width_and_mode_stays_possible() {
        for (name, _) in MODES.iter().chain(&DATA_MODES) {
            for width in ["0", "1", "50", "500", "3000", "1e9", "-1"] {
                let r = receiver(Mode::Am);
                assert_eq!(say(&r, &format!("M {name} {width}")), "RPRT 0\n", "{name} {width}");
                assert!(say(&r, "m").starts_with(name));
            }
        }
    }

    #[test]
    fn saying_again_what_was_read_keeps_digital_voice() {
        let r = receiver(Mode::Dmr);
        assert_eq!(say(&r, "m"), "FM\n12500\n");
        assert_eq!(say(&r, "M FM 12500"), "RPRT 0\n");
        assert_eq!(r.chosen().expect("still there").spec, RxSpec::new(7_074_000.4, Mode::Dmr));
        say(&r, "M USB 0");
        assert_eq!(r.chosen().expect("still there").spec.mode, Mode::Usb);
    }

    #[test]
    fn other_languages_are_not_answered() {
        for line in [&b"POST / HTTP/1.1\r\n"[..], b"\x16\x03\x01\x02\n", b"\xff\xfe\n", b"f\0\n", &[b'f'; 300]] {
            assert_eq!(understand(line), None, "{line:?}");
        }
        // Letters of any width.
        for line in ["é", "+é f", "\\", "+", "+\\", "\\é é"] {
            let answer = say(&receiver(Mode::Usb), line);
            assert!(answer.is_empty() || answer.ends_with("RPRT -11\n"), "{line}: {answer}");
        }
    }
}
