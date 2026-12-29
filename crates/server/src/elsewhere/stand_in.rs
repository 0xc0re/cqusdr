//! Made-up receivers elsewhere, for tests. Nothing is connected to: whoever asks for one
//! hears a tone, or whatever the test tells it to say.

use super::{Event, Events, Heard, Range, Remote, Remotes, Sound, Tuning, list::Place};
use crate::lock;
use cq_dsp::lineup::RATE;
use std::{
    collections::HashMap,
    f64::consts::TAU,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, watch},
    time::{MissedTickBehavior, interval},
};

/// The pitch that is heard at every one of them, and how loud.
pub const PITCH_HZ: f64 = 700.0;
const LOUD: f64 = 0.2;
const EVERY: Duration = Duration::from_millis(40);

/// All of them, by their host.
#[derive(Default)]
pub struct Places(Arc<Mutex<HashMap<String, Site>>>);

#[derive(Default)]
struct Site {
    visits: usize,
    here: usize,
    tuned: Vec<Tuning>,
    answer: Option<Event>,
    tell: Option<mpsc::UnboundedSender<Event>>,
}

impl Places {
    fn at<T>(&self, host: &str, look: impl FnOnce(&mut Site) -> T) -> T {
        look(lock(&self.0).entry(host.into()).or_default())
    }

    /// How often somebody connected.
    pub fn visits(&self, host: &str) -> usize {
        self.at(host, |site| site.visits)
    }

    /// How many are connected now.
    pub fn here(&self, host: &str) -> usize {
        self.at(host, |site| site.here)
    }

    /// Everything it was tuned to, in order.
    pub fn tuned(&self, host: &str) -> Vec<Tuning> {
        self.at(host, |site| site.tuned.clone())
    }

    /// Say this to whoever comes next, and nothing else.
    pub fn answers(&self, host: &str, last: Event) {
        self.at(host, |site| site.answer = Some(last));
    }

    /// Say this to whoever came last. After a last event nothing follows.
    pub fn tell(&self, host: &str, event: Event) {
        let tell = self.at(host, |site| site.tell.clone());
        let _ = tell.map(|tell| tell.send(event));
    }
}

impl Remotes for Places {
    fn connect(&self, runtime: &Handle, place: &Place, tuning: Tuning, mut events: Events) -> Box<dyn Remote> {
        let (line, mut tunes) = watch::channel((0, tuning));
        let (tell, mut told) = mpsc::unbounded_channel();
        let answer = self.at(&place.host, |site| {
            (site.visits, site.here, site.tell) = (site.visits + 1, site.here + 1, Some(tell));
            site.tuned.push(tuning);
            site.answer.take()
        });
        runtime.spawn(async move {
            if let Some(answer) = answer {
                return events(answer);
            }
            let around = |hz: f64| Range { low_hz: hz - 5e5, high_hz: hz + 5e5, name: "Made up".into() };
            events(Event::Range(around(tuning.freq_hz)));
            let mut tick = interval(EVERY);
            tick.set_missed_tick_behavior(MissedTickBehavior::Burst);
            let mut count = 0_u64;
            loop {
                tokio::select! {
                    changed = tunes.changed() => if changed.is_err() { return },
                    event = told.recv() => {
                        let Some(event) = event else { return };
                        let last = matches!(event, Event::Refused(_) | Event::Ended(_));
                        events(event);
                        if last { return }
                    }
                    _ = tick.tick() => {
                        let block = u64::from(RATE) * EVERY.as_millis() as u64 / 1000;
                        let turn = |n: u64| TAU * (PITCH_HZ * n as f64 / f64::from(RATE)).fract();
                        let samples = (count..count + block).map(|n| (LOUD * turn(n).sin()) as f32).collect();
                        count += block;
                        let tuned = tunes.borrow().0;
                        events(Event::Sound(Sound { samples, arrived: Instant::now(), heard: Heard::Unknown, tuned }));
                    }
                }
            }
        });
        Box::new(Line { line, all: self.0.clone(), host: place.host.clone() })
    }
}

struct Line {
    line: watch::Sender<(u32, Tuning)>,
    all: Arc<Mutex<HashMap<String, Site>>>,
    host: String,
}

impl Remote for Line {
    fn tune(&self, number: u32, tuning: Tuning) {
        if let Some(site) = lock(&self.all).get_mut(&self.host) {
            site.tuned.push(tuning);
        }
        self.line.send_replace((number, tuning));
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        if let Some(site) = lock(&self.all).get_mut(&self.host) {
            site.here -= 1;
        }
    }
}
