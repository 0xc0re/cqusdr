//! IMA ADPCM audio frames as described in [`cq_proto::frame`].

use cq_proto::{
    At,
    frame::{HEADER, Header, Kind},
};

pub const CODEC_PCM: u8 = 0;
pub const CODEC_ADPCM: u8 = 1;
/// The middle as with [`CODEC_ADPCM`], and half the difference of left and right after it.
pub const CODEC_STEREO: u8 = 2;
/// Predictor, step index and a zero byte.
const STATE: usize = 4;

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107,
    118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963,
    1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894,
    6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];
const INDEX_MOVES: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// Where a run of codes stands. Every IMA ADPCM stream decodes this way, whatever its frames look like.
#[derive(Debug, Clone, Copy, Default)]
pub struct State {
    predictor: i32,
    index: i32,
}

impl State {
    /// From what a stream says of itself, however wrong that may be.
    pub fn new(predictor: i16, index: i16) -> Self {
        Self { predictor: predictor.into(), index: i32::from(index).clamp(0, 88) }
    }

    fn encode(&mut self, sample: i16) -> u8 {
        let step = STEPS[self.index as usize];
        let diff = i32::from(sample) - self.predictor;
        let mut code = if diff < 0 { 8 } else { 0 };
        let mut left = diff.abs();
        for (bit, part) in [(4, step), (2, step >> 1), (1, step >> 2)] {
            if left >= part {
                code |= bit;
                left -= part;
            }
        }
        self.decode(code);
        code
    }

    fn write(&mut self, audio: &[f32], out: &mut Vec<u8>) {
        // The step size carries on from the last frame, but the decoder never
        // needs that frame, because it is written down here.
        self.predictor = i32::from(audio.first().map_or(0, |x| to_i16(*x)));
        out.extend((self.predictor as i16).to_le_bytes());
        out.extend([self.index as u8, 0]);
        out.extend(audio.chunks(2).map(|pair| {
            let low = self.encode(to_i16(pair[0]));
            let high = pair.get(1).map_or(0, |x| self.encode(to_i16(*x)));
            low | high << 4
        }));
    }

    /// The first `count` samples in `body` and what follows them. `None` if it is too short.
    fn read(body: &[u8], count: usize) -> Option<(Vec<i16>, &[u8])> {
        let (start, rest) = body.split_at_checked(STATE)?;
        let mut state = State {
            predictor: i32::from(i16::from_le_bytes([start[0], start[1]])),
            index: i32::from(start[2]).min(88),
        };
        let (codes, rest) = rest.split_at_checked(count.div_ceil(2))?;
        Some(((0..count).map(|i| state.decode(codes[i / 2] >> (4 * (i % 2)) & 15)).collect(), rest))
    }

    /// The next sample. Only the low four bits of `code` count.
    pub fn decode(&mut self, code: u8) -> i16 {
        let step = STEPS[self.index as usize];
        let mut change = step >> 3;
        for (bit, part) in [(4, step), (2, step >> 1), (1, step >> 2)] {
            if code & bit != 0 {
                change += part;
            }
        }
        let change = if code & 8 != 0 { -change } else { change };
        self.predictor = (self.predictor + change).clamp(-32768, 32767);
        self.index = (self.index + INDEX_MOVES[usize::from(code & 7)]).clamp(0, 88);
        self.predictor as i16
    }
}

fn to_i16(x: f32) -> i16 {
    (x * 32767.0).round() as i16
}

/// Writes audio frames for one stream.
#[derive(Debug, Clone)]
pub struct Encoder {
    stream: u32,
    state: State,
    side: State,
}

impl Encoder {
    pub fn new(stream: u32) -> Self {
        Self { stream, state: State::default(), side: State::default() }
    }

    /// Append one complete frame. Holds at most 65535 samples; more are dropped.
    pub fn frame(&mut self, at: At, audio: &[f32], out: &mut Vec<u8>) {
        let audio = &audio[..audio.len().min(usize::from(u16::MAX))];
        header(CODEC_ADPCM, self.stream, at, audio.len()).write(out);
        self.state.write(audio, out);
    }

    /// Append the second channel to a frame just written, which becomes one of
    /// [`CODEC_STEREO`] with that in its header. `side` has to be as long as its sound.
    pub fn side(&mut self, side: &[f32], out: &mut Vec<u8>) {
        self.side.write(&side[..side.len().min(usize::from(u16::MAX))], out);
    }
}

/// Append one complete uncompressed frame, for when quality matters more than size.
pub fn pcm_frame(stream: u32, at: At, audio: &[f32], out: &mut Vec<u8>) {
    let audio = &audio[..audio.len().min(usize::from(u16::MAX))];
    header(CODEC_PCM, stream, at, audio.len()).write(out);
    out.extend(audio.iter().flat_map(|x| to_i16(*x).to_le_bytes()));
}

fn header(codec: u8, stream: u32, at: At, count: usize) -> Header {
    Header { kind: Kind::Audio, codec, count: count as u16, stream, at }
}

/// Read an audio frame of any codec, of two channels their middle. `None` if it is damaged.
pub fn decode(frame: &[u8]) -> Option<(Header, Vec<i16>)> {
    decode_both(frame).map(|(header, middle, _)| (header, middle))
}

/// Read an audio frame with half the difference of its channels, which is empty if it has only one.
pub fn decode_both(frame: &[u8]) -> Option<(Header, Vec<i16>, Vec<i16>)> {
    let header = Header::read(frame).filter(|h| h.kind == Kind::Audio)?;
    let body = &frame[HEADER..];
    let count = usize::from(header.count);
    Some(match header.codec {
        CODEC_PCM => {
            let samples = body.get(..count * 2)?.as_chunks().0;
            (header, samples.iter().map(|b| i16::from_le_bytes(*b)).collect(), Vec::new())
        }
        CODEC_ADPCM => (header, State::read(body, count)?.0, Vec::new()),
        CODEC_STEREO => {
            let (middle, rest) = State::read(body, count)?;
            (header, middle, State::read(rest, count)?.0)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(count: usize, phase: usize) -> Vec<f32> {
        (0..count).map(|i| 0.5 * ((i + phase) as f32 * 0.3).sin()).collect()
    }

    fn snr_db(want: &[f32], got: &[i16]) -> f32 {
        let (mut signal, mut error) = (0.0, 0.0);
        for (w, g) in want.iter().zip(got) {
            signal += w * w;
            error += (w - f32::from(*g) / 32767.0).powi(2);
        }
        10.0 * (signal / error).log10()
    }

    #[test]
    fn every_frame_can_be_read_on_its_own() {
        let mut encoder = Encoder::new(9);
        for n in 0..5 {
            let audio = tone(241, n * 241);
            let mut frame = Vec::new();
            encoder.frame(At { epoch: 1, sample: n as u64 }, &audio, &mut frame);
            assert_eq!(frame.len(), HEADER + 4 + 121);
            assert_eq!(frame[HEADER + 3], 0);
            let (header, got) = decode(&frame).expect("a good frame");
            assert_eq!((header.stream, header.at.sample, header.count), (9, n as u64, 241));
            // The very first frame has to find its step size.
            let skip = if n == 0 { 60 } else { 0 };
            let snr = snr_db(&audio[skip..], &got[skip..]);
            assert!(snr > 25.0, "frame {n}: {snr} dB");
        }
    }

    #[test]
    fn the_second_channel_follows_the_first_and_can_be_cut_off() {
        let mut encoder = Encoder::new(3);
        let (middle, side) = (tone(480, 0), tone(480, 77).iter().map(|x| x * 0.1).collect::<Vec<_>>());
        for round in 0..2 {
            let mut frame = Vec::new();
            encoder.frame(At { epoch: 1, sample: 7 }, &middle, &mut frame);
            let mono = frame.len();
            encoder.side(&side, &mut frame);
            assert_eq!(frame.len() - HEADER, 2 * (mono - HEADER));
            let one = decode_both(&frame).expect("still a good frame of one channel");
            assert!(one.2.is_empty());
            frame[1] = CODEC_STEREO;
            let (header, m, s) = decode_both(&frame).expect("a good frame");
            assert_eq!((header.count, &m, s.len()), (480, &one.1, 480));
            if round > 0 {
                assert!(snr_db(&side, &s) > 20.0, "{}", snr_db(&side, &s));
            }
            assert!(decode(&frame[..frame.len() - 1]).is_none() && decode(&frame[..mono]).is_none());
        }
    }

    #[test]
    fn codes_match_the_reference_by_hand() {
        // Step 7: a rise of 7 is code 4, which adds 0 + 7 and moves the index by 2.
        let mut s = State::default();
        assert_eq!((s.encode(7), s.predictor, s.index), (4, 7, 2));
        // Step 9: a fall of 9 is code 12, which adds -(1 + 9).
        assert_eq!((s.encode(-2), s.predictor, s.index), (12, -3, 4));
    }

    #[test]
    fn a_state_from_elsewhere_can_be_anything() {
        for (predictor, index) in [(0, 0), (i16::MIN, i16::MIN), (i16::MAX, i16::MAX), (5, 89)] {
            let mut state = State::new(predictor, index);
            for code in 0..=255 {
                let _ = state.decode(code);
            }
        }
        assert_eq!(State::new(0, 0).decode(4), 7);
    }

    #[test]
    fn loud_and_damaged_input_is_harmless() {
        let mut out = Vec::new();
        Encoder::new(0).frame(At { epoch: 0, sample: 0 }, &[9.0, f32::NAN, -9.0, f32::INFINITY], &mut out);
        assert!(decode(&out).is_some());
        assert!(decode(&out[..out.len() - 1]).is_none());
        out[HEADER + 2] = 255;
        assert!(decode(&out).is_some());
        assert!(decode(&[]).is_none());
        out.clear();
        pcm_frame(1, At { epoch: 0, sample: 5 }, &[0.5, -0.5], &mut out);
        assert_eq!(decode(&out).expect("pcm").1, vec![16384, -16384]);
    }
}
