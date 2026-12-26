//! RDS: what an FM station calls itself and what it is playing, 1187.5 bits a second far
//! above its sound. Written from the standards IEC 62106 and NRSC-4-B.

mod call;
mod code;
mod signal;
mod station;
mod sync;
mod text;
mod wave;

use crate::clock::Clock;
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Payload, Samples};
use signal::Subcarrier;
use station::{Said, Station};
use sync::Groups;

pub use signal::RATE;

pub struct Rds {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    signal: Subcarrier,
    /// For each of the two signals there may be.
    groups: [Groups; 2],
    stations: [Station; 2],
    said: Said,
}

impl Rds {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>) -> Self {
        Self {
            info,
            freq_hz,
            clock: Clock::new(RATE, raw_rate),
            signal: Subcarrier::new(),
            groups: [Groups::new(), Groups::new()],
            stations: Default::default(),
            said: Said::default(),
        }
    }

    fn restart(&mut self) {
        self.signal = Subcarrier::new();
        self.groups = [Groups::new(), Groups::new()];
        self.stations = Default::default();
        self.said = Said::default();
    }
}

impl Decoder for Rds {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Iq(iq) = samples else { return };
        if !self.clock.advance(at, iq.len()) {
            self.restart();
        }
        let Self { info, freq_hz, clock, signal, groups, stations, said } = self;
        signal.hear(iq, |which, levels| {
            groups[which].hear(&levels, |group| {
                if group.after_gap {
                    stations[which].missed();
                }
                let Some(told) = stations[which].hear(&group.blocks, said) else { return };
                out.push(Decoded {
                    decoder: info.id.into(),
                    at: clock.at(group.at),
                    freq_hz: *freq_hz,
                    snr_db: None,
                    drift: None,
                    topic: info.topic,
                    payload: Payload::Message { text: told.text, from: told.call, to: None, position: None },
                });
            });
        });
    }

    fn reset(&mut self) {
        self.clock.reset();
        self.restart();
    }
}

#[cfg(test)]
mod tests;
