//! What aircraft send on 1090 MHz, twice a second or when asked: ADS-B and Mode S,
//! from ICAO Annex 10 and "The 1090 Megahertz Riddle" by J. Sun.

mod frame;
mod signal;

use crate::{clock::Clock, host::RawLines, outside::adsb::Sky};
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Samples};
pub use frame::leftover;
use frame::{Frame, Known};
pub use signal::RATE;
use signal::{Ear, FINE};
use std::time::{Duration, Instant};

/// The same burst is found at several places next to each other, a fifth of a
/// sample apart. The best of them counts.
const SAME: u64 = 8;
const PER_SECOND: u64 = RATE as u64 * FINE as u64;
/// What a gap of unknown length counts as: longer than anyone is remembered.
const LONG: u64 = 3600 * PER_SECOND;

pub struct Aircraft {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    raw_rate: Option<u32>,
    began: Instant,
    ear: Ear,
    known: Known,
    sky: Sky,
    best: Option<(u64, Frame)>,
    raw: Option<RawLines>,
}

impl Aircraft {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>) -> Self {
        Self {
            info,
            freq_hz,
            clock: Clock::new(RATE, raw_rate),
            raw_rate,
            began: Instant::now(),
            ear: Ear::new(),
            known: Known::default(),
            sky: Sky::default(),
            best: None,
            raw: None,
        }
    }

    /// Every message also goes to `raw`, in the usual way of writing them: `*8d...;`
    pub fn telling(mut self, raw: RawLines) -> Self {
        self.raw = Some(raw);
        self
    }

    /// How many places went by between where samples were due and where they went on.
    fn missing(&self, due: At, at: At) -> u64 {
        match (self.raw_rate, at.sample.checked_sub(due.sample)) {
            (Some(rate), Some(samples)) if rate > 0 && at.epoch == due.epoch => {
                ((samples as f64 / f64::from(rate) * PER_SECOND as f64) as u64).min(LONG)
            }
            _ => LONG,
        }
    }
}

impl Decoder for Aircraft {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Iq(iq) = samples else { return };
        let due = self.clock.at(self.clock.count() as f64);
        if !self.clock.advance(at, iq.len()) {
            // Nobody may be remembered for longer than they are, nor forgotten for a moment's gap.
            self.ear.skip(self.missing(due, at));
        }
        let Self { info, freq_hz, began, ear, known, sky, best, raw, .. } = self;
        let mut tell = |place: u64, frame: Frame| {
            if let Some(raw) = raw {
                let hex: String = frame.bytes.iter().map(|b| format!("{b:02x}")).collect();
                raw(format!("*{hex};").as_bytes());
            }
            let now = *began + Duration::from_secs_f64(place as f64 / PER_SECOND as f64);
            let Some(reply) = sky.read(&frame.bytes, now) else { return };
            out.push(Decoded {
                decoder: info.id.into(),
                at,
                freq_hz: *freq_hz,
                snr_db: None,
                drift: None,
                topic: info.topic,
                payload: reply.payload,
            });
        };
        ear.hear(iq, |place, burst| {
            if let Some((_, frame)) = best.take_if(|(since, _)| place - *since > SAME) {
                tell(place, frame);
            }
            let now = place as f64 / PER_SECOND as f64;
            let Some(frame) = frame::check(burst, known, now) else { return };
            frame.introduce(known, now);
            match best {
                Some((_, old)) if !frame.better_than(old) => {}
                Some((_, old)) => *old = frame,
                None => *best = Some((place, frame)),
            }
        });
        if let Some((place, frame)) = best.take_if(|(since, _)| ear.place().saturating_sub(*since) > SAME) {
            tell(place, frame);
        }
    }

    fn reset(&mut self) {
        self.ear = Ear::new();
        self.best = None;
        self.known = Known::default();
        self.sky = Sky::default();
        self.began = Instant::now();
        self.clock.reset();
    }
}

#[cfg(test)]
mod tests;
