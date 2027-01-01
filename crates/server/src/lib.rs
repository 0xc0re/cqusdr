//! The cqusdr server: a radio or a few, many listeners.
//!
//! Signal work runs on its own threads ([`engine`], [`replay`], [`decoding`]).
//! Each radio that is on is a [`tuner`]; the [`room`] knows who listens to which.
//! Each browser has a [`session`] on the async side, and everything on its way
//! to a browser passes through its [`outbox`].

pub mod address;
pub mod args;
pub mod audio;
pub mod auth;
pub mod backfill;
pub mod backup;
pub mod bands;
pub mod blocked;
pub mod bookmarks;
pub mod budget;
pub mod changes;
pub mod chat;
pub mod check;
pub mod config;
pub mod config_edit;
pub mod connect;
pub mod countries;
pub mod dates;
pub mod decoding;
pub mod deeds;
pub mod desk;
pub mod door;
pub mod elsewhere;
pub mod engine;
pub mod files;
pub mod finding;
pub mod gallery;
pub mod heard;
pub mod http;
pub mod hub;
pub mod keeping;
pub mod limits;
pub mod line;
pub mod links;
pub mod map;
pub mod markers;
pub mod memory;
pub mod metrics;
pub mod names;
pub mod openwebrx;
pub mod options;
pub mod outbox;
pub mod overview;
#[cfg(test)]
mod page_types;
pub mod parts;
pub mod people;
pub mod place;
pub mod plan;
pub mod programs;
pub mod radios;
pub mod repeaters;
pub mod replay;
pub mod reports;
pub mod robots;
pub mod room;
pub mod serving;
pub mod session;
pub mod settings;
pub mod stretch;
pub mod themes;
pub mod timeline;
pub mod traces;
pub mod tuned;
pub mod tuner;
pub mod updates;
pub mod view;
pub mod voices;
pub mod votes;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Lock, carrying on if another thread panicked while holding it. Everything
/// kept behind these locks is valid between statements.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
