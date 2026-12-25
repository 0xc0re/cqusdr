//! The shared forward transform.
//!
//! Each block transforms 40 ms of signal and moves on by 20 ms. Channels filter
//! by multiplying bins, which is right for the middle 20 ms of the block as long
//! as their filters reach no further than 10 ms each way (overlap-save). Bins
//! are 25 Hz apart at every sample rate.

use crate::{BLOCKS_PER_SECOND, DspError, fft::Transform};
use cq_proto::{At, Epoch, Iq};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub const BIN_HZ: f64 = 25.0;
/// Blocks kept for reuse. More are allocated if readers hold on to them.
const POOL: usize = 8;

/// Blackman-Harris window, applied as a sum over neighboring bins. A steady
/// tone of amplitude 1 reads as power 1.
const W: [f32; 4] = [1.0, -0.680_54, 0.196_907, -0.016_279];
/// White noise reads this much higher than its power per bin.
pub const NOISE_BINS: f32 = 2.004;

/// 20 ms of signal as frequency bins, shared by everything that listens to it.
pub struct Block {
    at: At,
    rate: u32,
    bins: Vec<Iq>,
    power: OnceLock<Vec<f32>>,
    spare: Mutex<Vec<f32>>,
}

impl Block {
    /// The first sample this block stands for. Blocks follow each other without gaps.
    pub fn at(&self) -> At {
        self.at
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Raw samples this block stands for.
    pub fn len(&self) -> usize {
        self.bins.len() / 2
    }

    pub fn is_empty(&self) -> bool {
        self.bins.is_empty()
    }

    /// Bins in FFT order, starting at the center frequency.
    pub(crate) fn bins(&self) -> &[Iq] {
        &self.bins
    }

    /// Windowed power `k` bins from the center, for looking at a few bins.
    pub(crate) fn power_at(&self, k: i64) -> f32 {
        let n = self.bins.len() as i64;
        let b = |d: i64| self.bins[(k + d).rem_euclid(n) as usize];
        windowed([b(-3), b(-2), b(-1), b(0), b(1), b(2), b(3)]) / (n as f32 * n as f32)
    }

    /// Windowed power of every bin, lowest frequency first; the center is in the
    /// middle. Worked out by the first reader and shared with the rest.
    pub fn power(&self) -> &[f32] {
        self.power.get_or_init(|| {
            let n = self.bins.len();
            let scale = 1.0 / (n as f32 * n as f32);
            let mut out = std::mem::take(&mut *self.spare.lock().unwrap_or_else(PoisonError::into_inner));
            out.clear();
            let half = (n / 2) as i64;
            out.extend((-half..-half + 3).map(|k| self.power_at(k)));
            // Both halves of the FFT order, minus the few bins next to a wrap.
            let row = |part: &[Iq], out: &mut Vec<f32>| {
                out.extend(part.windows(7).map(|w| windowed([w[0], w[1], w[2], w[3], w[4], w[5], w[6]]) * scale));
            };
            row(&self.bins[n / 2..], &mut out);
            out.extend((-3..3).map(|k| self.power_at(k)));
            row(&self.bins[..n / 2], &mut out);
            out.extend((half - 3..half).map(|k| self.power_at(k)));
            out
        })
    }
}

#[inline(always)]
fn windowed(b: [Iq; 7]) -> f32 {
    let re = b[3].re * W[0] + (b[2].re + b[4].re) * W[1] + (b[1].re + b[5].re) * W[2] + (b[0].re + b[6].re) * W[3];
    let im = b[3].im * W[0] + (b[2].im + b[4].im) * W[1] + (b[1].im + b[5].im) * W[2] + (b[0].im + b[6].im) * W[3];
    re * re + im * im
}

/// Turns raw samples of one epoch into blocks.
pub struct Channelizer {
    epoch: Epoch,
    transform: Transform,
    buffer: Vec<Iq>,
    filled: usize,
    /// Position of the first sample the next block stands for.
    next: u64,
    pool: Vec<Arc<Block>>,
}

impl Channelizer {
    pub fn new(epoch: Epoch) -> Result<Self, DspError> {
        if !epoch.rate.is_multiple_of(100) || !(24_000..=20_000_000).contains(&epoch.rate) {
            return Err(DspError::BadRate(epoch.rate));
        }
        let len = (epoch.rate / BLOCKS_PER_SECOND * 2) as usize;
        Ok(Self {
            epoch,
            transform: Transform::forward(len),
            buffer: vec![Iq::default(); len],
            filled: 0,
            next: 0,
            pool: Vec::new(),
        })
    }

    pub fn epoch(&self) -> &Epoch {
        &self.epoch
    }

    /// Take samples starting at position `first` and append the finished blocks.
    /// If they don't follow on the last call, a new run starts at `first`.
    /// A block needs 10 ms of signal beyond its own 20 ms.
    pub fn push(&mut self, first: u64, mut samples: &[Iq], out: &mut Vec<Arc<Block>>) {
        let len = self.buffer.len();
        let expected = self.next + self.filled as u64;
        if self.filled == 0 || expected != first + (len / 4) as u64 {
            self.buffer[..len / 4].fill(Iq::default());
            self.filled = len / 4;
            self.next = first;
        }
        while !samples.is_empty() {
            let (now, later) = samples.split_at(samples.len().min(len - self.filled));
            self.buffer[self.filled..][..now.len()].copy_from_slice(now);
            self.filled += now.len();
            samples = later;
            if self.filled == len {
                out.push(self.finish_block());
                self.buffer.copy_within(len / 2.., 0);
                self.filled = len / 2;
                self.next += (len / 2) as u64;
            }
        }
    }

    fn finish_block(&mut self) -> Arc<Block> {
        let free = self.pool.iter_mut().position(|b| Arc::get_mut(b).is_some());
        let mut block = match free {
            Some(i) => self.pool.swap_remove(i),
            None => Arc::new(Block {
                at: At { epoch: self.epoch.id, sample: 0 },
                rate: self.epoch.rate,
                bins: vec![Iq::default(); self.buffer.len()],
                power: OnceLock::new(),
                spare: Mutex::default(),
            }),
        };
        if let Some(b) = Arc::get_mut(&mut block) {
            b.at.sample = self.next;
            b.bins.copy_from_slice(&self.buffer);
            if let Some(old) = b.power.take() {
                *b.spare.get_mut().unwrap_or_else(PoisonError::into_inner) = old;
            }
            self.transform.run(&mut b.bins);
        }
        if self.pool.len() < POOL {
            self.pool.push(block.clone());
        }
        block
    }
}
