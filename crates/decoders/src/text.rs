//! Wraps a character engine as a [`Decoder`]: tuning range, positions, output.

use crate::{clock::Clock, filter::Decimator};
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Input, Iq, Payload, Samples};

/// Characters this close together go out as one piece of text.
const PIECE_S: f64 = 1.0;

/// One received character.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Char {
    /// When it began, in engine samples since the start.
    pub pos: f64,
    pub text: char,
    /// Where the signal really was, relative to the tuned frequency.
    pub offset_hz: f32,
    /// In 2500 Hz of noise, like the other amateur modes.
    pub snr_db: Option<f32>,
}

/// Turns a slow complex signal into characters.
pub trait Engine: Send {
    fn feed(&mut self, samples: &[Iq], out: &mut Vec<Char>);
    fn reset(&mut self);
}

pub struct TextDecoder<E> {
    info: &'static DecoderInfo,
    freq_hz: f64,
    rate: u32,
    factor: usize,
    clock: Clock,
    decimator: Decimator,
    engine: E,
    slow: Vec<Iq>,
    chars: Vec<Char>,
    wrong_input: bool,
}

impl<E: Engine> TextDecoder<E> {
    /// The engine gets every `factor`-th sample of what lies within `cutoff_hz`.
    pub fn new(
        info: &'static DecoderInfo,
        freq_hz: f64,
        raw_rate: Option<u32>,
        factor: usize,
        cutoff_hz: f32,
        engine: E,
    ) -> Self {
        let rate = match info.input {
            Input::Iq { rate } | Input::Audio { rate, .. } => rate,
            Input::Wideband => 0,
        };
        Self {
            info,
            freq_hz,
            rate,
            factor,
            clock: Clock::new(rate, raw_rate),
            decimator: Decimator::new(rate as f32, factor, cutoff_hz),
            engine,
            slow: Vec::new(),
            chars: Vec::new(),
            wrong_input: false,
        }
    }

    fn restart(&mut self) {
        self.decimator.reset();
        self.engine.reset();
    }

    fn deliver(&mut self, out: &mut Vec<Decoded>) {
        let limit = PIECE_S * f64::from(self.rate) / self.factor as f64;
        let mut rest = &self.chars[..];
        while let Some(first) = rest.first() {
            let n = rest.iter().position(|c| c.pos > first.pos + limit).unwrap_or(rest.len());
            let (piece, later) = rest.split_at(n);
            out.push(Decoded {
                decoder: self.info.id.into(),
                at: self.clock.at(first.pos.max(0.0) * self.factor as f64),
                freq_hz: self.freq_hz + f64::from(first.offset_hz),
                snr_db: first.snr_db,
                drift: None,
                topic: self.info.topic,
                payload: Payload::Stream { text: piece.iter().map(|c| c.text).collect() },
            });
            rest = later;
        }
        self.chars.clear();
    }
}

impl<E: Engine> Decoder for TextDecoder<E> {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Iq(iq) = samples else {
            if !self.wrong_input {
                tracing::error!(decoder = self.info.id, "needs raw signal but was given something else");
                self.wrong_input = true;
            }
            return;
        };
        if !self.clock.advance(at, iq.len()) {
            self.restart();
        }
        self.slow.clear();
        self.decimator.push(iq, &mut self.slow);
        self.engine.feed(&self.slow, &mut self.chars);
        self.deliver(out);
    }

    fn reset(&mut self) {
        self.clock.reset();
        self.restart();
    }
}
