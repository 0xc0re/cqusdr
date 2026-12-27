//! Captions: cuts a voice into pieces at its pauses and has a Whisper server
//! nearby write them down. Quiet about anything it is unsure of, for
//! Whisper makes up sentences when it is given noise.

mod cut;
mod place;
mod whisper;

use cq_proto::{At, Decoded, Decoder, DecoderInfo, Epoch, Payload, Samples, decoder::Word, privacy::Topic};
use cut::Cutter;
pub(crate) use cut::range;
pub use place::Named;
use place::Place;
use std::{
    io::ErrorKind,
    net::SocketAddr,
    sync::{
        Once, PoisonError, RwLock,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::Duration,
};

/// What Whisper was trained on.
pub const RATE: u32 = 16_000;
/// Pieces being written down or waiting for it, from all receivers together.
/// More would only make every caption late.
const MOST_WAITING: usize = 4;

/// How often to look whether the server answers.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// And for its name, while nobody knows that. Others are asked for it each time.
const LOOK_UP_EVERY: Duration = Duration::from_secs(15);

static SERVER: Server = Server::new();
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// Where the Whisper server listens, and how that goes.
struct Server {
    now: RwLock<Option<Now>>,
    watched: Once,
}

#[derive(Clone)]
struct Now {
    place: Place,
    /// At the last look.
    answers: bool,
    /// At any time since the start.
    has_answered: bool,
}

/// A speech server that the command line names.
#[derive(Debug, Clone, PartialEq)]
pub struct Given {
    pub name: String,
    /// None as long as it has never answered: then this station may simply have none.
    pub answers: Option<bool>,
}

impl Server {
    const fn new() -> Self {
        Self { now: RwLock::new(None), watched: Once::new() }
    }

    fn get(&self) -> Option<Now> {
        self.now.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn put(&'static self, new: Option<Now>) {
        let is_there = new.is_some();
        *self.now.write().unwrap_or_else(PoisonError::into_inner) = new;
        if is_there {
            self.watched.call_once(|| {
                if let Err(e) = thread::Builder::new().name("speech-watch".into()).spawn(|| self.watch()) {
                    tracing::error!("cannot watch the speech recognition: {e}");
                }
            });
        }
    }

    fn set(&'static self, address: Option<SocketAddr>) {
        // The settings can't change what the command line says.
        if self.given().is_some() {
            return;
        }
        self.put(address.map(Place::Here).map(|place| {
            let answers = whisper::answers(&place).is_ok();
            Now { place, answers, has_answered: answers }
        }));
    }

    fn give(&'static self, named: Named) {
        self.put(Some(Now { place: Place::Named(named), answers: false, has_answered: false }));
    }

    fn given(&self) -> Option<Given> {
        let now = self.get()?;
        let Place::Named(named) = &now.place else { return None };
        Some(Given { name: named.to_string(), answers: now.has_answered.then_some(now.answers) })
    }

    fn watch(&self) {
        let mut refused = false;
        loop {
            let pause = self.get().map_or(LOOK_EVERY, |now| self.look(&now.place, &mut refused));
            thread::sleep(pause);
        }
    }

    /// Returns how long to wait before the next look.
    fn look(&self, place: &Place, refused: &mut bool) -> Duration {
        let found = whisper::answers(place).map_err(|e| (e.kind(), e));
        let is_refused = matches!(found, Err((ErrorKind::PermissionDenied, _)));
        if let Err((_, e)) = &found
            && is_refused
            && !*refused
        {
            tracing::warn!("no captions: {e}");
        }
        *refused = is_refused;
        let mut now = self.now.write().unwrap_or_else(PoisonError::into_inner);
        // It may be another one by now.
        if let Some(now) = now.as_mut().filter(|now| now.place == *place) {
            now.answers = found.is_ok();
            now.has_answered |= now.answers;
        }
        if matches!(found, Err((ErrorKind::NotFound, _))) { LOOK_UP_EVERY } else { LOOK_EVERY }
    }

    fn unavailable(&self) -> Option<String> {
        match self.get() {
            Some(now) if now.answers => None,
            Some(now) if now.has_answered || matches!(now.place, Place::Here(_)) => {
                Some("speech recognition is not running".into())
            }
            _ => Some("no speech recognition is set up".into()),
        }
    }
}

/// Where the Whisper server listens, on this computer: what is said on the air is
/// sent to it. Takes a moment, to see whether it answers. Changes nothing after
/// [`give_server`].
pub fn set_server(address: Option<SocketAddr>) {
    SERVER.set(address);
}

/// Use the one that whoever started the server named, for good.
pub fn give_server(named: Named) {
    SERVER.give(named);
}

pub fn given_server() -> Option<Given> {
    SERVER.given()
}

fn server() -> Option<Place> {
    SERVER.get().map(|now| now.place)
}

/// Never waits: this is what was found at the last look.
pub fn unavailable() -> Option<String> {
    SERVER.unavailable()
}

pub struct Captions {
    info: &'static DecoderInfo,
    freq_hz: f64,
    epoch: Epoch,
    cutter: Cutter,
    /// Position of the first sample the cutter holds.
    start: Option<At>,
}

impl Captions {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, epoch: Epoch) -> Option<Self> {
        server()?;
        Some(Self { info, freq_hz, epoch, cutter: Cutter::default(), start: None })
    }

    fn later(&self, at: At, seconds: f64) -> At {
        At { sample: at.sample + (seconds * f64::from(self.epoch.rate)) as u64, ..at }
    }

    /// A draft is only worth it while nobody else is waiting.
    fn write_down(&self, piece: &[f32], start: At, draft: bool) -> Option<Decoded> {
        // Asked each time: once it is switched off, nothing more is written down.
        let server = server()?;
        if WAITING.fetch_add(1, SeqCst) >= if draft { 1 } else { MOST_WAITING } {
            WAITING.fetch_sub(1, SeqCst);
            if draft {
                return None;
            }
            tracing::warn!("too many people are talking to caption them all; left a piece out");
            return None;
        }
        let answer = whisper::ask(&server, piece);
        WAITING.fetch_sub(1, SeqCst);
        let heard = answer.inspect_err(|e| tracing::warn!("no captions: {e}")).ok()?;
        let word = |w: whisper::Heard| Word { at: self.later(start, w.start), text: w.text, sure: w.sure };
        let words: Vec<Word> = heard.into_iter().map(word).collect();
        (!words.is_empty()).then(|| Decoded {
            decoder: self.info.id.into(),
            at: words[0].at,
            freq_hz: self.freq_hz,
            snr_db: None,
            drift: None,
            // Whoever runs this knows whether it is a net or a broadcast, and
            // says so. Until then it is nobody else's business.
            topic: Topic::PrivateSpeech,
            payload: Payload::Words { words, draft },
        })
    }
}

impl Decoder for Captions {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Audio(audio) = samples else { return };
        let mut start = *self.start.get_or_insert(at);
        self.cutter.push(audio);
        while let Some(cut) = self.cutter.next_piece() {
            if cut.is_voice {
                out.extend(self.write_down(&cut.samples, start, false));
            }
            start = self.later(start, cut.samples.len() as f64 / f64::from(RATE));
        }
        let growing = self.cutter.so_far().map(<[f32]>::to_vec);
        out.extend(growing.and_then(|piece| self.write_down(&piece, start, true)));
        self.start = Some(start);
    }

    fn reset(&mut self) {
        self.cutter = Cutter::default();
        self.start = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, time::Instant};

    #[test]
    fn asking_whether_it_answers_never_connects() {
        static SPEECH: Server = Server::new();
        let socket = TcpListener::bind("127.0.0.1:0").expect("a port");
        let at = socket.local_addr().expect("an address");
        SPEECH.set(Some(at));
        assert_eq!(SPEECH.unavailable(), None, "known at once");
        for _ in 0..200 {
            assert_eq!(SPEECH.unavailable(), None);
        }
        socket.set_nonblocking(true).expect("set");
        let came = std::iter::from_fn(|| socket.accept().ok()).count();
        assert!((1..5).contains(&came), "{came} connections");

        let until = |there: bool| {
            let began = Instant::now();
            while SPEECH.unavailable().is_none() != there {
                assert!(began.elapsed() < 4 * LOOK_EVERY, "nobody noticed");
                thread::sleep(Duration::from_millis(20));
            }
        };
        drop(socket);
        until(false);
        let _socket = TcpListener::bind(at).expect("the same port");
        until(true);
        SPEECH.set(None);
        assert!(SPEECH.unavailable().is_some());
    }

    #[test]
    fn one_from_the_command_line_stays_and_is_only_missed_once_it_was_there() {
        static SPEECH: Server = Server::new();
        let socket = TcpListener::bind("127.0.0.1:0").expect("a port");
        let at = socket.local_addr().expect("an address");
        drop(socket);
        let is = |answers| Some(Given { name: at.to_string(), answers });
        let until = |answers| {
            let began = Instant::now();
            while SPEECH.given() != is(answers) {
                assert!(began.elapsed() < 4 * LOOK_EVERY, "nobody noticed");
                thread::sleep(Duration::from_millis(20));
            }
        };
        SPEECH.give(at.to_string().parse().expect("a place"));
        thread::sleep(LOOK_EVERY / 2);
        until(None);
        assert!(SPEECH.unavailable().is_some_and(|why| why.contains("set up")));
        let socket = TcpListener::bind(at).expect("the same port");
        until(Some(true));
        for address in [None, Some(SocketAddr::from(([127, 0, 0, 1], 1)))] {
            SPEECH.set(address);
            assert_eq!((SPEECH.given(), SPEECH.unavailable()), (is(Some(true)), None));
        }
        drop(socket);
        until(Some(false));
        assert!(SPEECH.unavailable().is_some_and(|why| why.contains("not running")));
    }
}
