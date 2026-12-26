//! Cutting a stream of audio into websocket frames.

use crate::parts::{Dsp, Encoder};
use axum::body::Bytes;
use cq_dsp::adpcm::CODEC_STEREO;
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
    /// Half the difference between left and right, as far as there is any.
    side: Vec<f32>,
    first: u64,
}

/// A frame that still needs its listener's stream number.
pub struct Frame {
    bytes: Vec<u8>,
    /// Where the second channel begins, or the end if there is only one.
    middle: usize,
}

impl Framer {
    pub fn new(dsp: &dyn Dsp, audio_rate: u32, radio_rate: u32) -> Self {
        let frame = (audio_rate / PER_SECOND) as usize;
        let ratio = f64::from(radio_rate) / f64::from(audio_rate);
        Self { encoder: dsp.encoder(), frame, ratio, samples: Vec::with_capacity(frame), side: Vec::new(), first: 0 }
    }

    /// Samples in one frame.
    pub fn frame_len(&self) -> usize {
        self.frame
    }

    /// Forget a half-filled frame after a jump in time.
    pub fn reset(&mut self) {
        self.samples.clear();
        self.side.clear();
    }

    /// `at` is the position of the first sample. `side` is empty while there is one channel.
    pub fn push(&mut self, at: At, mut samples: &[f32], mut side: &[f32], mut done: impl FnMut(&Frame)) {
        let mut used = 0;
        while !samples.is_empty() {
            if self.samples.is_empty() {
                self.first = at.sample + (used as f64 * self.ratio) as u64;
            }
            let take = samples.len().min(self.frame - self.samples.len());
            if !side.is_empty() {
                // It may begin or end anywhere in a frame.
                self.side.resize(self.samples.len(), 0.0);
                self.side.extend_from_slice(&side[..take.min(side.len())]);
                side = &side[take.min(side.len())..];
            }
            self.samples.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            used += take;
            if self.samples.len() == self.frame {
                let mut bytes = Vec::with_capacity(HEADER + self.frame * 2);
                self.encoder.frame(At { epoch: at.epoch, sample: self.first }, &self.samples, &mut bytes);
                let middle = bytes.len();
                if self.side.iter().any(|x| *x != 0.0) {
                    self.side.resize(self.frame, 0.0);
                    self.encoder.side(&self.side, &mut bytes);
                }
                done(&Frame { bytes, middle });
                self.reset();
            }
        }
    }
}

impl From<Vec<u8>> for Frame {
    fn from(bytes: Vec<u8>) -> Self {
        Self { middle: bytes.len(), bytes }
    }
}

impl Frame {
    pub fn has_two(&self) -> bool {
        self.middle < self.bytes.len()
    }

    /// Position of the first sample.
    pub fn start(&self) -> u64 {
        Header::read(&self.bytes).map_or(0, |h| h.at.sample)
    }

    /// With `both` the second channel comes along, if there is one.
    pub fn for_stream(&self, stream: u32, both: bool) -> Bytes {
        let Some(header) = Header::read(&self.bytes) else { return Bytes::new() };
        let both = both && self.has_two();
        let (end, codec) = if both { (self.bytes.len(), CODEC_STEREO) } else { (self.middle, header.codec) };
        let mut out = Vec::with_capacity(end);
        Header { stream, codec, ..header }.write(&mut out);
        out.extend_from_slice(&self.bytes[HEADER..end]);
        out.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect::RealDsp;
    use crate::parts::stand_in::SimpleDsp;
    use cq_dsp::adpcm::decode_both;

    #[test]
    fn frames_know_where_they_start() {
        let mut framer = Framer::new(&SimpleDsp, 12_000, 48_000);
        let mut starts = Vec::new();
        for block in 0..4u64 {
            let at = At { epoch: 1, sample: 1000 + block * 300 * 4 };
            framer.push(at, &[0.5; 300], &[], |f| {
                let bytes = f.for_stream(9, true);
                let header = Header::read(&bytes).expect("header");
                assert_eq!((header.stream, header.count, bytes.len()), (9, 480, 20 + 960));
                starts.push(header.at.sample);
            });
        }
        assert_eq!(starts, [1000, 1000 + 480 * 4]);
    }

    #[test]
    fn whoever_wants_one_channel_gets_a_frame_of_one() {
        let mut framer = Framer::new(&RealDsp, 48_000, 48_000);
        let mut sent = Vec::new();
        for (block, side) in [&[][..], &[], &[0.1; 960], &[], &[], &[], &[0.0; 960], &[0.0; 960]].iter().enumerate() {
            let at = At { epoch: 1, sample: block as u64 * 960 };
            framer.push(at, &[0.2; 960], side, |f| {
                let (one, both) = (f.for_stream(5, false), f.for_stream(5, true));
                let (header, middle, side) = decode_both(&both).expect("a good frame");
                assert_eq!((header.stream, middle.len(), one.len()), (5, 1920, HEADER + 4 + 960));
                assert_eq!(decode_both(&one).map(|(_, m, s)| (m, s.len())), Some((middle, 0)));
                assert_eq!(side.len() + one.len() - HEADER, both.len() - HEADER + if f.has_two() { 956 } else { 0 });
                sent.push(f.has_two());
            });
        }
        assert_eq!(sent, [false, true, false, false]);
    }
}
