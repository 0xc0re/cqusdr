//! One other place: the connection, how it goes, and its sound in step with ours.

use super::aside::{Aside, Task};
use crate::{
    elsewhere::{BETWEEN, End, Event, RETRY, Refusal, Sound, Tuning, list::Place, registry::Seat, words},
    lock,
};
use cq_dsp::{
    follow::{Fit, Follower, KEEP, Tracker},
    lineup::{Answer, BLOCK, Job, Line, RATE, WIDEST_HZ},
};
use cq_proto::{Mode, message::PlaceState};
use std::{
    collections::VecDeque,
    ops::Range,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const SECOND: f64 = RATE as f64;
/// Most of its sound that may wait for us. More of it would say nothing any more.
const MOST_WAITING: usize = 8 * RATE as usize;
/// If another receiver of the station has it, look again so often whether that is over.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// After it was tuned anew, what still comes is of the old tuning for this long, or for as
/// long as it is late if that is more.
const OLD_TUNING: Duration = Duration::from_secs(1);
/// It sends in lumps. Without any for longer than this, the line stands still.
const STALLED: Duration = Duration::from_millis(600);
/// How much of that lateness is forgotten in one block: 10 ms a second.
const FORGETS: f64 = 0.01 * BLOCK as f64;
/// Beyond this a line is another one: 40 ms.
const ANOTHER: f64 = 0.04 * SECOND;
/// How far it is behind is measured for this long at first, since sound comes in lumps, and
/// said anew only so often.
const MEASURES: Duration = Duration::from_millis(1500);
const SAYS: Duration = Duration::from_secs(5);

/// For a place that was picked on the map: it never comes back by itself.
const LOST: &str = "Connection lost. No automatic reconnect for a receiver picked on the map.";

/// Between the connection, which must never wait, and the thread that plays.
#[derive(Default)]
pub struct Post(Mutex<Waiting>);

#[derive(Default)]
struct Waiting {
    events: VecDeque<Event>,
    samples: usize,
    /// Sound that found no room.
    missing: usize,
}

impl Waiting {
    /// Gaps with nothing between them are one, however many a site makes.
    fn put(&mut self, event: Event) {
        if let (Some(Event::Gap(before)), Event::Gap(more)) = (self.events.back_mut(), &event) {
            *before = before.zip(*more).map(|(before, more)| before.saturating_add(more));
        } else {
            self.events.push_back(event);
        }
    }
}

impl Post {
    pub fn put(&self, event: Event) {
        let mut waiting = lock(&self.0);
        if let Event::Sound(sound) = &event {
            let count = sound.samples.len();
            if waiting.samples + count > MOST_WAITING {
                waiting.missing += count;
                return;
            }
            waiting.samples += count;
            if waiting.missing > 0 {
                let missing = std::mem::take(&mut waiting.missing) as f64 / SECOND;
                waiting.put(Event::Gap(Some(Duration::from_secs_f64(missing))));
            }
        }
        waiting.put(event);
    }

    fn take(&self) -> VecDeque<Event> {
        let mut waiting = lock(&self.0);
        waiting.samples = 0;
        std::mem::take(&mut waiting.events)
    }
}

/// How far the connection is.
enum Visit {
    None,
    /// Being asked. Events may come before the seat does.
    Asked,
    There(Seat),
}

/// What the searches told since its sound began or broke off.
#[derive(Clone, Copy, PartialEq)]
enum Searched {
    NoSpeech,
    Miss,
    /// One match. Another has to confirm it.
    Once,
}

/// In words, how it is lined up.
#[derive(Default)]
struct Synced {
    /// When that was said last, or since when it is lined up.
    at: Option<Instant>,
    /// The least that its sound was behind ours when it arrived, since then, in samples.
    behind: Option<f64>,
    said: Option<String>,
}

pub struct Other {
    pub site: Place,
    /// Different for each that ever was there.
    pub number: u64,
    visit: Visit,
    /// Which connection this is, counted from 1.
    visits: u32,
    post: Arc<Post>,
    /// What it was tuned to last, and the number of that.
    tuning: Tuning,
    tuned: u32,
    /// Since when it has sent sound of that tuning, less what was still on its way.
    fresh: Option<Instant>,
    state: PlaceState,
    why: Option<String>,
    /// When it may be asked again after it ended, by hand.
    free: Option<Instant>,
    /// When to connect again, or for the first time if it had to wait.
    again: Option<Instant>,
    /// Whether that is because the connection broke, and whether that happened before.
    lost: bool,
    retried: bool,

    sound: Follower,
    /// The first that is of any use, once there is one.
    first: Option<u64>,
    /// What comes next doesn't follow what came last.
    broken: bool,
    tracker: Tracker,
    /// The search that counts, and what came of the last ones.
    search: Option<Job>,
    searched: Searched,
    synced: Synced,
    fit: Fit,
    came: Option<Instant>,
    /// How many samples its newest sound is late, at the worst of late.
    late: f64,
    line: Option<Line>,
    /// Blocks lately that were wanted before they were here.
    pub starved: f64,
}

/// How far off its tuning may be. Nothing sounds higher or lower in AM.
fn tracker(mode: Mode) -> Tracker {
    Tracker::new(if matches!(mode, Mode::Am | Mode::Sam) { 0.0 } else { WIDEST_HZ })
}

impl Other {
    pub fn new(site: Place, number: u64, tuning: Tuning, aside: &Aside) -> Self {
        let mut this = Self {
            site,
            number,
            visit: Visit::None,
            visits: 0,
            post: Arc::default(),
            tuning,
            tuned: 0,
            fresh: None,
            state: PlaceState::Connecting,
            why: None,
            free: None,
            again: None,
            lost: false,
            retried: false,
            sound: Follower::new(KEEP),
            first: None,
            broken: true,
            tracker: tracker(tuning.mode),
            search: None,
            searched: Searched::NoSpeech,
            synced: Synced::default(),
            fit: Fit::Missing,
            came: None,
            late: 0.0,
            line: None,
            starved: 0.0,
        };
        this.connect(aside);
        this
    }

    // The connection

    fn connect(&mut self, aside: &Aside) {
        // What an earlier one still says is not for us.
        self.post = Arc::default();
        (self.visit, self.visits, self.again) = (Visit::Asked, self.visits + 1, None);
        (self.tuned, self.fresh, self.broken) = (0, None, true);
        let post = self.post.clone();
        let (place, visit, site, tuning) = (self.number, self.visits, self.site.clone(), self.tuning);
        aside.give(Task::Connect { place, visit, site, tuning, events: Box::new(move |event| post.put(event)) });
    }

    pub fn connected(&mut self, visit: u32, seat: Seat, aside: &Aside) {
        if visit != self.visits || !matches!(self.visit, Visit::Asked) {
            return aside.give(Task::LetGo(seat));
        }
        // The receiver may have been changed meanwhile.
        if self.tuned > 0 {
            seat.tune(self.tuned, self.tuning);
        }
        self.visit = Visit::There(seat);
    }

    pub fn hang_up(&mut self, aside: &Aside) {
        if let Visit::There(seat) = std::mem::replace(&mut self.visit, Visit::None) {
            aside.give(Task::LetGo(seat));
        }
    }

    /// The owner never wants to use it from now on. One that is over already keeps its reason.
    pub fn shut(&mut self, aside: &Aside) {
        if self.is_done() {
            return;
        }
        self.hang_up(aside);
        // Nothing that it still says is for us, nor a connection that is just being made.
        self.post = Arc::default();
        (self.visit, self.again, self.lost, self.free) = (Visit::None, None, false, None);
        (self.state, self.why) = (End::Never.state(), Some(End::Never.why(self.tuning.freq_hz)));
    }

    /// It goes by this id and name from now on. Once it is only picked on the map, it doesn't
    /// come back by itself, whatever was planned before.
    pub fn is_now(&mut self, site: Place) {
        self.site = site;
        if self.site.is_picked() && self.again.take().is_some() {
            if std::mem::take(&mut self.lost) {
                (self.state, self.why) = (End::Lost.state(), Some(LOST.into()));
            } else {
                self.state = PlaceState::Refused;
            }
        }
    }

    /// Whether it is time to connect again.
    pub fn look_at_the_clock(&mut self, now: Instant, aside: &Aside) {
        if self.again.is_some_and(|at| now >= at) {
            self.retried |= self.lost;
            // One that is in use is looked at every other second.
            if self.why.is_none() {
                self.state = PlaceState::Connecting;
            }
            self.connect(aside);
        }
    }

    /// Whether nothing comes from it any more, unless the listener asks again.
    pub fn is_done(&self) -> bool {
        matches!(self.visit, Visit::None) && self.again.is_none()
    }

    #[cfg(test)]
    pub fn pass(&mut self, time: Duration) {
        self.again = self.again.map(|at| at - time);
        self.free = self.free.map(|at| at - time);
    }

    /// Tune it to where our receiver is now.
    pub fn tune(&mut self, tuning: Tuning) {
        let other_mode = tuning.mode != self.tuning.mode;
        self.tuning = tuning;
        if other_mode {
            // Above and below change places between the side bands, and AM has neither.
            self.tracker = tracker(tuning.mode);
            self.broken = true;
        } else {
            self.tracker.jumped(false);
        }
        self.unsynced();
        (self.first, self.fresh) = (None, None);
        if !matches!(self.visit, Visit::None) {
            self.tuned += 1;
        }
        if let Visit::There(seat) = &self.visit {
            seat.tune(self.tuned, tuning);
        }
    }

    // What comes from it

    /// Take in all that came. `newest` is our newest sample now, and the one that our radio
    /// is at. True if what it sends
    /// has a break, and what was known of its sound is worth less.
    pub fn listen(&mut self, newest: (u64, u64), now: Instant, aside: &Aside) -> bool {
        let (mut broke, picked) = (false, self.site.is_picked());
        for event in self.post.take() {
            match event {
                Event::Range(_) => {}
                Event::Sound(sound) => broke |= self.hear(&sound, newest, now),
                Event::Gap(missing) => {
                    if let Some(missing) = missing {
                        self.sound.skip((missing.as_secs_f64() * SECOND) as u64);
                    }
                    self.tracker.jumped(false);
                    self.unsynced();
                    self.broken = true;
                    broke = true;
                }
                Event::Refused(refusal) => {
                    self.hang_up(aside);
                    let rest = refusal.rest();
                    (self.state, self.why) = (refusal.state(), Some(refusal.why(self.site.kind)));
                    self.free = (!rest.is_zero()).then(|| now + rest);
                    if let Refusal::TooSoon(left) = refusal {
                        (self.why, self.free) = (None, Some(now + left));
                        if left > BETWEEN {
                            self.state = PlaceState::Refused;
                        }
                    }
                    if picked && self.state == PlaceState::Waiting {
                        self.state = PlaceState::Refused;
                    }
                    self.again = match refusal {
                        // Each connection to it begins with a press.
                        _ if picked => None,
                        Refusal::InUse => Some(now + LOOK_AGAIN),
                        // Whoever asks again after a long time does it by hand.
                        Refusal::TooSoon(left) if left <= BETWEEN => Some(now + left),
                        _ => None,
                    };
                    self.lost &= self.again.is_some();
                }
                Event::Ended(end) => {
                    self.hang_up(aside);
                    (self.state, self.why) = (end.state(), Some(end.why(self.tuning.freq_hz)));
                    // On another band, or on the list "Never use", when to ask again is not the question.
                    self.free = (!matches!(end, End::OtherBand(_) | End::Never)).then(|| now + end.rest());
                    self.lost = end.may_retry() && !self.retried && !picked;
                    if picked && end == End::Lost {
                        self.why = Some(LOST.into());
                    }
                    if self.lost {
                        self.why = None;
                        (self.state, self.again) = (PlaceState::Waiting, Some(now + RETRY));
                    }
                }
            }
        }
        broke
    }

    fn hear(&mut self, sound: &Sound, (newest, on_air): (u64, u64), now: Instant) -> bool {
        let count = sound.samples.len() as u64;
        if sound.tuned != self.tuned {
            self.sound.skip(count);
            return false;
        }
        let old = if self.tuned == 0 { Duration::ZERO } else { OLD_TUNING.max(self.is_late()) };
        if now < *self.fresh.get_or_insert(now + old) {
            self.sound.skip(count);
            return false;
        }
        (self.state, self.why, self.free, self.lost) = (PlaceState::Ready, None, None, false);
        self.came = Some(now);
        self.first.get_or_insert(self.sound.kept().end);
        self.sound.push(&sound.samples);
        // Which of ours was the newest when it arrived.
        let waited = now.saturating_duration_since(sound.arrived).as_secs_f64() * SECOND;
        let guess = Line {
            ours: newest.saturating_sub(waited as u64),
            theirs: self.sound.kept().end as f64,
            tuning_hz: 0.0,
            drift: 0.0,
        };
        let broke = std::mem::take(&mut self.broken);
        // The first may have been held up on its way, and nothing comes too soon.
        let sooner = self.tracker.fit() == Fit::Guessed
            && self.tracker.line().is_some_and(|line| guess.theirs > line.theirs_at(guess.ours) + ANOTHER);
        if broke {
            self.tracker.jumped(false);
            self.unsynced();
        }
        if self.tracker.fit() >= Fit::Rough
            && let Some(line) = self.tracker.line()
        {
            let behind = line.theirs_at(on_air) - waited - guess.theirs;
            self.synced.behind = Some(self.synced.behind.map_or(behind, |least| least.min(behind)));
        }
        if broke || sooner {
            self.tracker.guess(guess);
        }
        broke
    }

    // Lining up

    fn range(&self) -> Range<u64> {
        let kept = self.sound.kept();
        kept.start.max(self.first.unwrap_or(kept.end)).min(kept.end)..kept.end
    }

    /// Has to be called with every block. The search that is due, if any.
    pub fn job(&mut self, ours: Range<u64>) -> Option<(Job, Vec<f32>)> {
        self.first?;
        let newest = ours.end;
        let job = self.tracker.job(ours, self.range());
        self.measure(newest);
        let job = job?;
        self.search = Some(job.clone());
        let mut theirs = Vec::new();
        if !self.sound.copy(job.theirs.clone(), &mut theirs) {
            self.answer(&job, Answer::NoSpeech);
            return None;
        }
        Some((job, theirs))
    }

    pub fn answer(&mut self, job: &Job, answer: Answer) {
        self.tracker.answer(job, answer);
        // One from before a break says nothing any more.
        if self.search.take_if(|search| search == job).is_none() {
            return;
        }
        self.searched = match answer {
            Answer::Found(_) => Searched::Once,
            Answer::Miss => Searched::Miss,
            // A pause after a match changes nothing.
            Answer::NoSpeech if self.searched == Searched::Once => Searched::Once,
            Answer::NoSpeech => Searched::NoSpeech,
        };
    }

    fn unsynced(&mut self) {
        (self.search, self.searched, self.synced) = (None, Searched::NoSpeech, Synced::default());
    }

    /// Say anew how it is lined up, if it is time to. Has to be called now and then.
    pub fn say_synced(&mut self, now: Instant) {
        if self.state() != PlaceState::Ready {
            self.synced = Synced::default();
            return;
        }
        let since = now.saturating_duration_since(*self.synced.at.get_or_insert(now));
        if since < if self.synced.said.is_none() { MEASURES } else { SAYS } {
            return;
        }
        let Some(line) = self.tracker.line() else { return };
        // Without any sound since, what was measured last is still the best.
        let Some(behind) = self.synced.behind.take() else { return };
        let ms = (behind / SECOND * 100.0).round() as i64 * 10;
        let side = if ms < 0 { "ahead of" } else { "behind" };
        let mut words = format!("{} ms {side} ours", words::thousands(ms.unsigned_abs() as u32));
        // Nothing sounds higher or lower in AM.
        if !matches!(self.tuning.mode, Mode::Am | Mode::Sam) {
            words += &format!(", tuned {:.0} Hz off", line.tuning_hz.abs());
        }
        let said = if self.lined_up() == Fit::Close {
            format!("Synced: {words}.")
        } else {
            format!("Sync uncertain, blending paused: about {words}.")
        };
        (self.synced.said, self.synced.at) = (Some(said), Some(now));
    }

    /// Something is missing in ours.
    pub fn ours_jumped(&mut self) {
        self.tracker.jumped(false);
        self.unsynced();
    }

    /// How late its newest sound is.
    fn measure(&mut self, newest: u64) {
        let Some(line) = self.tracker.line() else { return };
        let there = |line: &Line| line.theirs_at(newest);
        let another = self.line.is_none_or(|before| (there(&before) - there(&line)).abs() > ANOTHER);
        self.line = Some(line);
        let late = there(&line) - self.sound.kept().end as f64;
        if another {
            self.late = late;
        } else if self.came.is_some_and(|came| came.elapsed() < STALLED) {
            self.late = late.max(self.late - FORGETS);
        }
    }

    pub fn is_late(&self) -> Duration {
        Duration::from_secs_f64((self.late / SECOND).clamp(0.0, 4.5))
    }

    /// How well it is lined up, whether or not there is sound of it now.
    pub fn lined_up(&self) -> Fit {
        if self.first.is_some() { self.tracker.fit() } else { Fit::Missing }
    }

    /// Whether there is or soon will be sound from it that can be played.
    pub fn sounds(&self) -> bool {
        self.first.is_some() && matches!(self.visit, Visit::There(_) | Visit::Asked)
    }

    /// Whether to go on playing late because of it: it sends, what it sent isn't played
    /// yet, or it may come back in a moment.
    pub fn is_worth_waiting_for(&self, at: u64) -> bool {
        self.sounds() || self.lost || self.first.is_some() && self.holds(at)
    }

    fn holds(&self, at: u64) -> bool {
        self.tracker.line().is_some_and(|line| line.theirs_at(at) < self.sound.kept().end as f64)
    }

    /// Its sound for the moment of ours that begins with `at`.
    pub fn read(&mut self, at: u64, out: &mut [f32; BLOCK]) -> Fit {
        out.fill(0.0);
        let line = self.tracker.line();
        let (Some(line), Some(first)) = (line, self.first) else {
            self.fit = Fit::Missing;
            return Fit::Missing;
        };
        let fit = self.tracker.fit();
        self.sound.follow(line, fit == Fit::Close && self.fit == Fit::Close);
        let whole = self.sound.read(at, out);
        let end = line.theirs_at(at + BLOCK as u64) + Follower::AHEAD as f64;
        let too_soon = self.sounds() && end > self.sound.kept().end as f64;
        self.starved = 0.995 * self.starved + f64::from(u8::from(too_soon));
        self.fit = if whole && line.theirs_at(at) >= first as f64 { fit } else { Fit::Missing };
        self.fit
    }

    /// What the last block had.
    pub fn fit(&self) -> Fit {
        self.fit
    }

    // In words

    pub fn state(&self) -> PlaceState {
        match self.state {
            PlaceState::Ready if self.lined_up() < Fit::Rough => PlaceState::LiningUp,
            state => state,
        }
    }

    pub fn why(&self, now: Instant) -> Option<String> {
        let left = |at: Instant| at.checked_duration_since(now).filter(|left| !left.is_zero()).map(words::time);
        match (self.state(), &self.why) {
            (PlaceState::Ready, _) => self.synced.said.clone(),
            (PlaceState::LiningUp, _) => Some(
                match self.searched {
                    Searched::NoSpeech => "Syncing: waiting for speech that both receivers hear.",
                    Searched::Miss => "Syncing: speech heard, no match with ours yet.",
                    Searched::Once => "Syncing: one match found, waiting for a second to confirm it.",
                }
                .into(),
            ),
            (PlaceState::Waiting, None) => {
                let left = self.again.and_then(left).unwrap_or_else(|| words::time(Duration::ZERO));
                Some(if self.lost {
                    format!("Connection lost. Reconnecting in {left}, one attempt.")
                } else {
                    format!("Reconnect hold-off: {left}. Quick reconnects can get this station banned there.")
                })
            }
            (PlaceState::Refused, None) => Some(match self.free.and_then(left) {
                Some(left) => format!("Reconnect hold-off: {left} left. Then turn it on again."),
                None => "Reconnect hold-off is over. Turn it on again.".into(),
            }),
            (_, Some(why)) => Some(match self.free.map(left) {
                Some(Some(left)) => format!("{why} Next attempt possible in {left}."),
                Some(None) => format!("{why} Next attempt possible now."),
                None => why.clone(),
            }),
            (_, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elsewhere::Heard;

    fn sound(count: usize) -> Event {
        Event::Sound(Sound { samples: vec![0.1; count], arrived: Instant::now(), heard: Heard::Unknown, tuned: 0 })
    }

    #[test]
    fn whoever_is_behind_loses_sound_and_nothing_else() {
        let post = Post::default();
        for _ in 0..20 {
            post.put(sound(RATE as usize));
        }
        post.put(Event::Gap(None));
        assert_eq!(post.take().len(), 9, "8 s of sound and the gap");
        post.put(sound(10));
        post.put(sound(10));
        let events = post.take();
        assert_eq!((events.len(), &events[0]), (3, &Event::Gap(Some(Duration::from_secs(12)))));
        assert!(post.take().is_empty());
        // Many gaps are one, and with one of unknown length nothing is known of it.
        (0..5).for_each(|_| post.put(Event::Gap(Some(Duration::from_secs(29)))));
        assert_eq!(post.take(), [Event::Gap(Some(Duration::from_secs(145)))]);
        let second = Some(Duration::from_secs(1));
        [second, None, second].into_iter().for_each(|gap| post.put(Event::Gap(gap)));
        assert_eq!(post.take(), [Event::Gap(None)]);
    }
}
