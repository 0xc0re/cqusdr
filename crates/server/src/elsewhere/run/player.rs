//! The thread that plays one receiver from several places.

use super::{
    Ask, CRASHED, Wish,
    aside::{Aside, Crashed, Done, Task},
    mix::{Mix, Others},
    other::Other,
    ours::{Came, Ours},
    stage::Stage,
};
use crate::{
    elsewhere::{ASKS_BEFORE, LONGEST, STILL, Tuning, guests, registry::Registry},
    limits::Who,
    parts::{Dsp, Radio},
};
use cq_dsp::{blend::Way, follow::Fit};
use cq_proto::{
    RxSpec, ServerMsg,
    message::{OURS, PlaceNow, PlaceState, Play},
};
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use tokio::runtime::Handle;

const SILENT: &str = "No samples from our own radio for 10 s. Other places disconnected.";
const TOO_SLOW: &str = "CPU overloaded: ours is still behind the radio after 30 s. Other places disconnected.";
const MOVED: &str = "Our own radio was tuned to another band. Other places disconnected.";
const NARROW: &str = "The line to this page is too slow for two channels. Playing the clearest one.";
/// Between two messages about how it goes.
const TELLS: Duration = Duration::from_millis(500);
/// A new line has to show first that it is good enough for two channels.
const LINE_SHOWS: Duration = Duration::from_secs(8);
/// If this falls further behind the radio, it goes on from now.
const TOO_SLOW_S: f64 = 1.5;
/// Longest to work through the history until ours is of now again.
const CATCHES_UP: Duration = Duration::from_secs(30);
/// Longest without anything from our radio. Nobody hears the others then.
const LONGEST_SILENCE: Duration = Duration::from_secs(10);
/// How long the page goes on showing why no place is left, before it ends.
const SHOWS_WHY: Duration = Duration::from_secs(60);
/// How much clearer another place has to be to take the right side, in dB.
const CLEARER_DB: f32 = 6.0;

pub struct Player {
    radio: Arc<dyn Radio>,
    dsp: Arc<dyn Dsp>,
    stage: Arc<Stage>,
    aside: Aside,
    wish: Wish,
    spec: RxSpec,
    tuning: Tuning,
    /// When the receiver will have been still for long enough to tune the others.
    tunes_at: Option<Instant>,
    ours: Ours,
    /// Whether ours is of now, after its beginning was read from the history.
    is_now: bool,
    /// When it was last begun like that, and when our radio last sent anything.
    opened: Instant,
    came: Instant,
    others: Others,
    last_number: u64,
    /// While the listener hears this and not the live sound.
    mix: Option<Mix>,
    /// Which one is on the right.
    right: Option<usize>,
    began: Instant,
    is_guest: bool,
    /// Since when it goes on without a word from the listener.
    heard_of: Instant,
    /// Since when no place is left that is heard or will be asked again.
    alone: Option<Instant>,
    said: Option<(Instant, ServerMsg)>,
}

/// The error is why it ended, for the listener.
type Going<T = ()> = Result<T, String>;

impl Player {
    pub fn new(
        radio: Arc<dyn Radio>,
        dsp: Arc<dyn Dsp>,
        registry: Arc<Registry>,
        (runtime, by): (Handle, Who),
        stage: Arc<Stage>,
        (spec, tuning): (RxSpec, Tuning),
        wish: Wish,
    ) -> Going<Self> {
        let aside = Aside::start(registry, runtime, stage.clone(), by).map_err(|e| {
            tracing::error!("cannot start what lines up places: {e}");
            CRASHED.to_string()
        })?;
        let (now, ours) = (Instant::now(), Ours::open(&radio, &*dsp, &tuning));
        let nobody = Wish { places: Vec::new(), ..wish.clone() };
        let mut this = Self {
            radio,
            dsp,
            stage,
            aside,
            wish: nobody,
            spec,
            tuning,
            tunes_at: None,
            ours,
            is_now: false,
            opened: now,
            came: now,
            others: Others::default(),
            last_number: 0,
            mix: None,
            right: None,
            began: now,
            is_guest: by != Who::Owner,
            heard_of: now,
            alone: None,
            said: None,
        };
        this.wish_for(wish);
        Ok(this)
    }

    pub fn run(mut self, asked: &mpsc::Receiver<Ask>) -> Going {
        while !self.stage.is_over() {
            while let Ok(ask) = asked.try_recv() {
                self.obey(ask);
            }
            let came = self.ours.read();
            let now = Instant::now();
            if !matches!(came, Came::Nothing) {
                self.came = now;
            } else if now >= self.came + LONGEST_SILENCE {
                return Err(SILENT.into());
            }
            match came {
                Came::Sound { jumped: true } => {
                    self.others.iter_mut().flatten().for_each(Other::ours_jumped);
                    if let Some(mix) = &mut self.mix {
                        mix.reset(0);
                    }
                }
                Came::Sound { jumped: false } | Came::Nothing => {}
                Came::Moved => return Err(MOVED.into()),
            }
            if now >= self.ends_at() {
                return Err(self.time_is_up());
            }
            if !self.has_caught_up() {
                if now >= self.opened + CATCHES_UP {
                    return Err(TOO_SLOW.into());
                }
                self.tell(now);
                continue;
            }
            if self.tunes_at.is_some_and(|at| now >= at) {
                self.tune();
                continue;
            }
            self.mind_the_others(now)?;
            // Until it is tuned, whatever comes is from where it was.
            if self.tunes_at.is_none() {
                self.play();
            }
            self.look_who_is_left(now)?;
            self.tell(now);
        }
        Ok(())
    }

    /// How long it goes on without a word from the listener.
    fn longest(&self) -> Duration {
        if self.is_guest { guests::LONGEST } else { LONGEST }
    }

    /// A visitor's ends some time whatever they say: others want to hear something, too.
    fn ends_at(&self) -> Instant {
        let unasked = self.heard_of + self.longest();
        if self.is_guest { unasked.min(self.began + guests::LONGEST_IN_ALL) } else { unasked }
    }

    fn time_is_up(&self) -> String {
        let (answer, all) = (self.longest().as_secs() / 60, guests::LONGEST_IN_ALL.as_secs() / 60);
        if self.is_guest && self.began + guests::LONGEST_IN_ALL <= self.heard_of + guests::LONGEST {
            return format!("Visitors can listen from elsewhere for {all} min at a time. Other places disconnected.");
        }
        format!("No answer to “Still listening?” within {answer} min. Other places disconnected.")
    }

    fn has_caught_up(&mut self) -> bool {
        let behind = self.ours.behind_s();
        if self.is_now && behind > TOO_SLOW_S {
            tracing::warn!("too slow to listen from elsewhere: skipped {behind:.1} s");
            self.open_ours();
        }
        self.is_now |= behind < 0.06;
        self.is_now
    }

    fn open_ours(&mut self) {
        self.ours = Ours::open(&self.radio, &*self.dsp, &self.tuning);
        (self.is_now, self.opened) = (false, Instant::now());
    }

    // What the listener asks for

    fn obey(&mut self, ask: Ask) {
        match ask {
            Ask::Wish(wish) => self.wish_for(wish),
            Ask::Shut(places) => {
                for other in self.others.iter_mut().flatten() {
                    if places.iter().any(|p| p.is_same_site(&other.site)) {
                        other.shut(&self.aside);
                    }
                }
            }
            Ask::StillHere => self.heard_of = Instant::now(),
            #[cfg(test)]
            Ask::Pass(time) => {
                self.heard_of -= time;
                self.began -= time;
                self.opened -= time;
                self.alone = self.alone.map(|since| since - time);
                self.others.iter_mut().flatten().for_each(|o| o.pass(time));
            }
            Ask::Change(spec) => {
                self.spec = spec;
                match Tuning::of(&spec) {
                    Some(tuning) if tuning == self.tuning && self.tunes_at.is_none() => {
                        if let Some(mix) = &mut self.mix {
                            mix.set_spec(&spec);
                        }
                    }
                    // While it is being tuned, the live sound follows at once.
                    _ => {
                        self.stop();
                        self.tunes_at = Some(Instant::now() + STILL);
                    }
                }
            }
        }
    }

    fn wish_for(&mut self, wish: Wish) {
        let mut left_one = false;
        for slot in &mut self.others {
            if let Some(mut gone) = slot.take_if(|o| !wish.places.iter().any(|p| p.is_same_site(&o.site))) {
                gone.hang_up(&self.aside);
                left_one = true;
            }
        }
        for place in &wish.places {
            if let Some(there) = self.others.iter_mut().flatten().find(|o| place.is_same_site(&o.site)) {
                // It may be called something else now.
                there.is_now(place.clone());
            } else if let Some(n) = self.others.iter().position(Option::is_none) {
                self.alone = None;
                self.last_number += 1;
                self.others[n] = Some(Other::new(place.clone(), self.last_number, self.tuning, &self.aside));
                if let Some(mix) = &mut self.mix {
                    mix.reset(n + 1);
                }
            }
        }
        if left_one && self.mix.as_ref().is_some_and(|mix| mix.is_later_than_needed(&self.others)) {
            // The next one is only as late as those that stay need it.
            self.stop();
        }
        self.wish = wish;
        self.said = None;
    }

    /// The receiver has been still for a while: all others go where it is now.
    fn tune(&mut self) {
        self.tunes_at = None;
        let Some(tuning) = Tuning::of(&self.spec) else { return };
        self.tuning = tuning;
        self.open_ours();
        for other in self.others.iter_mut().flatten() {
            other.tune(tuning);
        }
    }

    // The others

    fn mind_the_others(&mut self, now: Instant) -> Going {
        while let Some(done) = self.aside.take().map_err(|Crashed| CRASHED.to_string())? {
            let mut others = self.others.iter_mut().flatten();
            match done {
                Done::Searched { place, job, answer } => {
                    if let Some(other) = others.find(|o| o.number == place) {
                        other.answer(&job, answer);
                    }
                }
                Done::Connected { place, visit, seat } => match others.find(|o| o.number == place) {
                    Some(other) => other.connected(visit, seat, &self.aside),
                    None => self.aside.give(Task::LetGo(seat)),
                },
            }
        }
        let (range, on_air) = (self.ours.range(), self.ours.on_air(now));
        for (n, other) in self.others.iter_mut().enumerate() {
            let Some(other) = other else { continue };
            other.look_at_the_clock(now, &self.aside);
            if other.listen((range.end, on_air), now, &self.aside)
                && let Some(mix) = &mut self.mix
            {
                mix.reset(n + 1);
            }
            other.say_synced(now);
            if let Some((job, theirs)) = other.job(range.clone()) {
                let mut ours = Vec::new();
                let window = job.ours..job.ours + cq_dsp::lineup::WINDOW as u64;
                // Without all of it the search says that nobody spoke.
                self.ours.copy(window, &mut ours);
                self.aside.give(Task::Search { place: other.number, job, ours, theirs });
            }
        }
        Ok(())
    }

    /// With nobody left, ours is played live, and going on here is for nothing.
    fn look_who_is_left(&mut self, now: Instant) -> Going {
        if self.mix.is_some() || !self.others.iter().flatten().all(Other::is_done) {
            self.alone = None;
            return Ok(());
        }
        if now < *self.alone.get_or_insert(now) + SHOWS_WHY {
            return Ok(());
        }
        let why = |other: &Other| Some(format!("{}: {}", other.site.name, other.why(now)?));
        Err(self.others.iter().flatten().filter_map(why).collect::<Vec<_>>().join(" "))
    }

    // Playing

    fn play(&mut self) {
        let two = self.stage.takes_two();
        self.choose_right();
        let (wish, right) = (&self.wish, self.right);
        let way = |others: &Others| way(wish, others, right, two);
        if self.mix.is_none() {
            if !can_begin(wish, &self.others, two) {
                return;
            }
            self.mix = Mix::begin(&self.spec, &*self.dsp, &self.ours, &mut self.others, &way);
        }
        let Some(mix) = &mut self.mix else { return };
        self.stage.hold();
        let at = mix.at();
        if !self.others.iter().flatten().any(|o| o.is_worth_waiting_for(at)) {
            return self.stop();
        }
        mix.play(&self.ours, &mut self.others, &way, &self.stage);
    }

    /// The live sound again.
    fn stop(&mut self) {
        self.mix = None;
        self.stage.release();
    }

    /// The clearest is on the right, but they don't take turns.
    fn choose_right(&mut self) {
        let db = |n: usize| self.mix.as_ref().and_then(|m| m.mixed.as_ref()?.clear_db[n + 1]);
        let sounds = |n: usize| {
            self.others[n].as_ref().is_some_and(|o| o.fit() > Fit::Missing || self.mix.is_none() && o.sounds())
        };
        let better = |n: usize, than: usize| matches!((db(n), db(than)), (Some(a), Some(b)) if a > b + CLEARER_DB);
        let on = self.right.filter(|&on| sounds(on));
        let all = (0..self.others.len()).filter(|&n| sounds(n));
        self.right = all.fold(on, |on, n| match on {
            Some(on) if !better(n, on) => Some(on),
            _ => Some(n),
        });
    }

    // Telling

    fn tell(&mut self, now: Instant) {
        if self.said.as_ref().is_some_and(|(at, _)| now < *at + TELLS) {
            return;
        }
        let message = self.describe(now);
        if self.said.as_ref().is_none_or(|(_, said)| *said != message) {
            self.stage.tell(message.clone());
            self.said = Some((now, message));
        }
    }

    fn describe(&self, now: Instant) -> ServerMsg {
        let mixed = self.mix.as_ref().and_then(|m| m.mixed.as_ref());
        // Rounded, so that it is only told when it matters.
        let clear_db = |n: usize| mixed.and_then(|m| m.clear_db[n]).map(f32::round);
        let share = |n: usize| mixed.map(|m| (m.shares[n] * 20.0).round() / 20.0);
        let ours = PlaceNow {
            id: OURS.into(),
            name: "Ours".into(),
            state: PlaceState::Ready,
            why: None,
            clear_db: clear_db(0),
            share: share(0).unwrap_or(1.0),
        };
        let theirs = self.wish.places.iter().filter_map(|place| {
            let (n, other) = self
                .others
                .iter()
                .enumerate()
                .find_map(|(n, o)| Some((n + 1, o.as_ref().filter(|o| place.is_same_site(&o.site))?)))?;
            Some(PlaceNow {
                id: place.id.clone(),
                name: place.name.clone(),
                state: other.state(),
                why: other.why(now),
                clear_db: clear_db(n),
                share: share(n).unwrap_or(0.0),
            })
        });
        let narrow = self.wish.play == Play::Beside
            && self.wish.only.is_none()
            && self.mix.is_some()
            && now > self.began + LINE_SHOWS
            && !self.stage.takes_two();
        let left = self.ends_at().saturating_duration_since(now);
        ServerMsg::Elsewhere {
            id: self.stage.rx,
            play: Some(self.wish.play),
            only: self.wish.only.clone(),
            why: narrow.then(|| NARROW.into()),
            late_ms: self.mix.as_ref().map_or(0, |m| (m.late_s() * 10.0).round() as u32 * 100),
            ends_in_s: (left <= ASKS_BEFORE && self.alone.is_none())
                .then(|| (left.as_secs() as u32).next_multiple_of(15)),
            places: std::iter::once(ours).chain(theirs).collect(),
        }
    }
}

/// Whether there is more to hear than the live sound.
fn can_begin(wish: &Wish, others: &Others, two: bool) -> bool {
    let mut there = others.iter().flatten().filter(|o| o.sounds());
    match &wish.only {
        Some(only) if only == OURS => false,
        Some(only) => there.any(|o| o.site.id == *only),
        None if wish.play == Play::Beside && two => there.next().is_some(),
        None => there.any(|o| o.lined_up() >= Fit::Rough),
    }
}

/// What to make of the next block. Ours is heard whenever something else can't be.
fn way(wish: &Wish, others: &Others, right: Option<usize>, two: bool) -> Way {
    let sounds = |n: &usize| others[*n].as_ref().is_some_and(|o| o.fit() > Fit::Missing);
    if let Some(only) = &wish.only {
        let place = others.iter().position(|o| o.as_ref().is_some_and(|o| o.site.id == *only));
        return Way::Only(place.filter(sounds).map_or(0, |n| n + 1));
    }
    match wish.play {
        Play::Beside if two => right.filter(sounds).map_or(Way::Only(0), |n| Way::Beside(n + 1)),
        Play::Beside | Play::Best => Way::Best,
        Play::Blend => Way::Blend,
    }
}
