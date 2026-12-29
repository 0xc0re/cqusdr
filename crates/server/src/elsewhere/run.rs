//! Plays one receiver from several places, as [`crate::replay`] plays one again: a thread
//! reads our own signal some seconds late from the history, lines the others up with it,
//! and sends one stream in place of the live sound. That is held only once there is
//! something else to hear, and comes back whatever happens.
//!
//! Our own sound is opened with [`crate::parts::Want::Decode`] and
//! [`cq_proto::decoder::Input::Audio`] at [`cq_dsp::lineup::RATE`], not with
//! `Want::Listen`. That one has the listening aids, the level control and the gate in it
//! already, which would spoil lining up and judging, and [`cq_dsp::finish`] does them once
//! after mixing. Such a channel can't be changed: for another tuning it is opened anew.
//!
//! [`ours`] has our sound, [`other`] that of one place, [`mix`] puts them together, and
//! [`player`] decides when. What may take a while, searching and connecting, is
//! done [`aside`]. Whatever goes to the listener goes over the [`stage`], which is shut
//! in one moment, so that nothing follows once it has ended.

mod aside;
mod mix;
mod other;
mod ours;
mod player;
mod stage;
#[cfg(test)]
mod tests;

pub use stage::off;

use super::{
    Tuning,
    list::{List, Place},
    never::Never,
    registry::Registry,
};
use crate::{
    engine::Engine,
    limits::{Slot, Who},
    outbox::Tap,
    parts::{Dsp, Radio},
    votes::ListenerId,
};
use cq_proto::{
    RxSpec,
    message::{OURS, Play, RxId},
};
use player::Player;
use stage::Stage;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, mpsc},
    thread,
};
use tokio::runtime::Handle;

pub const NO_VOICE: &str = "Elsewhere works only on USB, LSB, AM and SAM.";
const OFF_THE_LIST: &str = "None of these places is on the list any more. Disconnected.";
const CRASHED: &str = "Internal error, details in the server's log. Other places disconnected.";

/// What to begin with.
pub struct Order {
    /// From [`crate::hub::Hub::number`], for the hold on the live sound.
    pub number: u64,
    pub who: ListenerId,
    /// For whom the connections are.
    pub by: Who,
    pub rx: RxId,
    pub stream: u32,
    pub spec: RxSpec,
    /// Where the sound goes, and what the page is told: `ServerMsg::Elsewhere`.
    pub tap: Tap,
    /// The one that plays the receiver live.
    pub engine: Engine,
    /// For the connections.
    pub runtime: Handle,
    pub wish: Wish,
    /// Of [`super::Elsewhere::uses`], or of [`super::guests::Guests::take`]. Given back once everything has ended.
    pub slot: Slot,
}

/// What the listener asked for, checked: 1 to [`super::MOST_AT_ONCE`] different places,
/// and `only` is one of them or ours.
#[derive(Debug, Clone, PartialEq)]
pub struct Wish {
    pub places: Vec<Place>,
    pub play: Play,
    pub only: Option<String>,
}

/// What a session asks of the thread.
enum Ask {
    Wish(Wish),
    StillHere,
    Change(RxSpec),
    /// These places are never to be used from now on.
    Shut(Vec<Place>),
    /// As if so much time had passed.
    #[cfg(test)]
    Pass(std::time::Duration),
}

/// One receiver that is heard from elsewhere, or is about to be. Dropping it hangs up
/// everywhere, gives the live sound back and tells the page nothing.
pub struct Use {
    stage: Arc<Stage>,
    asks: mpsc::Sender<Ask>,
    /// The last that was asked for.
    wish: Wish,
    /// Those that were picked on the map, as they were called there. The owner's list may
    /// call them something else by now.
    picked: Vec<Place>,
}

impl Use {
    /// The error is for the listener. None of these wait.
    pub fn start(
        radio: Arc<dyn Radio>,
        dsp: Arc<dyn Dsp>,
        registry: Arc<Registry>,
        order: Order,
    ) -> Result<Self, String> {
        let Order { number, who, by, rx, stream, spec, tap, engine, runtime, wish, slot } = order;
        let tuning = Tuning::of(&spec).ok_or(NO_VOICE)?;
        let stage = Arc::new(Stage::new(number, who, rx, stream, tap, engine));
        let (asks, asked) = mpsc::channel();
        let mut this = Self { stage: stage.clone(), asks, wish: wish.clone(), picked: Vec::new() };
        this.remember(&wish);
        let work = move || {
            let _slot = slot;
            let played = catch_unwind(AssertUnwindSafe(|| {
                Player::new(radio, dsp, registry, (runtime, by), stage.clone(), (spec, tuning), wish)
                    .and_then(|player| player.run(&asked))
            }));
            let why = played.unwrap_or_else(|_| {
                tracing::error!("listening from elsewhere crashed");
                Err(CRASHED.into())
            });
            // Whatever happened, the live sound comes back.
            stage.end(why.err().as_deref());
        };
        thread::Builder::new().name("elsewhere".into()).spawn(work).map_err(|e| {
            tracing::error!("cannot start to listen from elsewhere: {e}");
            "Listening from elsewhere is not possible right now."
        })?;
        Ok(this)
    }

    /// Play them another way or change the places. Those that stay keep their connection.
    pub fn wish(&mut self, wish: Wish) {
        self.remember(&wish);
        self.wish = wish.clone();
        self.ask(Ask::Wish(wish));
    }

    /// Who was picked on the map, and forget those that were left.
    fn remember(&mut self, wish: &Wish) {
        self.picked.retain(|p| wish.places.iter().any(|there| there.is_same_site(p)));
        for place in wish.places.iter().filter(|p| p.is_picked()) {
            if !self.picked.iter().any(|p| p.is_same_site(place)) {
                self.picked.push(place.clone());
            }
        }
    }

    /// The last that were asked for.
    pub fn places(&self) -> &[Place] {
        &self.wish.places
    }

    /// The owner changed one of the lists. Leave the places that are gone from the first or
    /// have another address there. One picked on the map goes by its id and name there while
    /// it is on it, and by those of the map again when that is undone, and keeps its
    /// connection. Those that are never to be used stay, to say why they are over. `is_hidden`
    /// says which are not for this listener any more. If no place is left, the error says so.
    pub fn follow(
        &mut self,
        list: &List,
        never: &Never,
        is_hidden: impl Fn(&Place) -> bool,
    ) -> Result<(), &'static str> {
        let (mut places, mut only) = (Vec::new(), self.wish.only.clone());
        for place in self.wish.places.iter().filter(|place| !is_hidden(place)) {
            let same = |all: &[Place]| all.iter().find(|p| p.is_same_site(place)).cloned();
            let kept = list.by_id(&place.id).filter(|kept| kept.is_same_site(place)).cloned();
            let picked = same(&self.picked);
            let now = kept.or_else(|| same(&list.places).filter(|_| picked.is_some())).or(picked);
            let Some(now) = now else { continue };
            if only.as_ref() == Some(&place.id) {
                only = Some(now.id.clone());
            }
            places.push(now);
        }
        if places.is_empty() {
            return Err(OFF_THE_LIST);
        }
        if places != self.wish.places {
            let only = only.filter(|id| id == OURS || places.iter().any(|p| p.id == *id));
            self.wish(Wish { places, only, ..self.wish });
        }
        let shut: Vec<Place> = self.wish.places.iter().filter(|p| never.has(&p.host)).cloned().collect();
        if !shut.is_empty() {
            self.ask(Ask::Shut(shut));
        }
        Ok(())
    }

    /// The hour starts again.
    pub fn still_here(&self) {
        self.ask(Ask::StillHere);
    }

    /// The receiver was changed. Another frequency or passband tunes the places anew, once
    /// it has been still for [`super::STILL`]. `spec` has to be one that
    /// [`super::Tuning::of`] takes; for others, end this.
    pub fn change(&self, spec: RxSpec) {
        self.ask(Ask::Change(spec));
    }

    /// The engine opened the receiver afresh, as it does when captions are switched on or
    /// off, and knows nothing of a hold any more. Call this right after.
    pub fn hold_again(&self) {
        self.stage.hold_again();
    }

    /// It ended by itself, after telling the page why. Then it only has to be dropped.
    pub fn is_over(&self) -> bool {
        self.stage.is_over()
    }

    /// End it now and tell the page why, unless it has ended and was told already.
    /// Whether it was told now.
    pub fn end(self, why: Option<&str>) -> bool {
        self.stage.end(why)
    }

    fn ask(&self, ask: Ask) {
        // One that has ended hears nothing any more.
        let _ = self.asks.send(ask);
    }
}

impl Drop for Use {
    fn drop(&mut self) {
        self.stage.leave();
    }
}
