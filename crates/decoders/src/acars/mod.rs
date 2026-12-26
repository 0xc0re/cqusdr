//! ACARS: short messages between airliners and their company, 2400 bits a second in two
//! tones on AM, as ARINC 618 describes them.

mod block;
mod modem;
mod parts;

use crate::{clock::Clock, outside::data};
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Samples};
use modem::Modem;
use parts::Parts;

/// Samples per second.
pub const RATE: u32 = 12_000;

pub struct Acars {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    modem: Modem,
    now: u64,
    parts: Parts,
}

impl Acars {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>) -> Self {
        let clock = Clock::new(RATE, raw_rate);
        Self { info, freq_hz, clock, modem: Modem::new(RATE as f32), now: 0, parts: Parts::default() }
    }
}

impl Decoder for Acars {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Audio(audio) = samples else { return };
        if !self.clock.advance(at, audio.len()) {
            self.modem = Modem::new(RATE as f32);
        }
        let first = self.clock.count() - audio.len() as u64;
        for (n, x) in (first..).zip(audio) {
            self.now += 1;
            self.modem.hear(*x, |block, ago| {
                let told = self.parts.join(&block.letters, self.now / u64::from(RATE));
                let Some(reply) = told.and_then(|t| data::airline(t.craft, t.flight, t.says, None)) else { return };
                out.push(Decoded {
                    decoder: self.info.id.into(),
                    at: self.clock.at(n as f64 - ago as f64),
                    freq_hz: self.freq_hz,
                    snr_db: None,
                    drift: None,
                    topic: self.info.topic,
                    payload: reply.payload,
                });
            });
        }
    }

    fn reset(&mut self) {
        self.modem = Modem::new(RATE as f32);
        self.clock.reset();
        self.parts = Parts::default();
    }
}

#[cfg(test)]
mod tests;
