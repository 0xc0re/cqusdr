//! Hearing one receiver from other places as well: what a page may ask for, and all that
//! ends it. How it is played is in [`crate::elsewhere::run`].

use super::{Place, Session};
use crate::{
    bands::fits,
    elsewhere::{
        Elsewhere, MOST_AT_ONCE, Tuning,
        guests::{self, CLOSED},
        list::{PICKED, Place as Site},
        run::{NO_VOICE, Order, Use, Wish, off},
    },
    limits::Who,
    people::Right,
};
use cq_proto::{
    RxSpec, ServerMsg,
    message::{OURS, Play, RxId},
};
use tokio::runtime::Handle;

pub const ONLY_LIVE: &str = "Other places can only be heard live, not while paused or back in time.";
pub const ONLY_OURS_AGAIN: &str = "Replay has only our own sound. Other places disconnected.";
pub const OTHER_BAND: &str = "Our own radio was tuned to another band. Other places disconnected.";
const STARTED_AGAIN: &str = "Our own sound had to restart. Other places disconnected.";

const OFF_THE_MAP: &str = "That receiver is no longer on the map. Get the list again.";

/// A message about it, as the page sent it.
pub struct Asked {
    pub places: Vec<String>,
    pub play: Play,
    pub only: Option<String>,
    pub still_here: bool,
}

impl Session {
    fn is_owner(&self) -> bool {
        self.rank.may(Right::Everything)
    }

    /// Whether to offer it to this listener.
    pub fn may_hear_elsewhere(&self) -> bool {
        let elsewhere = &self.hub.elsewhere;
        elsewhere.is_there() && (self.is_owner() || elsewhere.guests.is_open())
    }

    pub fn elsewhere(&mut self, id: RxId, asked: Asked) {
        if !self.is_owner() && !self.may_hear_elsewhere() {
            return self.complain(Some(id), "Only the owner can listen from elsewhere.");
        }
        if asked.places.is_empty() {
            if !self.end_elsewhere(id, None) {
                // The page waits for an answer, whether or not it was on.
                self.out.send(off(id, None));
            }
            return;
        }
        if let Err(why) = self.begin_elsewhere(id, asked) {
            self.complain(Some(id), &why);
        }
    }

    fn begin_elsewhere(&mut self, id: RxId, asked: Asked) -> Result<(), String> {
        let registry = self.hub.elsewhere.registry().filter(|_| self.hub.elsewhere.is_there());
        let registry = registry.ok_or("This station can't listen from elsewhere.")?.clone();
        let wish = self.wish(id, &asked)?;
        let receiver = self.receivers.get_mut(&id).ok_or("That receiver is not open.")?;
        if let Some(on) = receiver.elsewhere.as_mut().filter(|on| !on.is_over()) {
            if asked.still_here {
                on.still_here();
            }
            on.wish(wish);
            return Ok(());
        }
        let Place::Live = &self.place else { return Err(ONLY_LIVE.into()) };
        if !fits(&receiver.spec, &self.now.epoch) {
            return Err("That receiver is not running.".into());
        }
        let elsewhere = &self.hub.elsewhere;
        let slot = if self.is_owner() {
            let slot = elsewhere.uses.take(Who::Owner);
            slot.map_err(|_| "All 4 slots for listening from elsewhere are in use on this station.")?
        } else {
            elsewhere.guests.take(self.who())?
        };
        let by = self.who();
        let Some(receiver) = self.receivers.get_mut(&id) else { return Ok(()) };
        // Only one thing can be heard in place of the live sound.
        (receiver.replay, receiver.elsewhere) = (None, None);
        let order = Order {
            number: self.hub.number(),
            who: self.id,
            by,
            rx: id,
            stream: receiver.stream,
            spec: receiver.spec,
            tap: self.tap.clone(),
            engine: self.tuner.live.clone(),
            runtime: Handle::current(),
            wish,
            slot,
        };
        let dsp = self.hub.workshop.parts.dsp.clone();
        receiver.elsewhere = Some(Use::start(self.tuner.bench.radio.clone(), dsp, registry, order)?);
        Ok(())
    }

    /// The page only knows ids. What they stand for is known here: from what this receiver
    /// is heard from already, from the owner's list, or from the lists for the map. In this
    /// order, so that a place goes on when a list has changed.
    fn wish(&self, id: RxId, asked: &Asked) -> Result<Wish, String> {
        let is_owner = self.is_owner();
        let most = if is_owner { MOST_AT_ONCE } else { guests::MOST_AT_ONCE };
        if asked.places.len() > most {
            let places = if most == 1 { "place" } else { "places" };
            return Err(format!("One receiver can be heard from {most} other {places} at most."));
        }
        let on = self.receivers.get(&id).and_then(|r| r.elsewhere.as_ref()).filter(|on| !on.is_over());
        let elsewhere = &self.hub.elsewhere;
        let all = elsewhere.kept().list;
        let kept = if is_owner { all.clone() } else { elsewhere.guests.list(&all) };
        let on_map = |id: &str| {
            // To a visitor it is as if those that the owner keeps weren't there.
            let place = elsewhere.directory.place(id)?;
            (is_owner || !elsewhere.guests.hides(&all, &place)).then_some(place)
        };
        let mut places: Vec<Site> = Vec::new();
        for id in &asked.places {
            let there = on.and_then(|on| on.places().iter().find(|p| p.is_called(id)));
            let known = there.or_else(|| kept.places.iter().find(|p| p.is_called(id)));
            let place = known.cloned().or_else(|| on_map(id));
            let place =
                place.ok_or(if id.starts_with(PICKED) { OFF_THE_MAP } else { "That place is not on the list." })?;
            // One that is there already was ended, and stays to say so.
            if there.is_none() && elsewhere.never.has(&place.host) {
                return Err(format!("{}: address is on this station's list “Never use”, not connected.", place.name));
            }
            if !places.iter().any(|p| p.is_same_site(&place)) {
                places.push(place);
            }
        }
        let only = match asked.only.as_deref() {
            None | Some(OURS) => asked.only.clone(),
            Some(only) => {
                let place = places.iter().find(|p| p.is_called(only));
                Some(place.ok_or("That is none of the places you chose.")?.id.clone())
            }
        };
        Ok(Wish { places, play: asked.play, only })
    }

    /// False if it wasn't on. The page is told why.
    pub fn end_elsewhere(&mut self, id: RxId, why: Option<&str>) -> bool {
        let on = self.receivers.get_mut(&id).and_then(|r| r.elsewhere.take());
        on.is_some_and(|on| on.end(why))
    }

    pub fn end_all_elsewhere(&mut self, why: &str) {
        for receiver in self.receivers.values_mut() {
            if let Some(on) = receiver.elsewhere.take() {
                on.end(Some(why));
            }
        }
    }

    /// The playhead leaves where it is, and what is played there ends.
    pub fn leave_elsewhere(&mut self, to: &Place) {
        self.end_all_elsewhere(if matches!(to, Place::Live) { STARTED_AGAIN } else { ONLY_LIVE });
    }

    /// The receiver was changed.
    pub fn change_elsewhere(&mut self, id: RxId, spec: RxSpec) {
        if Tuning::of(&spec).is_none() {
            self.end_elsewhere(id, Some(NO_VOICE));
        } else if let Some(on) = self.receivers.get(&id).and_then(|r| r.elsewhere.as_ref()) {
            on.change(spec);
        }
    }

    /// Once a second: let go of what ended by itself, and of places the owner took off the
    /// list, gave another address or never wants to use.
    pub fn mind_elsewhere(&mut self) {
        let is_offered = self.may_hear_elsewhere();
        if std::mem::replace(&mut self.offers_elsewhere, is_offered) != is_offered {
            self.out.send(ServerMsg::Features { features: self.features() });
            if !is_offered {
                self.end_all_elsewhere(CLOSED);
            }
        }
        for receiver in self.receivers.values_mut() {
            receiver.elsewhere.take_if(|on| on.is_over());
        }
        if self.receivers.values().all(|r| r.elsewhere.is_none()) {
            return;
        }
        let is_owner = self.is_owner();
        let Elsewhere { guests, never, .. } = &self.hub.elsewhere;
        let kept = self.hub.elsewhere.kept();
        let now = (kept.revision, never.revision(), guests.revision());
        if self.places_seen == now {
            return;
        }
        self.places_seen = now;
        let list = if is_owner { kept.list.clone() } else { guests.list(&kept.list) };
        let is_hidden = |place: &Site| !is_owner && guests.hides(&kept.list, place);
        for receiver in self.receivers.values_mut() {
            let Some(on) = &mut receiver.elsewhere else { continue };
            if let Err(why) = on.follow(&list, never, is_hidden)
                && let Some(on) = receiver.elsewhere.take()
            {
                on.end(Some(why));
            }
        }
    }
}
