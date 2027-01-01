//! Which band a radio is on. Its live engine reports every move here, so there
//! is one order of events for everyone who listens to it.

use crate::{lock, radios::RECORDING, timeline::Timeline};
use cq_decoders::dab;
use cq_proto::{Band, Epoch, Mode, RxSpec, ServerMsg, Signal};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering::SeqCst},
};
use tokio::sync::watch;

#[derive(Debug, Clone, PartialEq)]
pub struct Now {
    pub band: Band,
    pub epoch: Epoch,
    pub by: String,
}

/// Wakes everyone up who has to look at the radios again. The number only
/// tells one time from the next.
#[derive(Clone, Default)]
pub struct News(Arc<watch::Sender<u64>>);

impl News {
    pub fn tell(&self) {
        self.0.send_modify(|n| *n += 1);
    }

    pub fn watch(&self) -> watch::Receiver<u64> {
        self.0.subscribe()
    }
}

pub struct Bands {
    news: News,
    all: Mutex<Vec<Band>>,
    now: watch::Sender<Now>,
    /// The band asked for last and by whom, until the radio gets there.
    wanted: Mutex<Option<(Band, String)>>,
    /// How often a band was asked for.
    asked: AtomicU64,
    timeline: Mutex<Timeline>,
}

impl Bands {
    /// `epoch` is where the radio is already. A recording may be of no known
    /// band, and then gets one of its own.
    pub fn new(mut all: Vec<Band>, epoch: Epoch, news: News) -> Self {
        let band = all.iter().find(|b| is_here(b, &epoch)).cloned().unwrap_or_else(|| {
            let (low_hz, high_hz) = epoch.usable_hz();
            let band = Band {
                id: RECORDING.into(),
                name: "Recording".into(),
                low_hz,
                high_hz,
                center_hz: epoch.center_hz,
                rate: epoch.rate,
                segments: vec![],
                opens_with: None,
                owner_only: false,
                on: false,
            };
            all.push(band.clone());
            band
        });
        let mut timeline = Timeline::default();
        timeline.restart(epoch.id, epoch.rate);
        let now = watch::Sender::new(Now { band, epoch, by: "the radio".into() });
        Self {
            news,
            all: Mutex::new(all),
            now,
            wanted: Mutex::default(),
            asked: AtomicU64::new(0),
            timeline: Mutex::new(timeline),
        }
    }

    pub fn all(&self) -> Vec<Band> {
        lock(&self.all).clone()
    }

    pub fn find(&self, id: &str) -> Option<Band> {
        lock(&self.all).iter().find(|b| b.id == id).cloned()
    }

    /// The owner changed the bands. The band is on takes its new name and edges, unless the radio has to move for it.
    pub fn replace(&self, mut new: Vec<Band>) {
        self.now.send_modify(|now| {
            if now.band.id == RECORDING && !new.iter().any(|b| b.id == RECORDING) {
                new.push(now.band.clone());
            }
            now.band = as_set_up(&new, now.band.clone(), &now.epoch);
            *lock(&self.all) = new;
        });
        self.news.tell();
    }

    pub fn now(&self) -> Now {
        self.now.borrow().clone()
    }

    /// Whether what is received in this epoch is only for the owner. Doesn't depend on
    /// whether this radio is still there, or known to be there yet.
    pub fn is_hidden(&self, epoch: &Epoch) -> bool {
        let now = self.now();
        if now.epoch.id == epoch.id {
            return now.band.owner_only;
        }
        lock(&self.all).iter().any(|b| b.owner_only && is_here(b, epoch))
    }

    /// Have everyone look at this radio again.
    pub fn tell(&self) {
        self.news.tell();
    }

    pub fn watch(&self) -> watch::Receiver<Now> {
        self.now.subscribe()
    }

    /// Where the radio is on its way to, or else where it is.
    pub fn heading(&self) -> String {
        let wanted = lock(&self.wanted).as_ref().map(|(b, _)| b.id.clone());
        wanted.unwrap_or_else(|| self.now.borrow().band.id.clone())
    }

    /// The band the radio is on its way to, if it is.
    pub fn wanted(&self) -> Option<Band> {
        lock(&self.wanted).as_ref().map(|(b, _)| b.clone())
    }

    /// The radio is about to be sent there. Gives the number of this wish.
    pub fn expect(&self, band: &Band, by: &str) -> u64 {
        let mut wanted = lock(&self.wanted);
        *wanted = Some((band.clone(), by.into()));
        self.asked.fetch_add(1, SeqCst) + 1
    }

    /// Whether nobody sent the radio anywhere since that wish.
    pub fn is_last(&self, wish: u64) -> bool {
        self.asked.load(SeqCst) == wish
    }

    /// The radio could not go there after all.
    pub fn give_up(&self, wish: u64) {
        let mut wanted = lock(&self.wanted);
        if self.is_last(wish) {
            *wanted = None;
        }
    }

    /// The live engine reached a new epoch.
    pub fn moved(&self, epoch: Epoch) {
        let wanted = lock(&self.wanted).take_if(|(b, _)| is_here(b, &epoch));
        lock(&self.timeline).restart(epoch.id, epoch.rate);
        // All at once, so that the owner can't change the bands in between.
        self.now.send_modify(|now| {
            let all = lock(&self.all);
            let (band, by) = wanted.unwrap_or_else(|| {
                let current = Some(&now.band).filter(|b| is_here(b, &epoch));
                let band = current.or_else(|| all.iter().find(|b| is_here(b, &epoch)));
                (band.unwrap_or(&now.band).clone(), "the radio".into())
            });
            *now = Now { band: as_set_up(&all, band, &epoch), epoch, by };
        });
        self.news.tell();
    }

    /// Drop what lies outside the band. The radio hears farther than the band goes,
    /// and nobody can open a receiver out there.
    pub fn keep_ours(&self, signals: &mut Vec<Signal>) {
        let now = self.now.borrow();
        signals.retain(|s| (now.band.low_hz..=now.band.high_hz).contains(&s.freq_hz));
    }

    pub fn heard(&self, at: cq_proto::At, signals: &[Signal]) {
        lock(&self.timeline).add(at, signals);
    }

    pub fn activity(&self, oldest: cq_proto::At) -> Option<ServerMsg> {
        lock(&self.timeline).message(oldest)
    }
}

/// The band as the owner has it now: it may be from before a change. If that gave it another place, it
/// stays what it was until the radio has moved, but if it is only for the owner now, that counts at once.
fn as_set_up(all: &[Band], band: Band, epoch: &Epoch) -> Band {
    match all.iter().find(|b| b.id == band.id) {
        Some(new) if is_here(new, epoch) => new.clone(),
        Some(new) => Band { owner_only: band.owner_only || new.owner_only, ..band },
        None => band,
    }
}

pub fn is_here(band: &Band, epoch: &Epoch) -> bool {
    band.center_hz == epoch.center_hz && band.rate == epoch.rate
}

/// Whether the radio can hear all of this receiver's passband right now.
pub fn fits(spec: &RxSpec, epoch: &Epoch) -> bool {
    let (low, high) = epoch.usable_hz();
    spec.freq_hz + f64::from(spec.low_hz) >= low && spec.freq_hz + f64::from(spec.high_hz) <= high
}

/// Where broadcast FM is sent, in hertz. Elsewhere it is only a heavy load.
const BROADCAST_FM: std::ops::RangeInclusive<f64> = 65e6..=108e6;
/// A station and its data reach this far to each side.
const BROADCAST_FM_REACH: f32 = 110_000.0;

/// Check a receiver a browser asked for. The error is shown to the listener.
pub fn check(spec: &RxSpec, now: &Now) -> Result<(), String> {
    if !spec.is_valid() {
        return Err("Those receiver settings are not possible.".into());
    }
    if spec.mode.is_hd_radio() && !BROADCAST_FM.contains(&spec.freq_hz) {
        return Err("HD Radio is only sent by FM stations.".into());
    }
    if spec.mode == Mode::Dab {
        let place = dab::place(spec.freq_hz).ok_or("Digital radio is only sent in blocks between 174 and 240 MHz.")?;
        let (low, high) = now.epoch.usable_hz();
        if place.block_hz - dab::REACH_HZ < low || place.block_hz + dab::REACH_HZ > high {
            return Err("The radio doesn't hear all of that block now.".into());
        }
    }
    if spec.mode == Mode::Wfm {
        if !BROADCAST_FM.contains(&spec.freq_hz) {
            return Err("There is no broadcast FM on this band.".into());
        }
        if spec.low_hz < -BROADCAST_FM_REACH || spec.high_hz > BROADCAST_FM_REACH {
            return Err("Those receiver settings are not possible.".into());
        }
    }
    if !(now.band.low_hz..=now.band.high_hz).contains(&spec.freq_hz) {
        return Err(format!("That frequency is outside {}.", now.band.name));
    }
    if !fits(spec, &now.epoch) {
        return Err("That is too close to the edge of what the radio hears now.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radios::Radios;

    fn epoch(id: u32, center_hz: f64, rate: u32) -> Epoch {
        Epoch { id, center_hz, rate, started_ms: 0 }
    }

    #[test]
    fn follows_the_radio_and_remembers_who_asked() {
        let bands = Bands::new(Radios::default().running().bands(), epoch(1, 3_750_000.0, 500_000), News::default());
        assert_eq!(bands.now().band.id, "80m");
        let forty = bands.find("40m").expect("configured");
        bands.expect(&forty, "the owner");
        bands.moved(epoch(2, 3_750_000.0, 500_000)); // reconnected before the change
        assert_eq!((bands.now().band.id.as_str(), bands.now().by.as_str()), ("80m", "the radio"));
        bands.moved(epoch(3, 7_150_000.0, 500_000));
        assert_eq!((bands.now().band.id.as_str(), bands.now().by.as_str()), ("40m", "the owner"));
    }

    #[test]
    fn knows_what_was_received_for_the_owner_only() {
        let mut all = Radios::default().running().bands();
        all.iter_mut().filter(|b| b.id == "40m").for_each(|b| b.owner_only = true);
        let bands = Bands::new(all, epoch(1, 3_750_000.0, 500_000), News::default());
        let hidden = epoch(2, 7_150_000.0, 500_000);
        assert!(!bands.is_hidden(&bands.now().epoch));
        assert!(bands.is_hidden(&hidden), "before anyone was told that the radio is there");
        bands.moved(hidden);
        assert!(bands.is_hidden(&hidden));
        bands.moved(epoch(3, 3_750_000.0, 500_000));
        assert!(bands.is_hidden(&hidden), "after it has left");
    }

    #[test]
    fn what_the_owner_changes_on_the_way_counts_on_arrival() {
        let mut all = Radios::default().running().bands();
        let bands = Bands::new(all.clone(), epoch(1, 3_750_000.0, 500_000), News::default());
        bands.expect(&bands.find("40m").expect("configured"), "a visitor");
        let forty = all.iter_mut().find(|b| b.id == "40m").expect("configured");
        (forty.owner_only, forty.name, forty.high_hz) = (true, "Mine".into(), 7_200_000.0);
        let forty = forty.clone();
        bands.replace(all);
        let there = epoch(2, 7_150_000.0, 500_000);
        bands.moved(there);
        assert!(bands.is_hidden(&there), "it reports nothing, and shows strangers nothing");
        assert_eq!((bands.now().band, bands.now().by.as_str()), (forty, "a visitor"));
    }

    #[test]
    fn a_band_is_the_owners_at_once_also_when_it_gets_another_place() {
        let mut all = Radios::default().running().bands();
        let bands = Bands::new(all.clone(), epoch(1, 3_750_000.0, 500_000), News::default());
        for id in ["80m", "40m"] {
            bands.expect(&bands.find("40m").expect("configured"), "a visitor");
            let band = all.iter_mut().find(|b| b.id == id).expect("configured");
            (band.owner_only, band.center_hz) = (true, band.center_hz + 10_000.0);
            bands.replace(all.clone());
            if id == "80m" {
                assert!(bands.is_hidden(&bands.now().epoch), "before the radio has moved");
            }
        }
        let old = epoch(2, 7_150_000.0, 500_000);
        bands.moved(old);
        assert!(bands.is_hidden(&old), "where it was sent before");
    }

    #[test]
    fn unknown_recordings_get_a_band() {
        let bands = Bands::new(Radios::default().running().bands(), epoch(1, 1000.0, 100), News::default());
        assert_eq!(bands.now().band.id, "recording");
        assert!(bands.find("recording").is_some());
    }

    #[test]
    fn receivers_must_be_inside_the_band() {
        let bands = Bands::new(Radios::default().running().bands(), epoch(1, 3_750_000.0, 500_000), News::default());
        let ok = |hz| check(&RxSpec::new(hz, Mode::Lsb), &bands.now()).is_ok();
        assert!(ok(3_905_000.0));
        assert!(ok(3_990_000.0));
        assert!(!ok(3_998_000.0)); // in the band, but past what the radio hears
        assert!(!ok(7_200_000.0));
        assert!(!ok(f64::NAN));
    }

    #[test]
    fn broadcast_fm_only_where_it_is_sent() {
        let now = |hz| Bands::new(vec![], epoch(1, hz, 1_000_000), News::default()).now();
        let wide = |hz, low_hz, high_hz| RxSpec { low_hz, high_hz, ..RxSpec::new(hz, Mode::Wfm) };
        assert!(check(&wide(3_750_000.0, -90_000.0, 90_000.0), &now(3_750_000.0)).is_err());
        assert!(check(&wide(98e6, -90_000.0, 90_000.0), &now(98e6)).is_ok());
        assert!(check(&wide(98e6, -110_000.0, 110_000.0), &now(98e6)).is_ok());
        assert!(check(&wide(98e6, -200_000.0, 0.0), &now(98e6)).is_err());
    }

    #[test]
    fn digital_radio_only_with_its_whole_block() {
        let now = |hz, rate| Bands::new(vec![], epoch(1, hz, rate), News::default()).now();
        let ok = |hz, now: &Now| check(&RxSpec::new(hz, Mode::Dab), now).is_ok();
        assert!(ok(202.5e6, &now(202.928e6, 2_048_000)));
        assert!(!ok(202.5e6, &now(202.5e6, 2_048_000)));
        assert!(!ok(202.5e6, &now(202.928e6, 1_000_000)));
        assert!(!ok(98e6, &now(98e6, 2_048_000)));
    }
}
