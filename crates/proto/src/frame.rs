//! Binary websocket frames, little endian.
//!
//! Header, 20 bytes: kind u8, codec u8, count u16, stream u32, epoch u32, sample u64.
//! - Spectrum (kind 1, codec 0): `count` bytes, one per column, each
//!   `(dB above -140) * 1.7` clamped to 0..=255. `stream` is 0 for the row at
//!   the playhead and 1 for an earlier one, sent to fill the picture. Followed by the
//!   view edges as two f64 in hertz, so a late frame can never be drawn in the wrong place.
//! - Close-up (kind 3, codec 0): the same for the surroundings of one receiver, much finer.
//!   `stream` is that receiver's, as in its audio.
//! - Traces (kind 4, codec 0): [`TRACE_COLUMNS`] bytes for each place of the last
//!   [`crate::ClientMsg::Traces`], in its order, lowest frequency first, by the same measure.
//!   `count` is all of them together and `stream` the `serial` of that message. A place the radio
//!   doesn't cover has zeros. Eight a second, finer than anything else.
//! - Audio (kind 2): `stream` is the id from `Opened`, `count` the number of samples.
//!   Codec 0 is i16 PCM. Codec 1 is IMA ADPCM: predictor i16, step index u8, zero u8,
//!   then `count` 4-bit codes, low nibble first; the predictor is the value before
//!   the first one, not a sample itself. Every frame starts fresh, so a lost one never
//!   damages the next. Codec 2 is the same for two channels: first codec 1 for their
//!   middle, `(left + right) / 2`, then in the same way, with a start of its own, half their
//!   difference, `(left - right) / 2`. `count` is for each. Only receivers that asked for
//!   `stereo` get it, and only while there is a second channel, so it may change from
//!   frame to frame. Whoever leaves the second part out has the station in mono.

use crate::types::At;

pub const HEADER: usize = 20;
/// Columns for each place in a frame of traces.
pub const TRACE_COLUMNS: usize = 24;
pub const DB_FLOOR: f32 = -140.0;
pub const DB_SCALE: f32 = 1.7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "types", derive(ts_rs::TS), ts(rename = "FrameKind", type = "FrameKinds[keyof FrameKinds]"))]
pub enum Kind {
    Spectrum = 1,
    Audio = 2,
    CloseUp = 3,
    Trace = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "types", derive(ts_rs::TS), ts(rename = "FrameHeader"))]
pub struct Header {
    pub kind: Kind,
    pub codec: u8,
    pub count: u16,
    pub stream: u32,
    pub at: At,
}

pub fn db_to_byte(db: f32) -> u8 {
    ((db - DB_FLOOR) * DB_SCALE).clamp(0.0, 255.0) as u8
}

impl Header {
    pub fn write(&self, out: &mut Vec<u8>) {
        out.push(self.kind as u8);
        out.push(self.codec);
        out.extend(self.count.to_le_bytes());
        out.extend(self.stream.to_le_bytes());
        out.extend(self.at.epoch.to_le_bytes());
        out.extend(self.at.sample.to_le_bytes());
    }

    pub fn read(b: &[u8]) -> Option<Self> {
        let b: &[u8; HEADER] = b.get(..HEADER)?.try_into().ok()?;
        let kind = match b[0] {
            1 => Kind::Spectrum,
            2 => Kind::Audio,
            3 => Kind::CloseUp,
            4 => Kind::Trace,
            _ => return None,
        };
        Some(Self {
            kind,
            codec: b[1],
            count: u16::from_le_bytes([b[2], b[3]]),
            stream: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            at: At {
                epoch: u32::from_le_bytes([b[8], b[9], b[10], b[11]]),
                sample: u64::from_le_bytes([b[12], b[13], b[14], b[15], b[16], b[17], b[18], b[19]]),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trips() {
        let h = Header { kind: Kind::Audio, codec: 1, count: 960, stream: 7, at: At { epoch: 2, sample: 1 << 40 } };
        let mut b = Vec::new();
        h.write(&mut b);
        assert_eq!(b.len(), HEADER);
        assert_eq!(Header::read(&b), Some(h));
        assert_eq!(Header::read(&b[..19]), None);
    }

    #[test]
    fn levels_stay_in_range() {
        assert_eq!(db_to_byte(-500.0), 0);
        assert_eq!(db_to_byte(50.0), 255);
    }
}
