//! Slow level control in two parts. A slow gain follows whoever is talking; a
//! fast one catches crashes of static and gets out of the way again. Neither
//! makes plain noise loud.

use cq_proto::Mode;

const STEPS_PER_SECOND: usize = 200;
/// How loud a voice should come out.
const TARGET: f32 = 0.2;
/// Most it will raise FM, whose level depends on the speaker and not the signal.
const FM_MAX_GAIN: f32 = 4.0;

/// One turn of a deep voice, in steps. Shorter dips are part of its sound.
const TURN: usize = 3;
/// A sound counts as a talker once it filled this much of the last `RECENT` steps.
const LASTING: usize = 9;
const RECENT: usize = 20;
/// Broadcast FM has no static and is made of short beats, so it needs less.
const LASTING_IN_MUSIC: usize = 2;
/// Long enough to have a whole syllable in it, dip included.
const SYLLABLE: usize = 55;

/// The last `N` values, in no useful order.
struct Last<const N: usize> {
    values: [f32; N],
    at: usize,
}

impl<const N: usize> Last<N> {
    fn new() -> Self {
        Self { values: [0.0; N], at: 0 }
    }

    fn push(&mut self, value: f32) {
        self.values[self.at] = value;
        self.at = (self.at + 1) % N;
    }

    fn highest(&self) -> f32 {
        self.values.iter().copied().fold(0.0, f32::max)
    }

    fn lowest(&self) -> f32 {
        self.values.iter().copied().fold(f32::MAX, f32::min)
    }

    /// The level that `count` of the values reach.
    fn reached_by(&self, count: usize) -> f32 {
        let mut sorted = self.values;
        *sorted.select_nth_unstable_by(count - 1, |a, b| b.total_cmp(a)).1
    }
}

pub struct Agc {
    rate: u32,
    turn: Last<TURN>,
    recent: Last<RECENT>,
    /// What lasted, and what was there at all, over about a syllable.
    lasting: Last<SYLLABLE>,
    heard: Last<SYLLABLE>,
    /// How loud the talker is, before any gain.
    talker: f32,
    /// Steps since the talker was last this loud, and since anyone spoke.
    since_loud: usize,
    since_voice: usize,
    /// On the way down to a weaker voice.
    weaker: bool,
    /// The fast gain. It only matters while it is below the slow one.
    catch: f32,
    gain: Option<f32>,
}

impl Agc {
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            turn: Last::new(),
            recent: Last::new(),
            lasting: Last::new(),
            heard: Last::new(),
            talker: 0.0,
            since_loud: 0,
            since_voice: 0,
            weaker: false,
            catch: f32::MAX,
            gain: None,
        }
    }

    /// `level` from 0 (only keeps the volume steady) to 100 (evens out voices more).
    /// `noise` is the loudness of the noise in `audio`. In FM that only limits how
    /// much a weak station is raised; it is never a reason to turn one down.
    pub fn run(&mut self, mode: Mode, level: u8, noise: f32, audio: &mut [f32], side: &mut [f32]) {
        let level = f32::from(level) / 100.0;
        let quiet = ratio(-33.0 + 6.0 * level) / noise.max(1e-9);
        let max_gain = if matches!(mode, Mode::Fm | Mode::Wfm) { quiet.clamp(1.0, FM_MAX_GAIN) } else { quiet };
        let music = mode == Mode::Wfm;
        let ease = per_second(-(5.0 + 9.0 * level));
        let let_go = per_second(250.0);
        let step = self.rate as usize / STEPS_PER_SECOND;
        let mut sides = side.chunks_mut(step);
        for part in audio.chunks_mut(step) {
            let now = (part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32).sqrt();
            self.follow(now, noise, ease, music);
            let slow = (TARGET / self.talker.max(1e-9)).min(max_gain);
            let ceiling = (1.4 * self.talker * slow).max(0.6 * TARGET);
            // A click is over long before a step is, so its peak counts too.
            let peak = part.iter().fold(0.0_f32, |a, x| a.max(x.abs()));
            let caught = ceiling / now.max(0.38 * peak).max(1e-9);
            self.catch = (self.catch * let_go).min(caught);
            let aim = slow.min(self.catch);
            let from = self.gain.unwrap_or(aim);
            // Down within a millisecond or so, up smoothly.
            let ramp = if aim < from { part.len().div_ceil(4) } else { part.len() } as f32;
            for part in [Some(part), sides.next()].into_iter().flatten() {
                for (i, x) in part.iter_mut().enumerate() {
                    *x *= from + (aim - from) * ((i + 1) as f32 / ramp).min(1.0);
                }
            }
            self.gain = Some(aim);
        }
    }

    /// Update who is talking, given the loudness of one step.
    fn follow(&mut self, now: f32, noise: f32, ease: f32, music: bool) {
        self.turn.push(now);
        let heard = self.turn.highest();
        self.recent.push(heard);
        self.heard.push(heard);
        let lasting = self.recent.reached_by(if music { LASTING_IN_MUSIC } else { LASTING });
        self.lasting.push(lasting);

        self.since_loud += 1;
        self.since_voice += 1;
        if lasting > 1.6 * noise {
            self.since_voice = 0;
        }
        if lasting >= self.talker {
            self.talker += (lasting - self.talker) * 0.3;
            self.since_loud = 0;
            self.weaker = false;
            return;
        }
        let latest = self.lasting.highest();
        // Syllables come and go; the hum of a room between two words does not.
        let spoken = latest > 2.0 * self.heard.lowest();
        // Once on the way to a weaker voice, go nearly all of it.
        let clearly = if self.weaker { 1.4 } else { 3.0 };
        self.weaker =
            !music && self.since_loud > 50 && self.since_voice < SYLLABLE && spoken && self.talker > clearly * latest;
        if self.weaker {
            // Someone else, farther away.
            self.talker = (self.talker * per_second(-90.0)).max(1.4 * latest);
        } else if self.since_voice > 6 * STEPS_PER_SECOND {
            self.talker *= per_second(-6.0);
        } else if self.since_voice < 20 && self.since_loud > 80 {
            self.talker *= ease;
        }
    }
}

fn ratio(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

/// The factor for one step of a change of `db` a second.
fn per_second(db: f32) -> f32 {
    ratio(db / STEPS_PER_SECOND as f32)
}
