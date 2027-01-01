//! Visitors asking to change the band of a radio that others listen to. Only
//! rules here, no clocks or sockets.

use crate::address;
use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    time::{Duration, Instant},
};

pub type ListenerId = u64;

pub const ANSWER_TIME: Duration = Duration::from_secs(10);
pub const BETWEEN_CHANGES: Duration = Duration::from_secs(120);
/// After a no, the same address can't nag everyone again right away.
pub const AFTER_REFUSAL: Duration = Duration::from_secs(60);
/// And everyone gets a moment of peace, whoever asks next.
pub const BETWEEN_QUESTIONS: Duration = Duration::from_secs(20);
/// Where visitors change the band without asking, or are alone, so that nobody can keep the radio busy moving.
pub const BETWEEN_FREE_CHANGES: Duration = Duration::from_secs(10);
/// The owner's choice stands at least this long while several listen.
pub const OWNERS_CHOICE: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Voter {
    id: ListenerId,
    home: IpAddr,
}

impl Voter {
    pub fn new(id: ListenerId, address: IpAddr) -> Self {
        Self { id, home: address::home(address) }
    }
}

/// One home gets one vote, however many tabs it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Ballot {
    Home(IpAddr),
    Tab(ListenerId),
}

#[derive(Debug)]
struct Ask {
    id: u32,
    band: String,
    asker: Voter,
    ends: Instant,
    /// Whether anyone at another address is listening. If not, the asker's
    /// other tabs decide.
    by_address: bool,
    voters: HashSet<Ballot>,
    answers: HashMap<Ballot, bool>,
}

#[derive(Debug, Default)]
pub struct Votes {
    last_id: u32,
    ask: Option<Ask>,
    last_change: Option<Instant>,
    owner_moved: Option<Instant>,
    /// Who was refused and when, oldest first. Kept only for as long as it matters.
    refusals: Vec<(IpAddr, Instant)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    /// Nobody else is listening.
    MoveNow,
    Wait {
        ask: u32,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Verdict {
    pub ask: u32,
    pub asker: ListenerId,
    pub band: String,
    pub moved: bool,
    pub yes: u32,
    pub no: u32,
}

impl Votes {
    /// For one of several radios. The numbers of their questions never meet.
    pub fn of_radio(number: u64) -> Self {
        Self { last_id: (number as u32).wrapping_mul(1 << 20), ..Self::default() }
    }

    pub fn ask(&mut self, now: Instant, asker: Voter, band: &str, listening: &[Voter]) -> Result<Asked, String> {
        if self.ask.is_some() {
            return Err("Someone else is asking right now. Try again in a few seconds.".into());
        }
        let others: Vec<_> = listening.iter().filter(|v| v.id != asker.id).collect();
        // Whoever is alone disturbs nobody, so neither the last change nor the owner's choice holds them.
        if others.is_empty() {
            self.change(now)?;
            return Ok(Asked::MoveNow);
        }
        if let Some(wait) = remaining(self.last_change, BETWEEN_CHANGES, now) {
            return Err(format!("The band changed a moment ago. You can ask again in {wait} seconds."));
        }
        if let Some(wait) = remaining(self.owner_moved, OWNERS_CHOICE, now) {
            let minutes = wait.div_ceil(60);
            return Err(format!("The owner chose this band. You can ask for another in {minutes} minutes."));
        }
        self.tidy(now);
        let mine = self.refusals.iter().find(|(home, _)| *home == asker.home).map(|(_, at)| *at);
        if let Some(wait) = remaining(mine, AFTER_REFUSAL, now) {
            return Err(format!("The others said no. You can ask again in {wait} seconds."));
        }
        let last = self.refusals.last().map(|(_, at)| *at);
        if let Some(wait) = remaining(last, BETWEEN_QUESTIONS, now) {
            return Err(format!("The others just said no to a change. You can ask in {wait} seconds."));
        }
        let by_address = others.iter().any(|v| v.home != asker.home);
        let mut ask = Ask {
            id: self.last_id.wrapping_add(1),
            band: band.into(),
            asker,
            ends: now + ANSWER_TIME,
            by_address,
            voters: HashSet::new(),
            answers: HashMap::new(),
        };
        ask.voters = others.iter().filter_map(|v| ask.ballot(**v)).collect();
        self.last_id = ask.id;
        self.ask = Some(ask);
        Ok(Asked::Wait { ask: self.last_id })
    }

    /// Called now and then: forget who was refused longer ago than it matters.
    pub fn tidy(&mut self, now: Instant) {
        self.refusals.retain(|(_, at)| remaining(Some(*at), AFTER_REFUSAL, now).is_some());
    }

    /// How many homes that were refused are remembered.
    #[cfg(test)]
    pub fn refused(&self) -> usize {
        self.refusals.len()
    }

    /// Why this asker may not bother anybody now, whichever radio they are on.
    pub fn bars(&self, now: Instant, asker: Voter) -> Option<String> {
        if self.ask.as_ref().is_some_and(|a| a.asker.home == asker.home) {
            return Some("You are asking for a band already. Wait for the answer.".into());
        }
        let refused = self.refusals.iter().rev().find(|(home, _)| *home == asker.home).map(|(_, at)| *at);
        let wait = remaining(refused, AFTER_REFUSAL, now)?;
        Some(format!("The others said no. You can ask again in {wait} seconds."))
    }

    /// The radio is going away, and an open question with it.
    pub fn withdraw(&mut self) -> Option<Verdict> {
        let ask = self.ask.take()?;
        let (yes, no) = ask.count();
        Some(Verdict { ask: ask.id, asker: ask.asker.id, band: ask.band, moved: false, yes, no })
    }

    /// It was agreed to move, but there is no need to any more.
    pub fn stayed(&mut self) {
        self.last_change = None;
    }

    /// A visitor changes the band without asking anyone. This settles an open question, too.
    pub fn change(&mut self, now: Instant) -> Result<Option<Verdict>, String> {
        if let Some(wait) = remaining(self.last_change, BETWEEN_FREE_CHANGES, now) {
            return Err(format!("The band changed a moment ago. Try again in {wait} seconds."));
        }
        let verdict = self.overrule(now);
        self.owner_moved = None;
        self.last_change = Some(now);
        Ok(verdict)
    }

    /// Answers from people who weren't asked, or about an old question, do nothing.
    pub fn answer(&mut self, now: Instant, who: Voter, ask: u32, yes: bool) -> Option<Verdict> {
        let current = self.ask.as_mut().filter(|a| a.id == ask)?;
        let ballot = current.ballot(who).filter(|b| current.voters.contains(b))?;
        current.answers.insert(ballot, yes);
        let (for_it, against) = current.count();
        let half = current.voters.len() as u32;
        let settled = for_it * 2 > half || against * 2 >= half || for_it + against == half;
        if settled { self.settle(now) } else { None }
    }

    /// Call when the time for `ask` is up.
    pub fn time_up(&mut self, now: Instant, ask: u32) -> Option<Verdict> {
        self.ask.as_ref().filter(|a| a.id == ask && now >= a.ends)?;
        self.settle(now)
    }

    /// The radio did not move after all, so there is no owner's choice to keep.
    pub fn not_moved(&mut self) {
        self.owner_moved = None;
    }

    /// The owner moved the band, which settles any open question.
    pub fn overrule(&mut self, now: Instant) -> Option<Verdict> {
        self.owner_moved = Some(now);
        self.withdraw()
    }

    fn settle(&mut self, now: Instant) -> Option<Verdict> {
        let ask = self.ask.take()?;
        let (yes, no) = ask.count();
        // Silence is no yes: a few must not move a room that did not answer.
        let asked = ask.voters.len() as u32;
        let enough = yes * 3 >= asked && (asked < 3 || yes >= 2);
        let moved = yes > no && enough;
        if moved {
            self.last_change = Some(now);
        } else {
            self.refusals.push((ask.asker.home, now));
        }
        Some(Verdict { ask: ask.id, asker: ask.asker.id, band: ask.band, moved, yes, no })
    }
}

impl Ask {
    fn ballot(&self, who: Voter) -> Option<Ballot> {
        match self.by_address {
            _ if who.id == self.asker.id => None,
            true => Some(who.home).filter(|h| *h != self.asker.home).map(Ballot::Home),
            false => Some(Ballot::Tab(who.id)),
        }
    }

    fn count(&self) -> (u32, u32) {
        let yes = self.answers.values().filter(|y| **y).count() as u32;
        (yes, self.answers.len() as u32 - yes)
    }
}

/// Whole seconds left of `wait`, or `None` when it is over.
fn remaining(since: Option<Instant>, wait: Duration, now: Instant) -> Option<u64> {
    let left = wait.checked_sub(now.duration_since(since?))?;
    (!left.is_zero()).then(|| left.as_secs() + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_visitors_may_change_the_band_nobody_is_asked() {
        let (mut votes, start) = (Votes::default(), Instant::now());
        votes.overrule(start);
        assert_eq!(votes.change(start), Ok(None), "the owner's choice does not hold it");
        assert!(votes.change(start + Duration::from_secs(9)).is_err_and(|e| e.contains("Try again in")));
        let later = start + BETWEEN_CHANGES;
        assert_eq!(votes.ask(later, voter(1), "20m", &room(3)), Ok(Asked::Wait { ask: 1 }));
        assert!(votes.change(later).is_ok_and(|v| v.is_some_and(|v| !v.moved)));
    }

    fn voter(id: u64) -> Voter {
        Voter::new(id, [10, 0, 0, id as u8].into())
    }
    fn room(n: u64) -> Vec<Voter> {
        (1..=n).map(voter).collect()
    }
    fn start(votes: &mut Votes, now: Instant, listeners: u64) -> u32 {
        match votes.ask(now, voter(1), "40m", &room(listeners)) {
            Ok(Asked::Wait { ask }) => ask,
            other => panic!("expected a vote, got {other:?}"),
        }
    }

    #[test]
    fn alone_moves_at_once_whatever_the_owner_chose() {
        let (mut v, now) = (Votes::default(), Instant::now());
        v.overrule(now);
        assert_eq!(v.ask(now, voter(1), "40m", &room(1)), Ok(Asked::MoveNow));
        assert!(v.ask(now + Duration::from_secs(9), voter(1), "80m", &room(1)).is_err(), "the radio gets a moment");
        let second = now + BETWEEN_FREE_CHANGES;
        assert_eq!(v.ask(second, voter(1), "80m", &room(1)), Ok(Asked::MoveNow));
        // Somebody comes: now there are two to think of, and the owner's choice is no longer on.
        let early = v.ask(second + Duration::from_secs(119), voter(1), "40m", &room(2));
        assert!(early.is_err_and(|e| e.contains("a moment ago")));
        assert!(matches!(v.ask(second + BETWEEN_CHANGES, voter(1), "40m", &room(2)), Ok(Asked::Wait { .. })));
    }

    #[test]
    fn majority_of_answers_decides_when_time_is_up() {
        let (mut v, now) = (Votes::default(), Instant::now());
        let ask = start(&mut v, now, 8);
        assert_eq!(v.answer(now, voter(2), ask, true), None);
        assert_eq!(v.answer(now, voter(3), ask, true), None);
        assert_eq!(v.answer(now, voter(4), ask, false), None);
        assert_eq!(v.answer(now, voter(5), ask, true), None);
        assert_eq!(v.time_up(now + Duration::from_secs(9), ask), None);
        let verdict = v.time_up(now + ANSWER_TIME, ask).expect("decided");
        assert_eq!((verdict.moved, verdict.yes, verdict.no), (true, 3, 1));
    }

    #[test]
    fn a_tie_or_silence_changes_nothing() {
        let (mut v, now) = (Votes::default(), Instant::now());
        let ask = start(&mut v, now, 4);
        assert!(!v.time_up(now + ANSWER_TIME, ask).expect("decided").moved);
        let later = now + ANSWER_TIME + AFTER_REFUSAL;
        let ask = start(&mut v, later, 3);
        assert_eq!(v.answer(later, voter(2), ask, true), None);
        assert!(!v.answer(later, voter(3), ask, false).expect("all answered").moved);
    }

    #[test]
    fn settles_early_once_the_rest_cannot_change_it() {
        let (mut v, now) = (Votes::default(), Instant::now());
        let ask = start(&mut v, now, 4);
        assert_eq!(v.answer(now, voter(2), ask, true), None);
        assert!(v.answer(now, voter(3), ask, true).expect("two of three").moved);
        assert_eq!(v.answer(now, voter(4), ask, false), None);
    }

    #[test]
    fn nobody_votes_twice_or_for_themselves() {
        let (mut v, now) = (Votes::default(), Instant::now());
        let ask = start(&mut v, now, 6);
        let tab = |id| Voter::new(id, [10, 0, 0, 1].into());
        assert_eq!(v.answer(now, voter(1), ask, true), None);
        assert_eq!(v.answer(now, tab(50), ask, true), None);
        for _ in 0..5 {
            assert_eq!(v.answer(now, voter(2), ask, true), None);
        }
        let twin = Voter::new(60, [10, 0, 0, 2].into());
        assert_eq!(v.answer(now, twin, ask, true), None);
        assert_eq!(v.time_up(now + ANSWER_TIME, ask).map(|r| r.yes), Some(1));
    }

    #[test]
    fn tabs_at_one_address_can_still_agree() {
        let (mut v, now) = (Votes::default(), Instant::now());
        let home = |id| Voter::new(id, [10, 0, 0, 1].into());
        let Ok(Asked::Wait { ask }) = v.ask(now, home(1), "40m", &[home(1), home(2)]) else { panic!("should ask") };
        assert!(v.answer(now, home(2), ask, true).expect("everyone answered").moved);
    }

    #[test]
    fn one_question_at_a_time_and_no_nagging() {
        let (mut v, now) = (Votes::default(), Instant::now());
        let ask = start(&mut v, now, 3);
        assert!(v.ask(now, voter(2), "20m", &room(3)).is_err());
        v.time_up(now + ANSWER_TIME, ask).expect("decided");
        assert!(v.ask(now + ANSWER_TIME, voter(2), "40m", &room(3)).is_err());
        let later = now + ANSWER_TIME + BETWEEN_QUESTIONS;
        assert!(v.ask(later, voter(1), "40m", &room(3)).is_err());
        assert!(v.ask(later, voter(2), "40m", &room(3)).is_ok());
        assert!(!v.overrule(later).expect("was open").moved);
    }

    #[test]
    fn who_was_refused_is_forgotten_after_a_minute_and_not_before() {
        let (mut v, now) = (Votes::default(), Instant::now());
        let ask = start(&mut v, now, 3);
        let refused = now + ANSWER_TIME;
        assert!(!v.time_up(refused, ask).expect("decided").moved);
        let just_before = refused + AFTER_REFUSAL - Duration::from_secs(1);
        v.tidy(just_before);
        assert_eq!(v.refused(), 1);
        assert!(v.bars(just_before, voter(1)).is_some_and(|why| why.contains("again in 2 seconds")));
        assert!(v.ask(just_before, voter(1), "40m", &room(3)).is_err());
        v.tidy(refused + AFTER_REFUSAL);
        assert_eq!(v.refused(), 0);
    }

    #[test]
    fn two_people_cannot_move_a_silent_room() {
        let (mut v, now) = (Votes::default(), Instant::now());
        let ask = start(&mut v, now, 5);
        assert_eq!(v.answer(now, voter(2), ask, true), None);
        assert!(!v.time_up(now + ANSWER_TIME, ask).expect("decided").moved);
        let later = now + ANSWER_TIME + AFTER_REFUSAL;
        let ask = start(&mut v, later, 5);
        assert_eq!(v.answer(later, voter(2), ask, true), None);
        assert_eq!(v.answer(later, voter(3), ask, true), None);
        assert!(v.time_up(later + ANSWER_TIME, ask).expect("decided").moved);
    }

    #[test]
    fn the_owners_choice_stands_for_a_while() {
        let (mut v, now) = (Votes::default(), Instant::now());
        assert_eq!(v.overrule(now), None);
        assert!(v.ask(now + Duration::from_secs(4 * 60), voter(1), "40m", &room(3)).is_err());
        assert!(v.ask(now + OWNERS_CHOICE, voter(1), "40m", &room(3)).is_ok());
        let mut v = Votes::default();
        v.overrule(now);
        v.not_moved();
        assert!(v.ask(now, voter(1), "40m", &room(3)).is_ok());
    }

    #[test]
    fn taking_turns_does_not_get_around_a_refusal() {
        let (mut v, start_at) = (Votes::default(), Instant::now());
        let mut asked = Vec::new();
        for second in 0..60 {
            let now = start_at + Duration::from_secs(second);
            for asker in [1, 2] {
                if let Ok(Asked::Wait { ask }) = v.ask(now, voter(asker), "40m", &room(5)) {
                    asked.push(second);
                    v.answer(now, voter(3), ask, false);
                    v.answer(now, voter(4), ask, false);
                }
            }
        }
        assert_eq!(asked, [0, 20]);
    }

    #[test]
    fn one_home_has_one_vote_whatever_its_networks() {
        let (mut v, now) = (Votes::default(), Instant::now());
        let at_home = |id: u64| Voter::new(id, std::net::Ipv6Addr::new(1, 2, 3, id as u16, 0, 0, 0, 0).into());
        let mut everyone: Vec<Voter> = (10..20).map(at_home).collect();
        everyone.extend(room(4));
        let Ok(Asked::Wait { ask }) = v.ask(now, voter(1), "40m", &everyone) else { panic!("should ask") };
        for id in 10..20 {
            assert_eq!(v.answer(now, at_home(id), ask, true), None);
        }
        assert_eq!(v.time_up(now + ANSWER_TIME, ask).map(|r| (r.moved, r.yes)), Some((false, 1)));
    }
}
