//! The way of a signal through the server, from the radio's samples to what a
//! decoder made of them. The same parts in the same order as `connect.rs`.

use cq_dsp::{AudioTap, Channelizer, IqTap};
use cq_proto::{At, Decoded, Epoch, Input, Iq, RxSpec, Samples};
use std::{
    thread,
    time::{Duration, Instant},
};

/// How a signal is played.
pub struct Pace {
    /// The wait after each block of 20 ms.
    pub block: Duration,
    /// Silence at the end, at least, to bring out the last of it.
    pub silence: Duration,
    /// How long the silence may go on until the first finding.
    pub patience: Duration,
}

impl Pace {
    pub fn new(block: Duration) -> Self {
        Self { block, silence: Duration::from_millis(1200), patience: Duration::ZERO }
    }
}

/// Everything a decoder finds in a signal, given in blocks of 20 ms, or None
/// (and a note) when its program is missing.
pub fn decode(
    decoder: &str,
    epoch: Epoch,
    freq_hz: f64,
    signal: impl Iterator<Item = Vec<Iq>>,
    pace: Pace,
) -> Option<Vec<Decoded>> {
    if let Some(why) = cq_decoders::unavailable(decoder) {
        println!("skipped: {why}");
        return None;
    }
    let info = cq_decoders::registry().into_iter().find(|i| i.id == decoder).expect("listed");
    let mut decoder = cq_decoders::create_in(decoder, freq_hz, epoch).expect("starts");
    enum Tap {
        Audio(Box<AudioTap>),
        Iq(IqTap),
    }
    let (rate, center_hz) = (epoch.rate, epoch.center_hz);
    let mut tap = match info.input {
        Input::Audio { mode, rate: out, low_hz, high_hz } => {
            let spec = RxSpec { low_hz, high_hz, ..RxSpec::new(freq_hz, mode) };
            Tap::Audio(Box::new(AudioTap::new(rate, center_hz, spec, out).expect("fits")))
        }
        Input::Iq { rate: out } => Tap::Iq(IqTap::new(rate, center_hz, freq_hz, out).expect("fits")),
        Input::Wideband => unreachable!(),
    };
    let mut channelizer = Channelizer::new(epoch).expect("a possible rate");
    let (mut found, mut blocks) = (Vec::new(), Vec::new());
    let mut given = 0;
    for (n, iq) in signal.enumerate() {
        channelizer.push(given, &iq, &mut blocks);
        given += iq.len() as u64;
        for block in blocks.drain(..) {
            match &mut tap {
                Tap::Audio(tap) => {
                    let mut audio = Vec::new();
                    if let Some(at) = tap.process(&block, &mut audio) {
                        decoder.push(Samples::Audio(&audio), at, &mut found);
                    }
                }
                Tap::Iq(tap) => {
                    let mut iq = Vec::new();
                    let at = tap.process(&block, &mut iq);
                    decoder.push(Samples::Iq(&iq), at, &mut found);
                }
            }
        }
        // Faster than it was sent, but not faster than a program can take it. It
        // begins with the first samples, and takes a while.
        thread::sleep(if n == 0 { pace.block * 750 } else { pace.block });
    }
    // Silence brings out the last of it.
    let started = Instant::now();
    for n in 0.. {
        let waited = started.elapsed();
        if waited >= pace.silence && (!found.is_empty() || waited > pace.patience) {
            break;
        }
        let at = At { epoch: epoch.id, sample: given + n * u64::from(rate / 50) };
        match info.input {
            Input::Iq { rate } => decoder.push(Samples::Iq(&vec![Iq::default(); rate as usize / 50]), at, &mut found),
            Input::Audio { rate, .. } => decoder.push(Samples::Audio(&vec![0.0; rate as usize / 50]), at, &mut found),
            Input::Wideband => {}
        }
        thread::sleep(Duration::from_millis(20));
    }
    Some(found)
}
