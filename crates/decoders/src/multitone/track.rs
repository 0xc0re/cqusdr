//! Finds where each tone begins and how far the signal is off.
//!
//! A signal's strength is measured at every eighth of a tone's own width and every
//! sixteenth of its length. Where the tones are met exactly, nearly all strength is
//! in one place at a time; that is sought over 32 tones around each one.

use super::Plan;
use crate::history::History;
use cq_proto::Iq;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

/// Measurements per tone length.
pub const HOPS: usize = 16;
/// Steps in frequency per 1/length of a tone.
const FINE: usize = 8;
const FFT: usize = 1024;
/// Tones before and after the present one over which timing and tuning are judged.
const HALF: usize = 16;
/// Tones between two measurements.
const EVERY: usize = 4;
/// Measurements that must agree before an open signal is left for another.
const PATIENCE: u32 = 6;

/// One received tone.
#[derive(Debug, Clone, Default)]
pub struct Tone {
    /// Where it began, in samples.
    pub pos: f64,
    /// Strength at each place a tone could be, one spacing apart.
    pub levels: Vec<f32>,
    /// Hertz of the first of them.
    pub lowest_hz: f32,
    /// Places by which tuning drifted since the signal was found.
    pub moved: i32,
    /// Share of the strongest in all strength here, over 32 tones, and over the
    /// eight before or after, whichever is better.
    pub share: f32,
    pub near: f32,
}

pub struct Tracker {
    fft: Arc<dyn Fft<f32>>,
    work: Vec<Iq>,
    /// Samples per hop and per tone.
    hop: f64,
    length: usize,
    /// Frequency steps per tone spacing, places for a tone, and the FFT bin of each step.
    spacing: usize,
    places: usize,
    bins: Vec<usize>,
    step_hz: f32,
    /// What `share` must exceed to count as a signal.
    open_at: f32,
    signal: History<Iq>,
    rows: History<f32>,
    /// For each hop and each way to lay the places, the share of the strongest.
    shares: History<f32>,
    /// Hops done, the hop at which the next tone begins, and tones until measuring.
    hops: usize,
    at: usize,
    wait: usize,
    open: bool,
    /// Steps from the tuned frequency.
    off: i32,
    strayed: u32,
}

impl Tracker {
    pub fn new(plan: &Plan) -> Self {
        let spacing = FINE * plan.spread;
        let places = plan.places();
        let step_hz = plan.baud / FINE as f32;
        let bin_hz = plan.rate() / FFT as f32;
        let middle = ((places - 1) * spacing / 2 + spacing / 2) as f32;
        let bins = (0..places * spacing)
            .map(|i| (((i as f32 - middle) * step_hz / bin_hz).round() as i32).rem_euclid(FFT as i32) as usize)
            .collect();
        let per_tone = plan.rate() / plan.baud;
        Self {
            fft: FftPlanner::new().plan_fft_forward(FFT),
            work: vec![Iq::default(); FFT],
            hop: f64::from(per_tone) / HOPS as f64,
            length: per_tone.round() as usize,
            spacing,
            places,
            bins,
            step_hz,
            open_at: plan.open_at,
            signal: History::new(),
            rows: History::new(),
            shares: History::new(),
            hops: 0,
            at: HOPS,
            wait: 0,
            open: false,
            off: 0,
            strayed: 0,
        }
    }

    pub fn reset(&mut self) {
        self.signal.clear();
        self.rows.clear();
        self.shares.clear();
        (self.hops, self.at, self.wait, self.open, self.off, self.strayed) = (0, HOPS, 0, false, 0, 0);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn feed(&mut self, samples: &[Iq]) {
        self.signal.extend(samples);
        loop {
            let from = (self.hops as f64 * self.hop).round() as usize;
            if from + self.length > self.signal.end() {
                break;
            }
            self.measure(from);
            self.hops += 1;
            self.signal.forget_before((self.hops as f64 * self.hop) as usize);
        }
    }

    fn measure(&mut self, from: usize) {
        self.work.fill(Iq::default());
        let run = self.signal.slice(from, from + self.length);
        self.work[..run.len()].copy_from_slice(run);
        self.fft.process(&mut self.work);
        let first = self.rows.end();
        for bin in &self.bins {
            self.rows.push(self.work[*bin].norm_sqr());
        }
        let row = self.rows.slice(first, first + self.bins.len());
        for lay in 0..self.spacing {
            let (mut all, mut top) = (1e-30, 0.0f32);
            for level in row[lay..].iter().step_by(self.spacing) {
                all += level;
                top = top.max(*level);
            }
            self.shares.push(top / all);
        }
    }

    /// The next tone, once enough after it is known.
    pub fn next(&mut self, tone: &mut Tone) -> bool {
        if self.at + (HALF + 1) * HOPS > self.hops {
            return false;
        }
        if self.wait == 0 {
            self.adjust();
            self.wait = EVERY;
        }
        self.wait -= 1;
        let lay = self.lay();
        tone.pos = self.at as f64 * self.hop;
        let row = self.at * self.bins.len();
        tone.levels.clear();
        tone.levels.extend(self.rows.slice(row + lay, row + self.bins.len()).iter().step_by(self.spacing));
        tone.lowest_hz = (lay as f32 - ((self.places - 1) * self.spacing / 2 + self.spacing / 2) as f32) * self.step_hz;
        tone.moved = (self.off + self.spacing as i32 / 2).div_euclid(self.spacing as i32);
        tone.share = self.mean(self.at, lay, HALF, HALF);
        tone.near = self.mean(self.at, lay, 7, 0).max(self.mean(self.at, lay, 0, 7));
        self.at += HOPS;
        let old = self.at.saturating_sub((HALF + 2) * HOPS);
        self.rows.forget_before(old * self.bins.len());
        self.shares.forget_before(old * self.spacing);
        true
    }

    /// Which of the ways to lay the places suits the present tuning.
    fn lay(&self) -> usize {
        (self.off + self.spacing as i32 / 2).rem_euclid(self.spacing as i32) as usize
    }

    /// Mean share of the tones that begin at `at` and so many before and after it.
    fn mean(&self, at: usize, lay: usize, before: usize, after: usize) -> f32 {
        let before = before.min(at / HOPS);
        let share = |i: usize| self.shares.get((at + i * HOPS - before * HOPS) * self.spacing + lay).unwrap_or(0.0);
        (0..=before + after).map(share).sum::<f32>() / (before + after + 1) as f32
    }

    fn adjust(&mut self) {
        let lay = self.lay();
        let here = self.mean(self.at, lay, HALF, HALF);
        let (mut best, mut shift, mut to) = (0.0, 0i32, lay);
        for later in 0..HOPS {
            for other in 0..self.spacing {
                let share = self.mean(self.at + later - HOPS / 2, other, HALF, HALF);
                if share > best {
                    (best, shift, to) = (share, later as i32 - HOPS as i32 / 2, other);
                }
            }
        }
        let half = self.spacing as i32 / 2;
        let turn = (to as i32 - lay as i32 + half).rem_euclid(self.spacing as i32) - half;
        if self.open && shift.abs() <= 3 && turn.abs() <= 2 {
            // Follow slowly: the signal's clock and tuning drift, the rest is noise.
            self.at = self.at.saturating_add_signed(shift.signum() as isize);
            self.off += turn.signum();
            self.strayed = 0;
        } else if !self.open || self.strayed >= PATIENCE || best > 1.5 * here {
            self.at = self.at.saturating_add_signed(shift as isize);
            self.off = (self.off + turn + half).rem_euclid(self.spacing as i32) - half;
            self.strayed = 0;
        } else {
            self.strayed += 1;
        }
        // Far enough for a whole spacing of drift; then the places are laid anew.
        if self.off.abs() > self.spacing as i32 {
            self.off -= self.off.signum() * self.spacing as i32;
        }
        self.open = best > if self.open { 0.9 * self.open_at } else { self.open_at };
    }
}
