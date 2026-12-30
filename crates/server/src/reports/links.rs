//! The sites that take what is heard as it comes: APRS-IS, SondeHub and the
//! owner's own MQTT broker.

use super::{
    Progress, REFUSED, Reports,
    aprs::{self, Login},
    hamdv,
    mqtt::{self, Broker},
    now_ms, random, sondehub,
    station::{Secrets, Station},
};
use crate::lock;
use cq_proto::{Decoded, Epoch};
use serde_json::Value;
use std::{
    collections::VecDeque,
    io,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const MOST_PACKETS: usize = 100;
const MOST_FRAMES: usize = 1000;
const MOST_ITEMS: usize = 1000;
/// What waited for longer is no news to anyone.
const STALE: Duration = Duration::from_secs(24 * 60 * 60);
/// Packets don't say when they were sent, so an old one would put someone in the wrong place.
const FRESH: Duration = Duration::from_secs(20);
/// The same packet comes again from every repeater.
const REPEATED: Duration = Duration::from_secs(30);
const MOST_SAID: usize = 300;
/// Sent before listening to the other side again.
const AT_ONCE: usize = 100;
const GLANCE: Duration = Duration::from_millis(200);
const LONGEST_WAIT: Duration = Duration::from_secs(10 * 60);
/// A connection that worked for so long counts as good.
const HEALTHY: Duration = Duration::from_secs(60);

/// Where everything goes, and how patiently.
#[derive(Clone)]
pub struct Sites {
    pub aprs: (String, u16),
    pub sondehub: (String, u16),
    /// The last is whether it is encrypted, as it is everywhere but in tests.
    pub hamdv: (String, u16, bool),
    /// Between reports of balloons.
    pub balloons_every: Duration,
    /// Before the second try. Every one after it waits twice as long.
    pub first_wait: Duration,
}

impl Default for Sites {
    fn default() -> Self {
        Self {
            aprs: ("rotate.aprs2.net".into(), 14_580),
            sondehub: (sondehub::HOST.into(), 80),
            hamdv: (hamdv::HOST.into(), 443, true),
            balloons_every: Duration::from_secs(15),
            first_wait: Duration::from_secs(5),
        }
    }
}

/// What waits to be sent, and since when. When a queue is full, the oldest goes.
#[derive(Default)]
pub struct Links {
    pub secrets: Secrets,
    packets: VecDeque<(Instant, Vec<u8>)>,
    said: VecDeque<(Instant, Vec<u8>)>,
    frames: VecDeque<(Instant, Value)>,
    items: VecDeque<(Instant, (String, Vec<u8>))>,
    /// Where the owner listens, for the map.
    pub place: hamdv::Place,
    pub aprs: Progress,
    pub sondehub: Progress,
    pub hamdv: Progress,
    pub mqtt: Progress,
}

impl Links {
    pub fn new(secrets: Secrets) -> Self {
        Self { secrets, ..Self::default() }
    }

    /// Drops what was heard under other settings.
    pub fn forget(&mut self) {
        self.packets.clear();
        self.said.clear();
        self.frames.clear();
        self.items.clear();
        self.place = hamdv::Place::default();
        for progress in [&mut self.aprs, &mut self.sondehub, &mut self.hamdv, &mut self.mqtt] {
            progress.is_fine();
        }
    }

    pub fn tidy(&mut self, now: Instant) {
        let waits = |since: &Instant, most| now.saturating_duration_since(*since) < most;
        self.packets.retain(|(since, _)| waits(since, FRESH));
        self.said.retain(|(since, _)| waits(since, REPEATED));
        self.frames.retain(|(since, _)| waits(since, STALE));
        self.items.retain(|(since, _)| waits(since, STALE));
    }

    fn packet(&mut self, line: Vec<u8>, now: Instant) {
        self.said.retain(|(then, _)| now.duration_since(*then) < REPEATED);
        let same = aprs::same(&line);
        if self.said.iter().any(|(_, said)| *said == same) {
            return;
        }
        put(&mut self.said, (now, same), MOST_SAID);
        put(&mut self.packets, (now, line), MOST_PACKETS);
    }

    fn next_packet(&mut self, now: Instant) -> Option<Vec<u8>> {
        self.packets.retain(|(then, _)| now.duration_since(*then) < FRESH);
        self.packets.pop_front().map(|(_, line)| line)
    }
}

fn put<T>(queue: &mut VecDeque<T>, new: T, most: usize) {
    if queue.len() >= most {
        queue.pop_front();
    }
    queue.push_back(new);
}

pub fn is_packet(decoder: &str) -> bool {
    matches!(decoder, "aprs" | "packet" | "loraaprs")
}

/// One site and the work of telling it things, which goes on until it fails or
/// the settings change.
struct Link {
    name: &'static str,
    on: fn(&Station) -> bool,
    progress: fn(&mut Links) -> &mut Progress,
    work: fn(&Reports, &Station, &Secrets) -> io::Result<()>,
}

/// Whether to start over with short waits. A site that accepts and then stays
/// silent takes long to fail, but nothing ever worked.
fn is_healthy(worked: bool, lasted: Duration) -> bool {
    worked && lasted > HEALTHY
}

impl Reports {
    /// A line from a program that always runs.
    pub(super) fn printed(&self, decoder: &str, line: &[u8], freq_hz: f64) {
        let mut inner = lock(&self.inner);
        let station = &inner.station;
        if station.aprs && is_packet(decoder) {
            let login = Login::new(&station.call, "").call;
            if let Some(line) = cq_decoders::aprs_packet(decoder, line).and_then(|p| aprs::line(&p, &login)) {
                inner.links.packet(line, Instant::now());
            }
        } else if station.sondehub
            && sondehub::is_balloon(decoder)
            && let Some(frame) = sondehub::frame(line, freq_hz, now_ms())
        {
            put(&mut inner.links.frames, (Instant::now(), frame), MOST_FRAMES);
        }
    }

    pub(super) fn tell_broker(&self, item: &Decoded, epoch: &Epoch) {
        let mut inner = lock(&self.inner);
        if inner.station.mqtt
            && inner.station.mqtt_topics.contains(&item.topic)
            && let Some((name, message)) = mqtt::message(item, epoch.time_ms(item.at.sample))
        {
            let name = format!("{}/{name}", inner.station.mqtt_prefix);
            put(&mut inner.links.items, (Instant::now(), (name, message)), MOST_ITEMS);
        }
    }

    pub(super) fn start_links(self: &Arc<Self>) -> io::Result<()> {
        let links = [
            Link { name: "aprs-is", on: |s| s.aprs, progress: |l| &mut l.aprs, work: Reports::pass_packets },
            Link { name: "sondehub", on: |s| s.sondehub, progress: |l| &mut l.sondehub, work: Reports::send_frames },
            Link { name: "hamdv", on: |s| s.hamdv, progress: |l| &mut l.hamdv, work: Reports::show_on_map },
            Link { name: "mqtt", on: |s| s.mqtt, progress: |l| &mut l.mqtt, work: Reports::send_items },
        ];
        for link in links {
            let me = self.clone();
            thread::Builder::new().name(format!("report-{}", link.name)).spawn(move || me.keep_up(&link))?;
        }
        Ok(())
    }

    /// Works for as long as the site is switched on, and starts again after
    /// every failure, each time later than the last.
    fn keep_up(&self, link: &Link) {
        let mut wait = self.sites.first_wait;
        loop {
            let now = self.settings();
            if !(link.on)(&now.0) {
                thread::sleep(GLANCE);
                continue;
            }
            let began = Instant::now();
            let ended = (link.work)(self, &now.0, &now.1);
            if !self.unchanged(&now.0, &now.1) {
                wait = self.sites.first_wait;
                continue;
            }
            let Err(e) = ended else { continue };
            let worked = {
                let progress = &mut lock(&self.inner).links;
                let progress = (link.progress)(progress);
                let worked = progress.trouble.is_none();
                progress.note(Err(e), link.name);
                worked
            };
            if is_healthy(worked, began.elapsed()) {
                wait = self.sites.first_wait;
            }
            // Not all stations at the same moment, when a site comes back.
            let until = Instant::now() + wait.mul_f64(1.0 + f64::from(random() % 100) / 400.0);
            while Instant::now() < until && self.unchanged(&now.0, &now.1) {
                thread::sleep(GLANCE.min(wait));
            }
            wait = (wait * 2).min(LONGEST_WAIT);
        }
    }

    fn settings(&self) -> (Station, Secrets) {
        let inner = lock(&self.inner);
        (inner.station.clone(), inner.links.secrets.clone())
    }

    fn unchanged(&self, station: &Station, secrets: &Secrets) -> bool {
        let inner = lock(&self.inner);
        inner.station.reports_like(station) && inner.links.secrets == *secrets
    }

    fn pass_packets(&self, station: &Station, secrets: &Secrets) -> io::Result<()> {
        let (host, port) = &self.sites.aprs;
        let mut session = aprs::Session::open(host, *port, &Login::new(&station.call, &secrets.aprs_passcode))?;
        while self.unchanged(station, secrets) {
            session.listen()?;
            if !session.accepted {
                continue;
            }
            lock(&self.inner).links.aprs.is_fine();
            for _ in 0..AT_ONCE {
                // Not in the condition of a loop, where it would stay locked while sending.
                let next = lock(&self.inner).links.next_packet(Instant::now());
                let Some(line) = next else { break };
                session.send(&line)?;
                lock(&self.inner).links.aprs.note(Ok(1), "");
            }
        }
        Ok(())
    }

    fn send_frames(&self, station: &Station, secrets: &Secrets) -> io::Result<()> {
        let mut due = Instant::now() + self.sites.balloons_every;
        while self.unchanged(station, secrets) {
            thread::sleep(GLANCE.min(self.sites.balloons_every));
            if Instant::now() < due {
                continue;
            }
            due = Instant::now() + self.sites.balloons_every;
            let (since, frames): (Vec<Instant>, Vec<Value>) = {
                let frames = &mut lock(&self.inner).links.frames;
                let n = frames.len().min(sondehub::MOST);
                frames.drain(..n).unzip()
            };
            if frames.is_empty() {
                continue;
            }
            let sent = sondehub::send(&self.sites.sondehub, station, &frames, now_ms());
            let mut inner = lock(&self.inner);
            // The settings may have changed while it was on its way.
            if inner.station != *station {
                return Ok(());
            }
            let taken = match sent {
                Ok(taken) => taken,
                Err(e) => {
                    for frame in since.into_iter().zip(frames).rev().take(MOST_FRAMES - inner.links.frames.len()) {
                        inner.links.frames.push_front(frame);
                    }
                    return Err(e);
                }
            };
            let count = if taken { frames.len() as u64 } else { 0 };
            inner.links.sondehub.note(Ok(count), "");
            debug_assert!(taken || inner.links.sondehub.trouble.as_deref() == Some(REFUSED));
        }
        Ok(())
    }

    /// On the map only while the owner listens to one of its modes.
    fn show_on_map(&self, station: &Station, secrets: &Secrets) -> io::Result<()> {
        let now = || lock(&self.inner).links.place.now(Instant::now());
        while now().is_none() {
            if !self.unchanged(station, secrets) {
                return Ok(());
            }
            thread::sleep(GLANCE);
        }
        let mut session = hamdv::Session::open(&self.sites.hamdv, station)?;
        while self.unchanged(station, secrets) {
            session.listen()?;
            if !session.accepted {
                continue;
            }
            lock(&self.inner).links.hamdv.is_fine();
            let Some((mode, freq_hz)) = now() else { return session.close() };
            session.show(mode, freq_hz)?;
            let next = lock(&self.inner).links.place.next();
            if let Some(caught) = next {
                session.hears(mode, &caught)?;
                lock(&self.inner).links.hamdv.note(Ok(1), "");
            }
        }
        session.close()
    }

    fn send_items(&self, station: &Station, secrets: &Secrets) -> io::Result<()> {
        let Station { mqtt_host: host, mqtt_port: port, mqtt_user: user, .. } = station;
        let broker = Broker { host, port: *port, user, password: &secrets.mqtt_password };
        // Two with the same name throw each other out.
        let mut session = mqtt::Session::open(&broker, &format!("cqusdr-{:08x}", random()))?;
        lock(&self.inner).links.mqtt.is_fine();
        while self.unchanged(station, secrets) {
            session.listen()?;
            for _ in 0..AT_ONCE {
                let next = lock(&self.inner).links.items.pop_front();
                let Some((_, (name, message))) = next else { break };
                session.publish(&name, &message)?;
                lock(&self.inner).links.mqtt.note(Ok(1), "");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
