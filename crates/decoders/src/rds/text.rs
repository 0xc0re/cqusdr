//! Puts a text together from its parts, which come one after another, over and over.
//! The text may change at any time, and half of one with half of another must not pass.

/// Parts in the longest text.
const PARTS: usize = 16;
/// Ends a text that is shorter than it could be.
const END: u8 = 0x0D;
/// A part with more doubt than this is not used.
pub const DOUBTFUL: f32 = 0.2;
/// Only parts this good may overturn what is already there.
pub const CLEAR: f32 = 0.02;
/// A first part that came again so often right after itself is all there is.
const ALONE: u8 = 3;
/// As much doubt may be left in all of a text.
const CERTAIN: f32 = 1e-3;

#[derive(Clone, Copy)]
struct Part<const N: usize> {
    bytes: [u8; N],
    doubt: f32,
    /// How often it came like this. Not at all if zero.
    times: u8,
    /// When it came first and last.
    seen: [u64; 2],
}

/// A text in parts of `N` characters.
pub struct Text<const N: usize> {
    parts: [Part<N>; PARTS],
    /// The part that came last, if nothing was lost since.
    last: Option<usize>,
    /// How many parts came in order from the first on, with nothing lost.
    row: usize,
    /// After how many parts it began again, and how often in a row.
    length: (usize, u8),
    /// How often the last part came again right after itself.
    again: u8,
    /// Counts what came.
    now: u64,
}

impl<const N: usize> Default for Text<N> {
    fn default() -> Self {
        let part = Part { bytes: [0; N], doubt: 1.0, times: 0, seen: [0; 2] };
        Self { parts: [part; PARTS], last: None, row: 0, length: (0, 0), again: 0, now: 0 }
    }
}

impl<const N: usize> Text<N> {
    /// Something was sent here that could not be read.
    pub fn missed(&mut self) {
        self.last = None;
        self.row = 0;
    }

    /// Takes a part and gives the whole text if it is certain now: when every part came
    /// twice, or, if `once` is enough, all of them in order. Such a text may be shorter than
    /// `most` parts, others may not.
    pub fn put(&mut self, place: usize, bytes: [u8; N], doubt: f32, most: usize, once: bool) -> Option<Vec<u8>> {
        let known = *self.parts.get(place)?;
        self.now += 1;
        let changed = known.times > 0 && known.bytes != bytes;
        if doubt > DOUBTFUL || changed && doubt > CLEAR {
            if doubt <= DOUBTFUL {
                // It may be another by now, until it comes as before.
                self.parts[place].seen[0] = u64::MAX;
            }
            self.missed();
            return None;
        }
        match self.last {
            // It has already begun to change.
            Some(last) if last == place && changed => self.row = usize::from(place == 0),
            Some(last) if last == place => {
                self.again = self.again.saturating_add(1);
                if place == 0 && self.again >= ALONE {
                    self.length = (1, 2);
                }
            }
            Some(last) if last + 1 == place && self.row == place => self.row += 1,
            last => {
                self.row = usize::from(place == 0);
                if let Some(last) = last.filter(|_| place == 0) {
                    let times = if self.length.0 == last + 1 { self.length.1.saturating_add(1) } else { 1 };
                    self.length = (last + 1, times);
                }
            }
        }
        if self.last != Some(place) {
            self.again = 0;
        }
        self.last = Some(place);
        if place >= self.length.0 {
            self.length = (0, 0);
        }
        if changed {
            // Only what came just before it may belong to the new text.
            for (n, part) in self.parts.iter_mut().enumerate() {
                part.times = u8::from(n < place && self.row > place && part.times > 0);
            }
            self.length = (0, 0);
        }
        self.parts[place] = if changed || known.times == 0 {
            Part { bytes, doubt, times: 1, seen: [self.now; 2] }
        } else {
            let (doubt, times) = (known.doubt * doubt, known.times.saturating_add(1));
            Part { bytes, doubt, times, seen: [known.seen[0].min(self.now), self.now] }
        };
        self.whole(most, once)
    }

    fn whole(&self, most: usize, once: bool) -> Option<Vec<u8>> {
        let ends = |part: &Part<N>| part.times > 0 && part.bytes.contains(&END);
        let count = match self.parts[..most].iter().position(ends) {
            _ if !once => most,
            Some(end) => end + 1,
            None if self.length.1 >= 2 => self.length.0,
            None => most,
        };
        let parts = &self.parts[..count];
        // Parts that were never there at the same time may be of two texts.
        let begun = parts.iter().map(|p| p.seen[0]).max();
        let together = begun <= parts.iter().map(|p| p.seen[1]).min();
        let twice = together && parts.iter().all(|p| p.times >= 2);
        let certain = parts.iter().map(|p| p.doubt).sum::<f32>() < CERTAIN;
        if !certain || !(twice || once && self.row == count) {
            return None;
        }
        Some(parts.iter().flat_map(|p| p.bytes).take_while(|b| !once || *b != END).collect())
    }
}

/// Names that change so fast that none comes twice.
#[derive(Default)]
pub struct Passing {
    parts: Name,
    /// How many of these came in order.
    row: usize,
    doubt: f32,
    /// The two whole ones before, the older one first.
    before: [Option<Name>; 2],
}

type Name = [[u8; 2]; 4];

impl Passing {
    pub fn missed(&mut self) {
        *self = Self::default();
    }

    /// Takes a part and gives the name before this one, if it cannot be the end of one and
    /// the beginning of another. Whatever is shown for longer than one pass has a part of
    /// its own in the pass next to it, on the side where it was cut.
    pub fn put(&mut self, place: usize, bytes: [u8; 2], doubt: f32) -> Option<Vec<u8>> {
        if self.row > 0 && place + 1 == self.row && self.parts[place] == bytes {
            return None;
        }
        if place != self.row || self.doubt + doubt > CERTAIN {
            self.missed();
            if place != 0 || doubt > CERTAIN {
                return None;
            }
        }
        self.parts[place] = bytes;
        self.doubt += doubt;
        self.row += 1;
        if self.row < self.parts.len() {
            return None;
        }
        let [older, name] = self.before;
        self.before = [name, Some(self.parts)];
        (self.row, self.doubt) = (0, 0.0);
        let (older, name) = (older?, name?);
        let newer = self.parts;
        let cut = (1..name.len()).any(|n| {
            let two = older[n - 1] == name[n - 1] && newer[n] == name[n];
            two && older[n..] != name[n..] && newer[..n] != name[..n]
        });
        // One odd pass among others that are the same is an error.
        (!cut && older != newer).then(|| name.concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told<const N: usize>(text: &mut Text<N>, all: &str, places: impl IntoIterator<Item = usize>) -> Vec<String> {
        let bytes = all.as_bytes().as_chunks::<N>().0;
        let put = |n: usize| text.put(n, bytes[n], 0.0, if N == 2 { 4 } else { 16 }, N == 4);
        let mut out: Vec<String> =
            places.into_iter().filter_map(put).map(|b| String::from_utf8(b).expect("plain")).collect();
        out.dedup();
        out
    }

    #[test]
    fn a_name_is_told_when_it_came_twice() {
        let mut name = Text::<2>::default();
        assert!(told(&mut name, "RADIO  1", [2, 3, 0, 1, 2, 3, 0]).is_empty());
        assert_eq!(told(&mut name, "RADIO  1", [1]), ["RADIO  1"]);
        let mut half = Text::<2>::default();
        assert!(told(&mut half, "RADIO  1", [0, 1, 0, 1, 0, 1, 0, 1]).is_empty());
        // It changes in the middle: never half of each.
        assert_eq!(told(&mut name, "RADIO  1", [2, 3, 0, 1]), ["RADIO  1"]);
        assert!(told(&mut name, "A SONG 2", [2, 3, 0, 1, 2, 3, 0, 1, 2]).is_empty());
        assert_eq!(told(&mut name, "A SONG 2", [3]), ["A SONG 2"]);
    }

    #[test]
    fn what_was_missed_does_not_join_two_names() {
        let mut name = Text::<2>::default();
        assert!(told(&mut name, "K-LOVE X", [2, 3, 2, 3]).is_empty());
        name.missed();
        assert!(told(&mut name, "SPORTS 9", [0, 1, 0, 1]).is_empty());
        assert_eq!(told(&mut name, "SPORTS 9", [2, 3, 0, 1, 2, 3]), ["SPORTS 9"]);
        // The words change after the second part, and the new first one is lost.
        let mut words = Text::<4>::default();
        assert!(told(&mut words, "0123456789AB\r   ", [0, 1]).is_empty());
        assert!(told(&mut words, "Top hits all\r   ", 1..4).is_empty());
    }

    #[test]
    fn words_end_where_they_say_or_where_they_begin_again() {
        let mut words = Text::<4>::default();
        assert_eq!(told(&mut words, "HELLO THERE\r    ", 0..3), ["HELLO THERE"]);
        assert_eq!(told(&mut words, "HELLO AGAIN\r    ", [1, 2, 0, 1, 2]), ["HELLO AGAIN"]);
        let mut words = Text::<4>::default();
        assert!(told(&mut words, "WITHOUT END ", [0, 1, 2, 0, 1, 2]).is_empty());
        assert_eq!(told(&mut words, "WITHOUT END ", [0]), ["WITHOUT END "]);
        let mut words = Text::<4>::default();
        assert_eq!(told(&mut words, "NEWS", [0; 4]), ["NEWS"]);
        let mut words = Text::<4>::default();
        assert!(told(&mut words, &"ALL OF 64 ROOMS ".repeat(4), (0..16).filter(|n| *n != 3)).is_empty());
        assert_eq!(told(&mut words, &"ALL OF 64 ROOMS ".repeat(4), 0..16), ["ALL OF 64 ROOMS ".repeat(4)]);
    }

    #[test]
    fn names_that_come_once_are_told_unless_they_may_be_two() {
        let told = |all: &str, doubt: f32| -> Vec<String> {
            let mut passing = Passing::default();
            let parts = all.as_bytes().as_chunks::<2>().0;
            let put = |(n, bytes): (usize, &[u8; 2])| passing.put(n % 4, *bytes, doubt);
            parts.iter().enumerate().filter_map(put).map(|b| String::from_utf8(b).expect("plain")).collect()
        };
        assert_eq!(told("ONE AAAATWO BBBBTHREECCCFOUR DDD", 0.0), ["TWO BBBB", "THREECCC"]);
        assert!(told("ONE AAAATWO BBBBTHREECCCFOUR DDD", 0.01).is_empty());
        // Each is shown for five parts, so that most passes hold two.
        assert_eq!(told("AAAAAAAAAABBBBBBBBBBCCCCCCCCCCDDDDDDDDDDEEEEEEEE", 0.0), ["DDDDDDDD"]);
        assert_eq!(told("AAAAAAAABBBBBBBBBBCCCCCCCCCCDDDDDDDDDDEEEEEEEEEE", 0.0), ["BBBBBBBB"]);
        // One wrong part in the middle of the same name.
        assert!(told("RADIO  1RADIXX 1RADIO  1", 0.0).is_empty());
        // The same spaces at the end do not make it two.
        assert_eq!(told("WAVE    JAZZ    HI      ", 0.0), ["JAZZ    "]);
    }

    #[test]
    fn doubt_has_to_go() {
        let mut name = Text::<2>::default();
        let mut round = |doubt: f32| (0..4).filter(|n| name.put(*n, *b"AB", doubt, 4, false).is_some()).count();
        assert_eq!([round(0.1), round(0.1), round(0.1), round(0.1)], [0, 0, 0, 1]);
        // Too much of it counts for nothing.
        assert_eq!(round(0.5), 0);
    }
}
