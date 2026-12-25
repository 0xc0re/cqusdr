//! Finds pauses to cut at, and tells a voice from noise by how much its
//! loudness moves: static hisses evenly, people don't.

use super::RATE;

/// 20 ms.
const FRAME: usize = RATE as usize / 50;
const SHORTEST: usize = 3 * 50;
const LONGEST: usize = 10 * 50;
/// A pause this long ends a piece.
const PAUSE: usize = 20;
/// About as long as it takes to say a few words.
const NEW_WORDS: usize = 3 * 50 / 2;
/// When nobody pauses, cut at the quietest moment of the last few seconds.
const LOOK_BACK: usize = 3 * 50;
/// Between the loud and the quiet parts of a piece, in dB. Static has about 2,
/// a clear FM voice 9 and one on shortwave 12. What is said too weakly is
/// caught by Whisper's own doubts.
const VOICE_DB: f32 = 7.0;

#[derive(Default)]
pub struct Cutter {
    samples: Vec<f32>,
    /// Loudness of each complete frame of `samples`, in dB.
    levels: Vec<f32>,
    /// Lengths up to here have been tried.
    looked_at: usize,
    /// How much of the piece that is still going on was shown already.
    shown: usize,
}

pub struct Piece {
    pub samples: Vec<f32>,
    pub is_voice: bool,
}

impl Cutter {
    pub fn push(&mut self, audio: &[f32]) {
        self.samples.extend_from_slice(audio);
        while let Some(frame) = self.samples.get(self.levels.len() * FRAME..(self.levels.len() + 1) * FRAME) {
            let power = frame.iter().map(|x| x * x).sum::<f32>() / FRAME as f32;
            self.levels.push(10.0 * (power + 1e-12).log10());
        }
    }

    pub fn next_piece(&mut self) -> Option<Piece> {
        // The frames looked at before had no pause, and still don't.
        let ready = self.levels.len().min(LONGEST);
        let pause = (self.looked_at.max(SHORTEST)..=ready).find(|n| self.is_pause(*n));
        self.looked_at = ready + 1;
        let frames = pause.or_else(|| {
            let quietest = |a: &usize, b: &usize| self.around(*a).total_cmp(&self.around(*b));
            (self.levels.len() >= LONGEST + 3).then(|| (LONGEST - LOOK_BACK..LONGEST).min_by(quietest)).flatten()
        })?;
        self.looked_at = 0;
        self.shown = 0;
        let (quiet, loud) = range(&self.levels[..frames]);
        self.levels.drain(..frames);
        Some(Piece { samples: self.samples.drain(..frames * FRAME).collect(), is_voice: loud - quiet >= VOICE_DB })
    }

    /// The piece that is still going on, whenever there is enough new in it to
    /// be worth reading.
    pub fn so_far(&mut self) -> Option<&[f32]> {
        let frames = self.levels.len();
        if frames < self.shown + NEW_WORDS {
            return None;
        }
        self.shown = frames;
        let (quiet, loud) = range(&self.levels);
        (loud - quiet >= VOICE_DB).then(|| &self.samples[..frames * FRAME])
    }

    /// Whether the piece of the first `n` frames ends in a pause.
    fn is_pause(&self, n: usize) -> bool {
        let (quiet, loud) = range(&self.levels[..n]);
        let limit = quiet + (loud - quiet) * 0.4;
        self.levels[n - PAUSE..n].iter().all(|l| *l <= limit)
    }

    fn around(&self, n: usize) -> f32 {
        self.levels[n - 2..n + 3].iter().sum()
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
    use super::*;

    fn noise(seconds: f32, level: f32) -> Vec<f32> {
        let mut state = 1u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / 8_388_608.0 - 1.0
        };
        (0..(seconds * RATE as f32) as usize).map(|_| next() * level).collect()
    }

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
    fn a_voice_is_cut_at_its_pause() {
        let syllables = |seconds: f32| -> Vec<f32> {
            noise(seconds, 0.3).iter().enumerate().map(|(n, x)| if n / 2400 % 3 == 2 { x * 0.05 } else { *x }).collect()
        };
        let mut audio = syllables(5.0);
        audio.extend(noise(0.8, 0.015));
        audio.extend(syllables(5.0));
        let found = pieces(&audio);
        assert!(found[0].1 && (5.0..5.8).contains(&found[0].0), "{found:?}");
    }

    #[test]
    fn a_long_sentence_is_shown_as_it_grows() {
        let voice: Vec<f32> =
            noise(5.0, 0.3).iter().enumerate().map(|(n, x)| if n / 1600 % 2 == 1 { x * 0.05 } else { *x }).collect();
        let mut cutter = Cutter::default();
        let mut shown = Vec::new();
        for block in voice.chunks(320) {
            cutter.push(block);
            assert!(cutter.next_piece().is_none());
            shown.extend(cutter.so_far().map(|s| s.len() as f32 / RATE as f32));
        }
        assert_eq!(shown, [1.5, 3.0, 4.5]);
        let mut hiss = Cutter::default();
        hiss.push(&noise(5.0, 0.1));
        assert!(hiss.so_far().is_none());
    }

    #[test]
    fn someone_who_never_pauses_is_cut_anyway() {
        let audio: Vec<f32> =
            noise(35.0, 0.3).iter().enumerate().map(|(n, x)| if n / 1600 % 2 == 1 { x * 0.05 } else { *x }).collect();
        let found = pieces(&audio);
        assert!(found.len() >= 3 && found.iter().all(|(s, voice)| *voice && *s <= 10.0), "{found:?}");
    }
}
