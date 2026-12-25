//! Cuts audio into recordings aligned to UTC and has them decoded.

use super::{
    Placed, Read, Reader,
    health::Monitor,
    pool::{self, Job, Pool},
    program::Program,
    wav,
};
use cq_proto::{At, Epoch};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// A slot of which more than this share is missing is not worth decoding.
const MISSING: f64 = 0.2;

pub struct SlotFeed {
    program: Program,
    pool: Arc<Pool>,
    every_ms: f64,
    name: fn(u64) -> String,
    read: Reader,
    rate: f64,
    epoch: Option<Epoch>,
    monitor: Arc<Monitor>,
    /// Milliseconds since 1970 at the first sample since the last restart.
    began_ms: Option<f64>,
    count: u64,
    /// Number of the current slot since 1970, and its audio so far.
    slot: u64,
    audio: Vec<f32>,
    cancelled: Arc<AtomicBool>,
    /// Slot number and what the program printed.
    results: Receiver<(u64, String)>,
    send_results: Sender<(u64, String)>,
    pending: usize,
}

impl SlotFeed {
    pub fn new(
        program: Program,
        every: Duration,
        name: fn(u64) -> String,
        read: Read,
        rate: u32,
        epoch: Option<Epoch>,
        monitor: Arc<Monitor>,
    ) -> Self {
        let (send_results, results) = channel();
        Self {
            program,
            pool: pool::shared().clone(),
            every_ms: every.as_secs_f64() * 1000.0,
            name,
            read: read.open(),
            rate: rate.into(),
            epoch,
            monitor,
            began_ms: None,
            count: 0,
            slot: 0,
            audio: Vec::new(),
            cancelled: Arc::default(),
            results,
            send_results,
            pending: 0,
        }
    }

    #[cfg(test)]
    pub fn use_pool(&mut self, pool: Arc<Pool>) {
        self.pool = pool;
    }

    pub fn reset(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.cancelled = Arc::default();
        (self.send_results, self.results) = channel();
        self.pending = 0;
        self.began_ms = None;
        self.count = 0;
        self.audio.clear();
    }

    /// The time at `at`, from the epoch or, without one, from the wall clock.
    fn time_ms(&self, at: At, len: usize) -> Option<f64> {
        let Some(epoch) = self.epoch else {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs_f64() * 1000.0;
            return Some(now - len as f64 * 1000.0 / self.rate);
        };
        if epoch.id != at.epoch {
            self.monitor.problem("the band changed under a running decoder; open it again");
            return None;
        }
        Some(epoch.started_ms as f64 + at.sample as f64 * 1000.0 / f64::from(epoch.rate))
    }

    pub fn push(&mut self, audio: &[f32], at: At, out: &mut Vec<Placed>) {
        if self.began_ms.is_none() {
            self.began_ms = self.time_ms(at, audio.len());
            if let Some(now) = self.began_ms {
                self.slot = (now / self.every_ms) as u64;
                let missed = (now - self.slot as f64 * self.every_ms) * self.rate / 1000.0;
                self.audio = vec![0.0; missed as usize];
            }
        }
        let Some(began) = self.began_ms else { return };
        let mut rest = audio;
        while !rest.is_empty() {
            // Worked out afresh for every slot, so rounding never adds up.
            let end_ms = (self.slot + 1) as f64 * self.every_ms;
            let end = ((end_ms - began) * self.rate / 1000.0).round() as u64;
            let n = (end.saturating_sub(self.count) as usize).min(rest.len());
            self.audio.extend_from_slice(&rest[..n]);
            self.count += n as u64;
            rest = &rest[n..];
            if self.count >= end {
                self.submit(end);
                self.slot += 1;
            }
        }
        self.collect(out);
    }

    fn submit(&mut self, received: u64) {
        let audio = std::mem::take(&mut self.audio);
        let full = self.every_ms * self.rate / 1000.0;
        if (received as f64) < full * (1.0 - MISSING) {
            return;
        }
        let job = Job {
            program: self.program.clone(),
            file_name: (self.name)((self.slot as f64 * self.every_ms) as u64),
            wav: wav::from_audio(&audio, self.rate as u32),
            cancelled: self.cancelled.clone(),
            monitor: self.monitor.clone(),
            slot: self.slot,
            results: self.send_results.clone(),
        };
        if self.pool.submit(job) {
            self.pending += 1;
        } else {
            self.monitor.overloaded("too much to decode at once; some time slots were skipped");
        }
    }

    fn collect(&mut self, out: &mut Vec<Placed>) {
        while let Ok(result) = self.results.try_recv() {
            self.place(result, out);
        }
    }

    fn place(&mut self, (slot, text): (u64, String), out: &mut Vec<Placed>) {
        self.pending = self.pending.saturating_sub(1);
        let start_ms = slot as f64 * self.every_ms - self.began_ms.unwrap_or(0.0);
        out.extend(text.lines().filter_map(|line| (self.read)(line)).map(|reply| {
            let ms = start_ms + f64::from(reply.seconds.unwrap_or(0.0)) * 1000.0;
            Placed { reply, index: ms * self.rate / 1000.0 }
        }));
    }

    pub fn finish(&mut self, patience: Duration, out: &mut Vec<Placed>) -> bool {
        let end = Instant::now() + patience;
        while self.pending > 0 {
            let Ok(result) = self.results.recv_timeout(end.saturating_duration_since(Instant::now())) else {
                return false;
            };
            self.place(result, out);
        }
        true
    }
}

impl Drop for SlotFeed {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}
