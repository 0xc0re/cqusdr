//! Cuts the sound into pieces at the pauses between people's sentences, and leaves out
//! what has no voice in it.

use super::listen::{Ear, FRAME};
use std::ops::Range;

const SHORTEST: usize = 3 * 50;
const LONGEST: usize = 10 * 50;
/// A pause this long ends a piece.
const PAUSE: usize = 20;
/// From here on a shorter one will do, or a sentence would be cut in two before long.
const LONG: usize = 6 * 50;
const BREATH: usize = 12;
/// About as long as it takes to say a few words.
const NEW_WORDS: usize = 3 * 50 / 2;
/// When nobody pauses, cut in the longest gap of the last few seconds.
const LOOK_BACK: usize = 4 * 50;
/// So much of the quiet before somebody speaks stays with it.
const LEAD: usize = 20;
/// Quiet is dropped in stretches of at least this.
const IDLE: usize = 50;
/// Speech with less between it is one run: gaps within a sentence are up to this long.
const GAP: usize = 10;
/// A run shorter than this is a crackle or a click.
const CLICK: usize = 8;
/// Shorter than this and so many dB weaker than the voice, it is somebody's breath or room.
const BREATHED: (usize, f32) = (25, 14.0);
/// A stretch of speech as long as this has at least a syllable in it.
const SYLLABLE: usize = 9;
/// A piece with less speech than this has none.
const LEAST: usize = 15;
/// The loud parts of speech are at least this far above the quiet, in dB.
const VOICE_DB: f32 = 10.0;

#[derive(Default)]
pub struct Cutter {
    samples: Vec<f32>,
    ear: Ear,
    /// What the ear says of each frame of `samples` it has heard.
    frames: Vec<Frame>,
    /// How much of the piece that is still going on was shown already.
    shown: usize,
}

struct Frame {
    is_speech: bool,
    level: f32,
    /// How far that is above the quiet.
    above: f32,
}

pub struct Piece {
    pub samples: Vec<f32>,
    pub is_voice: bool,
    /// Where in it somebody speaks, in seconds.
    pub speech: Vec<Range<f64>>,
}

impl Cutter {
    pub fn push(&mut self, audio: &[f32]) {
        self.samples.extend_from_slice(audio);
    }

    pub fn next_piece(&mut self) -> Option<Piece> {
        loop {
            if let Some(frames) = self.end() {
                self.shown = 0;
                let samples = self.samples.drain(..frames * FRAME).collect();
                let piece = Piece { samples, is_voice: self.is_voice(frames), speech: self.speech(frames) };
                self.frames.drain(..frames);
                return Some(piece);
            }
            let from = self.frames.len() * FRAME;
            let verdict = self.ear.hear(self.samples.get(from..from + FRAME)?);
            for before in self.frames.iter_mut().rev().take(verdict.also_before) {
                before.is_speech = verdict.is_speech;
            }
            let (level, above) = (self.ear.level(), self.ear.above());
            self.frames.push(Frame { is_speech: verdict.is_speech, level, above });
        }
    }

    /// The piece that is still going on, whenever there is enough new in it to
    /// be worth reading.
    pub fn so_far(&mut self) -> Option<Piece> {
        let frames = self.frames.len();
        if frames < self.shown + NEW_WORDS {
            return None;
        }
        self.shown = frames;
        self.is_voice(frames).then(|| Piece {
            samples: self.samples[..frames * FRAME].to_vec(),
            is_voice: true,
            speech: self.speech(frames),
        })
    }

    /// How many frames are ready to go, if any.
    fn end(&self) -> Option<usize> {
        let heard = self.frames.len();
        let Some(first) = self.frames.iter().position(|f| f.is_speech) else {
            return (heard >= LEAD + IDLE).then(|| heard - LEAD);
        };
        if first > LEAD {
            return Some(first - LEAD);
        }
        let quiet = self.frames.iter().rev().take_while(|f| !f.is_speech).count();
        if heard >= SHORTEST && quiet >= if heard < LONG { PAUSE } else { BREATH } {
            return Some(heard);
        }
        (heard >= LONGEST).then(|| self.best_cut())
    }

    /// The middle of the longest gap of the last few seconds.
    fn best_cut(&self) -> usize {
        let from = self.frames.len() - LOOK_BACK;
        let mut best = (0, 0);
        let mut quiet = 0;
        for (n, frame) in self.frames.iter().enumerate().skip(from) {
            quiet = if frame.is_speech { 0 } else { quiet + 1 };
            // Of two that are as long, the later one.
            if quiet > 0 && quiet >= best.0 {
                best = (quiet, n + 1 - quiet / 2);
            }
        }
        if best.0 > 0 {
            return best.1;
        }
        let around = |n: usize| self.frames[n - 2..n + 3].iter().map(|f| f.above).sum::<f32>();
        (from..self.frames.len() - 3).min_by(|a, b| around(*a).total_cmp(&around(*b))).unwrap_or(from)
    }

    fn is_voice(&self, frames: usize) -> bool {
        // Crashes of static are as loud as words but shorter, so they don't add up to one.
        let stretches = self.frames[..frames].chunk_by(|a, b| a.is_speech == b.is_speech);
        let words = stretches.filter(|s| s[0].is_speech && s.len() >= SYLLABLE);
        let mut loud: Vec<f32> = words.flatten().map(|f| f.above).collect();
        loud.sort_by(f32::total_cmp);
        loud.len() >= LEAST && loud[loud.len() * 9 / 10] >= VOICE_DB
    }

    fn speech(&self, frames: usize) -> Vec<Range<f64>> {
        let mut runs: Vec<Range<usize>> = Vec::new();
        for (n, _) in self.frames[..frames].iter().enumerate().filter(|(_, f)| f.is_speech) {
            match runs.last_mut() {
                Some(run) if n < run.end + GAP => run.end = n + 1,
                _ => runs.push(n..n + 1),
            }
        }
        let loudest = |r: &Range<usize>| self.frames[r.clone()].iter().map(|f| f.level).fold(f32::MIN, f32::max);
        let voice = runs.iter().map(loudest).fold(f32::MIN, f32::max);
        let is_faint = |r: &Range<usize>| r.len() < BREATHED.0 && loudest(r) < voice - BREATHED.1;
        // At an edge it may be the rest of a longer one.
        runs.retain(|r| !is_faint(r) && (r.len() >= CLICK || r.start == 0 || r.end == frames));
        let seconds = |n: usize| n as f64 / 50.0;
        runs.into_iter().map(|r| seconds(r.start)..seconds(r.end)).collect()
    }
}

/// The level of the quiet and of the loud parts.
pub fn range(levels: &[f32]) -> (f32, f32) {
    let mut sorted = levels.to_vec();
    sorted.sort_by(f32::total_cmp);
    (sorted[sorted.len() / 10], sorted[sorted.len() * 9 / 10])
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            RATE,
            talk::{noise, quiet, words},
        },
        *,
    };

    fn pieces(audio: &[f32]) -> Vec<(f32, bool)> {
        let (mut cutter, mut out) = (Cutter::default(), Vec::new());
        for block in audio.chunks(320) {
            cutter.push(block);
            out.extend(std::iter::from_fn(|| cutter.next_piece()));
        }
        out.iter().map(|p| (p.samples.len() as f32 / RATE as f32, p.is_voice)).collect()
    }

    #[test]
    fn static_is_not_a_voice() {
        let found = pieces(&noise(60.0, 0.1));
        assert!(!found.is_empty() && found.iter().all(|(_, voice)| !voice), "{found:?}");
    }

    #[test]
    fn empty_fm_channels_and_loud_hiss_are_not_a_voice() {
        let hiss = |seconds| noise(seconds, 0.8);
        for sound in [hiss(20.0), [quiet(5.0), hiss(5.0), quiet(5.0), hiss(0.4), quiet(5.0)].concat()] {
            let found = pieces(&sound);
            assert!(!found.is_empty() && found.iter().all(|(_, voice)| !voice), "{found:?}");
        }
    }

    #[test]
    fn hiss_between_two_transmissions_is_a_pause() {
        let sound = [quiet(1.0), words(6), noise(0.8, 0.8), quiet(0.2), words(6), quiet(1.0)].concat();
        let mut cutter = Cutter::default();
        cutter.push(&sound);
        let voices: Vec<Piece> = std::iter::from_fn(|| cutter.next_piece()).filter(|p| p.is_voice).collect();
        assert_eq!(voices.len(), 2, "{:?}", voices.iter().map(|p| &p.speech).collect::<Vec<_>>());
    }

    #[test]
    fn a_hum_under_the_voice_hides_no_pause() {
        let mut sound = [quiet(1.0), words(9), quiet(0.6), words(9), quiet(1.0)].concat();
        for (n, x) in sound.iter_mut().enumerate() {
            *x += 0.2 * (n as f32 / RATE as f32 * 110.9 * std::f32::consts::TAU).sin();
        }
        let voices: Vec<_> = pieces(&sound).into_iter().filter(|p| p.1).collect();
        assert_eq!(voices.len(), 2, "{voices:?}");
    }

    #[test]
    fn a_short_answer_is_a_voice() {
        let found = pieces(&[quiet(9.0), words(2), quiet(9.0)].concat());
        assert_eq!(found.iter().filter(|p| p.1).count(), 1, "{found:?}");
    }

    #[test]
    fn sound_that_is_no_number_does_no_harm() {
        let mut sound = words(20);
        sound[100] = f32::NAN;
        sound[5000] = f32::INFINITY;
        sound[9000] = 1e30;
        assert!(pieces(&[sound, quiet(12.0), words(9), quiet(1.0)].concat()).iter().any(|p| p.1));
        assert!(pieces(&[0.0; 160_000]).iter().all(|p| !p.1));
    }

    #[test]
    fn a_voice_is_cut_at_its_pause() {
        let found = pieces(&[words(13), quiet(0.8), words(13)].concat());
        assert!(found[0].1 && (5.1..5.9).contains(&found[0].0), "{found:?}");
    }

    #[test]
    fn a_long_sentence_is_shown_as_it_grows() {
        let mut cutter = Cutter::default();
        let mut shown = Vec::new();
        for block in words(13).chunks(320) {
            cutter.push(block);
            assert!(cutter.next_piece().is_none());
            shown.extend(cutter.so_far().map(|p| p.samples.len() as f32 / RATE as f32));
        }
        assert_eq!(shown, [1.5, 3.0, 4.5]);
        let mut hiss = Cutter::default();
        hiss.push(&noise(5.0, 0.1));
        while hiss.next_piece().is_some() {}
        assert!(hiss.so_far().is_none());
    }

    #[test]
    fn someone_who_never_pauses_is_cut_between_two_words() {
        let mut cutter = Cutter::default();
        cutter.push(&words(90));
        let found: Vec<Piece> = std::iter::from_fn(|| cutter.next_piece()).collect();
        assert!(found.len() >= 3 && found.iter().all(|p| p.is_voice && p.samples.len() <= 10 * RATE as usize));
        for piece in found {
            let edge = &piece.samples[piece.samples.len() - 160..];
            assert!(edge.iter().all(|x| x.abs() < 0.01), "in the middle of a word");
        }
    }
}
