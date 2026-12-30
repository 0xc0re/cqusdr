//! Fine traces of many places at once, for the rows in Conversations.
//!
//! The band is cut into slabs of 96 kHz, and only those somebody looks at are
//! worked out, once for everybody. So the work grows with what is looked at and
//! not with the sample rate, and levels and detail are the same for every radio.

use crate::{
    BLOCKS_PER_SECOND, DspError,
    channelizer::Block,
    extract::Extractor,
    fft::Transform,
    spectrum::{Column, blackman_harris, column},
};
use cq_proto::{
    At, Epoch, Iq,
    frame::{Header, Kind, TRACE_COLUMNS, db_to_byte},
    message::TraceSpot,
};

const PER_SECOND: u32 = 8;
/// From the middle of one slab to that of the next. A whole number of shared bins.
const SLAB_HZ: f64 = 96_000.0;
const SLAB_RATE: u32 = 100_000;
/// Flat a little beyond the slab, for a column that lies across two.
const REACH_HZ: f64 = SLAB_HZ / 2.0 + 250.0;
/// Blocks in one transform: 160 ms, so bins are 6.25 Hz apart, as in the close-up of a
/// narrow mode.
const BLOCKS: usize = 8;
const PART: usize = (SLAB_RATE / BLOCKS_PER_SECOND) as usize;
const LEN: usize = PART * BLOCKS;
const BIN_HZ: f64 = SLAB_RATE as f64 / LEN as f64;

struct Slab {
    /// Counted from the center of the capture.
    number: i64,
    extractor: Extractor,
    /// The last blocks, round and round.
    recent: Vec<Iq>,
    filled: usize,
    power: Vec<f32>,
}

struct Request {
    who: u64,
    serial: u32,
    /// Where to look for each column: the slab's place in the list, and its bins.
    columns: Vec<Option<(i64, Column)>>,
}

/// Draws traces for everyone at one playhead, eight a second. A steady signal of
/// amplitude 1 reads 0 dB.
pub struct Traces {
    epoch: Epoch,
    /// The filter is the same for every slab.
    pattern: Extractor,
    transform: Transform,
    window: Vec<f32>,
    work: Vec<Iq>,
    part: Vec<Iq>,
    slabs: Vec<Slab>,
    requests: Vec<Request>,
    /// Which part of `recent` the next block goes to.
    turn: usize,
    due: u64,
    expected: Option<At>,
}

impl Traces {
    pub fn new(epoch: &Epoch) -> Result<Self, DspError> {
        Ok(Self {
            epoch: *epoch,
            pattern: Extractor::wide(0.0, SLAB_RATE, -REACH_HZ, REACH_HZ)?,
            transform: Transform::forward(LEN),
            window: blackman_harris(LEN),
            work: vec![Iq::default(); LEN],
            part: Vec::with_capacity(PART),
            slabs: Vec::new(),
            requests: Vec::new(),
            turn: 0,
            due: 0,
            expected: None,
        })
    }

    /// What `who` wants from now on, in place of what it was. No spots end it.
    pub fn want(&mut self, who: u64, serial: u32, spots: &[TraceSpot]) {
        self.requests.retain(|r| r.who != who);
        if !spots.is_empty() {
            let columns = spots.iter().flat_map(|spot| (0..TRACE_COLUMNS).map(|c| self.place(spot, c))).collect();
            self.requests.push(Request { who, serial, columns });
        }
        let mut needed: Vec<i64> =
            self.requests.iter().flat_map(|r| &r.columns).filter_map(|c| c.map(|(slab, _)| slab)).collect();
        needed.dedup();
        needed.sort_unstable();
        needed.dedup();
        self.slabs.retain(|s| needed.binary_search(&s.number).is_ok());
        for number in needed {
            if !self.slabs.iter().any(|s| s.number == number) {
                self.slabs.push(Slab {
                    number,
                    extractor: self.pattern.at(number as f64 * SLAB_HZ),
                    recent: vec![Iq::default(); LEN],
                    filled: 0,
                    power: vec![0.0; LEN],
                });
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.requests.is_empty()
    }

    /// Nothing where the radio doesn't hear.
    fn place(&self, spot: &TraceSpot, c: usize) -> Option<(i64, Column)> {
        let width = f64::from(spot.width_hz) / TRACE_COLUMNS as f64;
        let low = spot.freq_hz - self.epoch.center_hz + (c as f64 - TRACE_COLUMNS as f64 / 2.0) * width;
        let middle = low + width / 2.0;
        let heard = middle.abs() < f64::from(self.epoch.rate) / 2.0;
        if !heard {
            return None;
        }
        let slab = (middle / SLAB_HZ).round();
        let bin = |hz: f64| (hz - slab * SLAB_HZ) / BIN_HZ + (LEN / 2) as f64;
        Some((slab as i64, column(bin(low), bin(low + width), LEN)))
    }

    /// Hand over one complete frame for each listener if a row is due. The frame's
    /// position is the middle of the signal it shows. What was only just asked for
    /// comes once there is enough signal, up to 0.16 s later.
    pub fn process(&mut self, block: &Block, mut out: impl FnMut(u64, Vec<u8>)) {
        if self.requests.is_empty() {
            self.expected = None;
            return;
        }
        let at = block.at();
        let step = u64::from(block.rate() / PER_SECOND);
        if self.expected != Some(at) {
            self.slabs.iter_mut().for_each(|s| s.filled = 0);
            self.due = at.sample + step;
        }
        let end = at.sample + block.len() as u64;
        self.expected = Some(At { sample: end, ..at });
        for slab in &mut self.slabs {
            self.part.clear();
            slab.extractor.run(block, &mut self.part);
            slab.recent[self.turn * PART..][..PART].copy_from_slice(&self.part);
            slab.filled = (slab.filled + 1).min(BLOCKS);
        }
        self.turn = (self.turn + 1) % BLOCKS;
        if end < self.due {
            return;
        }
        self.due += step;
        let oldest = self.turn * PART;
        for slab in self.slabs.iter_mut().filter(|s| s.filled == BLOCKS) {
            let recent = slab.recent[oldest..].iter().chain(&slab.recent[..oldest]);
            for ((z, x), w) in self.work.iter_mut().zip(recent).zip(&self.window) {
                *z = x * *w;
            }
            self.transform.run(&mut self.work);
            let (above, below) = self.work.split_at(LEN / 2);
            for (p, z) in slab.power.iter_mut().zip(below.iter().chain(above)) {
                *p = z.norm_sqr();
            }
        }
        let shown = At { sample: end - (BLOCKS * block.len() / 2) as u64, ..at };
        for request in &self.requests {
            let level = |place: &Option<(i64, Column)>| {
                let Some((number, column)) = place else { return Some(0) };
                let slab = self.slabs.iter().find(|s| s.number == *number && s.filled == BLOCKS)?;
                Some(db_to_byte(10.0 * column.of(&slab.power).max(1e-15).log10()))
            };
            let mut frame = Vec::with_capacity(cq_proto::frame::HEADER + request.columns.len());
            let count = request.columns.len() as u16;
            Header { kind: Kind::Trace, codec: 0, count, stream: request.serial, at: shown }.write(&mut frame);
            frame.extend(request.columns.iter().map_while(level));
            // Without all of its slabs it waits for the next one.
            if frame.len() == cq_proto::frame::HEADER + request.columns.len() {
                out(request.who, frame);
            }
        }
    }
}
