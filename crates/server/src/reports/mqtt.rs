//! Sends what is decoded to the owner's own MQTT broker, with version 3.1.1 of
//! the protocol. Only ever sends; it asks for nothing. Not encrypted.

use super::net;
use cq_proto::{Decoded, Payload, privacy::Topic};
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(10);
const GLANCE: Duration = Duration::from_millis(50);
/// The broker hears from us at least this often, or takes us for gone.
const KEEP_ALIVE_S: u16 = 60;
const PING_EVERY: Duration = Duration::from_secs(25);
const LARGEST: usize = 64 * 1024;

/// The kinds that can go there. Speech and pagers are not among them and never will be.
pub const TOPICS: [Topic; 5] =
    [Topic::HamContact, Topic::PublicService, Topic::Aircraft, Topic::PositionReport, Topic::Neighborhood];

pub struct Broker<'a> {
    pub host: &'a str,
    pub port: u16,
    pub user: &'a str,
    pub password: &'a str,
}

/// Where a message goes below the owner's prefix, and what it says. None for
/// speech, which is never told to anyone, and for pictures.
pub fn message(item: &Decoded, time_ms: u64) -> Option<(String, Vec<u8>)> {
    if !TOPICS.contains(&item.topic) || !matches!(item.payload, Payload::Message { .. } | Payload::Stream { .. }) {
        return None;
    }
    let kind = serde_json::to_value(item.topic).ok()?;
    let says = serde_json::json!({
        "decoder": item.decoder, "time_ms": time_ms, "freq_hz": item.freq_hz, "snr_db": item.snr_db,
        "topic": kind, "payload": item.payload,
    });
    Some((format!("{}/{}", kind.as_str()?, item.decoder), serde_json::to_vec(&says).ok()?))
}

/// One connection to the broker.
pub struct Session {
    stream: TcpStream,
    got: Vec<u8>,
    sent: Instant,
    /// Since when a sign of life is due.
    asked: Option<Instant>,
}

impl Session {
    pub fn open(broker: &Broker<'_>, id: &str) -> io::Result<Self> {
        let mut stream = net::connect(broker.host, broker.port, PATIENCE)?;
        stream.write_all(&hello(broker, id))?;
        let mut answer = [0; 4];
        stream.read_exact(&mut answer)?;
        match answer {
            [0x20, 2, _, 0] => {}
            [0x20, 2, _, 4 | 5] => return Err(io::Error::other("it does not accept the user name and password")),
            [0x20, 2, _, code] => return Err(io::Error::other(format!("it refused, with code {code}"))),
            _ => return Err(io::Error::other("it is not an MQTT broker")),
        }
        stream.set_read_timeout(Some(GLANCE))?;
        Ok(Self { stream, got: Vec::new(), sent: Instant::now(), asked: None })
    }

    pub fn publish(&mut self, topic: &str, message: &[u8]) -> io::Result<()> {
        let mut body = text(topic);
        body.extend(message);
        self.send(&packet(0x30, &body))
    }

    /// Keeps the connection alive and notices when it is not.
    pub fn listen(&mut self) -> io::Result<()> {
        let mut some = [0; 256];
        match self.stream.read(&mut some) {
            Ok(0) => return Err(io::Error::other("it ended the connection")),
            // All it has to say to someone who only sends is that it is there.
            Ok(n) => {
                self.got.extend(&some[..n]);
                while self.got.len() >= 2 {
                    if self.got[..2] != [0xD0, 0] {
                        return Err(io::Error::other("it said something unexpected"));
                    }
                    self.got.drain(..2);
                    self.asked = None;
                }
            }
            Err(e) if net::is_quiet(&e) => {}
            Err(e) => return Err(e),
        }
        if self.asked.is_some_and(|since| since.elapsed() > PING_EVERY) {
            return Err(io::Error::other("it went silent"));
        }
        // A connection can be dead and still take what is sent, so ask even while sending.
        if self.asked.is_none() && self.sent.elapsed() > PING_EVERY {
            self.send(&[0xC0, 0])?;
            self.sent = Instant::now();
            self.asked = Some(self.sent);
        }
        Ok(())
    }

    fn send(&mut self, packet: &[u8]) -> io::Result<()> {
        self.stream.write_all(packet)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stream.write_all(&[0xE0, 0]);
    }
}

fn hello(broker: &Broker<'_>, id: &str) -> Vec<u8> {
    let (user, password) = (!broker.user.is_empty(), !broker.user.is_empty() && !broker.password.is_empty());
    let mut body = text("MQTT");
    // Version 4 is what 3.1.1 calls itself. Start afresh every time.
    body.extend([4, 0x02 | if user { 0x80 } else { 0 } | if password { 0x40 } else { 0 }]);
    body.extend(KEEP_ALIVE_S.to_be_bytes());
    body.extend(text(id));
    if user {
        body.extend(text(broker.user));
    }
    if password {
        body.extend(text(broker.password));
    }
    packet(0x10, &body)
}

fn text(s: &str) -> Vec<u8> {
    let mut end = s.len().min(LARGEST - 1);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    [&(end as u16).to_be_bytes(), &s.as_bytes()[..end]].concat()
}

/// Seven bits of the length at a time, the lowest first.
fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let (mut out, mut left) = (vec![kind], body.len());
    loop {
        let more = if left > 127 { 0x80 } else { 0 };
        out.push((left & 127) as u8 | more);
        left >>= 7;
        if left == 0 {
            break;
        }
    }
    out.extend(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::{At, decoder::Word};

    #[test]
    fn packets_byte_by_byte() {
        let broker = Broker { host: "", port: 0, user: "me", password: "pw" };
        assert_eq!(hello(&broker, "a"), b"\x10\x15\0\x04MQTT\x04\xC2\0\x3C\0\x01a\0\x02me\0\x02pw");
        assert_eq!(hello(&Broker { user: "", ..broker }, "a"), b"\x10\x0D\0\x04MQTT\x04\x02\0\x3C\0\x01a");
        // The lengths where the standard says another byte begins.
        for (length, bytes) in
            [(127, &[0x7F][..]), (128, &[0x80, 1]), (16_383, &[0xFF, 0x7F]), (16_384, &[0x80, 0x80, 1])]
        {
            assert_eq!(packet(0x30, &vec![0; length])[1..=bytes.len()], *bytes);
        }
    }

    #[test]
    fn speech_is_never_a_message() {
        let at = At { epoch: 1, sample: 0 };
        let item = |topic, payload| Decoded {
            decoder: "test".into(),
            at,
            freq_hz: 7e6,
            snr_db: None,
            drift: None,
            topic,
            payload,
        };
        let says = || Payload::Message { text: "hi".into(), from: None, to: None, position: None };
        let words =
            || Payload::Words { words: vec![Word { at, text: "hi".into(), sure: 1.0, pause: 0.0 }], draft: false };
        for topic in [Topic::PrivateSpeech, Topic::AmateurSpeech, Topic::PublicSpeech] {
            assert!(message(&item(topic, says()), 0).is_none() && message(&item(topic, words()), 0).is_none());
        }
        assert!(message(&item(Topic::HamContact, words()), 0).is_none());
        let (to, says) = message(&item(Topic::HamContact, says()), 7).expect("told");
        assert_eq!(to, "ham_contact/test");
        let says: serde_json::Value = serde_json::from_slice(&says).expect("json");
        assert_eq!((&says["time_ms"], &says["payload"]["text"]), (&7.into(), &"hi".into()));
    }
}
