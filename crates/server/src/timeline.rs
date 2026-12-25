//! When people were talking, for the strip along the bottom of the screen.

use cq_proto::{At, Mode, ServerMsg, Signal};
use std::collections::VecDeque;

const STEP_SECONDS: u32 = 10;
/// Six hours; the history is usually much shorter.
const MAX_STEPS: usize = 2160;

/// Signals closer together than this are the same one, whose place is a guess.
const SAME_HZ: f64 = 1200.0;
/// Signals watched at once. The server lists fewer.
const MAX_WATCHED: usize = 100;
/// Seconds in which what was usual gives way to what is, while a signal is
/// stronger than usual and while it is weaker or gone. A pause counts sooner, so
/// that the next word stands out again.
const RISE: f32 = 150.0;
const FALL: f32 = 40.0;
/// What is there in the first seconds was there before, as far as anyone knows.
const FIRST_SECONDS: u32 = 15;
/// Decibels above the usual that count for nothing, and that count as one clear voice.
const WAVERING: f32 = 3.0;
const CLEAR: f32 = 15.0;

#[derive(Debug, Default)]
pub struct Timeline {
    epoch: u32,
    step_samples: u32,
    /// Number of the first step kept.
    first: u64,
    steps: VecDeque<Step>,
    watched: Vec<Watched>,
    seconds: u32,
}

/// A frequency where something that could be a voice was heard, and how strong it
/// usually is there, silence included.
#[derive(Debug)]
struct Watched {
    middle_hz: f64,
    usual_db: f32,
    now_db: f32,
}

#[derive(Debug, Default, Clone, Copy)]
struct Step {
    sum: u32,
    count: u32,
}

impl Timeline {
    pub fn restart(&mut self, epoch: u32, rate: u32) {
        *self = Self { epoch, step_samples: rate * STEP_SECONDS, ..Self::default() };
    }

    /// Call this once a second with what is on the band.
    pub fn add(&mut self, at: At, signals: &[Signal]) {
        if at.epoch != self.epoch || self.step_samples == 0 {
            return;
        }
        let step = at.sample / u64::from(self.step_samples);
        if self.steps.is_empty() {
            self.first = step;
        }
        let Some(index) = step.checked_sub(self.first) else { return };
        if index >= (self.steps.len() + MAX_STEPS) as u64 {
            self.steps.clear();
            self.first = step;
        }
        while self.first + self.steps.len() as u64 <= step {
            self.steps.push_back(Step::default());
        }
        while self.steps.len() > MAX_STEPS {
            self.steps.pop_front();
            self.first += 1;
        }
        let talk = self.talk(signals);
        if let Some(s) = self.steps.back_mut() {
            s.sum += u32::from(talk);
            s.count += 1;
        }
    }

    /// How much talk there is, 0 to 255: more for more voices and for stronger ones.
    /// Each is held against what is usual on its frequency, so a carrier or a hum
    /// that is always there counts for nothing.
    fn talk(&mut self, signals: &[Signal]) -> u8 {
        let begins = self.seconds < FIRST_SECONDS;
        self.seconds = self.seconds.saturating_add(1);
        for w in &mut self.watched {
            w.now_db = 0.0;
        }
        for s in signals.iter().filter(|s| s.decoder.is_none() && !matches!(s.mode, None | Some(Mode::Cw))) {
            let middle_hz = s.freq_hz + f64::from(s.low_hz + s.high_hz) / 2.0;
            let away = |w: &Watched| (w.middle_hz - middle_hz).abs();
            let db = if s.snr_db.is_finite() { s.snr_db.clamp(0.0, 60.0) } else { 0.0 };
            let room = self.watched.len() < MAX_WATCHED;
            match self.watched.iter_mut().min_by(|a, b| away(a).total_cmp(&away(b))).filter(|w| away(w) < SAME_HZ) {
                Some(w) => w.now_db = w.now_db.max(db),
                None if room => {
                    self.watched.push(Watched { middle_hz, usual_db: if begins { db } else { 0.0 }, now_db: db });
                }
                None => {}
            }
        }
        let mut voices = 0.0;
        for w in &mut self.watched {
            let more = w.now_db - w.usual_db;
            voices += ((more - WAVERING) / (CLEAR - WAVERING)).clamp(0.0, 1.5);
            w.usual_db += more / if more > 0.0 { RISE } else { FALL };
        }
        self.watched.retain(|w| w.now_db > 0.0 || w.usual_db > 0.5);
        // Every further voice adds less, so a busy evening still has its ups and downs.
        (255.0 * (1.0 - (-voices / 2.0).exp())) as u8
    }

    /// The part still in the history, or `None` before anything was heard.
    pub fn message(&self, oldest: At) -> Option<ServerMsg> {
        if oldest.epoch != self.epoch || self.steps.is_empty() {
            return None;
        }
        let skip = (oldest.sample / u64::from(self.step_samples)).saturating_sub(self.first) as usize;
        let level = |s: &Step| (s.sum / s.count.max(1)) as u8;
        let levels: Vec<u8> = self.steps.iter().skip(skip).map(level).collect();
        let from = At { epoch: self.epoch, sample: (self.first + skip as u64) * u64::from(self.step_samples) };
        (!levels.is_empty()).then_some(ServerMsg::Activity { from, step_samples: self.step_samples, levels })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn signal(freq_hz: f64, snr_db: f32, decoder: Option<&str>) -> Signal {
        let decoder = decoder.map(String::from);
        Signal {
            freq_hz,
            low_hz: 100.0,
            high_hz: 2800.0,
            snr_db,
            mode: Some(Mode::Usb),
            decoder,
            name: None,
            why: vec![],
        }
    }

    /// The strip after this many seconds.
    fn strip(seconds: u64, on: impl Fn(u64) -> Vec<Signal>) -> Vec<u8> {
        let mut t = Timeline::default();
        t.restart(3, 100);
        (0..seconds).for_each(|s| t.add(At { epoch: 3, sample: s * 100 }, &on(s)));
        let message = t.message(At { epoch: 3, sample: 0 });
        let Some(ServerMsg::Activity { levels, .. }) = message else { panic!("levels") };
        levels
    }

    #[test]
    fn keeps_a_level_for_each_ten_seconds_and_forgets_old_ones() {
        let mut t = Timeline::default();
        t.restart(3, 100);
        let at = |s: u64| At { epoch: 3, sample: s * 100 };
        (0..20).for_each(|s| t.add(at(s), &[]));
        t.add(at(45), &[signal(1e6, 20.0, None)]);
        t.add(At { epoch: 2, sample: 0 }, &[signal(1e6, 20.0, None)]);
        let Some(ServerMsg::Activity { from, step_samples, levels }) = t.message(at(0)) else { panic!("levels") };
        assert_eq!((from, step_samples, levels.len(), &levels[..4]), (at(0), 1000, 5, &[0; 4][..]));
        assert!(levels[4] > 100);
        let Some(ServerMsg::Activity { from, levels, .. }) = t.message(at(32)) else { panic!("levels") };
        assert_eq!((from, levels.len(), levels[0]), (at(30), 2, 0));
        assert_eq!(t.message(At { epoch: 4, sample: 0 }), None);
    }

    #[test]
    fn data_and_what_is_always_there_are_no_talk() {
        assert_eq!(strip(600, |_| vec![signal(7.074e6, 30.0, Some("ft8"))]), [0; 60]);
        // A carrier that wavers a little, from the start on.
        let steady = |s: u64| vec![signal(7.2e6, 25.0 + (s % 5) as f32 / 2.0, None)];
        assert_eq!(strip(600, steady), [0; 60]);
        // One that comes later is noticed, and then forgotten.
        let later = strip(1200, |s| if s < 60 { vec![] } else { vec![signal(7.2e6, 25.0, None)] });
        assert!(later[6] > 60 && later[60..].iter().all(|l| *l == 0), "{later:?}");
    }

    #[test]
    fn people_who_come_and_go_show_as_bursts() {
        // Beside FT8 and a steady station, someone talks 30 seconds of every 60.
        let talks = |s: u64| s % 60 >= 30;
        let band = |s: u64, voices: u32| {
            let mut all = vec![signal(7.074e6, 30.0, Some("ft8")), signal(7.29e6, 35.0, None)];
            let more = (0..voices).filter(|_| talks(s));
            all.extend(more.map(|v| signal(7.15e6 + f64::from(v) * 10e3 + (s % 3) as f64 * 500.0, 16.0, None)));
            all
        };
        let one = strip(1200, |s| band(s, 1));
        for (i, level) in one.iter().enumerate() {
            assert_eq!(*level > 30, i % 6 >= 3, "step {i}: {one:?}");
        }
        let three = strip(1200, |s| band(s, 3));
        assert!(three.iter().zip(&one).all(|(t, o)| t >= o) && three[117] > one[117] + 40, "{three:?}");
    }
}
