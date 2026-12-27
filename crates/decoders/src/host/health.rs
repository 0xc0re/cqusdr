//! What outside programs are doing, for the owner's overview, `/metrics` and the logs.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
};

/// Totals since the server started, for one mode.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Health {
    /// Slot recordings waiting or being decoded.
    pub waiting: u64,
    pub done: u64,
    /// Runs that ended with an error or took too long.
    pub failed: u64,
    /// Pieces of signal that were not decoded because the queue was full.
    pub overloaded: u64,
    /// Failures since the last run that went well. For a streaming program that is one
    /// that went on for a while.
    pub in_a_row: u64,
    /// Times a streaming program was started again.
    pub restarts: u64,
    pub last_problem: Option<String>,
}

#[derive(Default)]
pub struct Monitor {
    id: &'static str,
    health: Mutex<Health>,
}

fn monitors() -> MutexGuard<'static, BTreeMap<&'static str, Arc<Monitor>>> {
    static ALL: OnceLock<Mutex<BTreeMap<&'static str, Arc<Monitor>>>> = OnceLock::new();
    ALL.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn monitor(id: &'static str) -> Arc<Monitor> {
    monitors().entry(id).or_insert_with(|| Arc::new(Monitor { id, ..Monitor::default() })).clone()
}

/// So many failures one after the other are no accident.
const NO_ACCIDENT: u64 = 3;

/// Whether the program of this decoder is there but only fails, as when Docker or the
/// image it runs in is gone.
pub fn fails(id: &str) -> bool {
    monitors().get(id).is_some_and(|m| m.lock().in_a_row >= NO_ACCIDENT)
}

/// Health of every outside program used so far, by decoder id.
pub fn health() -> BTreeMap<&'static str, Health> {
    monitors().iter().map(|(id, m)| (*id, m.lock().clone())).collect()
}

impl Monitor {
    fn lock(&self) -> MutexGuard<'_, Health> {
        self.health.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn update(&self, change: impl FnOnce(&mut Health)) {
        change(&mut self.lock());
    }

    /// Remember a problem, and log it unless it is the same as the last one.
    pub fn problem(&self, what: impl Into<String>) {
        let what = what.into();
        let mut health = self.lock();
        if health.last_problem.as_ref() != Some(&what) {
            tracing::warn!(decoder = self.id, "{what}");
            health.last_problem = Some(what);
        }
    }

    pub fn overloaded(&self, what: &str) {
        self.update(|h| h.overloaded += 1);
        self.problem(what);
    }
}
