//! Which place is the clearest, without going back and forth.

use super::MOST;

/// Blocks between two changes of mind: 3 s.
const STAYS: u32 = 150;
/// Another place has to be clearer for 1 s, or this much for 200 ms.
const LONG: u32 = 50;
const SHORT: u32 = 10;
const MUCH_DB: f32 = 10.0;

pub struct Pick {
    /// The place chosen last.
    pub on: usize,
    since: u32,
    clearer: [u32; MOST],
    much_clearer: [u32; MOST],
}

impl Pick {
    pub fn new() -> Self {
        Self { on: 0, since: STAYS, clearer: [0; MOST], much_clearer: [0; MOST] }
    }

    /// Decide for one block. `usable` are the places that may be heard in it, `clear_db`
    /// says how clear each one is as far as it's known, and `margin_db` how much clearer
    /// another one has to be.
    pub fn choose(&mut self, usable: [bool; MOST], clear_db: [Option<f32>; MOST], margin_db: f32) -> usize {
        self.since = self.since.saturating_add(1);
        for i in 0..MOST {
            let more = match (clear_db[i], clear_db[self.on]) {
                (Some(this), Some(on)) if usable[i] => this - on,
                _ => f32::MIN,
            };
            self.clearer[i] = if more >= margin_db { self.clearer[i] + 1 } else { 0 };
            self.much_clearer[i] = if more >= MUCH_DB { self.much_clearer[i] + 1 } else { 0 };
        }
        let db = |i: usize| clear_db[i].unwrap_or(f32::MIN);
        let clearest = |wanted: &dyn Fn(usize) -> bool| {
            (0..MOST).filter(|&i| wanted(i)).reduce(|best, i| if db(i) > db(best) { i } else { best })
        };
        let next = if !usable[self.on] {
            Some(clearest(&|i| usable[i]).unwrap_or(0))
        } else if self.since >= STAYS {
            clearest(&|i| self.clearer[i] >= LONG || self.much_clearer[i] >= SHORT)
        } else {
            None
        };
        if let Some(next) = next.filter(|&next| next != self.on) {
            self.on = next;
            self.since = 0;
            self.clearer = [0; MOST];
            self.much_clearer = [0; MOST];
        }
        self.on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [bool; MOST] = [true, true, false, false];

    fn db(ours: f32, theirs: f32) -> [Option<f32>; MOST] {
        [Some(ours), Some(theirs), None, None]
    }

    #[test]
    fn it_waits_before_it_changes_and_stays_a_while() {
        let mut pick = Pick::new();
        let mut after = |clear, times: u32| (0..times).map(|_| pick.choose(BOTH, clear, 3.0)).collect::<Vec<_>>();
        assert!(after(db(10.0, 12.9), 500).iter().all(|on| *on == 0));
        let waits = after(db(10.0, 13.1), 60);
        assert_eq!(waits.iter().position(|on| *on == 1), Some(LONG as usize - 1));
        // Even if it was wrong.
        let back = after(db(30.0, 10.0), 200);
        assert_eq!(back.iter().position(|on| *on == 0), Some(139));
        assert_eq!(after(db(10.0, 21.0), 200).iter().position(|on| *on == 1), Some(89));
    }

    #[test]
    fn a_place_that_is_gone_is_left_at_once() {
        let mut pick = Pick::new();
        assert_eq!(pick.choose([false, true, true, false], [Some(9.0), Some(1.0), Some(2.0), None], 3.0), 2);
        assert_eq!(pick.choose([false, true, false, false], [None; MOST], 3.0), 1);
        assert_eq!(pick.choose([false; MOST], db(1.0, 1.0), 3.0), 0);
        // Nothing is known of them, so ours stays.
        assert!((0..500).all(|_| pick.choose([true; MOST], [Some(1.0), None, None, None], 3.0) == 0));
    }
}
