//! Counting things that must not run out: connections, receivers, engines.

use crate::{
    address::{home, networks},
    lock,
};
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

/// Kept free for the owner, so a full house can't lock them out.
const OWNER_RESERVE: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Visitor(IpAddr),
    Owner,
    /// Shared work, such as a decoder several people read.
    Server,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Full {
    Everyone,
    Address,
}

/// What each network uses of something. The caller keeps the total.
#[derive(Debug, Default)]
pub struct Shares(HashMap<(IpAddr, u8), u32>);

impl Shares {
    /// Whether `ip` may use `more`. A wide network may use a few times what one
    /// address may, but no more than half of everything.
    pub fn allow(&self, ip: IpAddr, more: u32, per_address: u32, total: u32) -> bool {
        networks(ip).into_iter().all(|(network, times)| {
            let most = per_address.saturating_mul(times).min(per_address.max(total / 2));
            self.0.get(&network).copied().unwrap_or(0).saturating_add(more) <= most
        })
    }

    pub fn add(&mut self, ip: IpAddr, more: u32) {
        for (network, _) in networks(ip) {
            *self.0.entry(network).or_default() += more;
        }
    }

    pub fn give_back(&mut self, ip: IpAddr, less: u32) {
        for (network, _) in networks(ip) {
            if let Some(used) = self.0.get_mut(&network) {
                *used = used.saturating_sub(less);
                if *used == 0 {
                    self.0.remove(&network);
                }
            }
        }
    }
}

/// A radio that is on, for counting what it uses. Different for every start.
pub type RadioNumber = u64;

/// What each radio uses of something. Half of everything is promised to the
/// radios in equal parts, so a busy one always leaves the others some. The
/// other half goes to whoever comes first. The caller keeps the total.
#[derive(Debug, Default)]
pub struct Promises {
    on: Vec<RadioNumber>,
    used: HashMap<RadioNumber, u32>,
}

impl Promises {
    /// Whether `radio` may use `more` when all together use `used` of `total`.
    pub fn allow(&self, radio: RadioNumber, more: u32, used: u32, total: u32) -> bool {
        let part = total.div_ceil(2 * self.on.len().max(1) as u32);
        let uses = |r: &RadioNumber| self.used.get(r).copied().unwrap_or(0);
        if uses(&radio).saturating_add(more) <= part {
            return true;
        }
        let still_promised: u32 = self.on.iter().filter(|r| **r != radio).map(|r| part.saturating_sub(uses(r))).sum();
        used.saturating_add(more).saturating_add(still_promised) <= total
    }

    pub fn set_radios(&mut self, on: Vec<RadioNumber>) {
        self.on = on;
    }

    pub fn add(&mut self, radio: RadioNumber, more: u32) {
        *self.used.entry(radio).or_default() += more;
    }

    pub fn give_back(&mut self, radio: RadioNumber, less: u32) {
        if let Some(used) = self.used.get_mut(&radio) {
            *used = used.saturating_sub(less);
            if *used == 0 {
                self.used.remove(&radio);
            }
        }
    }
}

#[derive(Debug)]
pub struct Slots {
    total: AtomicUsize,
    per_address: usize,
    used: Mutex<Used>,
}

#[derive(Debug, Default)]
struct Used {
    total: usize,
    /// How many of those are the owner's.
    owner: usize,
    shares: Shares,
    radios: Promises,
}

/// Slots as one radio may take them.
#[derive(Debug, Clone)]
pub struct RadioSlots {
    slots: Arc<Slots>,
    radio: RadioNumber,
}

impl RadioSlots {
    pub fn take(&self, who: Who) -> Result<Slot, Full> {
        self.slots.take_on(who, Some(self.radio))
    }
}

/// One taken slot, given back when dropped.
#[derive(Debug)]
pub struct Slot {
    slots: Arc<Slots>,
    who: Who,
    radio: Option<RadioNumber>,
}

/// How long a program may take to end after it is stopped.
pub const ENDING: Duration = Duration::from_secs(3);

/// The place of a program. It stays taken until the program has really ended,
/// so nobody can pile them up by opening and closing quickly.
#[derive(Debug)]
pub struct ProgramSlot(Option<Slot>);

impl ProgramSlot {
    pub fn new(slot: Slot) -> Self {
        Self(Some(slot))
    }
}

impl Drop for ProgramSlot {
    fn drop(&mut self) {
        // Outside the runtime, as when the server stops, nobody is waiting for it.
        if let (Some(slot), Ok(runtime)) = (self.0.take(), tokio::runtime::Handle::try_current()) {
            runtime.spawn(async move {
                tokio::time::sleep(ENDING).await;
                drop(slot);
            });
        }
    }
}

impl Slots {
    pub fn new(total: usize, per_address: usize) -> Arc<Self> {
        Arc::new(Self { total: total.into(), per_address, used: Mutex::default() })
    }

    /// Another number from now on. Whoever has one keeps it.
    pub fn set_total(&self, total: usize) {
        self.total.store(total, Ordering::Relaxed);
    }

    pub fn on(self: &Arc<Self>, radio: RadioNumber) -> RadioSlots {
        RadioSlots { slots: self.clone(), radio }
    }

    /// Which radios are on, and so have a part of these promised.
    pub fn set_radios(&self, on: Vec<RadioNumber>) {
        lock(&self.used).radios.set_radios(on);
    }

    pub fn take(self: &Arc<Self>, who: Who) -> Result<Slot, Full> {
        self.take_of(who, self.per_address)
    }

    /// With another limit for this one address.
    pub fn take_of(self: &Arc<Self>, who: Who, per_address: usize) -> Result<Slot, Full> {
        self.take_within(who, None, per_address)
    }

    fn take_on(self: &Arc<Self>, who: Who, radio: Option<RadioNumber>) -> Result<Slot, Full> {
        self.take_within(who, radio, self.per_address)
    }

    fn take_within(self: &Arc<Self>, who: Who, radio: Option<RadioNumber>, per_address: usize) -> Result<Slot, Full> {
        let mut used = lock(&self.used);
        let all = self.total.load(Ordering::Relaxed);
        // There can be more than `all`, after it was lowered: the reserve comes on top of them.
        let total = if who == Who::Owner { all.max(used.total - used.owner) + OWNER_RESERVE } else { all };
        if used.total >= total {
            return Err(Full::Everyone);
        }
        let promised = |r| !used.radios.allow(r, 1, used.total as u32, all as u32);
        if who != Who::Owner && radio.is_some_and(promised) {
            return Err(Full::Everyone);
        }
        if let Who::Visitor(ip) = who {
            if !used.shares.allow(ip, 1, per_address as u32, all as u32) {
                return Err(Full::Address);
            }
            used.shares.add(ip, 1);
        }
        used.total += 1;
        used.owner += usize::from(who == Who::Owner);
        if let Some(radio) = radio {
            used.radios.add(radio, 1);
        }
        Ok(Slot { slots: self.clone(), who, radio })
    }

    pub fn used(&self) -> usize {
        lock(&self.used).total
    }
}

impl Slot {
    /// Use it on another radio. False, and nothing changes, if that one has no room.
    pub fn follow(&mut self, radio: RadioNumber) -> bool {
        let mut used = lock(&self.slots.used);
        if let Some(old) = self.radio {
            used.radios.give_back(old, 1);
        }
        let others = used.total.saturating_sub(1) as u32;
        let fits = self.who == Who::Owner
            || used.radios.allow(radio, 1, others, self.slots.total.load(Ordering::Relaxed) as u32);
        if fits {
            self.radio = Some(radio);
        }
        if let Some(now) = self.radio {
            used.radios.add(now, 1);
        }
        fits
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut used = lock(&self.slots.used);
        used.total -= 1;
        used.owner -= usize::from(self.who == Who::Owner);
        if let Some(radio) = self.radio {
            used.radios.give_back(radio, 1);
        }
        if let Who::Visitor(ip) = self.who {
            used.shares.give_back(ip, 1);
        }
    }
}

/// Lets a burst through, then a steady rate. The caller waits instead of
/// dropping messages, so the last position of a drag always arrives.
#[derive(Debug)]
pub struct Pace {
    gap: Duration,
    burst: Duration,
    next: Instant,
}

impl Pace {
    pub fn new(per_second: u32, now: Instant) -> Self {
        let gap = Duration::from_secs(1) / per_second.max(1);
        Self { gap, burst: Duration::from_secs(1), next: now }
    }

    /// How long to wait before handling one more message.
    pub fn wait(&mut self, now: Instant) -> Duration {
        self.next = self.next.max(now) + self.gap;
        self.next.saturating_duration_since(now + self.burst)
    }
}

/// Says beforehand that something ends, and then that it does.
#[derive(Debug, Default)]
pub struct Countdown {
    told: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Look {
    Fine,
    /// Say now that this much is left.
    Tell(Duration),
    Over,
}

impl Countdown {
    /// Something that began at `since` may take `limit`, and is told of `notice` before
    /// the end, or earlier where that would be most of it. It never ends without
    /// that notice, also when the limit is new. No `limit` means none.
    pub fn look(&mut self, since: Instant, now: Instant, limit: Duration, notice: Duration) -> Look {
        let notice = notice.min(limit / 4);
        let used = now.saturating_duration_since(since);
        if limit.is_zero() || used + notice < limit || self.told.is_some_and(|told| since > told) {
            self.told = None;
            return Look::Fine;
        }
        match self.told {
            None => {
                self.told = Some(now);
                Look::Tell(notice)
            }
            Some(told) if used >= limit && now.saturating_duration_since(told) >= notice => Look::Over,
            Some(_) => Look::Fine,
        }
    }
}

/// How long visitors have been here in one go. Nobody is recognized: whoever comes
/// back from a home that someone just left goes on with that one's time, so that
/// loading the page again starts nothing anew.
#[derive(Debug, Default)]
pub struct Stays(Mutex<HashMap<IpAddr, Vec<Been>>>);

#[derive(Debug, Clone, Copy)]
struct Been {
    began: Instant,
    left: Option<Instant>,
    /// They left because their time was up.
    over: bool,
}

/// One visitor's time, from when they came until this is dropped.
#[derive(Debug)]
pub struct Stay {
    stays: Arc<Stays>,
    home: IpAddr,
    pub began: Instant,
    over: bool,
}

impl Stays {
    /// Beyond this many homes, those who come are not timed together.
    const HOMES: usize = 10_000;

    /// The error says how much of the `pause` is left. Without `limited` there is none.
    pub fn come(self: &Arc<Self>, ip: IpAddr, now: Instant, pause: Duration, limited: bool) -> Result<Stay, Duration> {
        let home = home(ip);
        let mut all = lock(&self.0);
        if all.len() >= Self::HOMES {
            all.retain(|_, been| matters(been, now, pause));
        }
        // Made last: dropping one needs the lock that is held here.
        let stay = |began| Stay { stays: self.clone(), home, began, over: false };
        if all.len() >= Self::HOMES && !all.contains_key(&home) {
            return Ok(stay(now));
        }
        let been = all.entry(home).or_default();
        matters(been, now, pause);
        if limited && let Some(left) = been.iter().filter(|b| b.over).filter_map(|b| b.left).max() {
            return Err(pause.saturating_sub(now.saturating_duration_since(left)));
        }
        match been.iter_mut().filter(|b| b.left.is_some() && !b.over).max_by_key(|b| b.left) {
            Some(before) => {
                before.left = None;
                Ok(stay(before.began))
            }
            None => {
                been.push(Been { began: now, left: None, over: false });
                Ok(stay(now))
            }
        }
    }

    /// Called now and then: forget who left longer ago than a `pause` lasts.
    pub fn tidy(&self, now: Instant, pause: Duration) {
        lock(&self.0).retain(|_, been| matters(been, now, pause));
    }
}

/// Take away who left longer ago than a `pause` lasts. Whether anybody is left.
fn matters(been: &mut Vec<Been>, now: Instant, pause: Duration) -> bool {
    been.retain(|b| b.left.is_none_or(|left| now.saturating_duration_since(left) < pause));
    !been.is_empty()
}

impl Stay {
    /// Their time is up, so the pause begins when this is dropped.
    pub fn is_over(&mut self) {
        self.over = true;
    }

    fn leave(&self, now: Instant) {
        let mut all = lock(&self.stays.0);
        let been =
            all.get_mut(&self.home).and_then(|all| all.iter_mut().find(|b| b.left.is_none() && b.began == self.began));
        if let Some(been) = been {
            (been.left, been.over) = (Some(now), self.over);
        }
    }
}

impl Drop for Stay {
    fn drop(&mut self) {
        self.leave(Instant::now());
    }
}

/// A few tries per address in each window.
#[derive(Debug)]
pub struct Tries {
    by_network: Mutex<HashMap<(IpAddr, u8), (Instant, u32)>>,
    window: Duration,
    allowed: u32,
}

/// For guessing keys.
impl Default for Tries {
    fn default() -> Self {
        Self::new(5, Duration::from_secs(60))
    }
}

impl Tries {
    /// Beyond this many networks at once, the oldest are forgotten. Refusing everyone
    /// instead would let a crowd keep the owner out.
    const ADDRESSES: usize = 10_000;

    pub fn new(allowed: u32, window: Duration) -> Self {
        Self { by_network: Mutex::default(), window, allowed }
    }

    /// Whether this address has none left. Doesn't count as one.
    pub fn spent(&self, ip: IpAddr, now: Instant) -> bool {
        let tries = lock(&self.by_network);
        networks(ip).into_iter().any(|(network, times)| {
            let recent = tries.get(&network).filter(|(since, _)| now.duration_since(*since) < self.window);
            recent.is_some_and(|(_, count)| *count >= self.allowed * times)
        })
    }

    /// How many networks are remembered.
    #[cfg(test)]
    pub fn networks(&self) -> usize {
        lock(&self.by_network).len()
    }

    /// Called now and then: forget everyone whose time is over.
    pub fn tidy(&self, now: Instant) {
        lock(&self.by_network).retain(|_, (since, _)| now.saturating_duration_since(*since) < self.window);
    }

    pub fn allow(&self, ip: IpAddr, now: Instant) -> bool {
        let mut tries = lock(&self.by_network);
        if tries.len() >= Self::ADDRESSES {
            tries.retain(|_, (since, _)| now.duration_since(*since) < self.window);
        }
        let networks = networks(ip);
        let is_spent = |(network, times): &((IpAddr, u8), u32)| {
            let recent = tries.get(network).filter(|(since, _)| now.duration_since(*since) < self.window);
            recent.is_some_and(|(_, count)| *count >= self.allowed * times)
        };
        // Whoever is refused leaves no trace, or one home could fill the table.
        if networks.iter().any(is_spent) {
            return false;
        }
        while tries.len() + networks.len() > Self::ADDRESSES {
            let Some(oldest) = tries.iter().min_by_key(|(_, (since, _))| *since).map(|(network, _)| *network) else {
                break;
            };
            tries.remove(&oldest);
        }
        for (network, _) in networks {
            let (since, count) = tries.entry(network).or_insert((now, 0));
            if now.duration_since(*since) >= self.window {
                (*since, *count) = (now, 0);
            }
            *count += 1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv6Addr;

    fn visitor(n: u8) -> Who {
        Who::Visitor([10, 0, 0, n].into())
    }

    #[tokio::test(start_paused = true)]
    async fn a_program_keeps_its_place_until_it_has_ended() {
        let slots = Slots::new(10, 2);
        let who = Who::Visitor("10.0.0.1".parse().expect("address"));
        for _ in 0..2 {
            drop(ProgramSlot::new(slots.take(who).expect("room")));
        }
        tokio::task::yield_now().await;
        assert!(slots.take(who).is_err(), "both are still ending");
        assert!(slots.take(Who::Visitor("10.0.0.2".parse().expect("address"))).is_ok(), "others are not held up");
        tokio::time::sleep(ENDING + Duration::from_millis(10)).await;
        assert!(slots.take(who).is_ok());
    }

    #[test]
    fn slots_come_back() {
        let slots = Slots::new(3, 2);
        let a = slots.take(visitor(1)).expect("first");
        let _b = slots.take(visitor(1)).expect("second");
        assert_eq!(slots.take(visitor(1)).err(), Some(Full::Address));
        let _c = slots.take(visitor(2)).expect("another address");
        assert_eq!(slots.take(visitor(3)).err(), Some(Full::Everyone));
        assert!(slots.take(Who::Owner).is_ok());
        drop(a);
        assert_eq!(slots.used(), 2);
        assert!(slots.take(visitor(1)).is_ok());
    }

    #[test]
    fn one_address_can_have_a_limit_of_its_own() {
        let slots = Slots::new(40, 2);
        let here: Vec<_> = (0..10).filter_map(|_| slots.take_of(visitor(1), 5).ok()).collect();
        let others: Vec<_> = (0..10).filter_map(|_| slots.take(visitor(2)).ok()).collect();
        assert_eq!((here.len(), others.len()), (5, 2));
    }

    #[test]
    fn a_lower_number_does_not_lock_the_owner_out() {
        let slots = Slots::new(40, 40);
        let mut here: Vec<_> = (0..40).map(|n| slots.take(visitor(n)).expect("there is room")).collect();
        slots.set_total(5);
        let own: Vec<_> = (0..OWNER_RESERVE).map(|_| slots.take(Who::Owner).expect("the reserve")).collect();
        assert_eq!(slots.take(Who::Owner).err(), Some(Full::Everyone), "no more than the reserve");
        assert_eq!(slots.take(visitor(50)).err(), Some(Full::Everyone));
        drop(own);
        here.truncate(5);
        assert_eq!(slots.take(visitor(50)).err(), Some(Full::Everyone));
        here.truncate(4);
        assert!(slots.take(visitor(50)).is_ok());
    }

    #[test]
    fn a_busy_radio_leaves_some_for_the_others() {
        let slots = Slots::new(8, 8);
        slots.set_radios(vec![1, 2]);
        let mut busy: Vec<Slot> = (0..20).filter_map(|n| slots.on(1).take(visitor(n)).ok()).collect();
        assert_eq!(busy.len(), 6, "a quarter is promised to the other");
        let mut other: Vec<Slot> = (0..20).filter_map(|n| slots.on(2).take(visitor(n)).ok()).collect();
        assert_eq!(other.len(), 2);
        assert!(slots.on(1).take(Who::Owner).is_ok(), "the owner's reserve");
        // One of them goes over to the busy radio, which has no room for them.
        assert!(!other[0].follow(1));
        assert!(busy[0].follow(2), "but the other way it has");
        busy.clear();
        assert!(other[0].follow(1));
        // Alone again, it may have everything.
        slots.set_radios(vec![1]);
        drop(other);
        assert_eq!((0..20).map(|n| slots.on(1).take(visitor(n))).collect::<Vec<_>>().iter().flatten().count(), 8);
        assert_eq!(slots.used(), 0);
        assert!(lock(&slots.used).radios.used.is_empty());
    }

    #[test]
    fn many_networks_of_one_home_share_a_limit() {
        let one_of = |n: u16, home: u16| Who::Visitor(Ipv6Addr::new(0x2001, 0xdb8, home, n, 0, 0, 0, 0).into());
        let slots = Slots::new(100, 8);
        let mut held: Vec<Slot> = (0..256).filter_map(|n| slots.take(one_of(n, 1)).ok()).collect();
        assert_eq!(held.len(), 16, "one /56");
        held.extend((0..=255).flat_map(|n| slots.take(one_of(n << 8, 1))));
        assert_eq!(held.len(), 32, "one /48");
        assert!(slots.take(one_of(0, 2)).is_ok());
        drop(held);
        assert_eq!(slots.used(), 0);
        assert!(lock(&slots.used).shares.0.is_empty());

        let (tries, now) = (Tries::default(), Instant::now());
        let guesses = (0..100).filter(|n| tries.allow(Ipv6Addr::new(1, 2, 3, *n, 0, 0, 0, 0).into(), now)).count();
        assert_eq!(guesses, 10);
    }

    #[test]
    fn floods_are_slowed_to_the_rate() {
        let now = Instant::now();
        let mut pace = Pace::new(10, now);
        let waits: Vec<_> = (0..20).map(|_| pace.wait(now)).collect();
        assert!(waits[..10].iter().all(Duration::is_zero));
        assert_eq!(waits[19].as_millis(), 1000);
        assert!(pace.wait(now + Duration::from_secs(5)).is_zero());
    }

    #[test]
    fn an_end_is_always_told_before() {
        let (start, s) = (Instant::now(), Duration::from_secs);
        let mut time = Countdown::default();
        let mut at = |n: u64, limit: u64| time.look(start, start + s(n), s(limit), s(300));
        assert_eq!([at(0, 0), at(9999, 0), at(3000, 3600)], [Look::Fine, Look::Fine, Look::Fine]);
        assert_eq!([at(3300, 3600), at(3301, 3600), at(3599, 3600)], [Look::Tell(s(300)), Look::Fine, Look::Fine]);
        assert_eq!(at(3600, 3600), Look::Over);
        // More time was given, so there is another notice.
        assert_eq!([at(3601, 7200), at(6900, 7200)], [Look::Fine, Look::Tell(s(300))]);
        // A new limit that has passed already still leaves the time of a notice.
        let mut late = Countdown::default();
        let mut at = |n: u64| late.look(start, start + s(n), s(600), s(300));
        assert_eq!([at(5000), at(5149), at(5150)], [Look::Tell(s(150)), Look::Fine, Look::Over]);
        // Whoever does something after being asked is not idle any more.
        let mut idle = Countdown::default();
        assert_eq!(idle.look(start, start + s(480), s(600), s(120)), Look::Tell(s(120)));
        assert_eq!(idle.look(start + s(500), start + s(600), s(600), s(120)), Look::Fine);
        assert_eq!(idle.look(start + s(500), start + s(980), s(600), s(120)), Look::Tell(s(120)));
    }

    #[test]
    fn loading_the_page_again_starts_no_new_time() {
        let (stays, start, s) = (Arc::new(Stays::default()), Instant::now(), Duration::from_secs);
        let (ip, pause) = ("203.0.113.1".parse().expect("address"), s(900));
        let come = |n: u64| stays.come(ip, start + s(n), pause, true);
        let end = |stay: Stay, n: u64| {
            stay.leave(start + s(n));
            std::mem::forget(stay); // it left at that time, not now
        };
        let first = come(0).expect("in");
        let neighbor = come(10).expect("in");
        assert_eq!(neighbor.began, start + s(10), "two at once have a time each");
        end(first, 100);
        let mut again = come(160).expect("in");
        assert_eq!(again.began, start);
        again.is_over();
        end(again, 3600);
        assert_eq!(come(3700).expect_err("a pause"), s(800));
        assert!(stays.come("203.0.113.2".parse().expect("address"), start + s(3700), pause, true).is_ok());
        assert!(stays.come(ip, start + s(3700), pause, false).is_ok(), "the owner switched it off");
        assert_eq!(come(4500).expect("in").began, start + s(4500), "after the pause everything is new");
        end(neighbor, 5000);
        assert_eq!(come(5900).expect("in").began, start + s(5900), "also after leaving for that long");
    }

    #[test]
    fn many_homes_cost_little() {
        let stays = Arc::new(Stays::default());
        let all: Vec<Stay> = (0..Stays::HOMES as u32 + 50)
            .map(|n| stays.come(std::net::Ipv4Addr::from(n).into(), Instant::now(), Duration::ZERO, true).expect("in"))
            .collect();
        assert_eq!(lock(&stays.0).len(), Stays::HOMES);
        drop(all);
        stays.come([1, 1, 1, 1].into(), Instant::now(), Duration::ZERO, true).expect("in");
        assert!(lock(&stays.0).len() < 3);
    }

    #[test]
    fn guessing_is_limited_per_address() {
        let (tries, now) = (Tries::default(), Instant::now());
        let (a, b) = ([1, 1, 1, 1].into(), [2, 2, 2, 2].into());
        assert!((0..5).all(|_| tries.allow(a, now)));
        assert!(tries.spent(a, now) && !tries.spent(b, now) && !tries.spent(a, now + Duration::from_secs(60)));
        assert!(!tries.allow(a, now));
        assert!(tries.allow(b, now));
        assert!(tries.allow(a, now + Duration::from_secs(61)));
    }

    #[test]
    fn a_crowd_of_guessers_keeps_nobody_else_out() {
        let (tries, now) = (Tries::default(), Instant::now());
        // All the networks one home can have.
        for n in 0..20_000 {
            tries.allow(Ipv6Addr::new(0x2001, 0xdb8, 1, n, 0, 0, 0, 0).into(), now);
        }
        assert!(lock(&tries.by_network).len() < 100, "what is refused is not kept");
        // And many homes.
        for n in 0..Tries::ADDRESSES as u32 + 500 {
            assert!(tries.allow(std::net::Ipv4Addr::from(n).into(), now + Duration::from_millis(n.into()) / 1000));
        }
        assert!(lock(&tries.by_network).len() <= Tries::ADDRESSES);
        assert!(tries.allow([203, 0, 113, 1].into(), now + Duration::from_secs(20)));
    }
}
