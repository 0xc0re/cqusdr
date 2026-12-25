//! Turns samples into the bytes a program wants to read.

use super::Format;
use cq_proto::{Iq, Samples};
use std::f32::consts::PI;

/// Remembers what the next samples need from the last ones.
pub struct Shape {
    format: Format,
    last: Iq,
}

impl Shape {
    pub fn new(format: Format) -> Self {
        Self { format, last: Iq::default() }
    }

    pub fn bytes(&mut self, samples: Samples<'_>) -> Vec<u8> {
        let iq = match samples {
            Samples::Audio(audio) => return plain(audio.iter().copied(), self.format),
            Samples::Iq(iq) => iq,
        };
        match self.format {
            Format::Fm => iq.iter().flat_map(|z| i16_bytes(self.swing(*z))).collect(),
            _ => plain(iq.iter().flat_map(|z| [z.re, z.im]), self.format),
        }
    }

    /// How far the phase turned since the last sample, 1.0 for half a turn.
    fn swing(&mut self, z: Iq) -> f32 {
        let turned = z * self.last.conj();
        self.last = z;
        turned.im.atan2(turned.re) / PI
    }
}

fn plain(values: impl Iterator<Item = f32>, format: Format) -> Vec<u8> {
    match format {
        Format::F32 => values.flat_map(f32::to_le_bytes).collect(),
        Format::I16 | Format::Fm => values.flat_map(i16_bytes).collect(),
        Format::Louder(times) => values.flat_map(|x| i16_bytes(x * f32::from(times))).collect(),
    }
}

fn i16_bytes(x: f32) -> [u8; 2] {
    ((x * 32767.0) as i16).to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(turns: f32, n: usize) -> Vec<Iq> {
        (0..n).map(|i| Iq::from_polar(0.5, TAU * turns * i as f32)).collect()
    }

    fn i16s(bytes: &[u8]) -> Vec<i16> {
        bytes.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
    }

    #[test]
    fn fm_gives_the_swing_across_blocks() {
        let mut shape = Shape::new(Format::Fm);
        let iq = tone(0.125, 100);
        let mut bytes = shape.bytes(Samples::Iq(&iq[..37]));
        bytes.extend(shape.bytes(Samples::Iq(&iq[37..])));
        // An eighth of a turn per sample is a quarter of the range.
        assert!(i16s(&bytes)[1..].iter().all(|s| s.abs_diff(8191) < 8));
    }

    #[test]
    fn louder_stops_at_the_limit() {
        let bytes = Shape::new(Format::Louder(8)).bytes(Samples::Iq(&[Iq::new(0.01, -0.9)]));
        assert_eq!(i16s(&bytes), [2621, i16::MIN]);
    }
}
