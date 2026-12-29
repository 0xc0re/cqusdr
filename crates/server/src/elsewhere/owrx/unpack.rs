//! From the bytes of a site to samples.

use cq_dsp::adpcm::State;

const SYNC: [u8; 4] = *b"SYNC";
/// `SYNC`, the step index and the predictor.
const HEAD: usize = 8;
/// Bytes of codes after each.
const BLOCK: usize = 1001;
const LAST_STEP: i16 = 88;

/// Unpacks compressed sound: IMA ADPCM with the low half of each byte first, and before
/// every 1001 bytes of it `SYNC`, the step index and the predictor. All of this may be
/// cut anywhere between two messages.
#[derive(Default)]
pub struct Unpacker {
    state: State,
    /// Bytes of this block that are still to come. 0 if a `SYNC` has to be next.
    left: usize,
    /// What may be the beginning of a head.
    held: Vec<u8>,
    /// It has found a head and nothing was skipped since.
    follows: bool,
    /// How often it lost its place so far. The beginning is no loss.
    pub breaks: u32,
}

impl Unpacker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append the samples in this message to `out`. False if they don't follow what came
    /// before: something was skipped, which lasts until the next `SYNC`, or a new `SYNC`
    /// came too soon, as when the site begins afresh. Then only what follows the break
    /// is added, which may be nothing.
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<f32>) -> bool {
        let start = out.len();
        let mut whole = true;
        for byte in bytes {
            self.held.push(*byte);
            while !self.may_be_head() {
                let code = self.held.remove(0);
                if self.left > 0 {
                    self.left -= 1;
                    out.extend([code, code >> 4].map(|c| full_scale(self.state.decode(c))));
                } else {
                    self.breaks += u32::from(std::mem::take(&mut self.follows));
                    whole = false;
                    out.truncate(start);
                }
            }
            if let [_, _, _, _, a, b, c, d] = self.held[..] {
                if self.left > 0 {
                    self.breaks += 1;
                    whole = false;
                    out.truncate(start);
                }
                self.follows = true;
                self.state = State::new(i16::from_le_bytes([c, d]), i16::from_le_bytes([a, b]));
                self.left = BLOCK;
                self.held.clear();
            }
        }
        whole
    }

    /// Whether what is held could still become a head, or is one. True if it is empty.
    fn may_be_head(&self) -> bool {
        let held = &self.held[..];
        let count = held.len().min(SYNC.len());
        held[..count] == SYNC[..count]
            && (held.len() < HEAD || (0..=LAST_STEP).contains(&i16::from_le_bytes([held[4], held[5]])))
    }
}

/// Sound that isn't compressed: 16 bits each, the low byte first.
#[derive(Default)]
pub struct Plain {
    /// Half a sample from the end of the last message.
    half: Option<u8>,
}

impl Plain {
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<f32>) {
        for byte in bytes {
            match self.half.take() {
                Some(low) => out.push(full_scale(i16::from_le_bytes([low, *byte]))),
                None => self.half = Some(*byte),
            }
        }
    }
}

fn full_scale(sample: i16) -> f32 {
    f32::from(sample) / 32768.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two blocks and what they mean, by the plainest reading of the format.
    fn blocks(seed: u32) -> (Vec<u8>, Vec<f32>) {
        let (mut bytes, mut samples, mut x) = (Vec::new(), Vec::new(), seed);
        for (index, predictor) in [(3_i16, -200_i16), (40, 1234)] {
            bytes.extend(SYNC);
            bytes.extend(index.to_le_bytes());
            bytes.extend(predictor.to_le_bytes());
            let mut state = State::new(predictor, index);
            for n in 0..BLOCK {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Many beginnings of a head that is none, but not at the end, where it would wait.
                let code = if x >> 30 == 0 && n + 1 < BLOCK { SYNC[(x >> 20) as usize % 4] } else { (x >> 24) as u8 };
                bytes.push(code);
                samples.push(full_scale(state.decode(code & 15)));
                samples.push(full_scale(state.decode(code >> 4)));
            }
        }
        (bytes, samples)
    }

    #[test]
    fn the_format_byte_by_byte() {
        // Step 0 is 7: code 4 adds 0 + 7 and goes to step 9, where code 12 takes 1 + 9 away.
        let mut out = Vec::new();
        assert!(Unpacker::new().push(&[b'S', b'Y', b'N', b'C', 0, 0, 100, 0, 0xc4], &mut out));
        assert_eq!(out, [107.0 / 32768.0, 97.0 / 32768.0]);
    }

    #[test]
    fn it_may_be_cut_anywhere() {
        let (bytes, samples) = blocks(1);
        assert_eq!(samples.len(), 4 * BLOCK);
        for size in (1..=40).chain([999, 1000, 1001, 1008, 1009, 1010, 5000]) {
            let (mut unpacker, mut out) = (Unpacker::new(), Vec::new());
            assert!(bytes.chunks(size).all(|piece| unpacker.push(piece, &mut out)), "{size}");
            assert!(out == samples, "{size}");
        }
    }

    #[test]
    fn it_finds_its_place_again() {
        let (bytes, samples) = blocks(2);
        let second = &samples[2 * BLOCK..];
        // Begins in the middle, and later leaves out some.
        for missing in [0..500, 600..700, 1000..1009] {
            let (mut unpacker, mut out) = (Unpacker::new(), Vec::new());
            let cut = [&bytes[..missing.start], &bytes[missing.end..]].concat();
            let whole = cut.chunks(64).map(|piece| unpacker.push(piece, &mut out)).filter(|whole| !whole).count();
            assert!(whole > 0 && out.ends_with(&second[out.len().min(140)..]), "{missing:?}");
        }
        // Without its head a block is lost, and only then.
        let (mut unpacker, mut out) = (Unpacker::new(), Vec::new());
        assert!(unpacker.push(&bytes[..HEAD + BLOCK], &mut out));
        out.clear();
        assert!(!unpacker.push(&bytes[HEAD + BLOCK + 3..], &mut out) && out.is_empty());
        assert!(!unpacker.push(b"zz", &mut out) && unpacker.push(&bytes, &mut out));
        assert!(out == samples);
    }

    #[test]
    fn a_break_counts_once_however_long_it_lasts() {
        let (bytes, _) = blocks(4);
        let (mut unpacker, mut out) = (Unpacker::new(), Vec::new());
        let mut breaks = |pieces: &[&[u8]]| {
            for piece in pieces.iter().flat_map(|p| p.chunks(50)) {
                unpacker.push(piece, &mut out);
            }
            unpacker.breaks
        };
        assert_eq!(breaks(&[&[9; 500], &bytes, &bytes]), 0, "it begins in the middle");
        assert_eq!(breaks(&[&[9; 5000]]), 1, "a hundred messages without a head");
        assert_eq!(breaks(&[&bytes, &bytes[..100], &bytes]), 2, "a head too soon");
        assert_eq!(breaks(&[&bytes[..HEAD + BLOCK], &[9; 4]].repeat(5)), 7);
    }

    #[test]
    fn a_site_that_begins_afresh_is_followed_at_once() {
        let (bytes, samples) = blocks(3);
        let (mut unpacker, mut out) = (Unpacker::new(), Vec::new());
        assert!(unpacker.push(&bytes[..500], &mut out));
        out.clear();
        assert!(!unpacker.push(&bytes, &mut out));
        assert!(out == samples, "only what follows the break");
    }

    #[test]
    fn nonsense_gives_nothing_or_noise() {
        let mut x = 9_u32;
        let mut junk = |_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        };
        let (mut unpacker, mut out) = (Unpacker::new(), Vec::new());
        assert!(!unpacker.push(&(0..100_000).map(&mut junk).collect::<Vec<_>>(), &mut out));
        assert!(out.is_empty());
        // A head whose step cannot be.
        assert!(!unpacker.push(b"SYNC\x59\x00\x00\x00zzzz", &mut out));
        assert!(!unpacker.push(b"SYNC\xff\xff\x00\x00zzzz", &mut out));
        assert!(out.is_empty());
        assert!(!unpacker.push(b"SYNSYNCSYNC\x01\x00\x00\x00zz", &mut out));
        assert_eq!(out.len(), 4);
        assert!(out.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn a_sample_may_be_cut_in_half() {
        let (mut plain, mut out) = (Plain::default(), Vec::new());
        for piece in [&[0, 0x40, 0][..], &[], &[0xc0], &[0, 0x80]] {
            plain.push(piece, &mut out);
        }
        assert_eq!(out, [0.5, -0.5, -1.0]);
    }
}
