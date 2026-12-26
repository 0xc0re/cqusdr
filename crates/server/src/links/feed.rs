//! Turns the radios' signals into what other programs asked for, with a thread for
//! each program while it is there. It reads the history like every other listener, so
//! it can't hold up a radio or anyone at the page.

use super::{
    State,
    ears::{Ear, Ears},
    level::Level,
};
use crate::{
    engine::{BLOCKS_PER_SECOND, WAIT},
    limits::RadioNumber,
    parts::{Read, Reader},
};
use axum::body::Bytes;
use cq_dsp::{AudioTap, Block, Channelizer, ShiftedIq};
use cq_proto::{Epoch, Iq, RxSpec};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};
use tokio::sync::{
    mpsc::{Sender, error::TrySendError},
    watch,
};

/// Samples per second of live sound, enough for everything there is to hear.
pub const SOUND_RATE: u32 = 48_000;
/// Blocks between two changes of sample rate, whose filters take a while to make.
const BETWEEN_RATES: u32 = BLOCKS_PER_SECOND / 4;
/// How often to look whether another radio is the right one now.
const LOOK: Duration = Duration::from_millis(250);

pub enum Client {
    Raw {
        wish: Arc<Wish>,
        out: Sender<Bytes>,
    },
    /// Hears the receiver that is chosen.
    Sound {
        state: watch::Receiver<State>,
        out: Sender<Bytes>,
    },
}

/// What a program wants of the raw signal. Only the last wish counts.
pub struct Wish {
    pub freq_hz: AtomicU32,
    pub rate: AtomicU32,
}

/// Give a program what it asked for, until the other end of its channel is dropped.
pub fn start(ears: Arc<Ears>, client: Client) -> std::io::Result<()> {
    let output = Output::new(client);
    thread::Builder::new().name("links".into()).spawn(move || run(&ears, output)).map(drop)
}

/// The radio one program hears now.
struct Heard {
    ear: Ear,
    reader: Box<dyn Reader>,
    epoch: Epoch,
    /// None if this sample rate is impossible.
    channelizer: Option<Channelizer>,
}

impl Heard {
    fn new(ear: Ear) -> Self {
        let epoch = ear.radio.epoch();
        let reader = ear.radio.reader(ear.radio.span().1);
        Self { ear, reader, epoch, channelizer: Channelizer::new(epoch).ok() }
    }

    fn moved(&mut self, to: Epoch) {
        self.epoch = to;
        self.channelizer = Channelizer::new(to).ok();
    }
}

fn run(ears: &Ears, mut output: Output) {
    let (mut heard, mut looked): (Option<Heard>, _) = (None, Instant::now());
    let (mut iq, mut blocks) = (Vec::new(), Vec::new());
    while !output.is_gone() {
        if heard.is_none() || looked.elapsed() >= LOOK {
            looked = Instant::now();
            let now = heard.as_ref().map(|h| h.ear.number);
            let (hz, before) = output.wants(now);
            if let Some(ear) = ears.best(hz, before).filter(|e| now != Some(e.number)) {
                heard = Some(Heard::new(ear));
            }
        }
        let Some(h) = &mut heard else {
            thread::sleep(WAIT);
            continue;
        };
        let at = match h.reader.read(&mut iq, (h.epoch.rate / BLOCKS_PER_SECOND) as usize, WAIT) {
            Read::Samples(at) => at,
            Read::Nothing => continue,
            Read::Moved(to) => {
                h.moved(to);
                continue;
            }
        };
        if at.epoch != h.epoch.id {
            // The band changed just as this reader was made.
            h.moved(h.ear.radio.epoch());
            if at.epoch != h.epoch.id {
                continue;
            }
        }
        let Some(channelizer) = &mut h.channelizer else { continue };
        channelizer.push(at.sample, &iq, &mut blocks);
        for block in blocks.drain(..) {
            output.block(&h.epoch, &block);
        }
        // Too slow for a second: go on from now instead of drifting back.
        let newest = h.ear.radio.span().1;
        if newest.epoch == h.epoch.id && newest.sample.saturating_sub(at.sample) > u64::from(h.epoch.rate) {
            h.reader = h.ear.radio.reader(newest);
        }
    }
}

enum Output {
    Raw(RawOutput),
    Sound(SoundOutput),
}

impl Output {
    fn new(client: Client) -> Self {
        match client {
            Client::Raw { wish, out } => {
                Self::Raw(RawOutput { wish, out, made: None, rest: 0, level: Level::default(), iq: Vec::new() })
            }
            Client::Sound { state, out } => {
                Self::Sound(SoundOutput { state, out, made: None, level: Level::default(), audio: Vec::new() })
            }
        }
    }

    /// The frequency to hear, and the radio that should do it if several can.
    fn wants(&self, now: Option<RadioNumber>) -> (Option<f64>, Option<RadioNumber>) {
        match self {
            Self::Raw(o) => (Some(o.wish.freq_hz.load(Relaxed).into()), now),
            Self::Sound(o) => match &o.state.borrow().chosen {
                Some(chosen) => (Some(chosen.spec.freq_hz), Some(chosen.radio)),
                None => (None, now),
            },
        }
    }

    fn is_gone(&self) -> bool {
        match self {
            Self::Raw(o) => o.out.is_closed(),
            Self::Sound(o) => o.out.is_closed(),
        }
    }

    fn block(&mut self, epoch: &Epoch, block: &Block) {
        match self {
            Self::Raw(o) => o.block(epoch, block),
            Self::Sound(o) => o.block(epoch, block),
        }
    }
}

struct RawOutput {
    wish: Arc<Wish>,
    out: Sender<Bytes>,
    /// For which epoch and output rate.
    made: Option<(u32, u32, ShiftedIq)>,
    rest: u32,
    level: Level,
    iq: Vec<Iq>,
}

impl RawOutput {
    fn block(&mut self, epoch: &Epoch, block: &Block) {
        if self.out.capacity() == 0 {
            return; // it is slow, and loses these
        }
        let (freq_hz, wanted) = (f64::from(self.wish.freq_hz.load(Relaxed)), self.wish.rate.load(Relaxed));
        self.rest = self.rest.saturating_sub(1);
        let had = self.made.as_ref().map(|(id, rate, _)| (*id, *rate));
        // A program that keeps changing its mind has to wait. A new band can't.
        let rate = had.map_or(wanted, |(_, rate)| if self.rest > 0 { rate } else { wanted });
        if had != Some((epoch.id, rate)) {
            self.rest = BETWEEN_RATES;
            self.made = ShiftedIq::new(epoch.center_hz, freq_hz, rate).ok().map(|s| (epoch.id, rate, s));
        }
        let Some((_, _, shifted)) = &mut self.made else { return };
        shifted.tune(freq_hz);
        self.iq.clear();
        shifted.process(block, &mut self.iq);
        let count = self.iq.len().max(1) as f32;
        let (from, to) = self.level.next(self.iq.iter().map(|z| z.norm_sqr()).sum::<f32>() / count);
        let step = (to - from) / count;
        let mut bytes = Vec::with_capacity(self.iq.len() * 2);
        for (i, z) in self.iq.iter().enumerate() {
            let gain = from + step * i as f32;
            bytes.extend([to_u8(z.re * gain), to_u8(z.im * gain)]);
        }
        send(&self.out, bytes);
    }
}

struct SoundOutput {
    state: watch::Receiver<State>,
    out: Sender<Bytes>,
    /// For which epoch and settings. None inside means that it can't be heard now.
    made: Option<(u32, Option<RxSpec>, Option<Box<AudioTap>>)>,
    level: Level,
    audio: Vec<f32>,
}

impl SoundOutput {
    fn block(&mut self, epoch: &Epoch, block: &Block) {
        // Programs hear one channel, whatever the listener has.
        let spec = self.state.borrow().chosen.as_ref().map(|c| RxSpec { stereo: false, ..c.spec });
        if !self.made.as_ref().is_some_and(|(id, made, _)| *id == epoch.id && *made == spec) {
            let heard = spec.filter(|s| !s.mode.is_digital());
            let tap = heard.and_then(|s| AudioTap::new(epoch.rate, epoch.center_hz, s, SOUND_RATE).ok());
            self.made = Some((epoch.id, spec, tap.map(Box::new)));
        }
        self.audio.clear();
        if let Some((_, _, Some(tap))) = &mut self.made {
            tap.process(block, &mut self.audio);
        }
        // Players give up when nothing comes, so silence is sent too.
        let count = (SOUND_RATE / BLOCKS_PER_SECOND) as usize;
        self.audio.resize(count, 0.0);
        let (from, to) = self.level.next(self.audio.iter().map(|s| s * s).sum::<f32>() / count as f32);
        let step = (to - from) / count as f32;
        let sound = self.audio.iter().enumerate().flat_map(|(i, s)| to_i16(s * (from + step * i as f32)).to_le_bytes());
        send(&self.out, sound.collect());
    }
}

/// A program that is slow loses what doesn't fit.
fn send(out: &Sender<Bytes>, bytes: Vec<u8>) {
    match out.try_send(bytes.into()) {
        Ok(()) | Err(TrySendError::Full(_) | TrySendError::Closed(_)) => {}
    }
}

/// Out of range saturates, and what is no number becomes 0.
fn to_u8(x: f32) -> u8 {
    (x * 127.5 + 128.0) as u8
}

fn to_i16(x: f32) -> i16 {
    (x * 32767.0) as i16
}
