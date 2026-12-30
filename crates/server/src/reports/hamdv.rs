//! The public map of who is on NORA and Mondrian, hamdv.rfcake.com. After its
//! author's description in github.com/ibelinp/nora-vocoder, docs/reporting.md:
//! Socket.IO over a websocket, where each message is a number and some JSON.
//!
//! The station is on the map for as long as it is connected.

use super::{
    net::{self, is_quiet},
    station::Station,
};
use cq_decoders::voice::Caught;
use cq_proto::Mode;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned, crypto::ring, pki_types::ServerName};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_tungstenite::tungstenite::{
    Error, HandshakeError, Message, WebSocket, client::client_with_config, protocol::WebSocketConfig,
};

pub const HOST: &str = "hamdv.rfcake.com";
const PATIENCE: Duration = Duration::from_secs(20);
const GLANCE: Duration = Duration::from_millis(200);
/// It asks every 25 seconds whether we are there.
const SILENT: Duration = Duration::from_secs(70);
const LARGEST: usize = 64 * 1024;
/// After the last word of a receiver, the station leaves the map.
const LISTENING: Duration = Duration::from_secs(10);
/// A signal is news for this long.
const FRESH: Duration = Duration::from_secs(3);
/// In 3 kHz. Below that a receiver holds on to a signal that has gone.
const WEAKEST_DB: f32 = -12.0;
/// The dial has come to rest.
const RESTED: Duration = Duration::from_secs(2);
/// Two receivers on two modes take turns only when one of them hears something.
const STAYS: Duration = Duration::from_secs(30);

/// What the map calls a mode, if it shows it.
pub fn name(mode: Mode) -> Option<&'static str> {
    match mode {
        Mode::Nora => Some("NORAV2"),
        Mode::Nora1 => Some("NORAV1"),
        Mode::Mondrian => Some("MONDRIAN1"),
        _ => None,
    }
}

/// Where the owner listens. The map has one place for a station, so of several
/// receivers it is the one that heard something last, or else the first.
#[derive(Default)]
pub struct Place {
    at: Option<At>,
    caught: Option<(Instant, Caught)>,
}

struct At {
    mode: &'static str,
    freq_hz: f64,
    /// When this receiver last said that it is there, and heard something.
    there: Instant,
    heard: Option<Instant>,
}

impl Place {
    pub fn listens(&mut self, mode: &'static str, freq_hz: f64, now: Instant) {
        match &mut self.at {
            Some(at) if at.mode == mode && at.freq_hz == freq_hz => at.there = now,
            // Another one, while this is still there.
            Some(at) if now.duration_since(at.there) < RESTED => {}
            at => {
                *at = Some(At { mode, freq_hz, there: now, heard: None });
                self.caught = None;
            }
        }
    }

    /// Only with a call sign: the receivers sometimes follow for seconds what is no
    /// signal of theirs, and nobody should be on the map who isn't on the air.
    pub fn catches(&mut self, mode: &'static str, freq_hz: f64, caught: Caught, now: Instant) {
        if caught.call.is_none() || caught.snr_db < WEAKEST_DB {
            return;
        }
        let same = |at: &At| at.mode == mode && at.freq_hz == freq_hz;
        let busy = |at: &At| at.heard.is_some_and(|heard| now.duration_since(heard) < STAYS);
        if self.at.as_ref().is_some_and(|at| !same(at) && busy(at) && now.duration_since(at.there) < RESTED) {
            return;
        }
        self.at = Some(At { mode, freq_hz, there: now, heard: Some(now) });
        self.caught = Some((now, caught));
    }

    pub fn now(&self, now: Instant) -> Option<(&'static str, f64)> {
        self.at.as_ref().filter(|at| now.duration_since(at.there) < LISTENING).map(|at| (at.mode, at.freq_hz))
    }

    pub fn next(&mut self) -> Option<Caught> {
        self.caught.take().filter(|(since, _)| since.elapsed() < FRESH).map(|(_, caught)| caught)
    }
}

trait Line: Read + Write + Send {}
impl<T: Read + Write + Send> Line for T {}

pub struct Session {
    socket: WebSocket<Box<dyn Line>>,
    /// It knows us now, and wants to hear from us.
    pub accepted: bool,
    sign_on: String,
    shown: Option<(&'static str, f64)>,
    /// Where the dial is, and since when.
    dial: Option<((&'static str, f64), Instant)>,
    last: Instant,
}

impl Session {
    pub fn open((host, port, secure): &(String, u16, bool), station: &Station) -> io::Result<Self> {
        let stream = net::connect(host, *port, PATIENCE)?;
        // Another handle on the same connection, to wait less once it is open.
        let waits = stream.try_clone()?;
        let (line, scheme): (Box<dyn Line>, _) =
            if *secure { (Box::new(encrypted(stream, host)?), "wss") } else { (Box::new(stream), "ws") };
        let address = format!("{scheme}://{host}:{port}/socket.io/?EIO=4&transport=websocket");
        let limits = WebSocketConfig::default().max_message_size(Some(LARGEST)).max_frame_size(Some(LARGEST));
        let (socket, _) = client_with_config(address, line, Some(limits)).map_err(|e| match e {
            HandshakeError::Failure(e) => failure(e),
            HandshakeError::Interrupted(_) => io::ErrorKind::TimedOut.into(),
        })?;
        waits.set_read_timeout(Some(GLANCE))?;
        let sign_on = json!({
            "role": "report_wo", "callsign": station.call, "grid_square": station.grid,
            "version": concat!("cqusdr ", env!("CARGO_PKG_VERSION")), "rx_only": true, "os": std::env::consts::OS,
            "protocol_version": 2,
        });
        let sign_on = format!("40{sign_on}");
        Ok(Self { socket, accepted: false, sign_on, shown: None, dial: None, last: Instant::now() })
    }

    /// Answers what has come, and waits a moment if that is nothing.
    pub fn listen(&mut self) -> io::Result<()> {
        let said = match self.socket.read() {
            Ok(Message::Text(said)) => said,
            Ok(Message::Close(_)) => return Err(io::Error::other("it hung up")),
            Ok(_) => return Ok(()),
            Err(Error::Io(e)) if is_quiet(&e) => {
                let silent = self.last.elapsed() > SILENT;
                return if silent { Err(io::Error::other("it says nothing any more")) } else { Ok(()) };
            }
            Err(e) => return Err(failure(e)),
        };
        self.last = Instant::now();
        match said.as_bytes() {
            [b'0', ..] => self.say(self.sign_on.clone()),
            [b'2', ..] => self.say("3".into()),
            [b'4', b'4', why @ ..] => Err(io::Error::other(format!("it refused: {}", reason(why)))),
            [b'1', ..] | [b'4', b'1', ..] => Err(io::Error::other("it hung up")),
            [b'4', b'2', event @ ..] => {
                let event: Option<Value> = serde_json::from_slice(event).ok();
                self.accepted |= event.is_some_and(|e| e[0] == "connection_successful");
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Tells where the station listens, if that is new and the dial has come to rest.
    pub fn show(&mut self, mode: &'static str, freq_hz: f64) -> io::Result<()> {
        let here = (mode, freq_hz);
        let since = match self.dial {
            Some((dial, since)) if dial == here => since,
            _ => self.dial.insert((here, Instant::now())).1,
        };
        if self.shown == Some(here) || self.shown.is_some() && since.elapsed() < RESTED {
            return Ok(());
        }
        self.event("freq_change", &json!({ "freq": freq_hz.round() as u64, "sideband": "USB" }))?;
        self.event("tx_report", &json!({ "mode": mode, "transmitting": false }))?;
        self.shown = Some(here);
        Ok(())
    }

    pub fn hears(&mut self, mode: &str, caught: &Caught) -> io::Result<()> {
        // What was heard before the map knows the place would be put on the old one.
        if self.shown != self.dial.map(|(dial, _)| dial) {
            return Ok(());
        }
        let snr = (f64::from(caught.snr_db) * 10.0).round() / 10.0;
        let call = caught.call.as_deref().unwrap_or_default();
        self.event("rx_report", &json!({ "callsign": call, "mode": mode, "snr": snr }))
    }

    /// Off the map.
    pub fn close(mut self) -> io::Result<()> {
        // It may be gone already, and then there is nothing left to do.
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
        Ok(())
    }

    fn event(&mut self, name: &str, about: &Value) -> io::Result<()> {
        self.say(format!("42{}", json!([name, about])))
    }

    fn say(&mut self, words: String) -> io::Result<()> {
        self.socket.send(Message::text(words)).map_err(failure)
    }
}

fn encrypted(stream: TcpStream, host: &str) -> io::Result<StreamOwned<ClientConnection, TcpStream>> {
    let mut roots = RootCertStore::empty();
    if roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs).0 == 0 {
        return Err(io::Error::other("this computer has no CA certificates: install ca-certificates"));
    }
    #[allow(deprecated, reason = "it lacks only keys for an age of quantum computers, and the others need cmake")]
    let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()));
    let config = config.with_safe_default_protocol_versions().map_err(io::Error::other)?;
    let config = config.with_root_certificates(roots).with_no_client_auth();
    let name = ServerName::try_from(host.to_owned()).map_err(io::Error::other)?;
    Ok(StreamOwned::new(ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?, stream))
}

fn failure(e: Error) -> io::Error {
    match e {
        Error::Io(e) => e,
        Error::Http(answer) => io::Error::other(format!("it answered {}", answer.status().as_u16())),
        Error::ConnectionClosed | Error::AlreadyClosed => io::Error::other("it hung up"),
        e => io::Error::other(e.to_string().chars().take(100).collect::<String>()),
    }
}

/// In its own words, which are shown to the owner as plain text.
fn reason(why: &[u8]) -> String {
    let why: Option<Value> = serde_json::from_slice(why).ok();
    let why = why.and_then(|v| v["message"].as_str().map(str::to_owned)).unwrap_or_else(|| "without a reason".into());
    why.chars().filter(|c| !c.is_control()).take(100).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_several_receivers_the_one_that_hears_something_is_shown() {
        let (mut place, start) = (Place::default(), Instant::now());
        let at = |s: f32| start + Duration::from_secs_f32(s);
        let caught = || Caught { snr_db: 3.0, call: Some("W9XYZ".into()) };
        assert_eq!(place.now(start), None);
        for step in 0..50 {
            place.listens("NORAV2", 14.236e6, at(step as f32 * 0.1));
            place.listens("MONDRIAN1", 14.180e6, at(step as f32 * 0.1));
        }
        assert_eq!(place.now(at(5.0)), Some(("NORAV2", 14.236e6)), "the first, without going back and forth");
        place.catches("MONDRIAN1", 14.180e6, caught(), at(5.0));
        assert_eq!(place.now(at(5.0)), Some(("MONDRIAN1", 14.180e6)));
        place.catches("NORAV2", 14.236e6, caught(), at(5.5));
        assert_eq!(place.now(at(5.5)), Some(("MONDRIAN1", 14.180e6)), "one conversation at a time");
        place.listens("MONDRIAN1", 14.180e6, at(40.0));
        place.catches("NORAV2", 14.236e6, caught(), at(40.0));
        assert_eq!(place.now(at(40.0)), Some(("NORAV2", 14.236e6)), "the other has been quiet for long");
        assert_eq!(place.now(at(51.0)), None, "nobody listens any more");
        assert!(place.next().is_some() && place.next().is_none(), "each once");
        place.catches("NORAV2", 14.236e6, Caught { call: None, ..caught() }, at(52.0));
        place.catches("NORAV2", 14.236e6, Caught { snr_db: -20.0, ..caught() }, at(52.0));
        assert!(place.next().is_none() && place.now(at(52.0)).is_none(), "nobody in particular");
    }

    #[test]
    fn what_a_refusal_says() {
        assert_eq!(reason(br#"{"message":"bad\ncall"}"#), "badcall");
        assert_eq!(reason(b"nonsense"), "without a reason");
        assert_eq!(reason(format!("{{\"message\":\"{}\"}}", "x".repeat(5000)).as_bytes()).len(), 100);
    }
}
