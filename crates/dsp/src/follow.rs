//! Keeps the sound of another place in step with ours: [`Tracker`] decides when to
//! search and what to believe, [`Follower`] moves the sound accordingly. The two don't
//! know each other: whoever has them passes [`Tracker::line`] to [`Follower::follow`]
//! before every block.
//!
//! Our own sound can lack up to half a second, or have as much silence put in, with no
//! mark of it. So one miss with speech at both places starts a wide search. A pause
//! proves nothing: the last line goes on.

use crate::lineup::RATE;

mod course;
mod reader;
#[cfg(test)]
mod tests;
mod tracker;

pub use reader::Follower;
pub use tracker::Tracker;

/// How well a place is lined up with ours, and so what may be done with its sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// There is no sound of it.
    Missing,
    /// There is, but only a guess at how late. Good for hearing it beside ours or alone.
    Guessed,
    /// The same talk within some tens of milliseconds. Good for picking the best.
    Rough,
    /// Surely within 4 ms, and about 2 Hz. Good for blending.
    Close,
}

/// Samples up to the newest that a wide search can ask for, of ours and of theirs, if
/// theirs come up to 4 s late.
pub const KEEP: usize = 11 * RATE as usize;
