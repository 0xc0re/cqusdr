//! Drawing the waterfall of the last seconds again, so it is full right after
//! the page loads, the view changes or the listener goes back in time. While
//! paused, traces as well, since no engine draws them then.

use crate::{
    engine::BLOCKS_PER_SECOND,
    limits::{Slots, Who},
    outbox::Tap,
    parts::{Channel, Dsp, PathOutput, Radio, Read},
    traces::Spots,
    view::View,
    votes::ListenerId,
};
use axum::body::Bytes;
use cq_proto::{At, Samples, frame::Header};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

/// About as much as a tall screen shows at 20 rows per second.
pub const SECONDS: u64 = 40;
/// Less than that at high sample rates, where drawing takes long.
const MAX_SAMPLES: u64 = 40_000_000;
/// How long to wait for more samples, and between looks for a free slot.
const PAUSE: Duration = Duration::from_millis(5);
/// How often to look whether a slow browser has room again.
const ROOM_PAUSE: Duration = Duration::from_millis(20);
/// Give up on a browser that takes nothing for this long, or not all in this long.
const PATIENCE: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(60);

pub struct Order {
    pub view: Option<View>,
    pub traces: Option<Spots>,
    /// Draw what led up to this.
    pub until: At,
    pub tap: Tap,
    pub who: Who,
}

/// Stops when dropped.
pub struct Backfill(Arc<AtomicBool>);

impl Drop for Backfill {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

impl Backfill {
    /// Waits for a free slot, and holds it only while drawing.
    pub fn start(radio: Arc<dyn Radio>, dsp: Arc<dyn Dsp>, slots: Arc<Slots>, order: Order) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        thread::Builder::new().name("backfill".into()).spawn(move || run(&*radio, &*dsp, &slots, &order, &stopped))?;
        Ok(Self(stop))
    }
}

fn run(radio: &dyn Radio, dsp: &dyn Dsp, slots: &Arc<Slots>, order: &Order, stop: &AtomicBool) {
    let Order { view, ref traces, until, ref tap, who } = *order;
    let give_up = Instant::now() + LONGEST;
    let wait_for_slot = || loop {
        if stop.load(Relaxed) || Instant::now() > give_up {
            return None;
        }
        if let Ok(slot) = slots.take(who) {
            return Some(slot);
        }
        thread::sleep(PAUSE);
    };
    let mut slot = wait_for_slot();
    if slot.is_none() {
        return;
    }
    let epoch = radio.epoch();
    if epoch.id != until.epoch {
        return;
    }
    let reach = (SECONDS * u64::from(epoch.rate)).min(MAX_SAMPLES);
    let mut path = dsp.path(&epoch);
    path.view(0, view.as_ref());
    path.traces(0, traces.as_ref());
    let mut reader = radio.reader(At { sample: until.sample.saturating_sub(reach), ..until });
    let mut rows = Rows(Vec::new());
    let mut iq = Vec::new();
    while !stop.load(Relaxed) {
        match reader.read(&mut iq, (epoch.rate / BLOCKS_PER_SECOND) as usize, PAUSE) {
            Read::Samples(at) if at.sample < until.sample => path.push(at.sample, &iq, &mut rows),
            _ => return,
        }
        for row in rows.0.drain(..) {
            if tap.old_row(&row) {
                continue;
            }
            // Others may draw while this browser catches up.
            slot = None;
            let since = Instant::now();
            while !tap.old_row(&row) {
                if stop.load(Relaxed) || since.elapsed() > PATIENCE || Instant::now() > give_up {
                    return;
                }
                thread::sleep(ROOM_PAUSE);
            }
        }
        if slot.is_none() {
            slot = wait_for_slot();
            if slot.is_none() {
                return;
            }
        }
    }
}

/// Rows drawn but not queued yet, marked as earlier ones.
struct Rows(Vec<Bytes>);

impl PathOutput for Rows {
    fn row(&mut self, _: ListenerId, frame: Vec<u8>) {
        let Some(header) = Header::read(&frame) else { return };
        let mut marked = Vec::with_capacity(frame.len());
        Header { stream: 1, ..header }.write(&mut marked);
        marked.extend_from_slice(&frame[marked.len()..]);
        self.0.push(marked.into());
    }

    /// Their position tells that they are earlier ones.
    fn traces(&mut self, _: ListenerId, frame: Vec<u8>) {
        self.0.push(frame.into());
    }

    fn channel(&mut self, _: Channel, _: u64, _: Samples<'_>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        outbox::Outbox,
        parts::stand_in::{SimRadio, SimpleDsp},
    };
    use cq_proto::Role;

    #[test]
    fn a_browser_that_takes_nothing_does_not_keep_the_slot() {
        let radio = Arc::new(SimRadio::tones(1e6, 48_000, &[], Duration::from_secs(60)));
        thread::sleep(Duration::from_secs(3)); // rows for more than the outbox holds
        let slots = Slots::new(1, 1);
        let out = Arc::new(Outbox::new(Role::Visitor));
        let order = Order {
            view: View::new(990_000.0, 1_010_000.0, 100),
            traces: None,
            until: radio.span().1,
            tap: out.new_tap(),
            who: Who::Visitor([10, 0, 0, 1].into()),
        };
        let _stuck = Backfill::start(radio, Arc::new(SimpleDsp), slots.clone(), order).expect("starts");
        thread::sleep(Duration::from_millis(500));
        assert_eq!(slots.used(), 0);
    }
}
