//! Playing speech faster without raising its pitch.
//!
//! Short overlapping pieces are taken from the input a little further apart
//! than they are laid down, each shifted slightly so its waveform lines up
//! with the piece before it (WSOLA). A second channel is shifted by the same.

pub struct Stretch {
    speed: f64,
    /// Length of the overlap, and of the output made in each step.
    half: usize,
    /// How far a piece may be shifted to line up.
    search: usize,
    /// Of each channel. The first alone decides.
    input: [Vec<f32>; 2],
    /// Where in `input` the next piece would start without shifting.
    next: f64,
    /// What would have followed the last piece; the next one fades in over it.
    tail: [Vec<f32>; 2],
}

impl Stretch {
    pub fn new(rate: u32, speed: f64) -> Self {
        let half = (rate / 66) as usize; // 15 ms
        let search = half / 2;
        let zeros = |n: usize| [vec![0.0; n], vec![0.0; n]];
        Self { speed, half, search, input: zeros(search), next: search as f64, tail: zeros(half) }
    }

    /// Append the sped-up version of `samples` to `out`, for both channels. The second may
    /// be empty, which is silence. Some input is held back until the next call.
    pub fn push(&mut self, samples: [&[f32]; 2], mut out: [&mut Vec<f32>; 2]) {
        for (input, samples) in self.input.iter_mut().zip(samples) {
            input.extend_from_slice(samples);
        }
        let len = self.input[0].len();
        self.input[1].resize(len, 0.0);
        while self.next as usize + self.search + 2 * self.half <= len {
            let start = self.best_start(self.next as usize);
            for ((input, tail), out) in self.input.iter().zip(&mut self.tail).zip(&mut out) {
                let piece = &input[start..start + 2 * self.half];
                out.extend(tail.iter().zip(piece).enumerate().map(|(i, (old, new))| {
                    let fade = (i as f32 + 0.5) / self.half as f32;
                    old * (1.0 - fade) + new * fade
                }));
                tail.copy_from_slice(&piece[self.half..]);
            }
            self.next += self.half as f64 * self.speed;
        }
        let spent = (self.next as usize).saturating_sub(self.search).min(len);
        self.input.iter_mut().for_each(|input| drop(input.drain(..spent)));
        self.next -= spent as f64;
    }

    /// How much input has been pushed beyond what the output covers, in samples.
    pub fn held_back(&self) -> f64 {
        self.input[0].len() as f64 - self.next
    }

    /// The shift at which the input looks most like the tail.
    fn best_start(&self, around: usize) -> usize {
        let first = around.saturating_sub(self.search);
        let mut best = (f32::NEG_INFINITY, around);
        for start in first..=around + self.search {
            let piece = &self.input[0][start..start + self.half];
            let (mut dot, mut energy) = (0.0f32, 1e-9f32);
            for (a, b) in self.tail[0].iter().zip(piece) {
                dot += a * b;
                energy += b * b;
            }
            let score = dot / energy.sqrt();
            if score > best.0 {
                best = (score, start);
            }
        }
        best.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn faster_but_the_same_pitch_and_level() {
        let tone: Vec<f32> = (0..24_000).map(|i| 0.5 * (TAU * 437.0 * i as f32 / 12_000.0).sin()).collect();
        let mut stretch = Stretch::new(12_000, 1.25);
        let (mut out, mut side) = (Vec::new(), Vec::new());
        for block in tone.chunks(240) {
            stretch.push([block, block], [&mut out, &mut side]);
        }
        assert_eq!(out, side, "both channels stay together");
        let expected = 24_000.0 / 1.25;
        assert!((out.len() as f32 - expected).abs() < 500.0, "{} samples", out.len());
        let steady = &out[1200..out.len() - 1200];
        let crossings = steady.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32;
        let hz = crossings * 12_000.0 / steady.len() as f32;
        assert!((hz - 437.0).abs() < 3.0, "{hz} Hz");
        for piece in steady.as_chunks::<600>().0 {
            let rms = (piece.iter().map(|s| s * s).sum::<f32>() / 600.0).sqrt();
            assert!((0.32..0.38).contains(&rms), "level {rms}");
        }
    }

    #[test]
    fn silence_stays_silent() {
        let mut out = Vec::new();
        let mut side = Vec::new();
        Stretch::new(12_000, 1.25).push([&[0.0; 5000], &[]], [&mut out, &mut side]);
        assert!(out.len() > 3000 && out.len() == side.len() && out.iter().all(|s| *s == 0.0));
    }
}
