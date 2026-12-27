//! Runs outside decoder programs, safely and visibly.
//!
//! [`ProcessDecoder`] is the plug-in. It feeds a program either a steady stream
//! on standard input or timed recordings, one per time slot. Slot recordings go
//! through one small [`pool`] shared by all decoders, so that twenty of them
//! ending in the same second cannot bury the machine. Work that does not fit is
//! refused and counted in [`health`]; nothing disappears silently.

mod health;
mod pool;
mod program;
mod room;
mod shape;
mod slots;
mod stream;
pub(crate) mod wav;

pub use health::{Health, fails, health};
pub use program::{Program, ROOM, find_program, limited, use_folder};
pub(crate) use program::{Running, private_folder};
pub(crate) use room::PrivateFolder;
pub(crate) use wav::from_audio as wav_file;

use crate::clock::Clock;
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Epoch, Input, Payload, Samples};
use health::Monitor;
use slots::SlotFeed;
use std::sync::Arc;
use std::time::Duration;
use stream::StreamFeed;

/// One result read from a program.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    /// Seconds after the slot or the stream began. None when the program does
    /// not say; then it is placed where the slot began, or at the newest sample
    /// the stream had been given.
    pub seconds: Option<f32>,
    /// Relative to the tuned frequency.
    pub offset_hz: f32,
    pub snr_db: Option<f32>,
    /// How far the frequency moved, in hertz, if the program says.
    pub drift: Option<f32>,
    pub payload: Payload,
}

/// Understands one line of output. Anything it does not know gives None.
#[derive(Clone, Copy)]
pub enum Read {
    Lines(fn(&str) -> Option<Reply>),
    Json(fn(&serde_json::Value) -> Option<Reply>),
    /// Makes a reader that remembers earlier lines, one for each run of the program.
    Own(fn() -> Reader),
}

/// Given each line a streaming program printed that made sense, as it was, on
/// the thread that reads it. It must not block.
pub type RawLines = Arc<dyn Fn(&[u8]) + Send + Sync>;

pub type Reader = Box<dyn FnMut(&str) -> Option<Reply> + Send>;

impl Read {
    fn open(self) -> Reader {
        match self {
            Read::Lines(read) => Box::new(read),
            Read::Json(read) => Box::new(move |line| read(&serde_json::from_str(line).ok()?)),
            Read::Own(open) => open(),
        }
    }
}

/// How samples are written to standard input, little endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    I16,
    F32,
    /// I/Q this many times as strong, for programs that expect a filled range.
    Louder(i16),
    /// I/Q in, the frequency it swings to out: FM with everything it carries.
    Fm,
}

/// How the program gets its signal.
#[derive(Clone, Copy)]
pub enum Feed {
    /// All of it as it comes, on standard input. I/Q is interleaved.
    Stream(Format),
    /// A WAV file per time slot, aligned to UTC. Its name is the last argument.
    Slots { every: Duration, name: fn(slot_start_ms: u64) -> String },
}

/// Longest line and largest total accepted from a program.
const LONGEST_LINE: u64 = 64 * 1024;
const LARGEST_OUTPUT: u64 = 1024 * 1024;

enum Feeder {
    Stream(StreamFeed),
    Slots(SlotFeed),
}

/// Where a reply belongs, in input samples since the decoder (re)started.
struct Placed {
    reply: Reply,
    index: f64,
}

pub struct ProcessDecoder {
    info: &'static DecoderInfo,
    freq_hz: f64,
    rate: u32,
    clock: Clock,
    feeder: Feeder,
    monitor: Arc<Monitor>,
    placed: Vec<Placed>,
}

impl ProcessDecoder {
    /// `epoch` tells slots the time. Without it the wall clock is used, which is
    /// right only for a live signal, not for the time machine.
    pub fn new(
        info: &'static DecoderInfo,
        freq_hz: f64,
        epoch: Option<Epoch>,
        program: Program,
        feed: Feed,
        read: Read,
    ) -> Self {
        let rate = match info.input {
            Input::Audio { rate, .. } | Input::Iq { rate } => rate,
            Input::Wideband => epoch.map_or(0, |e| e.rate),
        };
        let monitor = health::monitor(info.id);
        let feeder = match feed {
            Feed::Stream(format) => Feeder::Stream(StreamFeed::new(program, format, read, monitor.clone())),
            Feed::Slots { every, name } => {
                Feeder::Slots(SlotFeed::new(program, every, name, read, rate, epoch, monitor.clone()))
            }
        };
        let clock = Clock::new(rate, epoch.map(|e| e.rate));
        Self { info, freq_hz, rate, clock, feeder, monitor, placed: Vec::new() }
    }

    /// Also give the program's own lines to `raw`. Only for those that run all the time.
    pub fn telling(mut self, raw: RawLines) -> Self {
        if let Feeder::Stream(stream) = &mut self.feeder {
            stream.tell(raw);
        }
        self
    }

    /// Wait until every slot handed over so far has been decoded. For tests and
    /// for the end of a recording; returns false when time ran out.
    pub fn finish(&mut self, patience: Duration, out: &mut Vec<Decoded>) -> bool {
        let done = match &mut self.feeder {
            Feeder::Slots(slots) => slots.finish(patience, &mut self.placed),
            Feeder::Stream(_) => true,
        };
        self.deliver(out);
        done
    }

    fn deliver(&mut self, out: &mut Vec<Decoded>) {
        for Placed { reply, index } in self.placed.drain(..) {
            out.push(Decoded {
                decoder: self.info.id.into(),
                at: self.clock.at(index),
                freq_hz: self.freq_hz + f64::from(reply.offset_hz),
                snr_db: reply.snr_db,
                drift: reply.drift,
                topic: self.info.topic,
                payload: reply.payload,
            });
        }
    }

    fn restart(&mut self) {
        match &mut self.feeder {
            Feeder::Stream(stream) => stream.reset(),
            Feeder::Slots(slots) => slots.reset(),
        }
    }
}

impl Decoder for ProcessDecoder {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let len = match samples {
            Samples::Audio(audio) => audio.len(),
            Samples::Iq(iq) => iq.len(),
        };
        if !self.clock.advance(at, len) {
            self.restart();
        }
        match &mut self.feeder {
            Feeder::Stream(stream) => stream.push(samples, self.clock.count(), self.rate, &mut self.placed),
            Feeder::Slots(slots) => match samples {
                Samples::Audio(audio) => slots.push(audio, at, &mut self.placed),
                Samples::Iq(_) => self.monitor.problem("needs audio but was given raw signal"),
            },
        }
        self.deliver(out);
    }

    fn reset(&mut self) {
        self.clock.reset();
        self.restart();
    }
}

#[cfg(test)]
mod tests;
