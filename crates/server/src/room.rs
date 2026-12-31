//! Who is here and which radio each of them listens to, and the rules for
//! finding a radio for a band. A listener never hears of radios: the same band
//! on several of them is one button.

use crate::{
    bands::News,
    limits::RadioNumber,
    outbox::Outbox,
    tuner::Tuner,
    votes::{ListenerId, Verdict, Voter, Votes},
};
use cq_proto::{Band, Role, ServerMsg};
use std::{
    cmp::Reverse,
    collections::HashMap,
    net::IpAddr,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Room {
    pub people: HashMap<ListenerId, Person>,
    /// In the order of the settings.
    seats: Vec<Seat>,
    pub closing: bool,
    pub news: News,
}

/// A radio that is on, and what the room decides about it.
pub struct Seat {
    pub tuner: Arc<Tuner>,
    pub votes: Votes,
    empty_since: Option<Instant>,
    /// When it was last sent to a public band for those who wait.
    opened: Option<Instant>,
}

pub struct Person {
    pub address: IpAddr,
    pub out: Arc<Outbox>,
    /// Of the owner or someone they added, so signing out ends the connection too.
    pub session: Option<String>,
    pub since_ms: u64,
    place: Place,
    /// Where they go once the radio is there. That radio is taken until then.
    going: Option<Going>,
    went: Option<Instant>,
    /// The question of theirs that others are answering.
    asked: Option<u32>,
}

/// The radio someone listens to and how they came there.
#[derive(Clone)]
pub struct Place {
    pub tuner: Arc<Tuner>,
    pub by: String,
    /// To be told to them, when it was not their choice.
    pub why: Option<String>,
}

struct Going {
    tuner: Arc<Tuner>,
    band: String,
}

/// A band as listeners see it. Its id is that of the first radio that has it.
struct Button {
    id: String,
    /// The radios, by their place in the room, and what each calls it.
    offers: Vec<(usize, Band)>,
}

/// One radio that has the band somebody wants.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Offer {
    seat: usize,
    /// It is there, or on its way there.
    on: bool,
    /// The one they listen to.
    mine: bool,
    /// Others who listen to it.
    others: usize,
    /// For how long nobody at all has listened to it.
    empty: Option<Duration>,
}

/// How to get to a band.
#[derive(Debug, PartialEq)]
enum Way {
    /// It is on. Nobody is disturbed.
    Join(usize),
    /// Nobody listens to these, so any may move. The best comes first.
    Free(Vec<usize>),
    /// People listen to all of them. The best to ask comes first.
    InUse(Vec<usize>),
}

/// What [`Room::ask`] found.
pub enum Found {
    /// They are on it already, or go to where it is.
    Joined,
    /// The first of these that may move should.
    Free(Vec<(Arc<Tuner>, Band)>),
    InUse(Vec<(Arc<Tuner>, Band)>),
}

/// Someone who clicks faster than this is no person.
const BETWEEN_VISITS: Duration = Duration::from_millis(250);
/// Before a radio that did not get to a public band is sent there again.
const BETWEEN_OPENINGS: Duration = Duration::from_secs(10);

/// For visitors while the radios are only on bands of the owner.
pub const NOTHING_FREE: &str =
    "There is no radio for you right now, because the owner is using it. You will hear one as soon as it is free.";

fn choose(offers: &[Offer]) -> Way {
    // Where most people are, to leave the other radios free.
    if let Some(there) = offers.iter().filter(|o| o.on).max_by_key(|o| (o.others, Reverse(o.seat))) {
        return Way::Join(there.seat);
    }
    let mut free: Vec<&Offer> = offers.iter().filter(|o| o.empty.is_some()).collect();
    if !free.is_empty() {
        free.sort_by_key(|o| (Reverse(o.empty), o.seat));
        return Way::Free(free.into_iter().map(|o| o.seat).collect());
    }
    let mut used: Vec<&Offer> = offers.iter().collect();
    used.sort_by_key(|o| (o.others, !o.mine, o.seat));
    Way::InUse(used.into_iter().map(|o| o.seat).collect())
}

fn same_band(a: &Band, b: &Band) -> bool {
    a.name == b.name && a.low_hz == b.low_hz && a.high_hz == b.high_hz
}

impl Person {
    pub fn new(address: IpAddr, out: Arc<Outbox>, session: Option<String>, since_ms: u64, tuner: Arc<Tuner>) -> Self {
        let place = Place { tuner, by: "the radio".into(), why: None };
        Self { address, out, session, since_ms, place, going: None, went: None, asked: None }
    }

    fn uses(&self, tuner: &Arc<Tuner>) -> bool {
        self.listens_to(tuner) || self.going.as_ref().is_some_and(|g| Arc::ptr_eq(&g.tuner, tuner))
    }

    pub fn listens_to(&self, tuner: &Arc<Tuner>) -> bool {
        Arc::ptr_eq(&self.place.tuner, tuner)
    }
}

impl Room {
    pub fn tuners(&self) -> impl Iterator<Item = &Arc<Tuner>> {
        self.seats.iter().map(|s| &s.tuner)
    }

    pub fn seat(&mut self, tuner: &Arc<Tuner>) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|s| Arc::ptr_eq(&s.tuner, tuner))
    }

    /// The radios nobody has listened to for this long.
    pub fn empty_for(&self, long: Duration) -> Vec<Arc<Tuner>> {
        let empty = |s: &&Seat| s.empty_since.is_some_and(|since| since.elapsed() >= long);
        self.seats.iter().filter(empty).map(|s| s.tuner.clone()).collect()
    }

    /// Call after every change of who listens to what.
    pub fn count(&mut self) {
        for seat in &mut self.seats {
            if self.people.values().any(|p| p.uses(&seat.tuner)) {
                seat.empty_since = None;
            } else {
                seat.empty_since.get_or_insert_with(Instant::now);
            }
        }
    }

    /// Where someone new begins. None when all radios are on bands that are only
    /// for the owner. Of a single radio everyone hears whatever it is on.
    pub fn landing(&self, role: Role) -> Option<Arc<Tuner>> {
        if let [only] = &self.seats[..] {
            return Some(only.tuner.clone());
        }
        self.open_radio(role)
    }

    /// A radio this person may be taken to: where the others are, which leaves
    /// the rest free, or else the first. One in trouble is better than a band
    /// that is not for them.
    fn open_radio(&self, role: Role) -> Option<Arc<Tuner>> {
        let rank = |(n, seat): &(usize, &Seat)| {
            let people = self.people.values().filter(|p| p.listens_to(&seat.tuner)).count();
            (seat.tuner.is_well(), people, Reverse(*n))
        };
        let open = self.seats.iter().enumerate().filter(|(_, seat)| role == Role::Owner || !hidden(&seat.tuner));
        open.max_by_key(rank).map(|(_, seat)| seat.tuner.clone())
    }

    // Waiting

    /// Whether they are on no radio, because there was none for them.
    pub fn waits(&self, who: ListenerId) -> bool {
        self.people.get(&who).is_some_and(|p| p.going.is_none() && !self.tuners().any(|t| p.listens_to(t)))
    }

    /// Take someone who waits to a radio that has become free for them.
    pub fn let_in(&mut self, who: ListenerId) -> bool {
        let Some(tuner) = self.people.get(&who).and_then(|p| self.open_radio(p.out.role())) else { return false };
        if let Some(person) = self.people.get_mut(&who) {
            person.place = Place { tuner, by: "the station".into(), why: None };
        }
        self.count();
        self.news.tell();
        true
    }

    /// A radio that could go to a public band for those who wait: the owner
    /// isn't listening to it, and it is not on its way already.
    pub fn can_open(&mut self) -> Option<Arc<Tuner>> {
        let people = &self.people;
        let owner_hears = |t: &Arc<Tuner>| people.values().any(|p| p.out.role() == Role::Owner && p.uses(t));
        let seat = self.seats.iter_mut().find(|s| {
            s.tuner.is_well()
                && s.opened.is_none_or(|at| at.elapsed() >= BETWEEN_OPENINGS)
                && s.tuner.bands.all().iter().any(|b| !b.owner_only)
                && !owner_hears(&s.tuner)
        })?;
        seat.opened = Some(Instant::now());
        Some(seat.tuner.clone())
    }

    pub fn place(&mut self, who: ListenerId) -> Option<Place> {
        let place = &mut self.people.get_mut(&who)?.place;
        let why = place.why.take();
        Some(Place { why, ..place.clone() })
    }

    // Bands

    /// Two bands of one radio are never the same button, whatever their names.
    fn buttons(&self) -> Vec<Button> {
        let mut all: Vec<Button> = Vec::new();
        for (n, seat) in self.seats.iter().enumerate() {
            for band in seat.tuner.bands.all() {
                let same = |b: &&mut Button| same_band(&b.offers[0].1, &band) && b.offers.iter().all(|(m, _)| *m != n);
                match all.iter_mut().find(same) {
                    Some(button) => button.offers.push((n, band)),
                    None => all.push(Button { id: band.id.clone(), offers: vec![(n, band)] }),
                }
            }
        }
        all
    }

    /// What this person can choose from, always with the band they are on.
    pub fn shown_to(&self, role: Role, mine: &Arc<Tuner>, now: &Band) -> Vec<Band> {
        let here = |(n, band): &(usize, Band)| Arc::ptr_eq(&self.seats[*n].tuner, mine) && band.id == now.id;
        let may_see = |offer: &&(usize, Band)| role == Role::Owner || !offer.1.owner_only || here(offer);
        let (mut shown, mut found) = (Vec::new(), false);
        for Button { id, offers } in self.buttons() {
            let Some((_, first)) = offers.iter().find(may_see) else { continue };
            let on = offers.iter().filter(may_see).any(|(n, band)| self.seats[*n].tuner.is_on(&band.id));
            found |= offers.iter().any(here);
            shown.push(Band { id, on, ..first.clone() });
        }
        if !found {
            shown.push(Band { on: mine.is_well(), ..now.clone() });
        }
        shown
    }

    /// The id listeners know this radio's band by.
    pub fn shown_id(&self, tuner: &Arc<Tuner>, band: &str) -> String {
        let is = |(n, b): &(usize, Band)| b.id == band && Arc::ptr_eq(&self.seats[*n].tuner, tuner);
        self.buttons().into_iter().find(|b| b.offers.iter().any(is)).map_or_else(|| band.into(), |b| b.id)
    }

    /// The radio that is on this band, or has it.
    pub fn radio_on(&self, id: &str) -> Option<(Arc<Tuner>, Band)> {
        let button = self.buttons().into_iter().find(|b| b.id == id)?;
        let on = button.offers.iter().find(|(n, b)| self.seats[*n].tuner.bands.now().band.id == b.id);
        on.or(button.offers.first()).map(|(n, b)| (self.seats[*n].tuner.clone(), b.clone()))
    }

    /// Find a radio for the band somebody wants, and take them there if it is
    /// on already. The error is shown to them.
    pub fn ask(&mut self, who: ListenerId, role: Role, id: &str) -> Result<Found, String> {
        let buttons = self.buttons();
        let named = |b: &&Button| b.id == id || b.offers.iter().any(|(_, band)| band.id == id);
        let button = buttons.iter().find(named).ok_or("There is no such band.")?;
        let mut offers = button.offers.clone();
        offers.retain(|(_, b)| role == Role::Owner || !b.owner_only);
        let Some(name) = offers.first().map(|(_, b)| b.name.clone()) else {
            return Err("Only the owner can choose that band.".into());
        };
        let me = self.people.get_mut(&who).ok_or("You are not listening.")?;
        let is_here = |(n, b): &&(usize, Band)| {
            me.listens_to(&self.seats[*n].tuner) && self.seats[*n].tuner.bands.now().band.id == b.id
        };
        // One in trouble is no reason to stay if another radio has the band.
        if let Some((mine, _)) = offers.iter().find(is_here) {
            let well = |n: usize| self.seats[n].tuner.is_well();
            if well(*mine) || !offers.iter().any(|(n, _)| n != mine && well(*n)) {
                me.asked = None;
                return Err(format!("The radio is already on {name}."));
            }
        }
        let me = self.people.get(&who).ok_or("You are not listening.")?;
        // The only radio takes every wish, even while it is in trouble or on its way.
        let several = self.seats.len() > 1 || self.waits(who);
        if several {
            let trouble = offers.first().and_then(|(n, _)| self.seats[*n].tuner.known_trouble());
            offers.retain(|(n, _)| self.seats[*n].tuner.is_well());
            if offers.is_empty() {
                let why = trouble.filter(|_| role == Role::Owner).map_or(String::new(), |t| format!(" ({t})"));
                return Err(format!(
                    "{name} is not available right now, because its radio is not working{why}. Try again later."
                ));
            }
        }
        let offer = |(n, band): &(usize, Band)| {
            let seat = &self.seats[*n];
            Offer {
                seat: *n,
                on: several && seat.tuner.bands.heading() == band.id,
                mine: me.listens_to(&seat.tuner),
                others: self.people.iter().filter(|(id, p)| **id != who && p.uses(&seat.tuner)).count(),
                empty: seat.empty_since.map(|since| since.elapsed()),
            }
        };
        let way = choose(&offers.iter().map(offer).collect::<Vec<_>>());
        let radios = |seats: Vec<usize>| {
            let one = |n: usize| {
                let band = offers.iter().find(|(m, _)| *m == n).map(|(_, b)| b.clone());
                band.map(|b| (self.seats[n].tuner.clone(), b))
            };
            seats.into_iter().filter_map(one).collect::<Vec<_>>()
        };
        Ok(match way {
            Way::Join(n) => {
                if me.went.is_some_and(|at| at.elapsed() < BETWEEN_VISITS) {
                    return Err("That was quick. Try again in a second.".into());
                }
                let Some((tuner, band)) = radios(vec![n]).pop() else { return Ok(Found::Joined) };
                self.join(who, &tuner, &band);
                Found::Joined
            }
            Way::Free(seats) => Found::Free(radios(seats)),
            Way::InUse(seats) => Found::InUse(radios(seats)),
        })
    }

    /// Another radio that is on this band of `tuner`, or on its way there, for anyone to join.
    pub fn on_elsewhere(&self, tuner: &Arc<Tuner>, band: &str) -> Option<(Arc<Tuner>, Band)> {
        let is = |(n, b): &(usize, Band)| b.id == band && Arc::ptr_eq(&self.seats[*n].tuner, tuner);
        let button = self.buttons().into_iter().find(|b| b.offers.iter().any(is))?;
        let mut offers = button.offers.into_iter().map(|(n, b)| (self.seats[n].tuner.clone(), b));
        offers.find(|(t, b)| !Arc::ptr_eq(t, tuner) && !b.owner_only && t.is_well() && t.bands.heading() == b.id)
    }

    /// Somebody goes to a radio that is on this band, or will be in a moment.
    pub fn join(&mut self, who: ListenerId, tuner: &Arc<Tuner>, band: &Band) {
        self.send_to(who, tuner, band);
        // Otherwise they follow when it has arrived.
        if now_on(tuner, band) {
            self.arrived(tuner);
        }
    }

    /// Somebody goes to this radio once it is on this band.
    pub fn send_to(&mut self, who: ListenerId, tuner: &Arc<Tuner>, band: &Band) {
        if let Some(person) = self.people.get_mut(&who) {
            person.went = Some(Instant::now());
            person.asked = None;
            let going = Going { tuner: tuner.clone(), band: band.id.clone() };
            person.going = (!person.listens_to(tuner)).then_some(going);
        }
        self.count();
    }

    /// The radio is where it should be, so whoever waits for that goes there.
    pub fn arrived(&mut self, tuner: &Arc<Tuner>) {
        let now = tuner.bands.now().band.id;
        for person in self.people.values_mut() {
            let there = person.going.take_if(|g| Arc::ptr_eq(&g.tuner, tuner) && g.band == now);
            if let Some(Going { tuner, .. }) = there {
                person.place = Place { tuner, by: "you".into(), why: None };
            }
        }
        self.count();
        self.news.tell();
    }

    /// The radio does not get to this band, so nobody goes there.
    pub fn stranded(&mut self, tuner: &Arc<Tuner>, band: &str, asker: Option<ListenerId>, why: &str) {
        for (id, person) in &mut self.people {
            let waited = person.going.take_if(|g| Arc::ptr_eq(&g.tuner, tuner) && g.band == band).is_some();
            if waited || Some(*id) == asker {
                person.out.send(ServerMsg::Error { about: None, message: why.into() });
            }
        }
        self.count();
    }

    // Radios coming and going

    /// Use these radios from now on. Everyone on one that is gone goes to
    /// another, or to `lobby` while there is none for them. Gives back those that are gone.
    pub fn seat_all(&mut self, tuners: Vec<Arc<Tuner>>, lobby: impl Fn() -> Option<Arc<Tuner>>) -> Vec<Arc<Tuner>> {
        let mut old = std::mem::take(&mut self.seats);
        for tuner in tuners {
            let known = old.iter().position(|s| Arc::ptr_eq(&s.tuner, &tuner)).map(|n| old.swap_remove(n));
            let new = || Seat { votes: Votes::of_radio(tuner.number), tuner, empty_since: None, opened: None };
            self.seats.push(known.unwrap_or_else(new));
        }
        // Nobody can answer them any more, so whoever waits for an answer gets one.
        for seat in &mut old {
            if let Some(verdict) = seat.votes.withdraw() {
                self.announce(&seat.tuner, verdict);
            }
        }
        let gone: Vec<Arc<Tuner>> = old.into_iter().map(|s| s.tuner).collect();
        for tuner in &gone {
            self.move_out(tuner, &lobby);
        }
        self.count();
        self.news.tell();
        gone
    }

    pub fn heard_by(&self, session: &str) -> Vec<RadioNumber> {
        let theirs = self.people.values().filter(|p| p.session.as_deref() == Some(session));
        theirs.map(|p| p.place.tuner.number).collect()
    }

    fn move_out(&mut self, gone: &Arc<Tuner>, lobby: &impl Fn() -> Option<Arc<Tuner>>) {
        let device = gone.device().id;
        let old = gone.bands.now().band;
        let again = self.tuners().find(|t| t.is(&device)).cloned();
        let twin = self.tuners().find(|t| t.is_well() && same_band(&t.bands.now().band, &old)).cloned();
        let sent: Vec<ListenerId> = self.people.iter().filter(|(_, p)| p.uses(gone)).map(|(id, _)| *id).collect();
        for who in sent {
            let role = self.people.get(&who).map_or(Role::Visitor, |p| p.out.role());
            // A single radio takes its listeners along when it starts anew.
            let same = again.clone().filter(|t| role == Role::Owner || !hidden(t) || self.seats.len() == 1);
            let other = same.or(twin.clone().filter(|t| role == Role::Owner || !hidden(t)));
            let other = other.or_else(|| self.open_radio(role));
            let waits = other.is_none();
            let Some(tuner) = other.or_else(lobby) else { continue };
            let Some(person) = self.people.get_mut(&who) else { continue };
            if person.going.take_if(|g| Arc::ptr_eq(&g.tuner, gone)).is_some() {
                let message = "The owner turned off the radio that was to take you there.".into();
                person.out.send(ServerMsg::Error { about: None, message });
            }
            if person.listens_to(gone) {
                let new = tuner.bands.now().band;
                let why = if waits {
                    let old = &old.name;
                    format!("The owner turned off the radio for {old}. {NOTHING_FREE} Your windows for {old} are kept.")
                } else if again.is_some() || same_band(&new, &old) {
                    "The owner changed the radio you listen to. It goes on from here.".into()
                } else {
                    let (old, new) = (&old.name, &new.name);
                    format!("The owner turned off the radio for {old}. This is {new}. Your windows for {old} are kept.")
                };
                person.place = Place { tuner, by: "the owner".into(), why: Some(why) };
            }
        }
    }

    /// This radio goes to a band that is only for the owner, so everyone else on it goes
    /// to another one, or to `lobby` while there is none for them. A single radio takes
    /// everyone along.
    pub fn leave_to_owner(&mut self, tuner: &Arc<Tuner>, lobby: impl Fn() -> Option<Arc<Tuner>>) {
        if self.seats.len() < 2 || !goes_to_owner(tuner) {
            return;
        }
        let old = tuner.bands.now().band.name;
        let is_guest = |p: &Person| p.out.role() != Role::Owner && p.uses(tuner);
        let guests: Vec<ListenerId> = self.people.iter().filter(|(_, p)| is_guest(p)).map(|(id, _)| *id).collect();
        for who in guests {
            let other = self.open_radio(Role::Visitor);
            let waits = other.is_none();
            let Some(new) = other.or_else(&lobby) else { continue };
            let Some(person) = self.people.get_mut(&who) else { continue };
            if person.going.take_if(|g| Arc::ptr_eq(&g.tuner, tuner)).is_some() {
                let message = "The owner needs the radio that was to take you there.".into();
                person.out.send(ServerMsg::Error { about: None, message });
            }
            if person.listens_to(tuner) {
                let why = if waits {
                    format!("{NOTHING_FREE} Your windows for {old} are kept.")
                } else {
                    let new = new.bands.now().band.name;
                    format!("The owner needs the radio for {old}. This is {new}. Your windows for {old} are kept.")
                };
                person.place = Place { tuner: new, by: "the owner".into(), why: Some(why) };
            }
        }
        self.count();
        self.news.tell();
    }

    // Words to people

    pub fn tell(&self, message: &ServerMsg) {
        for person in self.people.values() {
            person.out.send(message.clone());
        }
    }

    /// Tell those who listen to this radio, but not the one who asked.
    pub fn tell_others_at(&self, tuner: &Arc<Tuner>, asker: ListenerId, message: &ServerMsg) {
        for (_, p) in self.people.iter().filter(|(id, p)| **id != asker && p.uses(tuner)) {
            p.out.send(message.clone());
        }
    }

    pub fn tell_one(&self, who: ListenerId, message: ServerMsg) {
        if let Some(person) = self.people.get(&who) {
            person.out.send(message);
        }
    }

    /// Tell those who listen to this radio, and whoever asked for something of it.
    pub fn tell_those_at(&self, tuner: &Arc<Tuner>, asker: Option<ListenerId>, message: &ServerMsg) {
        for (_, p) in self.people.iter().filter(|(id, p)| p.uses(tuner) || Some(**id) == asker) {
            p.out.send(message.clone());
        }
    }

    pub fn announce(&mut self, tuner: &Arc<Tuner>, v: Verdict) {
        self.no_longer_waits(v.asker, v.ask);
        let message = ServerMsg::BandAnswer { ask: v.ask, moved: v.moved, yes: v.yes, no: v.no };
        self.tell_those_at(tuner, Some(v.asker), &message);
    }

    /// Someone is asking the others.
    pub fn waits_for(&mut self, who: ListenerId, ask: u32) {
        if let Some(person) = self.people.get_mut(&who) {
            person.asked = Some(ask);
        }
    }

    /// The question is settled. False if whoever asked has chosen something else meanwhile.
    pub fn no_longer_waits(&mut self, who: ListenerId, ask: u32) -> bool {
        self.people.get_mut(&who).is_some_and(|p| p.asked.take_if(|a| *a == ask).is_some())
    }

    /// Called now and then: forget who was refused longer ago than it matters.
    pub fn tidy(&mut self, now: Instant) {
        self.seats.iter_mut().for_each(|s| s.votes.tidy(now));
    }

    /// Why this person may not ask anybody anything now, on whichever radio.
    pub fn bars(&self, asker: Voter) -> Option<String> {
        self.seats.iter().find_map(|s| s.votes.bars(Instant::now(), asker))
    }

    pub fn voters(&self, tuner: &Arc<Tuner>) -> Vec<Voter> {
        let here = self.people.iter().filter(|(_, p)| p.uses(tuner));
        here.map(|(id, p)| Voter::new(*id, p.address)).collect()
    }

    /// An answer to a question. Gives the radio it was about when that settles it.
    pub fn answer(&mut self, who: ListenerId, ask: u32, yes: bool) -> Option<(Arc<Tuner>, Verdict)> {
        let voter = Voter::new(who, self.people.get(&who)?.address);
        self.seats.iter_mut().find_map(|s| Some((s.tuner.clone(), s.votes.answer(Instant::now(), voter, ask, yes)?)))
    }
}

fn now_on(tuner: &Tuner, band: &Band) -> bool {
    tuner.bands.now().band.id == band.id && tuner.bands.heading() == band.id
}

/// On a band that is only for the owner, or on its way to one.
pub(crate) fn hidden(tuner: &Tuner) -> bool {
    tuner.bands.now().band.owner_only || goes_to_owner(tuner)
}

/// Where it will be, or stays, is only for the owner.
fn goes_to_owner(tuner: &Tuner) -> bool {
    tuner.bands.find(&tuner.bands.heading()).is_some_and(|b| b.owner_only)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(seat: usize) -> Offer {
        Offer { seat, on: false, mine: false, others: 1, empty: None }
    }
    fn empty(seat: usize, seconds: u64) -> Offer {
        Offer { others: 0, empty: Some(Duration::from_secs(seconds)), ..offer(seat) }
    }

    #[test]
    fn a_band_that_is_on_is_joined_where_most_people_are() {
        let on = |seat, others| Offer { on: true, others, ..offer(seat) };
        assert_eq!(choose(&[empty(0, 99), on(1, 1), on(2, 5), on(3, 5)]), Way::Join(2));
        assert_eq!(choose(&[on(0, 0), empty(1, 99)]), Way::Join(0));
    }

    #[test]
    fn then_a_radio_nobody_uses_moves_and_people_are_asked_last() {
        let mine = Offer { mine: true, others: 0, ..offer(0) };
        assert_eq!(choose(&[mine, empty(1, 5), empty(2, 50), offer(3)]), Way::Free(vec![2, 1]));
        // Alone on their own radio, they disturb nobody there.
        assert_eq!(choose(&[offer(1), mine]), Way::InUse(vec![0, 1]));
        let crowd = |seat, others| Offer { others, ..offer(seat) };
        let mine = Offer { mine: true, ..crowd(2, 3) };
        assert_eq!(choose(&[crowd(0, 9), crowd(1, 3), mine]), Way::InUse(vec![2, 1, 0]));
        assert_eq!(choose(&[Offer { mine: true, others: 0, ..offer(0) }]), Way::InUse(vec![0]), "the only radio");
    }
}
