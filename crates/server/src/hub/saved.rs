//! What the owner sets up: kept on the disk first, and used from then on.

use super::Hub;
use crate::{
    bookmarks::{self, Bookmark},
    lock,
    options::Options,
    plan,
    radios::Radios,
    reports::station::{NewSecrets, Station},
    settings,
    tuner::Follow,
};
use serde_json::Value;
use std::sync::Arc;

/// The radios as they are set up now.
#[derive(Clone)]
pub struct Kept {
    pub radios: Radios,
    /// Goes up with every change, so two open settings pages can't undo each other's work unseen.
    pub revision: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NotSaved {
    /// Someone saved something else meanwhile.
    Outdated,
    /// A mistake, in words for the owner.
    Mistake(String),
    /// It could not be written.
    Failed,
}

impl Hub {
    pub fn radios(&self) -> Kept {
        lock(&self.radios).clone()
    }

    /// Keep the owner's new radios and bands and use them at once. A radio
    /// only moves if the band it is on has changed place or is gone.
    pub fn change_radios(self: &Arc<Self>, revision: u64, mut radios: Radios) -> Result<Kept, NotSaved> {
        radios.check().map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
        radios.name_parts();
        let mut kept = lock(&self.radios);
        if kept.revision != revision {
            return Err(NotSaved::Outdated);
        }
        radios.save(&self.data).map_err(|e| {
            tracing::error!("cannot keep the radios: {e:#}");
            NotSaved::Failed
        })?;
        *kept = Kept { radios, revision: revision + 1 };
        // Still holding the lock, so that two changes take effect in the order they are kept.
        let wanted = self.workshop.parts.opener.wanted(&kept.radios);
        for (device, _) in &wanted {
            let Some(tuner) = self.tuners().into_iter().find(|t| t.is(&device.id)) else { continue };
            match tuner.change(device.clone()) {
                Follow::Nothing => {}
                Follow::SetUp => {
                    let tuner = tuner.clone();
                    tokio::task::spawn_blocking(move || tuner.set_up(&tuner.bands.now().band.id));
                }
                Follow::Move(band) => self.move_to(tuner.clone(), band, "the owner", None),
            }
            self.leave_to_owner(&mut lock(&self.room), &tuner);
        }
        let result = kept.clone();
        drop(kept);
        let hub = self.clone();
        tokio::task::spawn_blocking(move || hub.arrange());
        Ok(result)
    }

    pub fn bookmarks(&self) -> Vec<Bookmark> {
        lock(&self.bookmarks).clone()
    }

    /// Change the bookmarks everyone sees. Holds everyone else off until they are written.
    pub fn change_bookmarks<T>(
        &self,
        change: impl FnOnce(&mut Vec<Bookmark>) -> Result<T, String>,
    ) -> Result<T, NotSaved> {
        let mut kept = lock(&self.bookmarks);
        let mut new = kept.clone();
        let result = change(&mut new).map_err(NotSaved::Mistake)?;
        bookmarks::check(&new).map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
        bookmarks::save(&self.data, &new).map_err(|e| {
            tracing::error!("cannot keep the bookmarks: {e:#}");
            NotSaved::Failed
        })?;
        self.workshop.names.set_marks(new.clone());
        *kept = new;
        Ok(result)
    }

    pub fn options(&self) -> Arc<Options> {
        lock(&self.options).clone()
    }

    /// Everything that looks at them from now on sees these.
    pub fn set_options(&self, options: Options) {
        self.connections.set_total(options.limits.listeners);
        *lock(&self.options) = Arc::new(options);
    }

    /// Change some fields of the station, if they still are what they `was`.
    pub fn change_part_of_station(
        &self,
        was: &serde_json::Map<String, Value>,
        now: serde_json::Map<String, Value>,
    ) -> Result<(), NotSaved> {
        let _one = lock(&self.changing_station);
        let nonsense = |_| NotSaved::Mistake("Those settings make no sense.".into());
        let station = settings::with(&self.workshop.reports.station(), was, now)?;
        self.keep_station(serde_json::from_value(station).map_err(nonsense)?)
    }

    /// Keep who runs this station and what it reports, and use it at once.
    pub fn change_station(&self, station: Station) -> Result<(), NotSaved> {
        let _one = lock(&self.changing_station);
        self.keep_station(station)
    }

    fn keep_station(&self, station: Station) -> Result<(), NotSaved> {
        let station = station.tidy().map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
        station.save(&self.data).map_err(|e| {
            tracing::error!("cannot keep the station: {e:#}");
            NotSaved::Failed
        })?;
        self.workshop.voices.keep_amateurs(station.keep_captions);
        self.workshop.heard.keep(!station.forget_heard);
        plan::settle_in(station.region());
        self.workshop.reports.change(station);
        Ok(())
    }

    /// Keep who was heard in the last day, or nothing of it.
    pub fn keep_heard(&self, on: bool) -> Result<(), NotSaved> {
        let _one = lock(&self.changing_station);
        self.keep_station(Station { forget_heard: !on, ..self.workshop.reports.station() })
    }

    /// Keep a password or two for the sites it reports to.
    pub fn change_secrets(&self, new: NewSecrets) -> Result<(), NotSaved> {
        let _one = lock(&self.changing_station);
        let mistake = |e| NotSaved::Mistake(format!("{e:#}"));
        let secrets = self.workshop.reports.secrets().with(new).map_err(mistake)?;
        secrets.save(&self.data).map_err(|e| {
            tracing::error!("cannot keep the station's passwords: {e:#}");
            NotSaved::Failed
        })?;
        self.workshop.reports.change_secrets(secrets);
        Ok(())
    }
}
