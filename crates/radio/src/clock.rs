//! Says which moment each sample of a radio belongs to, and keeps that true.
//!
//! Time is counted in samples, and no radio takes exactly as many a second as it
//! says. When the count is about a quarter of a second off, some samples are left
//! out or a little silence is put in. The count itself has no jump then, so nothing
//! that listens has to start afresh.

use crate::now_ms;
use cq_proto::{Epoch, Iq, IqChunk};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Seconds the count may be off.
const LIMIT: f64 = 0.25;
/// The most that is left out or put in at once. An engine that finds more than a
/// second waiting takes itself for too slow.
const STEP: f64 = 0.5;
/// Samples may come late, but not for this long without a single one in time. So
/// what every one of the last minutes agrees on is no delay.
const MINUTE: Duration = Duration::from_secs(60);
const MINUTES: usize = 5;
/// Beyond this someone set the computer's clock, back or forward, and the count starts anew.
const SET_BACK: f64 = 3.0;
const SET_FORWARD: f64 = 60.0;
/// The end of every other minute, in milliseconds, when WSPR, FT8, FT4 and their
/// relatives are all silent. Some of it is left for the correction itself.
const TWO_MINUTES: u64 = 120_000;
const QUIET: std::ops::Range<u64> = 118_300..119_500;

/// The computer's two clocks: one that only ever goes on, and the time of day.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub steady: Instant,
    pub wall_ms: u64,
}

impl Now {
    pub fn read() -> Self {
        Self { steady: Instant::now(), wall_ms: now_ms() }
    }
}

/// Places the samples of one epoch.
pub struct OnTime {
    epoch: Epoch,
    started: Instant,
    next: u64,
    /// Samples are missing before the next one.
    interrupted: bool,
    /// Samples still to be left out, and to be put in.
    skip: u64,
    silence: u64,
    /// How late the promptest samples of each of the last minutes were, in seconds.
    /// Below zero they came before their time.
    minutes: VecDeque<f64>,
    minute_began: Instant,
    least: f64,
    over: bool,
}

impl OnTime {
    /// Its first `len` samples have just arrived.
    pub fn new(id: u32, center_hz: f64, rate: u32, len: usize, now: Now) -> Self {
        let lasted = Duration::from_secs_f64(len as f64 / f64::from(rate));
        let started_ms = now.wall_ms.saturating_sub(lasted.as_millis() as u64);
        Self {
            epoch: Epoch { id, center_hz, rate, started_ms },
            started: now.steady.checked_sub(lasted).unwrap_or(now.steady),
            next: 0,
            interrupted: false,
            skip: 0,
            silence: 0,
            minutes: VecDeque::with_capacity(MINUTES),
            minute_began: now.steady,
            least: f64::INFINITY,
            over: false,
        }
    }

    /// The connection was lost.
    pub fn interrupt(&mut self) {
        self.interrupted = true;
        (self.skip, self.silence) = (0, 0);
    }

    /// Whether the count is so wrong that a new epoch has to begin.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The next piece of silence, if some has to be put in before the next samples.
    pub fn silence(&mut self) -> Option<IqChunk> {
        let len = self.silence.min(u64::from(self.epoch.rate / 50).max(1));
        self.silence -= len;
        (len > 0).then(|| self.chunk(vec![Iq::default(); len as usize]))
    }

    /// Place samples that have just arrived. Nothing is left of them while some are left out.
    pub fn place(&mut self, mut samples: Vec<Iq>, now: Now) -> IqChunk {
        let len = samples.len() as u64;
        if std::mem::take(&mut self.interrupted) {
            // Skip the samples that were missed, so positions still tell the time.
            let elapsed = now.steady.saturating_duration_since(self.started).as_secs_f64();
            let there = (elapsed * f64::from(self.epoch.rate)) as u64;
            self.next = there.saturating_sub(len).max(self.next + 1);
            self.watch_afresh(now);
        }
        if self.skip > 0 {
            let skipped = self.skip.min(len);
            self.skip -= skipped;
            samples.drain(..skipped as usize);
            return self.chunk(samples);
        }
        let chunk = self.chunk(samples);
        self.watch(now);
        chunk
    }

    fn chunk(&mut self, samples: Vec<Iq>) -> IqChunk {
        let first = self.next;
        self.next += samples.len() as u64;
        IqChunk { epoch: self.epoch, first, samples }
    }

    /// Notice how late the samples up to `next` came, and correct what lasts.
    fn watch(&mut self, now: Now) {
        let late = now.wall_ms as f64 / 1000.0 - self.time_s();
        self.least = self.least.min(late);
        if now.steady.saturating_duration_since(self.minute_began) >= MINUTE {
            if self.minutes.len() == MINUTES {
                self.minutes.pop_front();
            }
            self.minutes.push_back(self.least);
            (self.minute_began, self.least) = (now.steady, f64::INFINITY);
        }
        let off = self.off();
        if off.abs() < LIMIT {
            return;
        }
        let rate = f64::from(self.epoch.rate);
        let samples = |seconds: f64| (seconds * rate).round() as u64;
        let by = if !(-SET_BACK..=SET_FORWARD).contains(&off) {
            self.over = true;
            off
        } else if off > STEP {
            // The radio's program lost that much. It is missing, as after an outage.
            self.next += samples(off);
            off
        } else if off < -STEP {
            self.skip = samples(STEP);
            -STEP
        } else if !QUIET.contains(&((self.time_s() * 1000.0) as u64 % TWO_MINUTES)) {
            return;
        } else if off > 0.0 {
            self.silence = samples(off);
            off
        } else {
            self.skip = samples(-off);
            off
        };
        tracing::info!("the radio's clock was {:.2} s {}", off.abs(), if off > 0.0 { "behind" } else { "ahead" });
        for late in self.minutes.iter_mut().chain([&mut self.least]) {
            *late -= by;
        }
        // Outages are measured from here on.
        let elapsed = Duration::from_millis(now.wall_ms.saturating_sub(self.epoch.started_ms));
        self.started = now.steady.checked_sub(elapsed).unwrap_or(self.started);
    }

    /// The time of the next sample, in seconds since 1970.
    fn time_s(&self) -> f64 {
        self.epoch.started_ms as f64 / 1000.0 + self.next as f64 / f64::from(self.epoch.rate)
    }

    /// By how much the count is behind the time of day, as far as all of the last minutes
    /// agree. Below zero it is ahead.
    fn off(&self) -> f64 {
        if self.minutes.len() < MINUTES {
            return 0.0;
        }
        let least = self.minutes.iter().copied().fold(f64::INFINITY, f64::min);
        let most = self.minutes.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if least > 0.0 { least } else { most.min(0.0) }
    }

    fn watch_afresh(&mut self, now: Now) {
        self.minutes.clear();
        self.minute_began = now.steady;
        self.least = f64::INFINITY;
    }
}

#[cfg(test)]
mod tests;
