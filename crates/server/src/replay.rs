//! "Again": play the last seconds of one receiver once more, slightly faster,
//! until it has caught up with the listener's playhead.

use crate::{
    audio::Framer,
    engine::{BLOCKS_PER_SECOND, Command, Engine, WAIT, wait_until_due},
    limits::Slot,
    outbox::Tap,
    parts::{Channel, Dsp, PathOutput, Radio, Read, Want},
    stretch::Stretch,
    votes::ListenerId,
};
use cq_proto::{At, RxSpec, Samples, message::RxId};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Instant,
};

const SPEED: f64 = 1.25;

/// Stops when dropped.
pub struct Replay {
    number: u64,
    who: ListenerId,
    rx: RxId,
    engine: Engine,
    stop: Arc<AtomicBool>,
}

pub struct Order {
    /// Different for every replay, so an old one can't end a new one's hold.
    pub number: u64,
    pub who: ListenerId,
    pub rx: RxId,
    pub stream: u32,
    pub spec: RxSpec,
    pub from: At,
    pub tap: Tap,
    /// Plays the receiver again when the replay has caught up.
    pub engine: Engine,
    pub slot: Slot,
}

impl Replay {
    pub fn start(radio: Arc<dyn Radio>, dsp: Arc<dyn Dsp>, order: Order) -> std::io::Result<Self> {
        let Order { number, who, rx, .. } = order;
        let stop = Arc::new(AtomicBool::new(false));
        let replay = Self { number, who, rx, engine: order.engine.clone(), stop: stop.clone() };
        replay.engine.send(Command::Hold { who, rx, replay: number });
        // If the thread can't start, dropping `replay` lifts the hold again.
        thread::Builder::new().name("again".into()).spawn(move || {
            // Whatever happens, the live sound comes back.
            let end = catch_unwind(AssertUnwindSafe(|| run(&*radio, &*dsp, &order, &stop))).unwrap_or_else(|_| {
                tracing::error!("a replay crashed");
                None
            });
            order.engine.send(Command::Release { who, rx, replay: number, end });
        })?;
        Ok(replay)
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.engine.send(Command::Release { who: self.who, rx: self.rx, replay: self.number, end: None });
    }
}

/// Returns where the sound that was sent ends, if it caught up.
fn run(radio: &dyn Radio, dsp: &dyn Dsp, order: &Order, stop: &AtomicBool) -> Option<u64> {
    let epoch = radio.epoch();
    if epoch.id != order.from.epoch {
        return None;
    }
    let mut path = dsp.path(&epoch);
    path.open(0, &Want::Listen(order.spec));
    let mut reader = radio.reader(order.from);
    let audio_rate = order.spec.mode.audio_rate();
    let mut catch_up = CatchUp {
        order,
        stretch: Stretch::new(audio_rate, SPEED),
        framer: Framer::new(dsp, audio_rate, epoch.rate),
        faster: Vec::new(),
        side: Vec::new(),
        ratio: f64::from(epoch.rate) / f64::from(audio_rate),
        end: None,
    };
    let mut iq = Vec::new();
    let mut due = Instant::now();
    let block = (epoch.rate / BLOCKS_PER_SECOND) as usize;
    while !stop.load(Relaxed) {
        match reader.read(&mut iq, block, WAIT) {
            Read::Samples(at) => {
                path.push(at.sample, &iq, &mut catch_up);
                if at.sample + 2 * block as u64 > order.engine.position() {
                    return catch_up.end;
                }
                due = wait_until_due(due, iq.len(), epoch.rate, SPEED);
            }
            Read::Nothing => {}
            Read::Moved(_) => return None,
        }
    }
    None
}

struct CatchUp<'a> {
    order: &'a Order,
    stretch: Stretch,
    framer: Framer,
    faster: Vec<f32>,
    /// Half the difference of the two channels, if there are any.
    side: Vec<f32>,
    /// Radio samples per audio sample.
    ratio: f64,
    end: Option<u64>,
}

impl PathOutput for CatchUp<'_> {
    fn row(&mut self, _: ListenerId, _: Vec<u8>) {}

    fn channel(&mut self, channel: Channel, sample: u64, samples: Samples<'_>) {
        if let Samples::Audio(audio) = samples {
            self.sound(channel, sample, audio, &[]);
        }
    }

    fn sound(&mut self, _: Channel, sample: u64, audio: &[f32], side: &[f32]) {
        self.faster.clear();
        self.side.clear();
        // What comes out now begins with what was held back last time.
        let sample = sample.saturating_sub((self.stretch.held_back().max(0.0) * self.ratio) as u64);
        self.stretch.push([audio, side], [&mut self.faster, &mut self.side]);
        let at = At { sample, ..self.order.from };
        let covers = (self.framer.frame_len() as f64 * self.ratio * SPEED) as u64;
        self.framer.push(at, &self.faster, &self.side, |frame| {
            self.end = Some(frame.start() + covers);
            let both = self.order.spec.stereo && frame.has_two() && self.order.tap.takes_stereo();
            self.order.tap.frame(frame.for_stream(self.order.stream, both));
        });
    }
}
