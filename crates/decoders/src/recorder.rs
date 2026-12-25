//! Keeps the sound of each transmission. It is fed the sound of a receiver
//! whose gaps are silenced, so sound begins and ends with the transmission.
//!
//! It is not in the registry: nobody who listens can open it. The server
//! starts it where its owner wants one, and only the owner may hear the result.

use crate::{clock::Clock, host::wav, speech::range};
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Epoch, Input, Mode, Samples, privacy::Topic};

pub const ID: &str = "recorder";
/// What people talk in without an outside program.
pub const MODES: [Mode; 5] = [Mode::Usb, Mode::Lsb, Mode::Am, Mode::Sam, Mode::Fm];

/// Seconds without sound that end a transmission.
const PAUSE_S: usize = 3;
const SHORTEST_S: usize = 2;
/// Whoever talks longer goes on in the next recording.
const LONGEST_S: usize = 10 * 60;
/// Between the loud and the quiet parts, in dB. A steady tone or an empty
/// carrier has next to none, static about 2, and a voice at least 9.
const VOICE_DB: f32 = 5.0;

static INFO: DecoderInfo = DecoderInfo {
    id: ID,
    name: "Recorder",
    about: "Keeps what is said, for the owner",
    // A fixed rule: nobody who talked agreed to be kept.
    topic: Topic::PrivateSpeech,
    input: Input::Audio { mode: Mode::Usb, rate: 12_000, low_hz: 100.0, high_hz: 2800.0 },
};

/// What to feed it, or `None` for modes it can't keep.
pub fn input(mode: Mode) -> Option<Input> {
    let (low_hz, high_hz) = mode.default_passband();
    MODES.contains(&mode).then(|| Input::Audio { mode, rate: mode.audio_rate(), low_hz, high_hz })
}

/// One transmission.
pub struct Take {
    /// When it began.
    pub at: At,
    pub seconds: f32,
    /// The sound as a WAV file.
    pub wav: Vec<u8>,
}

/// Told about each transmission once it is over. Runs on the decoder's thread.
pub type Keep = Box<dyn FnMut(Take) + Send>;

pub struct Recorder {
    rate: usize,
    clock: Clock,
    keep: Keep,
    start: Option<At>,
    sound: Vec<f32>,
    /// Samples up to the last one that was not silent.
    heard: usize,
}

impl Recorder {
    pub fn new(mode: Mode, epoch: Epoch, keep: Keep) -> Self {
        let rate = mode.audio_rate();
        let clock = Clock::new(rate, Some(epoch.rate));
        Self { rate: rate as usize, clock, keep, start: None, sound: Vec::new(), heard: 0 }
    }

    /// Hand over what there is, if it is worth keeping, and wait for the next.
    fn finish(&mut self) {
        let start = self.start.take();
        self.sound.truncate(self.heard);
        self.heard = 0;
        // Not kept at its full size, which is large after a long transmission.
        let sound = std::mem::take(&mut self.sound);
        let Some(at) = start.filter(|_| self.is_voice(&sound)) else { return };
        let seconds = sound.len() as f32 / self.rate as f32;
        (self.keep)(Take { at, seconds, wav: wav::from_audio(&sound, self.rate as u32) });
    }

    fn is_voice(&self, sound: &[f32]) -> bool {
        let level = |frame: &[f32]| frame.iter().map(|x| x * x).sum::<f32>() / frame.len() as f32;
        // Short pauses are silenced too and say nothing about the sound.
        let levels: Vec<f32> = sound
            .chunks_exact(self.rate / 50)
            .map(level)
            .filter(|power| *power > 0.0)
            .map(|power| 10.0 * power.log10())
            .collect();
        if levels.len() < SHORTEST_S * 50 {
            return false;
        }
        let (quiet, loud) = range(&levels);
        loud - quiet >= VOICE_DB
    }
}

impl Decoder for Recorder {
    fn info(&self) -> &DecoderInfo {
        &INFO
    }

    fn push(&mut self, samples: Samples<'_>, at: At, _: &mut Vec<Decoded>) {
        let Samples::Audio(audio) = samples else { return };
        if !self.clock.advance(at, audio.len()) {
            self.finish();
        }
        let last = audio.iter().rposition(|x| *x != 0.0 && x.is_finite());
        if self.start.is_none() {
            if last.is_none() {
                return;
            }
            self.start = Some(at);
        }
        if let Some(last) = last {
            self.heard = self.sound.len() + last + 1;
        }
        self.sound.extend(audio.iter().map(|x| if x.is_finite() { *x } else { 0.0 }));
        if self.sound.len() - self.heard >= PAUSE_S * self.rate || self.sound.len() >= LONGEST_S * self.rate {
            self.finish();
        }
    }

    fn reset(&mut self) {
        self.finish();
        self.clock.reset();
    }
}

impl Drop for Recorder {
    /// The radio went to another band, or the owner switched it off.
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const RATE: usize = 12_000;
    const RAW: u32 = 480_000;

    /// Seconds of made-up talk: a tone that comes and goes like syllables.
    fn talk(seconds: f32) -> Vec<f32> {
        let loud = |n: usize| if n / 1800 % 3 == 2 { 0.02 } else { 0.3 };
        (0..(seconds * RATE as f32) as usize).map(|n| (n as f32 * 0.3).sin() * loud(n) + 0.001).collect()
    }
    fn silence(seconds: f32) -> Vec<f32> {
        vec![0.0; (seconds * RATE as f32) as usize]
    }

    /// When each recording began and how long it is, in seconds.
    fn takes(parts: &[Vec<f32>]) -> Vec<(f32, f32)> {
        let found = Arc::new(Mutex::new(Vec::new()));
        let keep = {
            let found = found.clone();
            move |t: Take| {
                assert_eq!(t.wav.len(), 44 + (t.seconds * RATE as f32).round() as usize * 2);
                found.lock().expect("fine").push((t.at.sample as f32 / RAW as f32, t.seconds));
            }
        };
        let epoch = Epoch { id: 1, center_hz: 7e6, rate: RAW, started_ms: 0 };
        let mut recorder = Recorder::new(Mode::Lsb, epoch, Box::new(keep));
        let mut nothing = Vec::new();
        for (n, block) in parts.concat().chunks(240).enumerate() {
            let at = At { epoch: 1, sample: (n * 240 * (RAW as usize / RATE)) as u64 };
            recorder.push(Samples::Audio(block), at, &mut nothing);
        }
        drop(recorder);
        assert!(nothing.is_empty(), "nothing goes to those who read text");
        Arc::into_inner(found).expect("dropped").into_inner().expect("fine")
    }

    fn close(found: &[(f32, f32)], wanted: &[(f32, f32)]) {
        let near = |a: f32, b: f32| (a - b).abs() < 0.05;
        let same =
            found.len() == wanted.len() && found.iter().zip(wanted).all(|(f, w)| near(f.0, w.0) && near(f.1, w.1));
        assert!(same, "{found:?} instead of {wanted:?}");
    }

    #[test]
    fn each_transmission_is_kept_without_the_silence_around_it() {
        let found = takes(&[
            silence(2.0),
            talk(4.0),
            silence(1.0),
            talk(3.0),
            silence(5.0),
            talk(1.0),
            silence(4.0),
            talk(6.0),
        ]);
        // A short pause stays inside, one second of talk is too short, and the end of the band ends the last.
        close(&found, &[(2.0, 8.0), (20.0, 6.0)]);
    }

    #[test]
    fn steady_tones_and_static_are_not_kept() {
        let tone: Vec<f32> = (0..RATE * 20).map(|n| (n as f32 * 0.3).sin() * 0.3).collect();
        let mut state = 1u32;
        let mut hiss = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / 8_388_608.0 - 1.0
        };
        let hiss: Vec<f32> = (0..RATE * 20).map(|_| hiss() * 0.1).collect();
        close(&takes(&[tone, silence(5.0), hiss, silence(5.0)]), &[]);
    }

    #[test]
    fn a_very_long_one_is_kept_in_pieces() {
        close(&takes(&[talk(700.0), silence(5.0)]), &[(0.0, 600.0), (600.0, 100.0)]);
    }

    #[test]
    fn broken_samples_do_no_harm() {
        let mut bad = talk(5.0);
        bad[2000] = f32::NAN;
        bad[3000] = f32::INFINITY;
        close(&takes(&[bad]), &[(0.0, 5.0)]);
    }

    #[test]
    fn it_only_takes_voices() {
        assert!(input(Mode::Fm).is_some() && input(Mode::Dmr).is_none() && input(Mode::Wfm).is_none());
        assert!(crate::create(ID, 7e6).is_none(), "nobody can open it by name");
        assert!(crate::registry().iter().all(|info| info.id != ID));
    }
}
