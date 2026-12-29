//! The way to the listener, for the sound and for what the page is told.

use crate::{
    audio::Frame,
    engine::{Command, Engine},
    lock,
    outbox::Tap,
    votes::ListenerId,
};
use cq_proto::{ServerMsg, message::RxId};
use std::sync::Mutex;

/// The session ends it from one thread while another one plays. So everything goes through
/// one lock, and after the end nothing does: no frame, no message, and no hold that nobody
/// would ever lift.
pub struct Stage {
    number: u64,
    who: ListenerId,
    pub rx: RxId,
    stream: u32,
    tap: Tap,
    engine: Engine,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    over: bool,
    held: bool,
}

impl Stage {
    pub fn new(number: u64, who: ListenerId, rx: RxId, stream: u32, tap: Tap, engine: Engine) -> Self {
        Self { number, who, rx, stream, tap, engine, now: Mutex::default() }
    }

    pub fn is_over(&self) -> bool {
        lock(&self.now).over
    }

    /// See [`Tap::takes_stereo`].
    pub fn takes_two(&self) -> bool {
        self.tap.takes_stereo()
    }

    /// From here on the listener hears what comes over this instead of the live sound.
    pub fn hold(&self) {
        let mut now = lock(&self.now);
        if !now.over && !now.held {
            now.held = true;
            self.send_hold();
        }
    }

    pub fn hold_again(&self) {
        let now = lock(&self.now);
        if !now.over && now.held {
            self.send_hold();
        }
    }

    fn send_hold(&self) {
        self.engine.send(Command::Hold { who: self.who, rx: self.rx, replay: self.number });
    }

    /// Back to the live sound for now.
    pub fn release(&self) {
        self.lift(&mut lock(&self.now));
    }

    fn lift(&self, now: &mut Now) {
        if std::mem::take(&mut now.held) {
            self.engine.send(Command::Release { who: self.who, rx: self.rx, replay: self.number, end: None });
        }
    }

    /// With two channels if it has two: whoever makes it knows whether they arrive.
    pub fn frame(&self, frame: &Frame) {
        let now = lock(&self.now);
        if !now.over && now.held {
            self.tap.frame(frame.for_stream(self.stream, true));
        }
    }

    pub fn tell(&self, message: ServerMsg) {
        let now = lock(&self.now);
        if !now.over {
            self.tap.text(message);
        }
    }

    /// The end, and the last word on it. False if it had ended before.
    pub fn end(&self, why: Option<&str>) -> bool {
        let mut now = lock(&self.now);
        if std::mem::replace(&mut now.over, true) {
            return false;
        }
        self.lift(&mut now);
        // The playhead may be somewhere else already, and the page still has to know.
        self.tap.out.send(off(self.rx, why));
        true
    }

    /// The end, without a word.
    pub fn leave(&self) {
        let mut now = lock(&self.now);
        now.over = true;
        self.lift(&mut now);
    }
}

/// What a page is told when it is off.
pub fn off(id: RxId, why: Option<&str>) -> ServerMsg {
    let why = why.map(Into::into);
    ServerMsg::Elsewhere { id, play: None, only: None, why, late_ms: 0, ends_in_s: None, places: Vec::new() }
}
