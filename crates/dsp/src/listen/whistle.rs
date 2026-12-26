//! Finds steady whistles (stray carriers) and notches them out. Speech changes
//! all the time, so a pitch that stays put for over a second isn't speech.

use crate::{fft::Transform, filter::Biquad};
use cq_proto::Iq;
use std::f32::consts::TAU;

const MAX_NOTCHES: usize = 4;
const NOTCH_WIDTH_HZ: f64 = 50.0;
/// Blocks per half of the watching time.
const HALF: u32 = 40;
/// How far the quietest moment of a whistle stands above its neighbors.
const STANDS_OUT: f32 = 8.0;

struct Notch {
    hz: f32,
    /// For each channel.
    filters: [Biquad; 2],
    mix: f32,
    wanted: bool,
}

pub struct WhistleFilter {
    rate: u32,
    transform: Transform,
    recent: Vec<f32>,
    now: Vec<Iq>,
    before: Vec<Iq>,
    smooth: Vec<f32>,
    /// Quietest moment of each bin in this and the previous half.
    quietest: [Vec<f32>; 2],
    blocks: u32,
    halves: u32,
    notches: Vec<Notch>,
}

impl WhistleFilter {
    pub fn new(rate: u32) -> Self {
        let len = (rate / 25) as usize;
        let bins = len / 2;
        Self {
            rate,
            transform: Transform::forward(len),
            recent: vec![0.0; len],
            now: vec![Iq::default(); len],
            before: vec![Iq::default(); len],
            smooth: vec![0.0; bins],
            quietest: [vec![f32::MAX; bins], vec![f32::MAX; bins]],
            blocks: 0,
            halves: 0,
            notches: Vec::with_capacity(MAX_NOTCHES),
        }
    }

    pub fn run(&mut self, on: bool, audio: &mut [f32], side: &mut [f32]) {
        if on {
            self.watch(audio);
        } else {
            (self.blocks, self.halves) = (0, 0);
            self.notches.iter_mut().for_each(|n| n.wanted = false);
        }
        let step = 1.0 / (0.05 * self.rate as f32);
        for n in &mut self.notches {
            let aim = if n.wanted { 1.0 } else { 0.0 };
            let from = n.mix;
            for (filter, channel) in n.filters.iter_mut().zip([&mut *side, &mut *audio]) {
                n.mix = from;
                for x in channel.iter_mut() {
                    n.mix += (aim - n.mix).clamp(-step, step);
                    *x += (filter.step(*x) - *x) * n.mix;
                }
            }
        }
        self.notches.retain(|n| n.wanted || n.mix > 0.0);
    }

    fn watch(&mut self, audio: &[f32]) {
        let len = self.recent.len();
        self.recent.copy_within(audio.len().., 0);
        self.recent[len - audio.len()..].copy_from_slice(audio);
        std::mem::swap(&mut self.now, &mut self.before);
        for (i, (z, x)) in self.now.iter_mut().zip(&self.recent).enumerate() {
            *z = Iq::new(x * (0.5 - 0.5 * (TAU * i as f32 / len as f32).cos()), 0.0);
        }
        self.transform.run(&mut self.now);
        for ((s, z), q) in self.smooth.iter_mut().zip(&self.now).zip(&mut self.quietest[0]) {
            *s += (z.norm_sqr() - *s) * 0.5;
            // Give the average a moment to settle after switching on.
            if self.halves > 0 || self.blocks > 10 {
                *q = q.min(*s);
            }
        }
        self.blocks += 1;
        if self.blocks == HALF {
            self.blocks = 0;
            self.halves += 1;
            if self.halves >= 2 {
                self.place_notches();
            }
            self.quietest.swap(0, 1);
            self.quietest[0].fill(f32::MAX);
        }
    }

    fn place_notches(&mut self) {
        let steady: Vec<f32> = self.quietest[0].iter().zip(&self.quietest[1]).map(|(a, b)| a.min(*b)).collect();
        let mean = |bins: &[f32]| bins.iter().sum::<f32>() / bins.len() as f32;
        let mut found: Vec<(f32, usize)> = (12..steady.len() - 12)
            .filter(|&k| steady[k] >= steady[k - 1] && steady[k] > steady[k + 1])
            .map(|k| (steady[k] / mean(&steady[k - 11..k - 3]).max(mean(&steady[k + 4..k + 12])).max(1e-20), k))
            .filter(|(ratio, _)| *ratio > STANDS_OUT)
            .collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.truncate(MAX_NOTCHES);

        self.notches.iter_mut().for_each(|n| n.wanted = false);
        for (_, k) in found {
            let hz = self.exact_hz(k);
            let filter = Biquad::notch(f64::from(self.rate), f64::from(hz), NOTCH_WIDTH_HZ);
            if let Some(n) = self.notches.iter_mut().find(|n| (n.hz - hz).abs() < 40.0) {
                n.filters.iter_mut().for_each(|f| f.retune(filter));
                (n.hz, n.wanted) = (hz, true);
            } else if self.notches.len() < MAX_NOTCHES {
                self.notches.push(Notch { hz, filters: [filter; 2], mix: 0.0, wanted: true });
            }
        }
    }

    /// The bin gives the pitch to 25 Hz; how far its phase moved since the last
    /// block, half a window ago, gives the rest.
    fn exact_hz(&self, k: usize) -> f32 {
        let half_turn = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
        let moved = self.now[k] * self.before[k].conj() * half_turn;
        let blocks_per_second = crate::BLOCKS_PER_SECOND as f32;
        k as f32 * blocks_per_second / 2.0 + moved.arg() / TAU * blocks_per_second
    }
}
