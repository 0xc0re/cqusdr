//! Running text decoders. Each has its own thread, so one that thinks for
//! seconds delays neither the radio nor the others.

use crate::{
    gallery::{Gallery, pictures::Drawing},
    limits::{ENDING, Slot, Who},
    lock,
    memory::Memory,
    outbox::Outbox,
    parts::Decoders,
    plan,
    reports::Reports,
    voices::{Heard, Voices},
    votes::ListenerId,
};
use cq_decoders::recorder::{self, Recorder};
use cq_proto::{At, Decoded, Decoder, Epoch, Input, Iq, Payload, Samples, ServerMsg, message::RxId};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{
            AtomicBool,
            Ordering::{Relaxed, SeqCst},
        },
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

/// How much a busy decoder may fall behind, in blocks of about 20 ms.
const MAX_WAITING: usize = 1000;
/// The same in samples, which matters for the few that take a whole band.
const MAX_SAMPLES: usize = 5_000_000;
/// Dragging along the band opens many decoders that live only a moment. Wait
/// this long before really starting one.
const SETTLE: Duration = Duration::from_millis(250);
/// How far beside a chart's frequency someone may tune, in hertz.
const CHART_REACH: f64 = 1000.0;

/// Someone reading a decoder's text.
#[derive(Clone)]
pub struct TextReader {
    pub who: ListenerId,
    pub rx: RxId,
    pub out: Arc<Outbox>,
    /// Whose share a decoder started for this reader comes from.
    pub payer: Who,
}

pub type TextReaders = Arc<Mutex<Vec<TextReader>>>;

/// Where a decoder's results go.
pub struct Output {
    pub readers: TextReaders,
    pub memory: Option<Arc<Memory>>,
    pub for_everyone: bool,
    /// Tells other sites, if the owner wants that.
    pub reports: Option<Arc<Reports>>,
    /// Finished pictures and recordings go here.
    pub gallery: Option<Arc<Gallery>>,
    /// Received on a band that is only for the owner.
    pub hidden: bool,
    pub voices: Arc<Voices>,
    /// What the decoder really listens to.
    pub heard: Option<Heard>,
}

impl Output {
    fn tell(&self, message: &dyn Fn(RxId) -> ServerMsg) {
        let readers = lock(&self.readers).clone();
        for r in readers {
            r.out.send(message(r.rx));
        }
    }

    /// Everyone hears of a picture the station received. One that somebody's own
    /// receiver drew is news to those who read it, or anyone could ring for all.
    fn announce(&self, news: Option<Decoded>) {
        let Some(news) = news else { return };
        match &self.memory {
            Some(memory) if self.for_everyone => memory.tell_everyone(&news),
            _ => self.tell(&|_| ServerMsg::Decoded { id: None, item: news.clone() }),
        }
    }

    /// Whether what is drawn here belongs in the gallery. The chart decoder
    /// draws anything that is steady enough, so a listener's has to be tuned to
    /// where charts are sent.
    fn is_worth_keeping(&self, decoder: &str, freq_hz: f64) -> bool {
        // Letters to be read by eye, and no picture that anybody would look for later.
        if decoder.starts_with("hell") {
            return false;
        }
        let near = |hz: &f64| (hz - freq_hz).abs() < CHART_REACH;
        self.for_everyone || decoder != "fax" || plan::usual("fax").iter().any(near)
    }

    fn found(&self, mut item: Decoded, dial_hz: f64, epoch: &Epoch) {
        if let Some(heard) = &self.heard {
            self.voices.label(&mut item, heard, epoch);
        }
        self.tell(&|rx| ServerMsg::Decoded { id: Some(rx), item: item.clone() });
        if let Some(reports) = &self.reports {
            reports.heard(&item, dial_hz, epoch);
        }
        if let Some(memory) = &self.memory {
            memory.keep(&item, epoch.rate);
            // A picture is announced once it is finished; its lines are only for those who opened it.
            if self.for_everyone && !matches!(item.payload, Payload::Picture { .. }) {
                memory.tell_everyone(&item);
            }
        }
    }
}

/// What to decode.
pub struct Job {
    pub decoder: String,
    pub freq_hz: f64,
    pub epoch: Epoch,
    pub output: Output,
}

/// Feeds a decoder thread, which stops when this is dropped.
pub struct Worker {
    blocks: SyncSender<Block>,
    /// Samples were left out since the last block.
    broken: bool,
    /// Tells the thread not to finish what is still waiting.
    stopped: Arc<AtomicBool>,
    /// Set once a program runs that needs a moment to end.
    keeps_program: Arc<AtomicBool>,
    /// Given back as soon as this is dropped, so the next decoder can have it
    /// while this one's thread is still ending.
    slot: Place,
}

/// Shared with the decoder's thread, which gives it back when a program has to end first.
type Place = Arc<Mutex<Option<Slot>>>;

impl Drop for Worker {
    fn drop(&mut self) {
        self.stopped.store(true, SeqCst);
        if !self.keeps_program.load(SeqCst) {
            lock(&self.slot).take();
        }
    }
}

struct Block {
    at: At,
    samples: Owned,
    broken: bool,
}

enum Owned {
    Audio(Vec<f32>),
    Iq(Vec<Iq>),
}

impl Worker {
    pub fn start(decoders: Arc<dyn Decoders>, job: Job, slot: Slot) -> std::io::Result<Self> {
        let rate = match decoders.info(&job.decoder).map(|i| i.input) {
            Some(Input::Iq { rate } | Input::Audio { rate, .. }) => rate as usize,
            _ => 0,
        };
        let (blocks, waiting) = sync_channel((MAX_SAMPLES / (rate / 50).max(1)).min(MAX_WAITING));
        let stopped = Arc::<AtomicBool>::default();
        let stop = stopped.clone();
        let (slot, keeps_program) = (Place::new(Mutex::new(Some(slot))), Arc::<AtomicBool>::default());
        let (place, keeps) = (slot.clone(), keeps_program.clone());
        thread::Builder::new().name(format!("text-{}", job.decoder)).spawn(move || {
            run(&*decoders, &job, &waiting, &stop, &keeps);
            // The program was stopped just now, at the end of `run`.
            if keeps.load(Relaxed) {
                thread::sleep(ENDING);
            }
            lock(&place).take();
        })?;
        Ok(Self { blocks, broken: false, stopped, keeps_program, slot })
    }

    /// Never waits. If the decoder is too far behind, the samples are left out
    /// and it starts afresh after the gap.
    pub fn push(&mut self, at: At, samples: Samples<'_>) {
        let samples = match samples {
            Samples::Audio(s) => Owned::Audio(s.to_vec()),
            Samples::Iq(s) => Owned::Iq(s.to_vec()),
        };
        match self.blocks.try_send(Block { at, samples, broken: self.broken }) {
            Ok(()) => self.broken = false,
            Err(TrySendError::Full(_)) => self.broken = true,
            // It could not start, and has said so.
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    pub fn reset(&mut self) {
        self.broken = true;
    }
}

fn run(decoders: &dyn Decoders, job: &Job, blocks: &Receiver<Block>, stop: &AtomicBool, keeps: &AtomicBool) {
    let Job { decoder: id, freq_hz, epoch, output } = job;
    let settled = Instant::now() + SETTLE;
    let mut early = Vec::new();
    loop {
        match blocks.recv_timeout(settled.saturating_duration_since(Instant::now())) {
            Ok(block) => early.push(block),
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
    // In this order, whoever stops it at this moment sees that a program is starting.
    keeps.store(decoders.keeps_program(id), SeqCst);
    if stop.load(SeqCst) {
        return;
    }
    let raw = output.reports.as_ref().and_then(|r| r.raw_lines(id, *freq_hz));
    let made = match raw {
        _ if id == recorder::ID => record(output, *freq_hz, *epoch),
        Some(raw) => decoders.create_telling(id, *freq_hz, *epoch, raw),
        None => decoders.create(id, *freq_hz, *epoch),
    };
    let mut decoder = match made {
        Ok(decoder) => decoder,
        Err(e) => {
            tracing::warn!("decoder {id} did not start: {e}");
            let message = "This text decoder could not be started.";
            return output.tell(&|rx| ServerMsg::Error { about: Some(rx), message: message.into() });
        }
    };
    let gallery = output.gallery.clone().filter(|_| output.is_worth_keeping(id, *freq_hz));
    let (asked, hidden) = (!output.for_everyone, output.hidden);
    let mut drawing = gallery.map(|gallery| Drawing::new(gallery, id, *freq_hz, *epoch, asked).hidden(hidden));
    let mut found = Vec::new();
    for block in early.into_iter().chain(blocks.iter()) {
        if stop.load(Relaxed) {
            break;
        }
        if block.broken {
            decoder.reset();
        }
        let samples = match &block.samples {
            Owned::Audio(s) => Samples::Audio(s),
            Owned::Iq(s) => Samples::Iq(s),
        };
        // It works on whatever anyone sends by radio. A mistake in it must not end in silence.
        let went = catch_unwind(AssertUnwindSafe(|| decoder.push(samples, block.at, &mut found)));
        if went.is_err() {
            tracing::error!("decoder {id} crashed");
            let message = "This text decoder stopped because of a mistake in it. Close it and open it again.";
            output.tell(&|rx| ServerMsg::Error { about: Some(rx), message: message.into() });
            break;
        }
        for item in found.drain(..) {
            if let Some(drawing) = &mut drawing {
                output.announce(drawing.add(&item));
            }
            output.found(item, *freq_hz, epoch);
        }
        if let Some(drawing) = &mut drawing {
            output.announce(drawing.look(block.at));
        }
    }
    if let Some(mut drawing) = drawing {
        output.announce(drawing.finish());
    }
}

/// The recorder talks to nobody but the gallery.
fn record(output: &Output, freq_hz: f64, epoch: Epoch) -> Result<Box<dyn Decoder>, String> {
    let gallery = output.gallery.clone().ok_or("there is no gallery")?;
    let mode = output.heard.as_ref().ok_or("it needs sound")?.mode;
    let keep = move |take: recorder::Take| gallery.add_recording(&take, freq_hz, mode, &epoch);
    Ok(Box::new(Recorder::new(mode, epoch, Box::new(keep))))
}
