//! Taking radios to other bands: who may, whom to ask, and where those go who can't come along.

use super::{Hub, now_ms};
use crate::{
    bands::News,
    deeds::Kind,
    lock,
    people::{Rank, Right, Standing},
    radios::Device,
    room::{Found, Room, hidden},
    tuner::Tuner,
    votes::{ANSWER_TIME, Asked, ListenerId, Verdict, Voter},
};
use cq_proto::{Band, ServerMsg};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

/// Someone who reloads the page or loses the connection should find their band again.
const BEFORE_RESTING: Duration = Duration::from_secs(5 * 60);
/// How long someone waits for a radio to get to their band.
const ARRIVAL: Duration = Duration::from_secs(10);
const TURNED_OFF: &str = "That radio was just turned off.";

impl Hub {
    /// Where visitors wait while all radios are on bands of the owner. It has
    /// the form of a radio, and never sends anything.
    pub(super) fn lobby(&self, news: &News) -> Option<Arc<Tuner>> {
        let mut lobby = lock(&self.lobby);
        if lobby.is_none() {
            let number = self.last_radio.fetch_add(1, Relaxed) + 1;
            let radio = Err("nothing is played here".into());
            let started = Tuner::start(&self.workshop, number, Device::waiting(), radio, 0, news);
            *lobby = started.inspect_err(|e| tracing::error!("cannot let anyone wait: {e}")).ok();
        }
        lobby.clone()
    }

    /// Called now and then for each listener. Someone who waits goes to a radio
    /// as soon as there is one for them. If all are on bands of the owner, one
    /// the owner isn't listening to goes to a band for everyone.
    pub fn end_waiting(self: &Arc<Self>, who: ListenerId) {
        let mut room = lock(&self.room);
        if !room.waits(who) || room.let_in(who) {
            return;
        }
        let Some(tuner) = room.can_open() else { return };
        let device = tuner.device();
        let rests_on = device.rests_on(now_ms(), self.workshop.reports.station().place()).map(|b| b.id.clone());
        let mut open: Vec<Band> = tuner.bands.all().into_iter().filter(|b| !b.owner_only).collect();
        open.sort_by_key(|b| Some(&b.id) != rests_on.as_ref());
        if let Some(band) = open.into_iter().next() {
            tracing::info!("someone is waiting, so going to {}", band.id);
            self.move_to(tuner, band, "the station", None);
        }
    }

    /// Called now and then: a radio nobody has listened to for a while goes to
    /// the band the owner wants it to rest on at this hour.
    pub fn rest(self: &Arc<Self>) {
        self.rest_at(now_ms(), BEFORE_RESTING);
    }

    /// The same at any time, for tests.
    pub fn rest_at(self: &Arc<Self>, at_ms: u64, empty_for: Duration) {
        let empty = lock(&self.room).empty_for(empty_for);
        let place = self.workshop.reports.station().place();
        for tuner in empty {
            let wanted = tuner.device().rests_on(at_ms, place).map(|b| b.id.clone());
            if let Some(band) = wanted.filter(|id| *id != tuner.bands.heading()).and_then(|id| tuner.bands.find(&id)) {
                tracing::info!("nobody is listening, so going to {}", band.id);
                self.move_to(tuner.clone(), band, "the schedule", None);
                // Someone may have come just now.
                self.leave_to_owner(&mut lock(&self.room), &tuner);
            }
        }
    }

    /// Someone picked another band. The error is shown to them.
    pub fn ask_band(self: &Arc<Self>, who: ListenerId, standing: &Standing, band: &str) -> Result<(), String> {
        let mut room = lock(&self.room);
        match room.ask(who, standing.rank.role(), band)? {
            Found::Joined => Ok(()),
            Found::Free(offers) => first_that_can(offers, |(tuner, band)| {
                let votes = &mut room.seat(&tuner).ok_or(TURNED_OFF)?.votes;
                let (settled, by) = if standing.may(Right::ChangeBand) {
                    (votes.overrule(Instant::now()), name_of(standing.rank))
                } else {
                    // Nobody is there, but someone could still keep it moving without end.
                    (votes.change(Instant::now())?, "a visitor")
                };
                if let Some(verdict) = settled {
                    room.announce(&tuner, verdict);
                }
                self.changes_band(&room, standing, &tuner, &band);
                self.take_to(&mut room, tuner, band, by, who);
                Ok(())
            }),
            Found::InUse(offers) => {
                first_that_can(offers, |(tuner, band)| self.move_others(&mut room, who, standing, tuner, band))
            }
        }
    }

    /// Others may be listening to this radio, so the owner or a helper, the settings
    /// or those others decide. A helper asks like everyone while the radio is on a
    /// band of the owner's own, or without the right to do more.
    fn move_others(
        self: &Arc<Self>,
        room: &mut Room,
        who: ListenerId,
        standing: &Standing,
        tuner: Arc<Tuner>,
        band: Band,
    ) -> Result<(), No> {
        let voters = room.voters(&tuner);
        let me = room.people.get(&who).ok_or_else(|| No::Anywhere("You are not listening.".into()))?;
        let asker = Voter::new(who, me.address);
        // Being refused here must not mean asking everybody else in turn.
        let bars = room.bars(asker);
        let votes = &mut room.seat(&tuner).ok_or(TURNED_OFF)?.votes;
        if standing.rank == Rank::Owner || standing.may(Right::ChangeBand) && !hidden(&tuner) {
            if let Some(verdict) = votes.overrule(Instant::now()) {
                room.announce(&tuner, verdict);
            }
            self.changes_band(room, standing, &tuner, &band);
            self.take_to(room, tuner, band, name_of(standing.rank), who);
            return Ok(());
        }
        if self.open_bands() {
            if let Some(verdict) = votes.change(Instant::now())? {
                room.announce(&tuner, verdict);
            }
            self.take_to(room, tuner, band, "a visitor", who);
            return Ok(());
        }
        if let Some(why) = bars.filter(|_| voters.iter().any(|v| *v != asker)) {
            return Err(No::Anywhere(why));
        }
        match votes.ask(Instant::now(), asker, &band.id, &voters)? {
            Asked::MoveNow => self.take_to(room, tuner, band, "a visitor", who),
            Asked::Wait { ask } => {
                room.waits_for(who, ask);
                let seconds = ANSWER_TIME.as_secs() as u8;
                let band = room.shown_id(&tuner, &band.id);
                let question = ServerMsg::BandAsked { ask, band, by: "a visitor".into(), seconds };
                room.tell_those_at(&tuner, Some(who), &question);
                let hub = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(ANSWER_TIME).await;
                    let mut room = lock(&hub.room);
                    let verdict = room.seat(&tuner).and_then(|s| s.votes.time_up(Instant::now(), ask));
                    if let Some(verdict) = verdict {
                        hub.settle(&mut room, tuner, verdict);
                    }
                });
            }
        }
        Ok(())
    }

    /// Note it if a helper used their right to.
    fn changes_band(&self, room: &Room, standing: &Standing, tuner: &Tuner, band: &Band) {
        let Some(name) = standing.helper().filter(|_| standing.may(Right::ChangeBand)) else { return };
        let on = if room.tuners().nth(1).is_some() { format!(" on {}", tuner.device().name) } else { String::new() };
        self.did(name, Kind::Band, format!("Chose {}{on} without a vote", band.name));
    }

    pub fn vote(self: &Arc<Self>, who: ListenerId, ask: u32, yes: bool) {
        let mut room = lock(&self.room);
        if let Some((tuner, verdict)) = room.answer(who, ask, yes) {
            self.settle(&mut room, tuner, verdict);
        }
    }

    fn settle(self: &Arc<Self>, room: &mut Room, tuner: Arc<Tuner>, verdict: Verdict) {
        let (ask, asker) = (verdict.ask, verdict.asker);
        let waits = room.no_longer_waits(asker, ask);
        // The band may have come on somewhere else while everyone was voting.
        // Then nobody has to move but the one who asked.
        if let Some((there, band)) = room.on_elsewhere(&tuner, &verdict.band) {
            if verdict.moved
                && let Some(seat) = room.seat(&tuner)
            {
                seat.votes.stayed();
            }
            let (yes, no) = (verdict.yes, verdict.no);
            room.tell_others_at(&tuner, asker, &ServerMsg::BandAnswer { ask, moved: false, yes, no });
            if waits {
                room.tell_one(asker, ServerMsg::BandAnswer { ask, moved: true, yes, no });
                room.join(asker, &there, &band);
            }
            return;
        }
        // The owner may have removed the band meanwhile.
        let band = tuner.bands.find(&verdict.band).filter(|b| verdict.moved && !b.owner_only);
        room.announce(&tuner, Verdict { moved: band.is_some(), ..verdict });
        match band {
            Some(band) if waits => self.take_to(room, tuner, band, "a visitor", asker),
            Some(band) => self.move_to(tuner, band, "a visitor", None),
            None => {}
        }
    }

    /// Move a radio for someone, who goes along if they are not there already.
    fn take_to(self: &Arc<Self>, room: &mut Room, tuner: Arc<Tuner>, band: Band, by: &'static str, who: ListenerId) {
        room.send_to(who, &tuner, &band);
        self.move_to(tuner.clone(), band, by, Some(who));
        self.leave_to_owner(room, &tuner);
    }

    /// With several radios, visitors are never on a band that is only for the owner. Call
    /// this when a radio is about to go to one, or the band it is on becomes one.
    pub(super) fn leave_to_owner(&self, room: &mut Room, tuner: &Arc<Tuner>) {
        let news = room.news.clone();
        room.leave_to_owner(tuner, || self.lobby(&news));
    }

    /// Tuning may take a moment, so it happens in the background. Listeners
    /// hear about it when the radio has really moved.
    pub(super) fn move_to(self: &Arc<Self>, tuner: Arc<Tuner>, band: Band, by: &'static str, who: Option<ListenerId>) {
        let wish = tuner.bands.expect(&band, by);
        let hub = self.clone();
        tokio::spawn(async move {
            let (radio, there) = (tuner.clone(), band.clone());
            let tuned = tokio::task::spawn_blocking(move || radio.go(&there, wish)).await;
            if !matches!(tuned, Ok(Ok(()))) {
                let mut room = lock(&hub.room);
                if let Some(seat) = room.seat(&tuner) {
                    seat.votes.not_moved();
                }
                return room.stranded(&tuner, &band.id, who, &format!("The radio could not move to {}.", band.name));
            }
            let mut moves = tuner.bands.watch();
            let arrived = tokio::time::timeout(ARRIVAL, moves.wait_for(|now| now.band.id == band.id)).await.is_ok();
            let mut room = lock(&hub.room);
            if arrived {
                room.arrived(&tuner);
            }
            // Someone else may have sent it elsewhere meanwhile.
            room.stranded(&tuner, &band.id, None, &format!("The radio did not get to {}. Try again.", band.name));
        });
    }
}

/// How those a band change is told to hear who did it.
fn name_of(rank: Rank) -> &'static str {
    match rank {
        Rank::Owner => "the owner",
        Rank::Helper => "a helper",
        Rank::Visitor => "a visitor",
    }
}

/// Why a wish for a band can't be fulfilled, in words for whoever has it.
enum No {
    /// This radio can't move now. Another might.
    Here(String),
    /// It is about them, so other radios are not tried.
    Anywhere(String),
}

impl From<String> for No {
    fn from(why: String) -> Self {
        Self::Here(why)
    }
}

impl From<&str> for No {
    fn from(why: &str) -> Self {
        Self::Here(why.into())
    }
}

/// Try these one after the other. The error is that of the first.
fn first_that_can<T>(all: Vec<T>, mut can: impl FnMut(T) -> Result<(), No>) -> Result<(), String> {
    let mut first = None;
    for one in all {
        match can(one) {
            Ok(()) => return Ok(()),
            Err(No::Anywhere(why)) => return Err(why),
            Err(No::Here(why)) => first = first.or(Some(why)),
        }
    }
    Err(first.unwrap_or_else(|| "There is no such band.".into()))
}
