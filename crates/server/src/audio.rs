//! Cutting a stream of audio into websocket frames.

use crate::parts::{Dsp, Encoder};
use axum::body::Bytes;
use cq_proto::{
    At,
    frame::{HEADER, Header},
};

/// Frames per second: 40 ms each.
pub const PER_SECOND: u32 = 25;

/// Collects samples until a frame is full.
pub struct Framer {
    encoder: Box<dyn Encoder>,
    frame: usize,
    /// Radio samples per audio sample.
    ratio: f64,
    samples: Vec<f32>,
    first: u64,
}

/// A frame that still needs its listener's stream number.
pub struct Frame(pub Vec<u8>);

impl Framer {
    pub fn new(dsp: &dyn Dsp, audio_rate: u32, radio_rate: u32) -> Self {
        let frame = (audio_rate / PER_SECOND) as usize;
        let ratio = f64::from(radio_rate) / f64::from(audio_rate);
        Self { encoder: dsp.encoder(), frame, ratio, samples: Vec::with_capacity(frame), first: 0 }
    }

    /// Samples in one frame.
    pub fn frame_len(&self) -> usize {
        self.frame
    }

    /// Forget a half-filled frame after a jump in time.
    pub fn reset(&mut self) {
        self.samples.clear();
    }

    /// `at` is the position of the first sample.
    pub fn push(&mut self, at: At, mut samples: &[f32], mut done: impl FnMut(&Frame)) {
        let mut used = 0;
        while !samples.is_empty() {
            if self.samples.is_empty() {
                self.first = at.sample + (used as f64 * self.ratio) as u64;
            }
            let take = samples.len().min(self.frame - self.samples.len());
            self.samples.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            used += take;
            if self.samples.len() == self.frame {
                let mut frame = Vec::with_capacity(HEADER + self.frame * 2);
                self.encoder.frame(At { epoch: at.epoch, sample: self.first }, &self.samples, &mut frame);
                done(&Frame(frame));
                self.samples.clear();
            }
        }
    }
}

impl Frame {
    /// Position of the first sample.
    pub fn start(&self) -> u64 {
        Header::read(&self.0).map_or(0, |h| h.at.sample)
    }

    pub fn for_stream(&self, stream: u32) -> Bytes {
        let Some(header) = Header::read(&self.0) else { return Bytes::new() };
        let mut out = Vec::with_capacity(self.0.len());
        Header { stream, ..header }.write(&mut out);
        out.extend_from_slice(&self.0[HEADER..]);
        out.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::stand_in::SimpleDsp;

    #[test]
    fn frames_know_where_they_start() {
        let mut framer = Framer::new(&SimpleDsp, 12_000, 48_000);
        let mut starts = Vec::new();
        for block in 0..4u64 {
            let at = At { epoch: 1, sample: 1000 + block * 300 * 4 };
            framer.push(at, &[0.5; 300], |f| {
                let bytes = f.for_stream(9);
                let header = Header::read(&bytes).expect("header");
                assert_eq!((header.stream, header.count, bytes.len()), (9, 480, 20 + 960));
                starts.push(header.at.sample);
            });
        }
        assert_eq!(starts, [1000, 1000 + 480 * 4]);
    }
}
