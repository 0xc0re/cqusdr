//! The time machine: the last minutes of raw signal in a fixed memory budget.
//!
//! The one writer fills a private block and publishes it under a lock held only
//! long enough to move a pointer. Readers copy out of shared blocks without the
//! lock, so none of them can hold the radio up.

use cq_proto::{At, Epoch, Iq, IqChunk};
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Samples per block, and the most one [`Reader::read`] returns. Live readers
/// lag by up to one block: 16 ms at 500 kS/s.
pub const BLOCK_SAMPLES: usize = 8192;
const FULL_SCALE: f32 = 32768.0;
/// A block's samples plus its bookkeeping: counters, allocation, queue slot.
const BLOCK_BYTES: usize = BLOCK_SAMPLES * size_of::<[i16; 2]>() + size_of::<Block>() + 32;
/// Blocks that are asked for in one go, which is 2 MB. One at a time they would lie
/// between what the radio's thread needs for a moment, and the holes that leaves
/// are too small for another block: they took a sixth to a third more than the history.
const AT_ONCE: usize = 64;

/// Memory of blocks that are no longer needed, for whoever fills the next one.
/// Radios that share it can grow by what another gives up, without the program
/// growing: memory freed by one thread is of little use to the others.
#[derive(Clone, Default)]
pub struct Spare(Arc<Mutex<Vec<Vec<[i16; 2]>>>>);

impl Spare {
    fn lock(&self) -> MutexGuard<'_, Vec<Vec<[i16; 2]>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self) -> Vec<[i16; 2]> {
        let mut free = self.lock();
        if free.is_empty() {
            // The system hands out the memory itself only as it is written to.
            free.extend((0..AT_ONCE).map(|_| Vec::with_capacity(BLOCK_SAMPLES)));
        }
        free.pop().unwrap_or_default()
    }
}

struct Block {
    /// Counts published blocks and never repeats.
    seq: u64,
    epoch: Epoch,
    first: u64,
    /// Seconds of signal since the first sample ever, across epochs.
    clock_s: f64,
    samples: Vec<[i16; 2]>,
    spare: Spare,
}

/// Its memory is used again as soon as no reader copies from it.
impl Drop for Block {
    fn drop(&mut self) {
        let mut samples = std::mem::take(&mut self.samples);
        samples.clear();
        self.spare.lock().push(samples);
    }
}

impl Block {
    fn start(&self) -> At {
        At { epoch: self.epoch.id, sample: self.first }
    }

    fn end(&self) -> At {
        At { epoch: self.epoch.id, sample: self.first + self.samples.len() as u64 }
    }

    fn end_clock_s(&self) -> f64 {
        self.clock_s + self.samples.len() as f64 / f64::from(self.epoch.rate)
    }
}

struct Inner {
    blocks: VecDeque<Arc<Block>>,
    next_seq: u64,
    closed: bool,
    max_blocks: usize,
}

struct Shared {
    inner: Mutex<Inner>,
    published: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A position together with the band it belongs to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub epoch: Epoch,
    pub sample: u64,
}

/// The wanted samples are not held: too old, or never received. The reader now
/// stands at `resume`, the oldest position available from there on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gap {
    pub resume: Place,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    pub oldest: Place,
    /// Just past the newest sample.
    pub newest: Place,
    /// How far back a reader can go. Includes any outage in between.
    pub seconds: f64,
    pub bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Read {
    /// `out` holds samples starting at `first`. They follow directly on the last
    /// ones unless the epoch differs, in which case the band changed in between.
    Samples {
        epoch: Epoch,
        first: u64,
    },
    Gap(Gap),
    /// Nothing new arrived within the timeout.
    Waiting,
    /// The radio is gone and everything held has been read.
    Closed,
}

/// The single writing end. Dropping it closes the history to new samples; what
/// is held stays readable.
pub struct HistoryWriter {
    shared: Arc<Shared>,
    epoch: Option<Epoch>,
    /// Position of the first sample in `building`.
    first: u64,
    clock_s: f64,
    building: Vec<[i16; 2]>,
    spare: Spare,
}

/// A cheap handle for looking at the history and making readers.
#[derive(Clone)]
pub struct History {
    shared: Arc<Shared>,
}

/// One listener's playhead.
pub struct Reader {
    shared: Arc<Shared>,
    seq: u64,
    offset: usize,
    /// Where the next sample should be, unknown before anything was received.
    expected: Option<At>,
}

impl HistoryWriter {
    /// Memory is taken as samples arrive, up to `budget_bytes`. The smallest
    /// history is two blocks (about 66 KB), even if the budget is less.
    pub fn new(budget_bytes: usize) -> Self {
        Self::sharing(budget_bytes, Spare::default())
    }

    /// The same, using memory that others give up. See [`History::resize`].
    pub fn sharing(budget_bytes: usize, spare: Spare) -> Self {
        let max_blocks = blocks_in(budget_bytes);
        let inner = Inner { blocks: VecDeque::with_capacity(max_blocks), next_seq: 0, closed: false, max_blocks };
        Self {
            shared: Arc::new(Shared { inner: Mutex::new(inner), published: Condvar::new() }),
            epoch: None,
            first: 0,
            clock_s: 0.0,
            building: spare.take(),
            spare,
        }
    }

    pub fn history(&self) -> History {
        History { shared: self.shared.clone() }
    }

    /// Append samples. A jump ahead in `chunk.first` is kept as a gap. Chunks
    /// that go back in time are dropped, because positions must only grow.
    pub fn write(&mut self, chunk: &IqChunk) {
        if chunk.samples.is_empty() {
            return;
        }
        let next = self.first + self.building.len() as u64;
        match self.epoch {
            Some(e) if e.id == chunk.epoch.id && chunk.first == next => {}
            Some(e) if e.id > chunk.epoch.id || (e.id == chunk.epoch.id && chunk.first < next) => {
                tracing::warn!(epoch = chunk.epoch.id, first = chunk.first, "dropped samples that go back in time");
                return;
            }
            _ if chunk.epoch.rate == 0 => {
                tracing::warn!("dropped samples without a sample rate");
                return;
            }
            before => {
                self.publish();
                if before.is_some_and(|e| e.id == chunk.epoch.id) {
                    self.clock_s += (chunk.first - next) as f64 / f64::from(chunk.epoch.rate);
                }
                self.epoch = Some(chunk.epoch);
                self.first = chunk.first;
            }
        }
        let mut rest = chunk.samples.as_slice();
        while !rest.is_empty() {
            let (now, later) = rest.split_at(rest.len().min(BLOCK_SAMPLES - self.building.len()));
            self.building.extend(now.iter().map(|s| [to_i16(s.re), to_i16(s.im)]));
            rest = later;
            if self.building.len() == BLOCK_SAMPLES {
                self.publish();
            }
        }
    }

    fn publish(&mut self) {
        let Some(epoch) = self.epoch.filter(|_| !self.building.is_empty()) else { return };
        let mut block = Block {
            seq: 0,
            epoch,
            first: self.first,
            clock_s: self.clock_s,
            samples: std::mem::take(&mut self.building),
            spare: self.spare.clone(),
        };
        self.first = block.end().sample;
        self.clock_s = block.end_clock_s();

        let mut inner = self.shared.lock();
        block.seq = inner.next_seq;
        inner.next_seq += 1;
        let evicted = if inner.blocks.len() >= inner.max_blocks { inner.blocks.pop_front() } else { None };
        inner.blocks.push_back(Arc::new(block));
        drop(inner);
        self.shared.published.notify_all();
        drop(evicted);
        self.building = self.spare.take();
    }
}

impl Drop for HistoryWriter {
    fn drop(&mut self) {
        self.publish();
        self.spare.lock().push(std::mem::take(&mut self.building));
        self.shared.lock().closed = true;
        self.shared.published.notify_all();
    }
}

fn blocks_in(budget_bytes: usize) -> usize {
    // One block is always being filled.
    (budget_bytes / BLOCK_BYTES).max(2) - 1
}

/// Multiplying by a power of two keeps recordings bit-exact. Out of range
/// saturates and NaN becomes zero.
fn to_i16(x: f32) -> i16 {
    let x = x * FULL_SCALE;
    (x + 0.5f32.copysign(x)) as i16
}

impl History {
    /// Keep more or less from now on. With less, the oldest go at once.
    pub fn resize(&self, budget_bytes: usize) {
        let mut inner = self.shared.lock();
        inner.max_blocks = blocks_in(budget_bytes);
        let more = inner.max_blocks.saturating_sub(inner.blocks.len());
        inner.blocks.reserve(more);
        let too_many = inner.blocks.len().saturating_sub(inner.max_blocks);
        let gone: Vec<_> = inner.blocks.drain(..too_many).collect();
        drop(inner);
        drop(gone);
    }

    /// `None` until the first samples arrive.
    pub fn held(&self) -> Option<Held> {
        let inner = self.shared.lock();
        let (old, new) = (inner.blocks.front()?, inner.blocks.back()?);
        Some(Held {
            oldest: Place { epoch: old.epoch, sample: old.first },
            newest: Place { epoch: new.epoch, sample: new.end().sample },
            seconds: new.end_clock_s() - old.clock_s,
            bytes: (inner.blocks.len() + 1) * BLOCK_BYTES,
        })
    }

    /// Oldest sample held of the newest band, and just past its newest one.
    pub fn newest_band(&self) -> Option<(Place, Place)> {
        let inner = self.shared.lock();
        let new = inner.blocks.back()?;
        let old = inner.blocks.get(inner.blocks.partition_point(|b| b.epoch.id < new.epoch.id))?;
        Some((Place { epoch: old.epoch, sample: old.first }, Place { epoch: new.epoch, sample: new.end().sample }))
    }

    /// How many samples of this band are held from here on. Gaps don't count.
    pub fn waiting(&self, from: At) -> u64 {
        let inner = self.shared.lock();
        let first = inner.blocks.partition_point(|b| b.end() <= from);
        let later = inner.blocks.range(first..).take_while(|b| b.epoch.id == from.epoch);
        later.map(|b| b.end().sample - b.first.max(from.sample)).sum()
    }

    /// A reader that starts with whatever arrives next.
    pub fn reader(&self) -> Reader {
        let mut r = Reader { shared: self.shared.clone(), seq: 0, offset: 0, expected: None };
        r.seek_live();
        r
    }
}

impl Reader {
    /// Replace the contents of `out` with the next samples, up to
    /// [`BLOCK_SAMPLES`] of them and always from one epoch. Waits up to
    /// `timeout` when there is nothing new. `out` is empty unless this
    /// returns [`Read::Samples`].
    pub fn read(&mut self, out: &mut Vec<Iq>, timeout: Duration) -> Read {
        out.clear();
        let shared = self.shared.clone();
        let deadline = Instant::now() + timeout;
        let mut inner = shared.lock();
        while self.seq == inner.next_seq {
            if inner.closed {
                return Read::Closed;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Read::Waiting;
            }
            inner = shared.published.wait_timeout(inner, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        let oldest = inner.next_seq - inner.blocks.len() as u64;
        if self.seq < oldest {
            return Read::Gap(self.resume_at(&inner.blocks[0]));
        }
        let block = inner.blocks[(self.seq - oldest) as usize].clone();
        drop(inner);

        if self.offset == 0 && self.expected.is_some_and(|e| e.epoch == block.epoch.id && e.sample != block.first) {
            return Read::Gap(self.resume_at(&block));
        }
        out.extend(block.samples[self.offset..].iter().map(|&[re, im]| {
            const STEP: f32 = 1.0 / FULL_SCALE;
            Iq::new(f32::from(re) * STEP, f32::from(im) * STEP)
        }));
        let first = block.first + self.offset as u64;
        self.seq += 1;
        self.offset = 0;
        self.expected = Some(block.end());
        Read::Samples { epoch: block.epoch, first }
    }

    /// Skip to the newest samples.
    pub fn seek_live(&mut self) {
        let shared = self.shared.clone();
        self.go_live(&shared.lock());
    }

    /// Go to an exact position. One in the future means live.
    pub fn seek(&mut self, at: At) -> Result<(), Gap> {
        let shared = self.shared.clone();
        let inner = shared.lock();
        let i = inner.blocks.partition_point(|b| b.end() <= at);
        let Some(block) = inner.blocks.get(i) else {
            self.go_live(&inner);
            return Ok(());
        };
        if block.start() <= at {
            self.stand_at(block, (at.sample - block.first) as usize);
            return Ok(());
        }
        let gap = self.resume_at(block);
        // The very end of a band is followed directly by the next band.
        let band_end = i > 0 && inner.blocks[i - 1].end() == at && block.epoch.id != at.epoch;
        if band_end { Ok(()) } else { Err(gap) }
    }

    /// Go back from the newest sample, across band changes. Zero means live.
    pub fn seek_seconds_ago(&mut self, seconds: f64) -> Result<(), Gap> {
        let shared = self.shared.clone();
        let inner = shared.lock();
        let Some(newest) = inner.blocks.back().filter(|_| seconds > 0.0) else {
            self.go_live(&inner);
            return Ok(());
        };
        let target = newest.end_clock_s() - seconds;
        let i = inner.blocks.partition_point(|b| b.end_clock_s() <= target);
        let Some(block) = inner.blocks.get(i) else {
            self.go_live(&inner);
            return Ok(());
        };
        if target < block.clock_s {
            return Err(self.resume_at(block));
        }
        let offset = ((target - block.clock_s) * f64::from(block.epoch.rate)) as usize;
        self.stand_at(block, offset.min(block.samples.len() - 1));
        Ok(())
    }

    /// How far this playhead is behind the newest sample.
    pub fn seconds_behind(&self) -> f64 {
        let inner = self.shared.lock();
        let Some(newest) = inner.blocks.back() else { return 0.0 };
        let oldest = inner.next_seq - inner.blocks.len() as u64;
        let i = self.seq.saturating_sub(oldest) as usize;
        inner
            .blocks
            .get(i)
            .map_or(0.0, |b| newest.end_clock_s() - b.clock_s - self.offset as f64 / f64::from(b.epoch.rate))
    }

    fn go_live(&mut self, inner: &Inner) {
        self.seq = inner.next_seq;
        self.offset = 0;
        self.expected = inner.blocks.back().map(|b| b.end());
    }

    fn stand_at(&mut self, block: &Block, offset: usize) {
        self.seq = block.seq;
        self.offset = offset;
        self.expected = Some(At { epoch: block.epoch.id, sample: block.first + offset as u64 });
    }

    fn resume_at(&mut self, block: &Block) -> Gap {
        self.stand_at(block, 0);
        Gap { resume: Place { epoch: block.epoch, sample: block.first } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Duration = Duration::ZERO;

    fn epoch(id: u32, rate: u32) -> Epoch {
        Epoch { id, center_hz: 1e6 * f64::from(id + 1), rate, started_ms: 0 }
    }

    /// Samples that spell out their own position.
    fn chunk(epoch: Epoch, first: u64, len: u64) -> IqChunk {
        let samples = (first..first + len).map(|n| sample(epoch.id, n)).collect();
        IqChunk { epoch, first, samples }
    }

    fn sample(epoch: u32, n: u64) -> Iq {
        Iq::new(((n % 60_000) as f32 - 30_000.0) / FULL_SCALE, epoch as f32 / FULL_SCALE)
    }

    fn blocks(n: usize) -> usize {
        n * BLOCK_BYTES
    }

    const B: u64 = BLOCK_SAMPLES as u64;

    #[test]
    fn every_i16_survives() {
        for v in i16::MIN..=i16::MAX {
            assert_eq!(to_i16(f32::from(v) / FULL_SCALE), v);
        }
        assert_eq!([to_i16(9.0), to_i16(-9.0), to_i16(f32::NAN)], [i16::MAX, i16::MIN, 0]);
    }

    #[test]
    fn a_slow_reader_gets_a_gap_with_the_oldest_position() {
        let mut w = HistoryWriter::new(blocks(5));
        let mut r = w.history().reader();
        let e = epoch(0, 1000);
        w.write(&chunk(e, 0, 10 * B));
        let mut out = Vec::new();
        assert_eq!(r.read(&mut out, NOW), Read::Gap(Gap { resume: Place { epoch: e, sample: 6 * B } }));
        assert!(out.is_empty());
        assert_eq!(r.read(&mut out, NOW), Read::Samples { epoch: e, first: 6 * B });
        assert_eq!(out[5], sample(0, 6 * B + 5));
    }

    #[test]
    fn budget_is_kept_and_seconds_reported() {
        let mut w = HistoryWriter::new(blocks(5) + 7);
        let h = w.history();
        assert!(h.held().is_none());
        w.write(&chunk(epoch(0, 8192), 0, 2 * B));
        assert_eq!(h.held().map(|s| (s.seconds, s.bytes)), Some((2.0, blocks(3))));
        w.write(&chunk(epoch(0, 8192), 2 * B, 20 * B));
        let held = h.held().expect("has samples");
        assert_eq!((held.seconds, held.bytes), (4.0, blocks(5)));
        assert_eq!((held.oldest.sample, held.newest.sample), (18 * B, 22 * B));
    }

    #[test]
    fn what_never_came_is_not_waiting() {
        let mut w = HistoryWriter::new(blocks(9));
        let h = w.history();
        let e = epoch(0, 1000);
        w.write(&chunk(e, 0, B + 100));
        w.write(&chunk(e, 50 * B, 2 * B));
        let waiting = |sample| h.waiting(At { epoch: 0, sample });
        assert_eq!(
            [waiting(0), waiting(B + 40), waiting(B + 100), waiting(51 * B)],
            [3 * B + 100, 2 * B + 60, 2 * B, B]
        );
        w.write(&chunk(epoch(1, 1000), 0, B));
        assert_eq!((waiting(51 * B), h.waiting(At { epoch: 1, sample: 0 })), (B, B));
    }

    #[test]
    fn what_one_gives_up_another_uses() {
        let spare = Spare::default();
        let mut a = HistoryWriter::sharing(blocks(9), spare.clone());
        let e = epoch(0, 8192);
        a.write(&chunk(e, 0, 20 * B));
        // All of them are from the first lot, or this would not come out even.
        let used = |spare: &Spare| AT_ONCE - spare.lock().len();
        assert_eq!(used(&spare), 9);
        a.history().resize(blocks(4));
        let held = a.history().held().expect("has samples");
        assert_eq!((held.oldest.sample, held.newest.sample, held.bytes), (17 * B, 20 * B, blocks(4)));
        assert_eq!(used(&spare), 4);
        let mut b = HistoryWriter::sharing(blocks(5), spare.clone());
        b.write(&chunk(e, 0, 20 * B));
        assert_eq!((used(&spare), b.history().held().map(|h| h.bytes)), (9, Some(blocks(5))));
        // A reader in the middle of what went away stands at the oldest again.
        let mut r = a.history().reader();
        r.seek(At { epoch: 0, sample: 17 * B }).expect("held");
        drop(b);
        a.history().resize(blocks(9));
        a.write(&chunk(e, 20 * B, 5 * B));
        assert_eq!((used(&spare), a.history().held().map(|h| h.bytes)), (9, Some(blocks(9))));
        a.history().resize(0);
        let mut out = Vec::new();
        assert_eq!(r.read(&mut out, NOW), Read::Gap(Gap { resume: Place { epoch: e, sample: 24 * B } }));
    }

    #[test]
    fn seeks_cross_band_changes() {
        let (a, b) = (epoch(0, 8192), epoch(1, 16384));
        let mut w = HistoryWriter::new(blocks(20));
        // Ends in the middle of a block.
        w.write(&chunk(a, 0, 2 * B + 100));
        w.write(&chunk(b, 0, 4 * B));
        let mut r = w.history().reader();
        let mut out = Vec::new();

        assert_eq!(r.seek_seconds_ago(3.0), Ok(()));
        assert!((r.seconds_behind() - 3.0).abs() < 1e-3);
        let Read::Samples { epoch, first } = r.read(&mut out, NOW) else { panic!("no samples") };
        assert_eq!((epoch, first), (a, B + 100));
        assert_eq!(out[0], sample(0, B + 100));
        assert_eq!(r.read(&mut out, NOW), Read::Samples { epoch: a, first: 2 * B });
        assert_eq!(out.len(), 100);
        assert_eq!(r.read(&mut out, NOW), Read::Samples { epoch: b, first: 0 });

        assert_eq!(r.seek(At { epoch: 0, sample: 2 * B + 99 }), Ok(()));
        assert_eq!(r.read(&mut out, NOW), Read::Samples { epoch: a, first: 2 * B + 99 });
        assert_eq!(r.seek(At { epoch: 0, sample: 2 * B + 100 }), Ok(()));
        assert_eq!(r.read(&mut out, NOW), Read::Samples { epoch: b, first: 0 });

        let oldest = Gap { resume: Place { epoch: a, sample: 0 } };
        assert_eq!(r.seek_seconds_ago(1e9), Err(oldest));
        assert_eq!(r.read(&mut out, NOW), Read::Samples { epoch: a, first: 0 });
        for live in [0.0, -1.0, f64::NAN] {
            assert_eq!(r.seek_seconds_ago(live), Ok(()));
            assert_eq!((r.read(&mut out, NOW), r.seconds_behind()), (Read::Waiting, 0.0));
        }
    }

    #[test]
    fn seeking_into_an_evicted_band_gives_the_oldest_one_held() {
        let (a, b) = (epoch(0, 8192), epoch(1, 8192));
        let mut w = HistoryWriter::new(blocks(4));
        w.write(&chunk(a, 0, 3 * B));
        w.write(&chunk(b, 0, 5 * B));
        let mut r = w.history().reader();
        let gap = Gap { resume: Place { epoch: b, sample: 2 * B } };
        assert_eq!(r.seek(At { epoch: 0, sample: 10 }), Err(gap));
        assert_eq!(r.seek(At { epoch: 9, sample: 10 }), Ok(()));
    }

    #[test]
    fn an_outage_is_a_gap_not_a_splice() {
        let e = epoch(0, 8192);
        let mut w = HistoryWriter::new(blocks(20));
        let mut r = w.history().reader();
        w.write(&chunk(e, 0, 10));
        w.write(&chunk(e, B, 10));
        w.write(&chunk(e, 5, 10)); // goes back: dropped
        drop(w);
        let mut out = Vec::new();
        let gap = Gap { resume: Place { epoch: e, sample: B } };
        assert_eq!(r.read(&mut out, NOW), Read::Samples { epoch: e, first: 0 });
        assert_eq!(r.read(&mut out, NOW), Read::Gap(gap));
        assert_eq!(r.read(&mut out, NOW), Read::Samples { epoch: e, first: B });
        assert_eq!(out.len(), 10);
        assert_eq!(r.read(&mut out, NOW), Read::Closed);
        assert_eq!(r.seek(At { epoch: 0, sample: 100 }), Err(gap));
        assert_eq!(r.seek_seconds_ago(0.5), Err(gap));
    }
}
