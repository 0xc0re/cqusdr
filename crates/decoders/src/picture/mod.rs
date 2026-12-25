//! Pictures sent as a tone whose pitch is the brightness.

mod fax;
mod sstv;

pub use fax::Fax;
pub use sstv::Sstv;

use crate::{RATE, clock::Clock, filter::Decimator};
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Iq, Payload, Samples};
use std::f32::consts::{PI, TAU};

/// Middle of the tones, from sync at 1200 Hz to white at 2300 Hz, above the dial frequency.
const MIDDLE_HZ: f32 = 1750.0;
const BLACK_HZ: f32 = 1500.0;
const WHITE_HZ: f32 = 2300.0;
/// Reaches a little further than the tones do, for signals not tuned exactly.
const REACH_HZ: f32 = 850.0;
const TAPS: usize = 49;

/// One finished line of a picture.
pub struct Line {
    pub picture: u32,
    pub number: u16,
    pub width: u16,
    pub rgb: Vec<u8>,
    /// Where it began, in samples since the start.
    pub pos: f64,
}

/// Turns pitch, in hertz for every sample, into lines.
pub trait Engine: Send {
    fn feed(&mut self, pitch: &[f32], out: &mut Vec<Line>);
    fn reset(&mut self);
}

/// Hears the pitch of the strongest tone in reach.
struct Ear {
    filter: Decimator,
    turn: usize,
    last: Iq,
    moved: Vec<Iq>,
    clean: Vec<Iq>,
}

impl Ear {
    fn new() -> Self {
        Self {
            filter: Decimator::with_length(RATE as f32, 1, REACH_HZ, TAPS),
            turn: 0,
            last: Iq::default(),
            moved: Vec::new(),
            clean: Vec::new(),
        }
    }

    fn pitch(&mut self, iq: &[Iq], out: &mut Vec<f32>) {
        self.moved.clear();
        for z in iq {
            // The middle divides the sample rate into 48 steps of 7.
            self.moved.push(z * Iq::from_polar(1.0, -TAU * (self.turn * 7 % 48) as f32 / 48.0));
            self.turn = (self.turn + 1) % 48;
        }
        self.clean.clear();
        self.filter.push(&self.moved, &mut self.clean);
        for z in &self.clean {
            let turned = z * self.last.conj();
            self.last = *z;
            out.push(MIDDLE_HZ + turned.im.atan2(turned.re) / (2.0 * PI) * RATE as f32);
        }
    }
}

pub struct PictureDecoder<E> {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    ear: Ear,
    engine: E,
}

impl<E: Engine> PictureDecoder<E> {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>, engine: E) -> Self {
        Self { info, freq_hz, clock: Clock::new(RATE, raw_rate), ear: Ear::new(), engine }
    }
}

impl<E: Engine> Decoder for PictureDecoder<E> {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Iq(iq) = samples else { return };
        if !self.clock.advance(at, iq.len()) {
            self.ear = Ear::new();
            self.engine.reset();
        }
        let (mut pitch, mut lines) = (Vec::with_capacity(iq.len()), Vec::new());
        self.ear.pitch(iq, &mut pitch);
        self.engine.feed(&pitch, &mut lines);
        out.extend(lines.into_iter().map(|l| Decoded {
            decoder: self.info.id.into(),
            at: self.clock.at(l.pos),
            freq_hz: self.freq_hz + f64::from(MIDDLE_HZ),
            snr_db: None,
            drift: None,
            topic: self.info.topic,
            payload: Payload::Picture { id: l.picture, width: l.width, line: l.number, rgb: l.rgb },
        }));
    }

    fn reset(&mut self) {
        self.clock.reset();
        self.ear = Ear::new();
        self.engine.reset();
    }
}

/// Black to white, 0 to 1 and a little beyond.
fn brightness(hz: f32) -> f32 {
    (hz - BLACK_HZ) / (WHITE_HZ - BLACK_HZ)
}

fn to_byte(x: f32) -> u8 {
    (x * 255.0).clamp(0.0, 255.0) as u8
}

fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len().max(1) as f32
}

#[cfg(test)]
mod testkit {
    use super::*;
    use crate::testkit::{Rng, add_noise, run};

    /// A transmitter: holds each pitch for a time, without jumps in phase.
    #[derive(Default)]
    pub struct Tones {
        pub signal: Vec<Iq>,
        phase: f64,
        time: f64,
    }

    impl Tones {
        pub fn hold(&mut self, hz: f32, ms: f64) {
            self.time += ms * f64::from(RATE) / 1000.0;
            while (self.signal.len() as f64) < self.time {
                self.phase = (self.phase + f64::from(hz) / f64::from(RATE)).fract();
                self.signal.push(Iq::from_polar(1.0, (self.phase * std::f64::consts::TAU) as f32));
            }
        }

        pub fn shade(&mut self, brightness: f32, ms: f64) {
            self.hold(BLACK_HZ + brightness * (WHITE_HZ - BLACK_HZ), ms);
        }
    }

    pub fn receive(id: &str, mut signal: Vec<Iq>, snr_db: f32) -> Vec<(u32, u16, u16, Vec<u8>)> {
        add_noise(&mut signal, snr_db, &mut Rng(7));
        let mut decoder = crate::create(id, 14_230_000.0).expect("always there");
        let lines = run(&mut *decoder, &signal).into_iter().map(|d| match d.payload {
            Payload::Picture { id, width, line, rgb } => (id, width, line, rgb),
            other => panic!("{other:?}"),
        });
        lines.collect()
    }

    /// Average difference between two lines, of 255.
    pub fn difference(a: &[u8], b: &[u8]) -> f32 {
        assert_eq!(a.len(), b.len());
        a.iter().zip(b).map(|(a, b)| f32::from(a.abs_diff(*b))).sum::<f32>() / a.len() as f32
    }
}
