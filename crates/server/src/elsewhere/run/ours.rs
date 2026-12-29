//! Our own sound of the last seconds, worked out again from the history.

use crate::{
    elsewhere::Tuning,
    engine::{BLOCKS_PER_SECOND, WAIT},
    parts::{Channel, Dsp, PathOutput, Radio, Read, Reader, SignalPath, Want},
    votes::ListenerId,
};
use cq_dsp::{
    follow::{Follower, KEEP},
    lineup::{BLOCK, RATE},
};
use cq_proto::{At, Epoch, Input, Iq, Samples};
use std::{ops::Range, sync::Arc, time::Instant};

/// How far back it begins, in seconds. A place that has just begun to send may tell of
/// something four seconds ago.
const BACK_S: u64 = 6;
/// How fast the clock counts between lumps. A little slow, so that it finds back when
/// something is missing in the signal.
const SLOWLY: f64 = 0.95 * RATE as f64;

/// Counts samples at [`RATE`] since the epoch began, so they stay the same when it is opened anew.
pub struct Ours {
    radio: Arc<dyn Radio>,
    epoch: Epoch,
    reader: Box<dyn Reader>,
    path: Box<dyn SignalPath>,
    iq: Vec<Iq>,
    /// First sample of the radio not read yet.
    next: u64,
    /// When a lump ended, and with which of our samples.
    clock: Option<(Instant, u64)>,
    sound: Taken,
}

pub enum Came {
    /// Whether what came doesn't follow what was there.
    Sound {
        jumped: bool,
    },
    Nothing,
    /// The radio went to another band.
    Moved,
}

struct Taken {
    /// Radio samples for each of ours.
    ratio: f64,
    sound: Follower,
    first: Option<u64>,
    jumped: bool,
}

impl PathOutput for Taken {
    fn row(&mut self, _: ListenerId, _: Vec<u8>) {}

    fn channel(&mut self, _: Channel, sample: u64, samples: Samples<'_>) {
        let Samples::Audio(audio) = samples else { return };
        let (at, next) = ((sample as f64 / self.ratio).round() as u64, self.sound.kept().end);
        if self.first.is_none() {
            self.first = Some(at);
            self.sound.skip(at);
        } else if at > next + BLOCK as u64 / 2 {
            // The reader fell out of the history.
            self.sound.skip(at - next);
            self.jumped = true;
        }
        self.sound.push(audio);
    }
}

fn expected((then, sample): (Instant, u64), now: Instant) -> u64 {
    sample + (now.saturating_duration_since(then).as_secs_f64() * SLOWLY) as u64
}

impl Ours {
    pub fn open(radio: &Arc<dyn Radio>, dsp: &dyn Dsp, tuning: &Tuning) -> Self {
        let (epoch, newest) = (radio.epoch(), radio.span().1);
        let back = At { sample: newest.sample.saturating_sub(BACK_S * u64::from(epoch.rate)), ..newest };
        let mut path = dsp.path(&epoch);
        let Tuning { freq_hz, mode, low_hz, high_hz } = *tuning;
        path.open(0, &Want::Decode { freq_hz, input: Input::Audio { mode, rate: RATE, low_hz, high_hz } });
        let ratio = f64::from(epoch.rate) / f64::from(RATE);
        Self {
            reader: radio.reader(back),
            radio: radio.clone(),
            epoch,
            path,
            iq: Vec::new(),
            next: back.sample,
            clock: None,
            sound: Taken { ratio, sound: Follower::new(KEEP), first: None, jumped: false },
        }
    }

    /// Take in the next 20 ms, waiting for them a moment.
    pub fn read(&mut self) -> Came {
        let came = self.take_in();
        self.look_at_the_clock(Instant::now());
        came
    }

    fn take_in(&mut self) -> Came {
        match self.reader.read(&mut self.iq, (self.epoch.rate / BLOCKS_PER_SECOND) as usize, WAIT) {
            Read::Samples(at) if at.epoch == self.epoch.id => {
                if at.sample != self.next {
                    self.path.reset();
                }
                self.path.push(at.sample, &self.iq, &mut self.sound);
                self.next = at.sample + self.iq.len() as u64;
                Came::Sound { jumped: std::mem::take(&mut self.sound.jumped) }
            }
            Read::Samples(_) | Read::Moved(_) => Came::Moved,
            Read::Nothing => Came::Nothing,
        }
    }

    /// Seconds of signal that are there and weren't taken in yet.
    pub fn behind_s(&self) -> f64 {
        let next = At { epoch: self.epoch.id, sample: self.next };
        self.radio.waiting(next) as f64 / f64::from(self.epoch.rate)
    }

    /// The number of the sample that the radio is at now. The signal comes in lumps, so this
    /// goes by the clock from the end of one lump to that of the next.
    pub fn on_air(&self, now: Instant) -> u64 {
        let there = self.came();
        self.clock.map_or(there, |clock| there.max(expected(clock, now)))
    }

    /// The end of the last lump that came.
    fn came(&self) -> u64 {
        ((self.next as f64 + self.behind_s() * f64::from(self.epoch.rate)) / self.sound.ratio) as u64
    }

    fn look_at_the_clock(&mut self, now: Instant) {
        let there = self.came();
        if self.clock.is_none_or(|clock| there >= expected(clock, now)) {
            self.clock = Some((now, there));
        }
    }

    /// Which samples there are.
    pub fn range(&self) -> Range<u64> {
        let kept = self.sound.sound.kept();
        kept.start.max(self.sound.first.unwrap_or(kept.end)).min(kept.end)..kept.end
    }

    /// Append these samples. False if they aren't all there.
    pub fn copy(&self, range: Range<u64>, out: &mut Vec<f32>) -> bool {
        range.start >= self.range().start && self.sound.sound.copy(range, out)
    }

    /// Where one of ours is in the radio's signal.
    pub fn at(&self, sample: u64) -> At {
        At { epoch: self.epoch.id, sample: (sample as f64 * self.sound.ratio) as u64 }
    }

    pub fn rate(&self) -> u32 {
        self.epoch.rate
    }
}
