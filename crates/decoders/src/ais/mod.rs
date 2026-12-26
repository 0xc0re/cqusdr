//! Ships telling where they are (AIS, ITU-R M.1371): short bursts of 9600 bits a second.

mod burst;
mod fleet;

use crate::clock::Clock;
use burst::Bursts;
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Samples};
use fleet::Fleet;

pub use burst::RATE;

pub struct Ships {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    bursts: Bursts,
    fleet: Fleet,
}

impl Ships {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>) -> Self {
        Self { info, freq_hz, clock: Clock::new(RATE, raw_rate), bursts: Bursts::new(), fleet: Fleet::default() }
    }
}

impl Decoder for Ships {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Iq(iq) = samples else { return };
        if !self.clock.advance(at, iq.len()) {
            self.bursts = Bursts::new();
        }
        self.bursts.hear(iq, |start, message| {
            let Some(reply) = self.fleet.read(&message) else { return };
            out.push(Decoded {
                decoder: self.info.id.into(),
                at: self.clock.at(start as f64),
                freq_hz: self.freq_hz,
                snr_db: None,
                drift: None,
                topic: self.info.topic,
                payload: reply.payload,
            });
        });
    }

    fn reset(&mut self) {
        self.bursts = Bursts::new();
        self.clock.reset();
    }
}

#[cfg(test)]
mod tests;
