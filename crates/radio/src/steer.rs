//! Automatic gain. The driver's own only levels the last stage and lets strong
//! stations overload the first, after which nothing at all can be received. This
//! backs off at once when the receiver is overloaded, and becomes more
//! sensitive slowly when there is room. It changes nothing without need, since
//! every step can be heard and seen.

use cq_proto::Iq;
use std::{
    collections::{HashMap, VecDeque},
    time::Duration,
};

/// Looks at a tenth of a second at a time.
const LOOK: Duration = Duration::from_millis(100);
/// Nothing is larger than 1.
const FULL: f32 = 0.98;
/// Overloaded when more than one in so many samples is full.
const CLIPPED: usize = 10_000;
/// The strongest moments should stay between these.
const TOO_LOUD: f32 = 0.6;
const TOO_QUIET: f32 = 0.1;
/// Looks after a change that still show the old setting.
const BLIND: usize = 4;
/// Looks to judge by: when the band is new, and later.
const NEW: usize = 10;
const SETTLED: usize = 300;
/// A band is new for this many looks.
const YOUNG: usize = 200;
/// A step that overloaded isn't tried again for this many looks, ten minutes.
const BURNT: usize = 6000;

pub struct Steer {
    steps: usize,
    step: usize,
    band: u64,
    /// The step each band was left at.
    left: HashMap<u64, usize>,
    /// The step that overloaded, and when that is forgotten.
    ceiling: Option<(usize, usize)>,
    looks: usize,
    blind: usize,
    count: usize,
    full: usize,
    peak: f32,
    peaks: VecDeque<f32>,
}

impl Steer {
    /// `steps` settings, from the least sensitive to the most.
    pub fn new(steps: usize) -> Self {
        Self {
            steps,
            step: steps * 3 / 4,
            band: 0,
            left: HashMap::new(),
            ceiling: None,
            looks: 0,
            blind: BLIND,
            count: 0,
            full: 0,
            peak: 0.0,
            peaks: VecDeque::new(),
        }
    }

    pub fn step(&self) -> usize {
        self.step
    }

    /// Another band, by its center. Returns the step to begin with.
    pub fn moved(&mut self, center_hz: f64) -> usize {
        self.left.insert(self.band, self.step);
        self.band = center_hz as u64;
        self.step = self.left.get(&self.band).copied().unwrap_or(self.steps * 3 / 4);
        self.ceiling = None;
        self.looks = 0;
        self.start_over();
        self.step
    }

    fn start_over(&mut self) {
        (self.blind, self.count, self.full, self.peak) = (BLIND, 0, 0, 0.0);
        self.peaks.clear();
    }

    /// Returns the new step when it has to change.
    pub fn heard(&mut self, samples: &[Iq], rate: u32) -> Option<usize> {
        let whole = (f64::from(rate) * LOOK.as_secs_f64()) as usize;
        let mut rest = samples;
        while !rest.is_empty() {
            let (now, later) = rest.split_at(rest.len().min(whole - self.count.min(whole - 1)));
            for z in now {
                let size = z.re.abs().max(z.im.abs());
                self.peak = self.peak.max(size);
                self.full += usize::from(size >= FULL);
            }
            self.count += now.len();
            rest = later;
            if self.count >= whole
                && let Some(step) = self.look(whole)
            {
                return Some(step);
            }
        }
        None
    }

    fn look(&mut self, len: usize) -> Option<usize> {
        let (peak, full) = (self.peak, self.full);
        (self.count, self.full, self.peak) = (0, 0, 0.0);
        self.looks += 1;
        if self.blind > 0 {
            self.blind -= 1;
            return None;
        }
        if full > len / CLIPPED {
            self.ceiling = Some((self.step, self.looks + BURNT));
            return self.go(self.step.saturating_sub((self.steps / 7).max(1)));
        }
        self.ceiling = self.ceiling.filter(|(_, until)| self.looks < *until);
        self.peaks.push_back(peak);
        let enough = if self.looks < YOUNG { NEW } else { SETTLED };
        if self.peaks.len() < enough {
            return None;
        }
        // A single crackle of lightning says nothing.
        let mut sorted: Vec<f32> = self.peaks.drain(..).collect();
        sorted.sort_by(f32::total_cmp);
        let loud = sorted[sorted.len() * 9 / 10];
        if loud > TOO_LOUD {
            self.go(self.step.saturating_sub(1))
        } else if loud < TOO_QUIET && self.ceiling.is_none_or(|(c, _)| self.step + 1 < c) {
            self.go((self.step + 1).min(self.steps - 1))
        } else {
            None
        }
    }

    fn go(&mut self, step: usize) -> Option<usize> {
        self.start_over();
        let changed = step != self.step;
        self.step = step;
        changed.then_some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 10_000;

    /// Seconds of a band where each step makes everything 1.6 times as strong,
    /// but the first stage adds a jump in the middle.
    fn listen(steer: &mut Steer, strength: f32, seconds: usize) -> Vec<usize> {
        let mut steps = Vec::new();
        for n in 0..seconds * 10 {
            let gain = 1.6_f32.powi(steer.step() as i32) * if steer.step() >= 10 { 5.0 } else { 1.0 };
            let one = |i: usize| (strength * gain * (0.5 + 0.5 * ((n * 7 + i) % 11) as f32 / 10.0)).min(1.0);
            let block: Vec<Iq> = (0..1000).map(|i| Iq::new(one(i), 0.0)).collect();
            steps.extend(steer.heard(&block, RATE));
        }
        steps
    }

    fn peak(steer: &Steer, strength: f32) -> f32 {
        strength * 1.6_f32.powi(steer.step() as i32) * if steer.step() >= 10 { 5.0 } else { 1.0 }
    }

    #[test]
    fn finds_a_good_step_from_either_side_and_stays() {
        for strength in [1e-5, 1e-4, 1e-3, 1e-2] {
            let mut steer = Steer::new(20);
            steer.moved(7e6);
            listen(&mut steer, strength, 60);
            assert!(peak(&steer, strength) < 0.98, "{strength}: {}", peak(&steer, strength));
            // Nothing happens for minutes unless something changes.
            let later = listen(&mut steer, strength, 400);
            assert!(later.len() <= 1, "{strength}: {later:?}");
            assert!(steer.step() == 19 || peak(&steer, strength) > 0.02, "{strength}: {}", steer.step());
        }
    }

    #[test]
    fn backs_off_within_a_second_when_a_station_drowns_the_rest() {
        let mut steer = Steer::new(20);
        steer.moved(98e6);
        listen(&mut steer, 1e-4, 60);
        let before = steer.step();
        assert!(!listen(&mut steer, 0.02, 1).is_empty() && steer.step() < before);
        listen(&mut steer, 0.02, 5);
        assert!(peak(&steer, 0.02) < 0.98);
    }

    #[test]
    fn a_band_is_found_as_it_was_left() {
        let mut steer = Steer::new(20);
        steer.moved(98e6);
        listen(&mut steer, 0.05, 30);
        let low = steer.step();
        let begin = steer.moved(7e6);
        assert!(begin > low);
        assert_eq!(steer.moved(98e6), low);
    }
}
