//! Passes APRS packets on to the APRS-IS network, as its rules want it:
//! <https://www.aprs-is.net/IGateDetails.aspx>. This only ever listens to the
//! radio, and says so with every packet; nothing goes from there to the air.

use super::net;
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

/// With the line end. Longer ones are not allowed.
const LONGEST: usize = 512;
const MOST_HOPS: usize = 10;
const PATIENCE: Duration = Duration::from_secs(10);
/// How long to look for something from the server at a time.
const GLANCE: Duration = Duration::from_millis(200);
/// The server says something every 20 seconds or so.
const SILENT: Duration = Duration::from_secs(120);
/// What gateways usually have behind their call sign.
const SUFFIX: &str = "-10";

/// Who we are there.
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub call: String,
    pub passcode: u16,
}

impl Login {
    /// With the owner's own passcode, or the one that belongs to the call sign.
    pub fn new(call: &str, typed: &str) -> Self {
        Self { call: format!("{call}{SUFFIX}"), passcode: typed.parse().unwrap_or_else(|_| passcode(call)) }
    }
}

/// The number that goes with a call sign. It is no secret, only a sign that
/// someone thought about it.
fn passcode(call: &str) -> u16 {
    call.bytes().enumerate().fold(0x73E2, |code: u16, (i, b)| {
        code ^ if i % 2 == 0 { u16::from(b.to_ascii_uppercase()) << 8 } else { u16::from(b.to_ascii_uppercase()) }
    }) & 0x7FFF
}

/// The line to send for a packet, or None when it must not be passed on.
pub fn line(packet: &[u8], login: &str) -> Option<Vec<u8>> {
    let end = packet.iter().position(|b| matches!(b, b'\r' | b'\n' | 0)).unwrap_or(packet.len());
    let (mut header, mut body) = parts(&packet[..end])?;
    // Someone else's packet inside another: only the inner one goes on.
    if let Some(inner) = body.strip_prefix(b"}") {
        (header, body) = parts(inner)?;
    }
    let from = header.split('>').next()?;
    let known = from != login && !matches!(from.split('-').next()?, "N0CALL" | "NOCALL" | "MYCALL");
    // `?` asks every station nearby something, `(` is how Dire Wolf shows what isn't APRS.
    if !known || matches!(body.first(), None | Some(b'?' | b'(' | b'}')) {
        return None;
    }
    let line = [header.as_bytes(), b",qAO,", login.as_bytes(), b":", body, b"\r\n"].concat();
    (line.len() <= LONGEST).then_some(line)
}

/// Header and body, if the header is in order and nothing in it forbids passing it on.
fn parts(packet: &[u8]) -> Option<(&str, &[u8])> {
    let colon = packet.iter().position(|b| *b == b':')?;
    let header = std::str::from_utf8(&packet[..colon]).ok()?;
    let (from, path) = header.split_once('>')?;
    let station = |s: &str| (1..=9).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let open = |hop: &str| {
        let hop = hop.strip_suffix('*').unwrap_or(hop);
        // A path with a q was on the network before, or pretends it was.
        station(hop)
            && !hop.starts_with('q')
            && !["TCPIP", "TCPXX", "NOGATE", "RFONLY"].contains(&hop.to_uppercase().as_str())
    };
    let good = station(from) && path.split(',').all(open) && path.split(',').count() <= MOST_HOPS;
    good.then_some((header, &packet[colon + 1..]))
}

/// What makes two packets the same, whichever way they came: all but the path.
pub fn same(line: &[u8]) -> Vec<u8> {
    let colon = line.iter().position(|b| *b == b':').unwrap_or(line.len());
    let comma = line.iter().position(|b| *b == b',').unwrap_or(colon).min(colon);
    [&line[..comma], &line[colon..]].concat()
}

/// A connection to one of its servers.
pub struct Session {
    stream: TcpStream,
    call: String,
    got: Vec<u8>,
    heard: Instant,
    /// The server believes who we are.
    pub accepted: bool,
}

impl Session {
    pub fn open(host: &str, port: u16, login: &Login) -> io::Result<Self> {
        let mut stream = net::connect(host, port, PATIENCE)?;
        stream.set_read_timeout(Some(GLANCE))?;
        let Login { call, passcode } = login;
        let hello = format!("user {call} pass {passcode} vers cqusdr {}\r\n", env!("CARGO_PKG_VERSION"));
        stream.write_all(hello.as_bytes())?;
        Ok(Self { stream, call: call.clone(), got: Vec::new(), heard: Instant::now(), accepted: false })
    }

    /// Reads what the server says, waiting a moment for it. Only its answer to
    /// who we are matters; the packets of others are thrown away.
    pub fn listen(&mut self) -> io::Result<()> {
        let mut some = [0; 2048];
        match self.stream.read(&mut some) {
            Ok(0) => return Err(io::Error::other("it ended the connection")),
            Ok(n) => {
                self.heard = Instant::now();
                self.got.extend(&some[..n]);
            }
            Err(e) if net::is_quiet(&e) => {}
            Err(e) => return Err(e),
        }
        while let Some(end) = self.got.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.got.drain(..=end).collect();
            self.read(&String::from_utf8_lossy(&line))?;
        }
        if self.got.len() > 4 * LONGEST {
            self.got.clear();
        }
        if self.heard.elapsed() > SILENT {
            return Err(io::Error::other("it went silent"));
        }
        Ok(())
    }

    fn read(&mut self, line: &str) -> io::Result<()> {
        // `# logresp K1ABC-10 verified, server T2TEST`
        let mut words = line.split_whitespace();
        if (words.next(), words.next()) != (Some("#"), Some("logresp")) || words.next() != Some(&self.call) {
            return Ok(());
        }
        if words.next().map(|w| w.trim_end_matches(',')) != Some("verified") {
            return Err(io::Error::other("it does not accept the passcode"));
        }
        self.accepted = true;
        Ok(())
    }

    pub fn send(&mut self, line: &[u8]) -> io::Result<()> {
        self.stream.write_all(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed(packet: &str) -> Option<String> {
        line(packet.as_bytes(), "K1ABC-10").map(|l| String::from_utf8(l).expect("text"))
    }

    // The passcode every program gives as its example, and call signs that belong to nobody.
    #[test]
    fn who_we_are() {
        assert_eq!(passcode("N0CALL"), 13023);
        assert_eq!(Login::new("N0CALL", "").passcode, 13023);
        let typed = Login::new("K1ABC", "12345");
        assert_eq!((typed.call.as_str(), typed.passcode), ("K1ABC-10", 12345));
    }

    #[test]
    fn packets_go_on_unchanged_with_how_they_came() {
        assert_eq!(
            passed("W9XYZ-9>APRS,WIDE1-1*,WIDE2-1:!4903.50N/07201.75W> 12: ok "),
            Some("W9XYZ-9>APRS,WIDE1-1*,WIDE2-1,qAO,K1ABC-10:!4903.50N/07201.75W> 12: ok \r\n".into())
        );
        let odd = b"W9XYZ>S32U6T:`(_f\x1c\xe9";
        assert_eq!(line(odd, "K1ABC-10").expect("passed"), b"W9XYZ>S32U6T,qAO,K1ABC-10:`(_f\x1c\xe9\r\n");
        // Nobody can put a second line, and so a packet of their own making, into ours.
        assert_eq!(passed("W9XYZ>APRS:>hi\r\nX1X>APRS:>no"), Some("W9XYZ>APRS,qAO,K1ABC-10:>hi\r\n".into()));
    }

    #[test]
    fn what_must_not_go_on_does_not() {
        for packet in [
            "W9XYZ>APRS,NOGATE:>hi",
            "W9XYZ>APRS,WIDE1-1*,RFONLY:>hi",
            "W9XYZ>APRS,TCPIP*:>hi",
            "W9XYZ>APRS,tcpxx*:>hi",
            "W9XYZ>APRS,qAR,W2XYZ:>hi",
            "W9XYZ>APRS:?APRS?",
            "W9XYZ>APRS:(SABM cmd, p=1)",
            "W9XYZ>APRS:",
            "N0CALL>APRS:>hi",
            "K1ABC-10>APRS:>our own",
            "W9XYZ>APRS,THISISTOOLONG:>hi",
            "W9 XYZ>APRS:>hi",
            "W9XYZ>APRS,:>hi",
            "W9XYZ:>hi",
            "",
            // Heard back from the network, or marked by whoever sent it on.
            "W9XYZ>APRS:}W2XYZ>APRS,TCPIP,W9XYZ*:>hi",
            "W9XYZ>APRS,NOGATE:}W2XYZ>APRS,W9XYZ*:>hi",
            "W9XYZ>APRS:}W2XYZ>APRS:}W2X>APRS:>hi",
        ] {
            assert_eq!(passed(packet), None, "{packet}");
        }
        assert_eq!(passed(&format!("W9XYZ>APRS:>{}", "x".repeat(600))), None);
        assert_eq!(
            passed("W9XYZ>APRS:}W2XYZ>APRS,W9XYZ*:>inside"),
            Some("W2XYZ>APRS,W9XYZ*,qAO,K1ABC-10:>inside\r\n".into())
        );
    }

    #[test]
    fn the_same_packet_by_another_way() {
        let one = |s: &str| same(s.as_bytes());
        assert_eq!(one("W9XYZ>APRS,WIDE1*:>hi, you"), one("W9XYZ>APRS:>hi, you"));
        assert_ne!(one("W9XYZ>APRS:>hi, you"), one("W9XYZ>APRS:>hi, me"));
    }
}
