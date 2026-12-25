//! How much signal work all receivers together may ask for. Counting them is
//! not enough: broadcast FM takes ten times the work of a voice receiver.

use crate::{
    limits::{Full, Promises, RadioNumber, Shares, Who},
    lock,
};
use cq_proto::{Clarity, Mode, RxSpec};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// Kept free for the owner, in microseconds per block.
const OWNER_RESERVE: u32 = 1000;
/// One percent of a core, in microseconds per block of 20 ms.
const PERCENT: u32 = 200;

/// Costs are the microseconds one block of 20 ms takes, as given by
/// [`crate::parts::Dsp::cost`].
#[derive(Debug)]
pub struct Budget {
    total: u32,
    per_address: u32,
    used: Mutex<Used>,
}

#[derive(Debug, Default)]
struct Used {
    total: u32,
    shares: Shares,
    radios: Promises,
    /// Everyone's receivers and how many hold each. Equal ones are worked out once.
    holders: HashMap<Key, u32>,
}

/// A receiver on one radio in a form that can be looked up.
type Key = (RadioNumber, u64, Mode, u32, u32, bool, Clarity);

fn key(radio: RadioNumber, s: &RxSpec) -> Key {
    (radio, s.freq_hz.to_bits(), s.mode, s.low_hz.to_bits(), s.high_hz.to_bits(), s.quiet_gaps, s.clarity)
}

/// One receiver's part of the budget, given back when dropped.
#[derive(Debug)]
pub struct Work {
    budget: Arc<Budget>,
    who: Who,
    key: Key,
    cost: u32,
}

impl Budget {
    /// Both in percent of one processor core.
    pub fn new(total: u32, per_address: u32) -> Arc<Self> {
        let us = |percent: u32| percent.saturating_mul(PERCENT);
        Arc::new(Self { total: us(total), per_address: us(per_address), used: Mutex::default() })
    }

    /// Which radios are on, and so have a part of it promised.
    pub fn set_radios(&self, on: Vec<RadioNumber>) {
        lock(&self.used).radios.set_radios(on);
    }

    /// Whether someone has this very receiver, so that one more adds no work.
    pub fn is_shared(&self, radio: RadioNumber, spec: &RxSpec) -> bool {
        lock(&self.used).holders.contains_key(&key(radio, spec))
    }

    pub fn take(self: &Arc<Self>, who: Who, radio: RadioNumber, spec: &RxSpec, cost: u32) -> Result<Work, Full> {
        let key = key(radio, spec);
        let mut used = lock(&self.used);
        self.check(&used, who, &key, cost)?;
        used.add(who, key, cost);
        Ok(Work { budget: self.clone(), who, key, cost })
    }

    fn check(&self, used: &Used, who: Who, key: &Key, cost: u32) -> Result<(), Full> {
        let more = if used.holders.contains_key(key) { 0 } else { cost };
        let total = if who == Who::Owner { self.total.saturating_add(OWNER_RESERVE) } else { self.total };
        if used.total + more > total {
            return Err(Full::Everyone);
        }
        if who != Who::Owner && more > 0 && !used.radios.allow(key.0, more, used.total, self.total) {
            return Err(Full::Everyone);
        }
        match who {
            Who::Visitor(ip) if !used.shares.allow(ip, cost, self.per_address, self.total) => Err(Full::Address),
            _ => Ok(()),
        }
    }
}

impl Work {
    pub fn cost(&self) -> u32 {
        self.cost
    }

    /// Exchange for the work of other settings, or keep the old when there is no room.
    pub fn change(&mut self, spec: &RxSpec, cost: u32) -> Result<(), Full> {
        self.exchange(key(self.key.0, spec), cost)
    }

    /// The same receiver on another radio, if there is room for it.
    pub fn follow(&mut self, radio: RadioNumber) -> Result<(), Full> {
        let mut next = self.key;
        next.0 = radio;
        self.exchange(next, self.cost)
    }

    fn exchange(&mut self, next: Key, cost: u32) -> Result<(), Full> {
        let mut used = lock(&self.budget.used);
        used.remove(self.who, &self.key, self.cost);
        let answer = self.budget.check(&used, self.who, &next, cost);
        if answer.is_ok() {
            (self.key, self.cost) = (next, cost);
        }
        used.add(self.who, self.key, self.cost);
        answer
    }
}

impl Used {
    fn add(&mut self, who: Who, key: Key, cost: u32) {
        let holders = self.holders.entry(key).or_default();
        *holders += 1;
        if *holders == 1 {
            self.total += cost;
            self.radios.add(key.0, cost);
        }
        if let Who::Visitor(ip) = who {
            self.shares.add(ip, cost);
        }
    }

    fn remove(&mut self, who: Who, key: &Key, cost: u32) {
        if let Some(holders) = self.holders.get_mut(key) {
            *holders -= 1;
            if *holders == 0 {
                self.holders.remove(key);
                self.total -= cost;
                self.radios.give_back(key.0, cost);
            }
        }
        if let Who::Visitor(ip) = who {
            self.shares.give_back(ip, cost);
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        lock(&self.budget.used).remove(self.who, &self.key, self.cost);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(n: u32) -> RxSpec {
        RxSpec::new(100_000_000.0 + f64::from(n), Mode::Wfm)
    }
    fn visitor(n: u8) -> Who {
        Who::Visitor([10, 0, 0, n].into())
    }

    #[test]
    fn heavy_receivers_fill_it_sooner_and_shared_ones_count_once() {
        let budget = Budget::new(10, 5); // 2000 and 1000 microseconds
        let mut held: Vec<Work> = (0..9).filter_map(|n| budget.take(visitor(1), 0, &spec(n), 300).ok()).collect();
        assert_eq!(held.len(), 3);
        assert_eq!(budget.take(visitor(1), 0, &spec(9), 300).err(), Some(Full::Address));
        assert!(budget.is_shared(0, &spec(0)) && !budget.is_shared(0, &spec(9)));
        held.extend((10..13).map(|n| budget.take(visitor(2), 0, &spec(n), 300).expect("room")));
        assert_eq!(budget.take(visitor(3), 0, &spec(20), 300).err(), Some(Full::Everyone));
        held.push(budget.take(visitor(3), 0, &spec(0), 300).expect("the same station again adds nothing"));
        held.push(budget.take(Who::Owner, 0, &spec(20), 300).expect("the owner's reserve"));
        held.remove(0);
        assert!(budget.is_shared(0, &spec(0)), "someone still has it");
        drop(held);
        assert_eq!(lock(&budget.used).total, 0);
        assert!(lock(&budget.used).holders.is_empty());
        assert!(budget.take(visitor(1), 0, &spec(9), 300).is_ok());
    }

    #[test]
    fn a_change_that_does_not_fit_keeps_the_old_settings() {
        let budget = Budget::new(5, 5);
        let mut mine = budget.take(visitor(1), 0, &spec(1), 100).expect("room");
        let _other = budget.take(visitor(2), 0, &spec(2), 800).expect("room");
        assert_eq!(mine.change(&spec(3), 300), Err(Full::Everyone));
        assert!(budget.is_shared(0, &spec(1)) && !budget.is_shared(0, &spec(3)));
        assert_eq!(mine.change(&spec(3), 200), Ok(()));
        assert_eq!((mine.cost(), lock(&budget.used).total), (200, 1000));
    }

    #[test]
    fn the_same_receiver_on_another_radio_is_other_work() {
        let budget = Budget::new(5, 5); // 1000 microseconds
        budget.set_radios(vec![1, 2]);
        let mut mine = budget.take(visitor(1), 1, &spec(1), 300).expect("room");
        let same = budget.take(visitor(2), 1, &spec(1), 300).expect("adds nothing");
        assert!(budget.is_shared(1, &spec(1)) && !budget.is_shared(2, &spec(1)));
        assert_eq!(mine.follow(2), Ok(()));
        assert!(budget.is_shared(2, &spec(1)));
        assert_eq!(lock(&budget.used).total, 600);
        drop(same);
        // The second radio has used what it was promised, and a part is kept for the first.
        assert_eq!(budget.take(visitor(3), 2, &spec(2), 500).err(), Some(Full::Everyone));
        assert!(budget.take(visitor(3), 2, &spec(2), 400).is_ok());
    }
}
