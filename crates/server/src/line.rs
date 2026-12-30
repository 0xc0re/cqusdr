//! How well the line to one browser carries what is sent.
//!
//! Whatever lies between here and the browser may hold back seconds of signal
//! without a word: this system, a proxy, somebody's router. So the browser is
//! asked again and again, in the stream itself, and how much later than usual its
//! answers come is how far it is behind. Pictures give way before that gets long.

use std::time::{Duration, Instant};

/// Pictures wait while the browser is further behind than this.
const TIGHT: Duration = Duration::from_millis(300);
/// Earlier waterfall rows wait sooner: nobody misses them for a moment.
const EASY: Duration = Duration::from_millis(100);
/// Only a line that stands still holds the sound back.
const STUCK: Duration = Duration::from_secs(2);
/// Even then a row now and then: the page knows where it is by them, and a gap of
/// more than half a second shows as a black stripe.
const LONGEST_WITHOUT_ROW: Duration = Duration::from_millis(400);
/// On a line that hardly carries the sound, black stripes are better than gaps in it.
const LONGEST_WHEN_NARROW: Duration = Duration::from_millis(1000);
/// The page takes three seconds without a row for a radio that stopped.
const LONGEST_WHEN_STUCK: Duration = Duration::from_millis(2000);

const ASK_EVERY: Duration = Duration::from_millis(500);
const ASK_OFTEN: Duration = Duration::from_millis(200);
/// Ask again although the last answer never came.
const ASK_ANYWAY: Duration = Duration::from_secs(20);
/// A browser that has not answered at all by now never will, and is trusted.
const FIRST_ANSWER: Duration = Duration::from_secs(2);
/// The usual time for an answer is the shortest in one or two of these.
const USUAL: Duration = Duration::from_secs(30);

/// Bytes of earlier rows on their way at once, more while answers come promptly.
const FIRST_WINDOW: usize = 16 << 10;
const LARGEST_WINDOW: usize = 1 << 20;

/// One waterfall row in so many, the time between two close-ups, and one frame of
/// traces in so many, at each step.
const STEPS: [(u32, Duration, u32); 5] = [
    (1, Duration::ZERO, 1),
    (2, Duration::ZERO, 2),
    (4, Duration::ZERO, 2),
    (4, Duration::from_millis(190), 4),
    (8, Duration::from_millis(390), 8),
];
/// Time for one step to show before the next.
const STEP_TIME: Duration = Duration::from_millis(700);
/// How long all has to be well before more is tried again, and the most after
/// that kept going wrong.
const PATIENCE: Duration = Duration::from_secs(5);
const LONGEST_PATIENCE: Duration = Duration::from_secs(120);

pub struct Line {
    number: u64,
    asked: Option<Instant>,
    first_asked: Option<Instant>,
    last_asked: Option<Instant>,
    /// How long the last answer took. None before the first.
    took: Option<Duration>,
    /// The shortest time lately and before that.
    least: (Duration, Duration),
    least_since: Instant,

    window: usize,
    unanswered: usize,

    step: usize,
    changed: Instant,
    bad: Instant,
    eased: Option<Instant>,
    patience: Duration,
    rows: u32,
    traces: u32,
    row_sent: Instant,
    /// The streams that had a close-up lately, and when.
    close_ups: Vec<(u32, Instant)>,

    /// Since when it carries a second channel of sound, when it last was in no state to,
    /// and how long all has to be well after that.
    stereo: Option<Instant>,
    no_stereo: Instant,
    stereo_patience: Duration,
}

impl Line {
    pub fn new(now: Instant) -> Self {
        Self {
            number: 0,
            asked: None,
            first_asked: None,
            last_asked: None,
            took: None,
            least: (Duration::MAX, Duration::MAX),
            least_since: now,
            window: FIRST_WINDOW,
            unanswered: 0,
            step: 0,
            changed: now,
            bad: now,
            eased: None,
            patience: PATIENCE,
            rows: 0,
            traces: 0,
            row_sent: now,
            close_ups: Vec::new(),
            stereo: None,
            no_stereo: now,
            stereo_patience: PATIENCE,
        }
    }

    /// A question to send now, if it is time for one.
    pub fn ask(&mut self, now: Instant) -> Option<[u8; 8]> {
        let since = self.last_asked.map_or(Duration::MAX, |at| now - at);
        let wait = if self.asked.is_some() {
            ASK_ANYWAY
        } else if self.unanswered >= self.window / 2 {
            Duration::ZERO
        } else if self.step > 0 || self.behind(now) > EASY {
            ASK_OFTEN
        } else {
            ASK_EVERY
        };
        if since < wait {
            return None;
        }
        self.number += 1;
        self.unanswered = 0;
        self.first_asked.get_or_insert(now);
        self.last_asked = Some(now);
        self.asked = Some(now);
        Some(self.number.to_be_bytes())
    }

    /// Whether this was the answer to the last question.
    pub fn answered(&mut self, answer: &[u8], now: Instant) -> bool {
        if answer != self.number.to_be_bytes() {
            return false;
        }
        let Some(asked) = self.asked.take() else { return false };
        let took = now - asked;
        self.took = Some(took);
        if now - self.least_since > USUAL {
            self.least = (took, self.least.0);
            self.least_since = now;
        }
        self.least.0 = self.least.0.min(took);
        let behind = self.behind(now);
        if behind < EASY / 2 {
            self.window = (self.window * 2).min(LARGEST_WINDOW);
        } else if behind > EASY {
            self.window = (self.window / 2).max(FIRST_WINDOW / 4);
        }
        true
    }

    /// How much later than usual things arrive there now.
    pub fn behind(&self, now: Instant) -> Duration {
        let Some(took) = self.took else { return Duration::ZERO };
        let waiting = self.asked.map_or(Duration::ZERO, |at| now - at);
        took.max(waiting).saturating_sub(self.least.0.min(self.least.1))
    }

    pub fn takes_sound(&self, now: Instant) -> bool {
        self.behind(now) < STUCK
    }

    pub fn takes_pictures(&self, now: Instant) -> bool {
        self.behind(now) < TIGHT
    }

    /// Whether a waterfall row has to go out whatever else waits, even sound.
    pub fn needs_row(&self, now: Instant) -> bool {
        let longest = if !self.takes_sound(now) {
            LONGEST_WHEN_STUCK
        } else if self.step + 1 == STEPS.len() {
            LONGEST_WHEN_NARROW
        } else {
            LONGEST_WITHOUT_ROW
        };
        now - self.row_sent >= longest
    }

    /// Whether there is room for an earlier row. If so, it counts as sent.
    pub fn takes_old_row(&mut self, bytes: usize, now: Instant) -> bool {
        let silent = self.took.is_none() && self.first_asked.is_some_and(|at| now - at > FIRST_ANSWER);
        // What was sent before the last question is still on its way until the answer.
        let room = self.asked.is_none() || self.unanswered < self.window / 2;
        if silent || room && self.unanswered < self.window && self.behind(now) < EASY {
            self.unanswered += bytes;
            return true;
        }
        false
    }

    pub fn row_sent(&mut self, now: Instant) {
        self.row_sent = now;
    }

    /// Whether to send this waterfall row at all. `waited` is how long the oldest
    /// frame has been waiting here.
    pub fn wants_row(&mut self, waited: Duration, now: Instant) -> bool {
        self.judge(waited, now);
        self.rows = self.rows.wrapping_add(1);
        self.rows.is_multiple_of(STEPS[self.step].0)
    }

    /// The same for a frame of traces.
    pub fn wants_traces(&mut self, waited: Duration, now: Instant) -> bool {
        self.judge(waited, now);
        self.traces = self.traces.wrapping_add(1);
        self.traces.is_multiple_of(STEPS[self.step].2)
    }

    /// The same for a close-up.
    pub fn wants_close_up(&mut self, stream: u32, waited: Duration, now: Instant) -> bool {
        self.judge(waited, now);
        let between = STEPS[self.step].1;
        self.close_ups.retain(|(_, at)| now - *at < between);
        if self.close_ups.iter().any(|(s, _)| *s == stream) {
            return false;
        }
        if !between.is_zero() {
            self.close_ups.push((stream, now));
        }
        true
    }

    /// Whether sound may have a second channel, which doubles it. That is the first thing to
    /// go and the last to come back, and a new line has to show first that it is good.
    pub fn takes_stereo(&mut self, now: Instant) -> bool {
        if self.step > 0 || !self.takes_pictures(now) {
            self.no_stereo = now;
            if let Some(since) = self.stereo.take() {
                let soon = now - since < LONGEST_PATIENCE;
                self.stereo_patience = if soon { (self.stereo_patience * 2).min(LONGEST_PATIENCE) } else { PATIENCE };
            }
        } else if self.stereo.is_none() && now - self.no_stereo >= self.stereo_patience {
            self.stereo = Some(now);
        }
        self.stereo.is_some()
    }

    /// Send less soon and more only after a while, and wait longer each time that
    /// turned out to be too early.
    fn judge(&mut self, waited: Duration, now: Instant) {
        let since = now - self.changed;
        if self.behind(now).max(waited) > TIGHT {
            self.bad = now;
            if self.step + 1 < STEPS.len() && since >= STEP_TIME {
                if self.eased.take().is_some_and(|at| now - at < 2 * PATIENCE) {
                    self.patience = (self.patience * 2).min(LONGEST_PATIENCE);
                }
                self.step += 1;
                self.changed = now;
            }
        } else if self.step > 0 && since.min(now - self.bad) > self.patience {
            self.step -= 1;
            self.changed = now;
            self.eased = Some(now);
        } else if self.step == 0 && since > LONGEST_PATIENCE {
            self.patience = PATIENCE;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Asks and answers for `lasts`, each answer taking `round`, with 20 rows a
    /// second. Returns how many of them were wanted.
    fn run(line: &mut Line, now: &mut Instant, lasts: Duration, round: Duration) -> usize {
        let (end, mut wanted) = (*now + lasts, 0);
        let mut open: Option<([u8; 8], Instant)> = None;
        while *now < end {
            if let Some((question, due)) = open
                && *now >= due
            {
                assert!(line.answered(&question, *now));
                open = None;
            }
            if let Some(question) = line.ask(*now) {
                open = Some((question, *now + round));
            }
            wanted += usize::from(line.wants_row(ms(0), *now));
            *now += ms(50);
        }
        if let Some((question, _)) = open {
            line.answered(&question, *now);
        }
        wanted
    }

    #[test]
    fn far_away_is_not_behind() {
        let mut now = Instant::now();
        let mut line = Line::new(now);
        assert_eq!(run(&mut line, &mut now, ms(60_000), ms(300)), 1200);
        assert!(line.behind(now) < ms(100) && line.takes_pictures(now));
        assert_eq!(line.window, LARGEST_WINDOW);
    }

    #[test]
    fn a_line_that_gets_late_has_less_to_carry_and_more_again_later() {
        let mut now = Instant::now();
        let mut line = Line::new(now);
        run(&mut line, &mut now, ms(5000), ms(50));
        run(&mut line, &mut now, ms(5000), ms(900));
        assert_eq!(line.step, STEPS.len() - 1);
        assert!(!line.takes_pictures(now) && line.takes_sound(now));
        let soon = run(&mut line, &mut now, ms(4000), ms(50));
        assert!(soon <= 11, "not at once: {soon}");
        run(&mut line, &mut now, ms(25_000), ms(50));
        assert_eq!(line.step, 0);
    }

    #[test]
    fn it_does_not_try_for_more_all_the_time() {
        let mut now = Instant::now();
        let mut line = Line::new(now);
        run(&mut line, &mut now, ms(5000), ms(50));
        // It carries every second row but not every one.
        let mut turns = 0;
        for _ in 0..1200 {
            let before = line.step;
            let round = if line.step == 0 { 600 } else { 50 };
            run(&mut line, &mut now, ms(500), ms(round));
            turns += usize::from(before != line.step);
        }
        assert!((2..=20).contains(&turns), "{turns} changes in ten minutes");
    }

    #[test]
    fn a_second_channel_is_only_for_lines_that_carry_it_with_ease() {
        let mut now = Instant::now();
        let mut line = Line::new(now);
        assert!(!line.takes_stereo(now), "nobody knows yet");
        run(&mut line, &mut now, ms(5000), ms(50));
        assert!(line.takes_stereo(now));
        // Late once, with the pictures: gone at once, and back after them.
        run(&mut line, &mut now, ms(1000), ms(700));
        assert!(!line.takes_stereo(now));
        let mut back = ms(0);
        while !line.takes_stereo(now) {
            run(&mut line, &mut now, ms(100), ms(50));
            back += ms(100);
        }
        assert!(line.step == 0 && back > PATIENCE && back < ms(30_000), "{back:?}");
        // A line that is good without and bad with it is left alone longer and longer.
        let mut times = 0;
        for _ in 0..600 {
            let (before, round) = (line.stereo, if line.stereo.is_some() { 700 } else { 50 });
            run(&mut line, &mut now, ms(1000), ms(round));
            times += usize::from(line.takes_stereo(now) && before.is_none());
        }
        assert!((2..=8).contains(&times), "{times} times in ten minutes");
    }

    #[test]
    fn close_ups_take_turns_fairly() {
        let mut now = Instant::now();
        let mut line = Line::new(now);
        line.step = 3;
        let mut had = [0; 4];
        for _ in 0..40 {
            for stream in 0..4 {
                had[stream as usize] += u32::from(line.wants_close_up(stream, ms(0), now));
            }
            now += ms(50);
        }
        assert_eq!(had, [10; 4]);
    }

    #[test]
    fn who_never_answers_still_gets_everything() {
        let start = Instant::now();
        let mut line = Line::new(start);
        assert!(line.ask(start).is_some());
        assert!(line.ask(start + ms(5000)).is_none());
        assert!((0..100).all(|_| line.takes_old_row(4096, start + ms(3000))));
        assert!(line.takes_pictures(start + ms(3000)) && line.wants_row(ms(0), start + ms(3000)));
        assert!(line.ask(start + ms(20_000)).is_some());
        assert!(!line.answered(b"nonsense", start) && !line.answered(&[], start));
    }
}
