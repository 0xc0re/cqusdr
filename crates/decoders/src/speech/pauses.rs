//! Which word comes after which pause. The sound says how long a pause is, and Whisper
//! which words there are, but it puts them up to half a second beside their place.

use super::whisper::Heard;
use std::ops::Range;

/// Gaps shorter than this belong to the sentence.
const SHORTEST: f64 = 0.2;
/// Longer than this is as good as this, in seconds: an hour.
const LONGEST: f64 = 3600.0;
/// How far a word may be on the wrong side of a pause without it counting.
const SLACK: f64 = 0.1;
/// People pause after a sentence rather than within one, which is worth this much
/// in seconds when the times leave a doubt.
const NO_COMMA: f64 = 0.15;
const NO_STOP: f64 = 0.1;
/// A pause with no word nearer to it than this belongs to words that weren't written down.
const TOO_FAR: f64 = 1.5;

/// The pause before each word, in seconds. `speech` is where in the piece somebody speaks,
/// and `said` where the last words before it ended, which is 0 or less, if there were any.
pub fn before(words: &[Heard], speech: &[Range<f64>], said: Option<f64>) -> Vec<f32> {
    let mut pauses = vec![0.0; words.len()];
    let (Some(first), Some(run)) = (pauses.first_mut(), speech.first()) else { return pauses };
    *first = said.map_or(0.0, |said| length(run.start - said));
    let mut from = 0;
    for (a, b) in speech.iter().zip(&speech[1..]) {
        let doubt = |next: usize| doubt(words, next, a.end, b.start);
        let Some(next) = (from..=words.len()).min_by(|m, n| doubt(*m).total_cmp(&doubt(*n))) else { break };
        // After the last word: what was said after this pause isn't there.
        if let Some(pause) = pauses.get_mut(next).filter(|_| doubt(next) < TOO_FAR) {
            *pause = length(b.start - a.end).max(*pause);
            from = next;
        }
    }
    // Nobody was waited for before the very first word.
    if said.is_none() {
        pauses[0] = 0.0;
    }
    pauses
}

/// How much speaks against the pause being right before word `next`, in seconds.
fn doubt(words: &[Heard], next: usize, from: f64, to: f64) -> f64 {
    let last = next.checked_sub(1).map(|n| &words[n]);
    let early = last.map_or(0.0, |w| (w.start + SLACK - from).max(0.0));
    let late = words.get(next).map_or(0.0, |w| (to + SLACK - w.end).max(0.0));
    let sentence = match last.and_then(|w| w.text.chars().last()) {
        Some('.' | '?' | '!') => 0.0,
        Some(',' | ';' | ':') => NO_STOP,
        _ => NO_STOP + NO_COMMA,
    };
    early + late + sentence
}

/// To a tenth of a second, which is as well as it can be told.
fn length(seconds: f64) -> f32 {
    if seconds < SHORTEST { 0.0 } else { (seconds.min(LONGEST) * 10.0).round() as f32 / 10.0 }
}
