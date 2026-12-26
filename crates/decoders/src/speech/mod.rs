//! Captions: cuts a voice into pieces at its pauses and has a Whisper server
//! on this machine write them down. Quiet about anything it is unsure of, for
//! Whisper makes up sentences when it is given noise.

mod cut;
mod whisper;

use cq_proto::{At, Decoded, Decoder, DecoderInfo, Epoch, Payload, Samples, decoder::Word, privacy::Topic};
use cut::Cutter;
pub(crate) use cut::range;
use std::{
    net::SocketAddr,
    sync::{
        PoisonError, RwLock,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
};

/// What Whisper was trained on.
pub const RATE: u32 = 16_000;
/// Pieces being written down or waiting for it, from all receivers together.
/// More would only make every caption late.
const MOST_WAITING: usize = 4;

static SERVER: RwLock<Option<SocketAddr>> = RwLock::new(None);
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// Where the Whisper server listens. It should be on this machine: what is
/// said on the air is sent to it.
pub fn set_server(address: Option<SocketAddr>) {
    *SERVER.write().unwrap_or_else(PoisonError::into_inner) = address;
}

fn server() -> Option<SocketAddr> {
    *SERVER.read().unwrap_or_else(PoisonError::into_inner)
}

pub fn unavailable() -> Option<String> {
    match server() {
        None => Some("no speech recognition is set up".into()),
        Some(address) if whisper::answers(address) => None,
        Some(_) => Some("speech recognition is not running".into()),
    }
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
        let answer = whisper::ask(server, piece);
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
