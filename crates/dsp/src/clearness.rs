//! How clearly a voice is heard, by the sound alone. The strength another receiver
//! reports says little: its level control has been at work, and noise is strength too.
//!
//! The noise of each part of the spectrum is what is left in the quietest moments of the
//! last seconds. A voice is what stands above it for a while, unevenly over the spectrum.
//! A crash of static raises everything alike, and a whistle only one spot.

use crate::{fft::Transform, lineup::BLOCK};
use cq_proto::Iq;
use std::f32::consts::PI;

/// Samples in one look at the spectrum. The next one begins a block later.
pub(crate) const FRAME: usize = 2 * BLOCK;
/// Parts of the spectrum, 25 Hz apart, from 0 to just below the highest pitch.
pub(crate) const BINS: usize = FRAME / 2;
/// Bins that share one figure for the noise: 250 Hz.
const WIDE: usize = 10;
const BANDS: usize = BINS / WIDE;
/// The bands that matter for a voice, 250 to 2750 Hz.
const VOICE: std::ops::Range<usize> = 1..11;

/// Blocks in which the quietest moments are looked for: 3 s.
const PAST: usize = 150;
/// Blocks until the noise counts as known.
const ENOUGH: usize = 75;
/// Which share of them is surely noise, and how much weaker those are than the average.
const QUIET: f32 = 0.15;
const WEAKER: f32 = 0.75;
/// Blocks of speech in the average: 1 s.
const SPEECH: f32 = 50.0;
/// Power below that of the usual sound at which there is none: 50 dB.
const NOTHING: f32 = 1e-5;

/// What a block was, compared with the noise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Kind {
    #[default]
    Noise,
    Voice,
    /// A crash of static, or a whistle. Tells nothing about a voice under it.
    Other,
    /// Nothing at all, not even noise.
    Lost,
}

/// Judges the sound of one place. The same for ours and all others.
pub struct Clearness {
    window: Vec<f32>,
    transform: Transform,
    work: Vec<Iq>,
    recent: Vec<f32>,
    fresh: usize,
    /// Power per bin in each band, now and one block ago.
    bands: [f32; BANDS],
    before: [f32; BANDS],
    /// The mean of those two, for the last blocks, one band after the other.
    past: Vec<f32>,
    sorted: Vec<f32>,
    blocks: usize,
    noise: [f32; BANDS],
    kind: Kind,
    /// One bit for each of the last blocks, set for a voice.
    voiced: u32,
    /// Power of the voice, and in how many blocks there was one.
    voice: f32,
    voices: f32,
    /// Power of everything.
    usual: f32,
    /// Shares of the samples that are cut off and of the blocks that are missing.
    clipped: f32,
    lost: f32,
}

impl Default for Clearness {
    fn default() -> Self {
        Self {
            window: window(),
            transform: Transform::forward(FRAME),
            work: vec![Iq::default(); FRAME],
            recent: vec![0.0; FRAME],
            fresh: 0,
            bands: [0.0; BANDS],
            before: [0.0; BANDS],
            past: vec![0.0; BANDS * PAST],
            sorted: vec![0.0; PAST],
            blocks: 0,
            noise: [0.0; BANDS],
            kind: Kind::Noise,
            voiced: 0,
            voice: 0.0,
            voices: 0.0,
            usual: 0.0,
            clipped: 0.0,
            lost: 0.0,
        }
    }
}

/// Used before and after a transform, it adds up to 1 with the frames next to it.
pub(crate) fn window() -> Vec<f32> {
    (0..FRAME).map(|i| (PI * (i as f32 + 0.5) / FRAME as f32).sin()).collect()
}

/// The mean power (RMS squared) of sound with this sum of power over all bins.
pub(crate) fn mean_power(sum: f32) -> f32 {
    2.0 * sum / (FRAME * BLOCK) as f32
}

impl Clearness {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next samples, at [`crate::lineup::RATE`]. Doesn't allocate.
    pub fn push(&mut self, sound: &[f32]) {
        let mut rest = sound;
        while !rest.is_empty() {
            let (part, later) = rest.split_at(rest.len().min(BLOCK - self.fresh));
            let from = BLOCK + self.fresh;
            for (kept, x) in self.recent[from..].iter_mut().zip(part) {
                *kept = if x.is_finite() { x.clamp(-4.0, 4.0) } else { 0.0 };
            }
            self.fresh += part.len();
            rest = later;
            if self.fresh == BLOCK {
                self.look();
                self.recent.copy_within(BLOCK.., 0);
                self.fresh = 0;
            }
        }
    }

    /// Forget everything, after a jump or another tuning.
    pub fn reset(&mut self) {
        self.recent.fill(0.0);
        self.fresh = 0;
        self.before = [0.0; BANDS];
        self.blocks = 0;
        self.kind = Kind::Noise;
        self.voiced = 0;
        (self.voice, self.voices) = (0.0, 0.0);
        (self.usual, self.clipped, self.lost) = (0.0, 0.0, 0.0);
    }

    /// How far speech stands above the noise between 300 and 2700 Hz, in dB, over about
    /// the last second in which somebody spoke. Less for whistles, clipping and
    /// dropouts. None until somebody did, or while the noise isn't known.
    pub fn clear_db(&self) -> Option<f32> {
        (self.is_known() && self.voices >= 5.0).then(|| self.db(self.voice / self.voice_noise().max(1e-20)))
    }

    /// Whether somebody spoke in what was pushed last, so push one block at a time. True
    /// while the noise isn't known: nothing may be cut off because of a mere guess.
    pub fn speaking(&self) -> bool {
        !self.is_known() || (self.voiced & 0xff).count_ones() >= 3
    }

    /// Loudness (RMS) of the noise in the whole sound, full scale 1.0. None until it is known.
    pub fn noise(&self) -> Option<f32> {
        self.is_known().then(|| mean_power(self.noise.iter().sum::<f32>() * WIDE as f32).sqrt())
    }

    fn is_known(&self) -> bool {
        self.blocks >= ENOUGH
    }

    /// The same as [`Self::clear_db`] for a voice so many times as strong as the noise.
    pub(crate) fn db(&self, ratio: f32) -> f32 {
        let faults = (200.0 * self.clipped).min(10.0) + (30.0 * self.lost).min(10.0);
        10.0 * ratio.max(0.05).log10() - faults
    }

    /// Power of the voice alone, by the same measure as [`Self::excess`].
    pub(crate) fn voice(&self) -> Option<f32> {
        (self.is_known() && self.voices >= 5.0).then_some(self.voice)
    }

    /// Whether somebody surely speaks, by a noise that is known.
    pub(crate) fn hears(&self) -> bool {
        self.is_known() && self.speaking()
    }

    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    /// Power of everything but the noise where voices are, in the last block. Below 0 if
    /// there was less than usual.
    pub(crate) fn excess(&self) -> f32 {
        self.bands[VOICE].iter().sum::<f32>() - self.voice_noise()
    }

    pub(crate) fn voice_noise(&self) -> f32 {
        self.noise[VOICE].iter().sum()
    }

    /// Power of the last block over the whole spectrum.
    pub(crate) fn power(&self) -> f32 {
        self.bands.iter().sum()
    }

    /// Power of the noise in one bin. Only of use once [`Self::noise`] is known.
    pub(crate) fn noise_at(&self, bin: usize) -> f32 {
        self.noise[(bin / WIDE).min(BANDS - 1)]
    }

    fn look(&mut self) {
        for ((z, x), w) in self.work.iter_mut().zip(&self.recent).zip(&self.window) {
            *z = Iq::new(x * w, 0.0);
        }
        self.transform.run(&mut self.work);
        self.before = self.bands;
        for (band, bins) in self.bands.iter_mut().zip(self.work.as_chunks::<WIDE>().0) {
            *band = bins.iter().map(|z| z.norm_sqr()).sum::<f32>() / WIDE as f32;
        }
        let new = &self.recent[BLOCK..];
        let (now, power) = (self.power(), new.iter().map(|x| x * x).sum::<f32>() / BLOCK as f32);
        let lost = power <= 1e-14 || power < NOTHING * mean_power(self.usual * WIDE as f32);
        self.lost += (if lost { 1.0 } else { 0.0 } - self.lost) / PAST as f32;
        if lost {
            self.kind = Kind::Lost;
            self.voiced <<= 1;
            return;
        }
        self.usual += (now - self.usual) * (1.0 / (self.blocks + 1) as f32).max(1.0 / PAST as f32);
        self.learn();
        self.kind = if self.is_known() { self.judge() } else { Kind::Noise };
        self.voiced = self.voiced << 1 | u32::from(self.kind == Kind::Voice);
        if self.kind == Kind::Voice && self.speaking() {
            self.voices += 1.0;
            // One loud moment is not the whole talk.
            let excess = self.excess().max(0.0);
            let most = if self.voices > 10.0 { 10.0 * self.voice } else { f32::MAX };
            self.voice += (excess.min(most) - self.voice) / self.voices.min(SPEECH);
            let clipped = self.recent[BLOCK..].iter().filter(|x| x.abs() >= 0.985).count() as f32 / BLOCK as f32;
            self.clipped += (clipped - self.clipped) / SPEECH;
        }
    }

    /// Keep the new block and find the noise in the last ones.
    fn learn(&mut self) {
        let at = self.blocks % PAST;
        self.blocks += 1;
        let held = self.blocks.min(PAST);
        for (b, past) in self.past.as_chunks_mut::<PAST>().0.iter_mut().enumerate() {
            past[at] = 0.5 * (self.bands[b] + self.before[b]);
            // Noise changes slowly, so a quarter of the bands at a time is enough.
            if self.blocks != ENOUGH && self.blocks % 4 != b % 4 {
                continue;
            }
            let sorted = &mut self.sorted[..held];
            sorted.copy_from_slice(&past[..held]);
            let i = (held as f32 * QUIET) as usize;
            self.noise[b] = (*sorted.select_nth_unstable_by(i, f32::total_cmp).1 / WEAKER).max(1e-20);
        }
        // Above and below the filter there is next to nothing, which is no reason to
        // think that the little there is means anything.
        let least = 1e-4 * self.voice_noise();
        self.noise.iter_mut().for_each(|n| *n = n.max(least));
    }

    fn judge(&self) -> Kind {
        let above = |b: usize| self.bands[b] / self.noise[b];
        let whole = self.bands[VOICE].iter().sum::<f32>() / self.voice_noise();
        let count = VOICE.len() as f32;
        let mean = VOICE.map(above).sum::<f32>() / count;
        if whole < 1.6 && VOICE.map(above).fold(0.0, f32::max) < 5.0 {
            return Kind::Noise;
        }
        let even = (VOICE.map(|b| above(b).ln()).sum::<f32>() / count).exp() / mean;
        if mean > 2.5 && even > 0.7 {
            return Kind::Other;
        }
        let bins = &self.work[VOICE.start * WIDE..VOICE.end * WIDE];
        let spot = bins.windows(3).map(|w| w.iter().map(|z| z.norm_sqr()).sum::<f32>()).fold(0.0, f32::max);
        if spot > 0.85 * self.excess() * WIDE as f32 { Kind::Other } else { Kind::Voice }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        blend::voices::{Take, crashes, noise, power, scaled, sum, whistle},
        lineup::RATE,
    };

    const SECOND: usize = RATE as usize;

    fn judged(sound: &[f32]) -> Clearness {
        let mut c = Clearness::new();
        sound.chunks(BLOCK).for_each(|b| c.push(b));
        c
    }

    /// Mean of what it says, once a second after the first four.
    fn mean_db(sound: &[f32]) -> f32 {
        let mut c = Clearness::new();
        let mut said = Vec::new();
        for (i, b) in sound.chunks(BLOCK).enumerate() {
            c.push(b);
            if i >= 200 && i % 50 == 0 {
                said.extend(c.clear_db());
            }
        }
        said.iter().sum::<f32>() / said.len() as f32
    }

    #[test]
    fn noise_is_measured_and_is_no_voice() {
        for seed in 0..5 {
            let sound = scaled(&noise(seed, 20 * SECOND), 0.02);
            let mut c = Clearness::new();
            let (mut speaking, mut worst) = (0, 0.0_f32);
            for (i, b) in sound.chunks(BLOCK).enumerate() {
                c.push(b);
                assert_eq!(c.noise().is_some(), i + 1 >= ENOUGH);
                assert!(i + 1 >= ENOUGH || c.speaking());
                if let Some(n) = c.noise() {
                    worst = worst.max((20.0 * (n / 0.02).log10()).abs());
                    speaking += usize::from(c.speaking());
                }
            }
            println!("noise off by at most {worst:.2} dB, speaking in {speaking} blocks");
            assert!(worst < 1.0 && speaking == 0);
            assert_eq!(c.clear_db(), None);
        }
    }

    #[test]
    fn a_clearer_voice_is_said_to_be_clearer_however_loud_it_is() {
        let take = Take::new(3, 40 * SECOND);
        let hiss = noise(4, 40 * SECOND);
        let mut last = None;
        for db in [0.0, 5.0, 10.0, 15.0, 20.0, 25.0] {
            let sound = sum(&scaled(&take.plain(), 10.0_f32.powf(db / 20.0)), &hiss);
            let said = [1.0, 1e-4, 0.05].map(|level| mean_db(&scaled(&sound, level * 0.01)));
            println!("{db} dB is called {said:.2?}");
            assert!(said.iter().all(|s| (s - said[0]).abs() < 0.3), "{said:?}");
            if let Some(last) = last.replace(said[0]) {
                assert!((3.5..6.5).contains(&(said[0] - last)));
            }
        }
    }

    #[test]
    fn it_knows_when_somebody_speaks() {
        let take = Take::new(8, 60 * SECOND);
        let voice = scaled(&take.plain(), 10.0_f32.powf(5.0 / 20.0));
        let sound = scaled(&sum(&voice, &noise(9, voice.len())), 0.02);
        let mut c = Clearness::new();
        let (mut heard, mut loud, mut wrong, mut quiet) = (0, 0, 0, 0);
        for (i, (b, v)) in sound.chunks(BLOCK).zip(voice.chunks(BLOCK)).enumerate() {
            c.push(b);
            if i < 200 {
                continue;
            }
            if power(v) > 1.0 {
                loud += 1;
                heard += usize::from(c.speaking());
            } else if i > 10 && power(&voice[(i - 10) * BLOCK..(i + 1) * BLOCK]) < 1e-3 {
                quiet += 1;
                wrong += usize::from(c.speaking());
            }
        }
        println!("heard {heard} of {loud} loud blocks, and {wrong} of {quiet} quiet ones");
        assert!(heard * 100 > loud * 85 && wrong * 50 < quiet);
    }

    #[test]
    fn crashes_and_whistles_are_no_voice() {
        let len = 30 * SECOND;
        let hiss = noise(1, len);
        for (what, extra) in [("crashes", crashes(2, len, 20.0)), ("a whistle", whistle(len, 1130.0, 3.0))] {
            let c = judged(&scaled(&sum(&hiss, &extra), 0.02));
            println!("{what}: {:?}", c.clear_db());
            assert!(c.clear_db().is_none(), "{what}");
        }
    }

    #[test]
    fn faults_make_a_voice_less_clear() {
        let take = Take::new(5, 40 * SECOND);
        let clean = sum(&scaled(&take.plain(), 5.0), &noise(6, 40 * SECOND));
        let mean_db = |sound: &[f32]| mean_db(&scaled(sound, 0.02));
        let fair = mean_db(&clean);
        let crashing = mean_db(&sum(&clean, &crashes(7, clean.len(), 20.0)));
        let whistling = mean_db(&sum(&clean, &whistle(clean.len(), 1500.0, 3.0)));
        let clipped: Vec<f32> = clean.iter().map(|x| (x * 0.15).clamp(-1.0, 1.0)).collect();
        let clipped = super::tests::mean_db(&clipped);
        let mut holes = clean.clone();
        holes.chunks_mut(SECOND).for_each(|s| s[..SECOND / 5].fill(0.0));
        let holes = mean_db(&holes);
        println!("{fair:.1}, crashes {crashing:.1}, whistle {whistling:.1}, clipped {clipped:.1}, holes {holes:.1}");
        assert!((crashing - fair).abs() < 1.5);
        assert!(whistling < fair - 3.0 && clipped < fair - 2.0 && holes < fair - 3.0);
    }

    #[test]
    fn nonsense_does_no_lasting_harm() {
        let mut c = Clearness::new();
        c.push(&[f32::NAN, f32::INFINITY, f32::MIN, 1e30].repeat(5000));
        c.push(&[]);
        c.reset();
        scaled(&noise(1, 5 * SECOND), 0.1).chunks(77).for_each(|b| c.push(b));
        assert!(c.noise().is_some_and(|n| (0.085..0.115).contains(&n)));
        assert!(judged(&vec![0.0; 5 * SECOND]).noise().is_none());
    }
}
