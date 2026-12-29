//! Tells when somebody speaks. Noise spreads evenly over the band, whatever a level
//! control does to it, and so does a crash of static. A voice is loud at some pitches
//! and not at others. One or two whistles are not a voice.

use super::band::{NARROW, middle};
use crate::fft::Transform;
use cq_proto::Iq;
use std::f32::consts::PI;

/// Samples of the band from one frame to the next: 16 ms.
pub const HOP: usize = 48;
const FRAME: usize = 2 * HOP;
/// Parts of the band that are compared, of so many bins each.
const PARTS: usize = 19;
const BINS: usize = 4;
/// The loudest parts, which may be whistles.
const LEFT_OUT: usize = 2;
/// Frames to either side that are taken together.
const NEAR: usize = 2;
/// What a part usually has is taken from so many frames, half a second, just before or
/// just after. Of both, the one that makes it look more even counts, so that the noise in
/// a pause isn't held against the voices around it.
const STEADY: usize = 30;
/// Unevenness of a frame, as variance over mean squared. Of noise, 3 frames in 1000 have
/// as much as `VOICE`, and 7 as much as `TRACE`. Of a voice as strong as the noise it is
/// one in 10 and one in 5.
const VOICE: f32 = 0.2;
const TRACE: f32 = 0.15;
/// So many frames with speech at both places tell whether it is the same.
const TELLING: usize = 12;
/// But not if they are spread over more than 2 s.
const RECENT: usize = 2 * NARROW / HOP;

/// How uneven each frame of a band is.
pub struct Talk(Vec<f32>);

impl Talk {
    pub fn of(band: &[Iq]) -> Self {
        let mut transform = Transform::forward(FRAME);
        let mut bins = [Iq::default(); FRAME];
        let frames: Vec<[f32; PARTS]> = (band.windows(FRAME).step_by(HOP))
            .map(|frame| {
                for (n, (to, x)) in bins.iter_mut().zip(frame).enumerate() {
                    *to = x * (PI * (n as f32 + 0.5) / FRAME as f32).sin();
                }
                transform.run(&mut bins);
                std::array::from_fn(|part| {
                    let first = FRAME - PARTS * BINS / 2 + part * BINS;
                    (first..first + BINS).map(|n| bins[n % FRAME].norm_sqr()).sum()
                })
            })
            .collect();
        let mut room = Vec::new();
        let mut usual = |frames: &[[f32; PARTS]]| -> [f32; PARTS] {
            std::array::from_fn(|part| middle(frames.iter().map(|f| f[part]), &mut room) + f32::MIN_POSITIVE)
        };
        let steady: Vec<_> =
            if frames.len() < STEADY { vec![usual(&frames)] } else { frames.windows(STEADY).map(&mut usual).collect() };
        let uneven = |n: usize| {
            let near = &frames[n.saturating_sub(NEAR)..(n + NEAR + 1).min(frames.len())];
            let sums: [f32; PARTS] = std::array::from_fn(|part| near.iter().map(|f| f[part]).sum());
            let last = steady.len() - 1;
            [(n + 1).saturating_sub(STEADY), n].map(|from| spread(&sums, &steady[from.min(last)]))
        };
        Self((0..frames.len()).map(uneven).map(|[before, after]| before.min(after)).collect())
    }

    /// Frames in which there may be a voice.
    pub fn traces(&self) -> usize {
        self.0.iter().filter(|x| **x > TRACE).count()
    }

    /// The frames in which there is one here and, `lag` samples of the band later, there.
    pub fn with(&self, theirs: &Self, lag: usize) -> impl DoubleEndedIterator<Item = usize> {
        let later = theirs.0.get((lag + HOP / 2) / HOP..).unwrap_or_default();
        let both = self.0.iter().zip(later).map(|(a, b)| *a > VOICE && *b > VOICE).collect::<Vec<_>>();
        (0..both.len()).filter(move |n| both[*n])
    }

    /// Where in the band the last speech at both places begins, if it is enough to tell.
    pub fn last_with(&self, theirs: &Self, lag: usize) -> Option<usize> {
        let mut last = self.with(theirs, lag).rev();
        let end = last.next()?;
        let start = last.nth(TELLING - 2)?;
        (end - start <= RECENT).then_some(start * HOP)
    }
}

/// How differently the parts have changed from what is usual.
fn spread(sums: &[f32; PARTS], usual: &[f32; PARTS]) -> f32 {
    let mut parts: [f32; PARTS] = std::array::from_fn(|n| sums[n] / usual[n]);
    parts.sort_unstable_by(f32::total_cmp);
    let parts = &parts[..PARTS - LEFT_OUT];
    let mean = parts.iter().sum::<f32>() / parts.len() as f32;
    parts.iter().map(|x| (x / mean - 1.0).powi(2)).sum::<f32>() / parts.len() as f32
}
