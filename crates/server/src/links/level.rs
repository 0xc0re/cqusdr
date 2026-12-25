//! Bringing a signal of any strength to a level the few bits of another program can
//! hold. It moves slowly, so that what is weak and what is strong keep their places.

/// Loudness it aims for, against full scale. Leaves room for peaks.
const WANTED: f32 = 0.15;
/// The most it lifts, so that silence stays silence.
const MOST: f32 = 1e5;
/// For each block of 20 ms: about 1.3 dB a second up, and most of the way down within
/// a tenth of a second.
const UP: f32 = 1.003;
const DOWN: f32 = 0.2;

#[derive(Default)]
pub struct Level {
    gain: Option<f32>,
}

impl Level {
    /// The gain at the beginning and at the end of a block with this mean power.
    pub fn next(&mut self, power: f32) -> (f32, f32) {
        if !power.is_finite() || power <= 0.0 {
            let gain = self.gain.unwrap_or(1.0);
            return (gain, gain);
        }
        let want = (WANTED / power.sqrt()).min(MOST);
        let from = self.gain.unwrap_or(want);
        let to = if want < from { from + (want - from) * DOWN } else { (from * UP).min(want) };
        self.gain = Some(to);
        (from, to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_right_and_moves_slowly() {
        let mut level = Level::default();
        assert_eq!(level.next(0.0), (1.0, 1.0));
        assert_eq!(level.next(f32::NAN), (1.0, 1.0));
        let quiet = 1e-8;
        let (from, to) = level.next(quiet);
        assert!((from - 1500.0).abs() < 1.0 && (to - from).abs() < 5.0);
        // One crash of static hardly matters, a strong station does.
        assert!(level.next(1e-2).1 > 1000.0);
        let loud = (0..50).map(|_| level.next(1e-2).1).last().expect("some");
        assert!((loud - 1.5).abs() < 0.1, "{loud}");
        let after = (0..50).map(|_| level.next(quiet).1).last().expect("some");
        assert!((1.6..2.0).contains(&after), "{after}");
        assert!((0..100_000).all(|_| level.next(1e-30).1 <= MOST));
    }
}
