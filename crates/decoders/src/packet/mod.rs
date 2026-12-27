//! Packet radio: short messages in two tones, 1200 bits a second on VHF, where they
//! are mostly APRS, and 300 on shortwave. Both ways to send them are read, AX.25 and IL2P.

pub mod frame;
mod il2p;
mod modem;

use crate::{clock::Clock, host::RawLines, outside::aprs};
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Samples};
use modem::{Kind, Modem};
use std::collections::VecDeque;

/// Samples per second.
pub const RATE: u32 = 12_000;

/// The tones of old telephone modems.
const FAST: Kind = Kind {
    baud: 1200.0,
    low_hz: 1200.0,
    high_hz: 2200.0,
    tilts: &[0.35, 0.5, 0.71, 1.0, 1.41, 2.0, 2.83, 4.0],
    off_hz: &[0.0],
    lifts: &[0.0, 0.9],
    looks: &[1.5, 2.0, 2.6],
};
const SLOW: Kind = Kind {
    baud: 300.0,
    low_hz: 1600.0,
    high_hz: 1800.0,
    tilts: &[0.6, 1.0, 1.7],
    off_hz: &[-60.0, -30.0, 0.0, 30.0, 60.0],
    lifts: &[0.0],
    looks: &[1.2, 1.6, 2.0],
};
/// The same packet is found several times at almost the same moment. Some stations send
/// one twice in a row, and that is two.
const SAME_S: f32 = 0.1;

pub struct Packets {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    kind: &'static Kind,
    modem: Modem,
    now: u64,
    told: VecDeque<(u64, Vec<u8>)>,
    raw: Option<RawLines>,
}

impl Packets {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>) -> Self {
        let kind = if info.id == "aprs" { &FAST } else { &SLOW };
        let clock = Clock::new(RATE, raw_rate);
        Self {
            info,
            freq_hz,
            clock,
            kind,
            modem: Modem::new(kind, RATE as f32),
            now: 0,
            told: VecDeque::new(),
            raw: None,
        }
    }

    /// Every APRS packet also goes to `raw`, as it was sent.
    pub fn telling(mut self, raw: RawLines) -> Self {
        self.raw = Some(raw);
        self
    }

    fn tell(&self, packet: &[u8], at: At, out: &mut Vec<Decoded>) {
        let Some(mut line) = frame::line(packet) else { return };
        line.splice(..0, *b"[0] ");
        if let Some(raw) = self.raw.as_ref().filter(|_| frame::is_aprs(packet)) {
            raw(&line);
        }
        let Some(reply) = aprs::read(&String::from_utf8_lossy(&line)) else { return };
        out.push(Decoded {
            decoder: self.info.id.into(),
            at,
            freq_hz: self.freq_hz,
            snr_db: None,
            drift: None,
            topic: self.info.topic,
            payload: reply.payload,
        });
    }
}

impl Decoder for Packets {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Audio(audio) = samples else { return };
        if !self.clock.advance(at, audio.len()) {
            self.modem = Modem::new(self.kind, RATE as f32);
        }
        let mut found = Vec::new();
        for x in audio {
            self.now += 1;
            self.modem.hear(*x, |packet| found.push((self.now, packet)));
        }
        for (when, packet) in found {
            let old = |t: u64| (when - t) as f32 > SAME_S * RATE as f32;
            while self.told.front().is_some_and(|(t, _)| old(*t)) {
                self.told.pop_front();
            }
            if !self.told.iter().any(|(_, p)| *p == packet) {
                self.tell(&packet, at, out);
                self.told.push_back((when, packet));
            }
        }
    }

    fn reset(&mut self) {
        self.modem = Modem::new(self.kind, RATE as f32);
        self.clock.reset();
        self.told.clear();
    }
}

#[cfg(test)]
mod tests;
