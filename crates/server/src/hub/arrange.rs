//! Starting radios, stopping them, and looking after those that are on.

use super::{Hub, now_ms};
use crate::{
    limits::RadioNumber,
    links::ears::Ear,
    lock,
    parts::Wanted,
    radios::Device,
    tuner::{Opened, Tuner},
};
use anyhow::bail;
use cq_proto::ServerMsg;
use std::{
    sync::{Arc, Weak, atomic::Ordering::Relaxed},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// How long to wait for the first samples before the page is up. Radios that take
/// longer join in when they can.
const PATIENCE: Duration = Duration::from_secs(3);
/// How often to look how the radios are doing, and to try again to start those
/// that could not be.
const LOOK_EVERY: Duration = Duration::from_millis(500);
const LOOKS_BETWEEN_TRIES: u32 = 40;
const LOOKS_BETWEEN_OVERVIEWS: u32 = 10;
const LOOKS_BETWEEN_TIDYINGS: u32 = 120;

impl Hub {
    fn open(&self, wanted: Wanted, history_bytes: u64) -> (Device, Opened) {
        let (device, way) = wanted;
        let opened = way.and_then(|way| {
            let radio = self.workshop.parts.opener.open(&device, &way, history_bytes)?;
            Ok((radio, way))
        });
        if let Err(why) = &opened {
            tracing::warn!("{} can't be used: {why}", device.name);
        }
        (device, opened)
    }

    pub(super) fn start_radios(&self, wanted: Vec<Wanted>) -> anyhow::Result<()> {
        let rates: Vec<u32> = wanted.iter().map(|(d, _)| most_rate(d)).collect();
        let shares = shares(self.workshop.keeping.history_bytes(), &rates);
        let radios: Vec<_> = wanted.into_iter().zip(&shares).map(|(w, bytes)| self.open(w, *bytes)).collect();
        let trouble = |radio: &Opened| match radio {
            Ok((radio, _)) => radio.trouble(),
            Err(why) => Some(why.clone()),
        };
        let started = Instant::now();
        // Whoever gave a recording that can't be played has to be told at once.
        let must = !self.workshop.parts.on_air;
        loop {
            let (mut well, mut hopeless) = (0, 0);
            for (_, radio) in &radios {
                well += usize::from(trouble(radio).is_none());
                hopeless += usize::from(radio.is_err());
            }
            if well > 0 && well + hopeless == radios.len() {
                break;
            }
            if hopeless == radios.len() || started.elapsed() > PATIENCE {
                if well > 0 {
                    break;
                }
                let all = radios.iter().map(|(d, r)| format!("{}: {}", d.name, trouble(r).unwrap_or_default()));
                let all = all.collect::<Vec<_>>().join("; ");
                if must {
                    bail!("nothing can be played. {all}");
                }
                tracing::warn!("no radio works yet. {all}");
                for program in radios.iter().filter_map(|(_, r)| r.as_ref().ok()?.0.program()) {
                    tracing::warn!("{}", program.last_words());
                }
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let mut tuners = Vec::new();
        for ((device, radio), bytes) in radios.into_iter().zip(shares) {
            tuners.push(self.start_tuner(device, radio, bytes)?);
        }
        lock(&self.room).seat_all(tuners, || None);
        self.share_out();
        Ok(())
    }

    fn start_tuner(&self, device: Device, radio: Opened, bytes: u64) -> std::io::Result<Arc<Tuner>> {
        let number: RadioNumber = self.last_radio.fetch_add(1, Relaxed) + 1;
        let news = lock(&self.room).news.clone();
        Tuner::start(&self.workshop, number, device, radio, bytes, &news)
    }

    /// Start and stop radios until they are what the settings say. May block for seconds.
    pub(super) fn arrange(&self) {
        let _one = lock(&self.arranging);
        if self.stopping.load(Relaxed) {
            return;
        }
        let wanted = self.workshop.parts.opener.wanted(&self.radios().radios);
        let have = self.tuners();
        let (mut tuners, mut changed) = (Vec::new(), false);
        for (device, way) in wanted {
            let old = have.iter().find(|t| t.is(&device.id));
            // One that could not be started is tried again; one that never will is left alone.
            let same = |t: &&Arc<Tuner>| match &way {
                Ok(way) => t.way() == Some(way.as_str()),
                Err(why) => t.way().is_none() && t.trouble().as_ref() == Some(why),
            };
            if let Some(tuner) = old.filter(same) {
                tuners.push(tuner.clone());
                continue;
            }
            let bytes = self.workshop.keeping.history_bytes();
            let rate = most_rate(&device);
            let others = tuners.iter().chain(&have).filter(|t| !t.is(&device.id)).map(|t| t.most_rate());
            let share = shares(bytes, &[rate].into_iter().chain(others).collect::<Vec<_>>())[0];
            // Only one program can use a radio, so the old one lets go of it first.
            if let Some(old) = old {
                old.bench.radio.close();
            }
            let (device, radio) = self.open((device, way), share);
            if let (Err(why), Some(old)) = (&radio, old)
                && old.way().is_none()
                && old.trouble().as_ref() == Some(why)
            {
                tuners.push(old.clone());
                continue;
            }
            match self.start_tuner(device, radio, share) {
                Ok(tuner) => {
                    tuners.push(tuner);
                    changed = true;
                }
                Err(e) => tracing::error!("cannot start a radio: {e}"),
            }
        }
        // Without any there would be nowhere for the listeners to go.
        if tuners.is_empty() || !changed && tuners.len() == have.len() {
            return;
        }
        let gone = {
            let mut room = lock(&self.room);
            let news = room.news.clone();
            room.seat_all(tuners, || self.lobby(&news))
        };
        self.share_out();
        for tuner in gone {
            tracing::info!("{} was turned off", tuner.device().name);
            tuner.close();
        }
    }

    /// Give each radio its part of what they share.
    fn share_out(&self) {
        let tuners = self.tuners();
        let numbers: Vec<RadioNumber> = tuners.iter().map(|t| t.number).collect();
        self.workshop.decoder_slots.set_radios(numbers.clone());
        self.receivers.set_radios(numbers.clone());
        self.budget.set_radios(numbers);
        self.links.ears.set(tuners.iter().map(|t| Ear::of(t)).collect());
        self.share_history(&tuners);
    }

    /// By the highest sample rate each can need, so that every radio reaches
    /// back about equally far, and one that changes its band takes nothing from the others.
    pub(crate) fn share_history(&self, tuners: &[Arc<Tuner>]) {
        let rates: Vec<u32> = tuners.iter().map(|t| t.most_rate()).collect();
        let mut parts: Vec<_> = tuners.iter().zip(shares(self.workshop.keeping.history_bytes(), &rates)).collect();
        // Those that shrink go first, so that the others find their memory.
        parts.sort_by_key(|(t, bytes)| *bytes > t.history_bytes());
        for (tuner, bytes) in parts {
            tuner.resize_history(bytes);
        }
    }

    /// Called twice a second.
    fn look(&self) {
        let tuners = self.tuners();
        self.share_history(&tuners);
        let looks: Vec<(bool, bool)> = tuners.iter().map(|t| t.look()).collect();
        for (tuner, _) in tuners.iter().zip(&looks).filter(|(_, (changed, _))| *changed) {
            let name = tuner.device().name;
            match tuner.trouble() {
                Some(why) => tracing::warn!("{name} is not working: {why}"),
                None => tracing::info!("{name} works"),
            }
        }
        let room = lock(&self.room);
        if looks.iter().any(|(changed, _)| *changed) {
            room.news.tell();
        }
        // The only radio has no other bands to offer; its listeners notice the silence.
        for (tuner, _) in tuners.iter().zip(&looks).filter(|(_, (_, tell))| *tell) {
            if tuners.iter().any(|t| t.is_well()) {
                let band = tuner.bands.now().band.name;
                let message = format!(
                    "The radio for {band} is not working right now. The other bands go on, and this one comes back by itself."
                );
                room.tell_those_at(tuner, None, &ServerMsg::Error { about: None, message });
            }
        }
    }
}

/// Look after the radios for as long as there is a hub.
pub(super) fn watch(hub: &Weak<Hub>) {
    let mut trying: Option<JoinHandle<()>> = None;
    for look in 1u32.. {
        thread::sleep(LOOK_EVERY);
        let Some(hub) = hub.upgrade().filter(|h| !h.stopping.load(Relaxed)) else { return };
        hub.look();
        if look.is_multiple_of(LOOKS_BETWEEN_OVERVIEWS) {
            hub.overview.look(&hub, Instant::now());
        }
        hub.renew_pages(now_ms());
        if look % LOOKS_BETWEEN_TIDYINGS == 1 {
            hub.tidy();
        }
        let failed = || hub.tuners().iter().any(|t| t.way().is_none());
        if look.is_multiple_of(LOOKS_BETWEEN_TRIES) && failed() && trying.as_ref().is_none_or(JoinHandle::is_finished) {
            // Finding its computer may take long, and the other radios need looking after.
            let hub = hub.clone();
            let started = thread::Builder::new().name("radio-again".into()).spawn(move || hub.arrange());
            trying = started.inspect_err(|e| tracing::error!("cannot try a radio again: {e}")).ok();
        }
    }
}

fn most_rate(device: &Device) -> u32 {
    device.bands.iter().map(|b| b.rate).max().unwrap_or(1)
}

/// Parts of this memory in proportion to the sample rates.
fn shares(bytes: u64, rates: &[u32]) -> Vec<u64> {
    let all: u64 = rates.iter().map(|r| u64::from(*r)).sum::<u64>().max(1);
    rates.iter().map(|r| (u128::from(bytes) * u128::from(*r) / u128::from(all)) as u64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_shared_by_sample_rate() {
        assert_eq!(shares(1_500_000_000, &[500_000]), [1_500_000_000], "one radio has it all");
        assert_eq!(shares(1200, &[500_000, 1_000_000]), [400, 800]);
        assert_eq!(shares(1200, &[0]), [0]);
    }
}
