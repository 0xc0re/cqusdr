//! One sound out of several places: beside each other, the clearest, or a blend.
//!
//! Two voices on a side band are never just added up. Their phases drift against each
//! other, and at times one cancels the other. A blend turns each part of the spectrum
//! into phase first, and falls back to the clearest place where that can't be done.

mod lanes;
mod phase;
mod pick;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod voices;

use crate::{
    clearness::{BINS, Clearness, Kind, mean_power},
    follow::Fit,
    lineup::BLOCK,
};
use cq_proto::Iq;
use lanes::{HELD, Lanes, Plan};
use phase::{Phases, REACH};
use pick::Pick;
use std::ops::{Range, RangeInclusive};

/// Ours, which is always the first, and three others.
pub const MOST: usize = 4;

/// What to make of the places, by their number. 0 is ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Just this one, however well it is lined up.
    Only(usize),
    /// Ours on the left and this one on the right, equally loud. Whoever asks for this
    /// has to know that both channels arrive: the middle alone would be a plain sum.
    Beside(usize),
    /// The clearest of those that are at least [`Fit::Rough`].
    Best,
    /// Those that are [`Fit::Close`], put together. The best where that is no use.
    Blend,
}

/// One block of one place.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// [`crate::lineup::BLOCK`] samples, in step with those of the others.
    pub sound: &'a [f32],
    /// [`Fit::Close`] for ours. With [`Fit::Missing`] the sound doesn't count.
    pub fit: Fit,
}

/// What the block that came out was made of, which went in [`Mixer::delay`] earlier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mixed {
    /// The part of each place in what is heard, 0 to 1.
    pub shares: [f32; MOST],
    /// How clear each one is, in dB: next to the others, or by itself while that isn't
    /// known. For showing and choosing, not for the gate.
    pub clear_db: [Option<f32>; MOST],
    /// Loudness (RMS) of the noise in the result, full scale 1.0, for [`crate::finish`].
    /// None while it isn't known.
    pub noise: Option<f32>,
    /// Whether somebody speaks in this block, in a place whose share is above 0, for the
    /// same. By [`crate::clearness::Clearness::speaking`] of those places, so true while
    /// that isn't known.
    pub speaking: bool,
}

/// Bins of 300 to 2700 Hz, by which shares are told.
const VOICE: Range<usize> = 12..108;
/// Blocks known in advance of the one that is mixed.
const AHEAD: usize = REACH;
/// Blocks in which a place joins a blend or leaves it.
const JOINS: usize = 10;
/// Blocks in which a talker is noticed after the first word began.
const NOTICED: usize = 4;
/// Blocks of speech in the comparison of the places: 1 s.
const SPEECH: f32 = 50.0;
/// The same for how far a voice stands above the noise: 1.5 s.
const CLEAR_SPEECH: f32 = 75.0;
/// A place that is this much worse is left out of a blend, until it is only so much worse.
const LEAVES_DB: f32 = 8.0;
const RETURNS_DB: f32 = 6.0;
/// How much clearer another place has to be. In a blend it matters less which one leads.
const CLEARER_DB: f32 = 3.0;
const LEADS_DB: f32 = 4.5;
/// Most that the loudness of a place that is heard changes in one block, 0.1 dB.
const EASE: f32 = 1.0116;
/// Blocks of silence at the end of a second channel, for [`crate::finish`] to run dry.
const RUNS_DRY: usize = 5;

/// What is known of one block when it goes in.
#[derive(Clone, Copy)]
struct Moment {
    way: Way,
    fit: [Fit; MOST],
    /// How often each place had been reset.
    turn: [u32; MOST],
    lost: [bool; MOST],
    speaking: [bool; MOST],
    clear_db: [Option<f32>; MOST],
}

/// The last [`HELD`] blocks, by their number.
struct Moments(Vec<Moment>);

impl Moments {
    fn at(&self, block: usize) -> &Moment {
        &self.0[block % HELD]
    }

    /// Whether a place was there and lined up this well in all `blocks`, without a break.
    fn holds(&self, place: usize, mut blocks: RangeInclusive<usize>, fit: Fit) -> bool {
        let turn = self.at(*blocks.end()).turn[place];
        blocks.all(|b| {
            let m = self.at(b);
            m.fit[place] >= fit && !m.lost[place] && m.turn[place] == turn
        })
    }
}

/// How loud a place has been in the moments when somebody spoke at any of them. Only so
/// can two be compared: each by itself would remember another talker.
#[derive(Clone, Copy, Default)]
struct Level {
    voice: f32,
    /// The voice over the noise of the same moment. A level control there may change both
    /// before the next word.
    ratio: f32,
    voices: f32,
    power: f32,
    powers: f32,
}

/// Listens to all places, chooses and mixes. Changes of any kind are faded.
pub struct Mixer {
    places: usize,
    way: Way,
    /// Blocks that went in.
    blocks: usize,
    lanes: Lanes,
    moments: Moments,
    clearness: Vec<Clearness>,
    turn: [u32; MOST],
    levels: [Level; MOST],
    gains: [f32; MOST],
    pick: Pick,
    /// How each place is turned against the leader, and whom that was found with.
    phases: Vec<Phases>,
    found_with: [(usize, u32, u32); MOST],
    /// How much of each place is wanted in a blend, 0 to 1.
    wanted: [f32; MOST],
    near_enough: [bool; MOST],
    plan: Plan,
    /// Shares and noise of the plan before.
    before: ([f32; MOST], Option<f32>),
    side_lasts: usize,
}

impl Mixer {
    /// For ours and `others` more places. None if that is none or too many.
    pub fn new(others: usize) -> Option<Self> {
        let places = others.checked_add(1).filter(|p| (2..=MOST).contains(p))?;
        let nothing = Moment {
            way: Way::Best,
            fit: [Fit::Missing; MOST],
            turn: [0; MOST],
            lost: [true; MOST],
            speaking: [false; MOST],
            clear_db: [None; MOST],
        };
        Some(Self {
            places,
            way: Way::Best,
            blocks: 0,
            lanes: Lanes::new(places),
            moments: Moments(vec![nothing; HELD]),
            clearness: (0..places).map(|_| Clearness::new()).collect(),
            turn: [0; MOST],
            levels: [Level::default(); MOST],
            gains: [1.0; MOST],
            pick: Pick::new(),
            phases: (0..places).map(|_| Phases::new()).collect(),
            found_with: [(0, 0, 0); MOST],
            wanted: [0.0; MOST],
            near_enough: [false; MOST],
            plan: Plan::silence(),
            before: ([0.0; MOST], None),
            side_lasts: 0,
        })
    }

    /// How many samples the result comes later than what went in. The same whatever is
    /// played, so that nothing jumps, and long enough to change places just before a
    /// dropout is heard.
    pub fn delay(&self) -> usize {
        (AHEAD + 1) * BLOCK
    }

    /// From the next block that goes in. What is still in the delay comes out as it was
    /// meant, so for a while after [`Way::Beside`] was left there are two channels yet.
    /// Whoever sends the sound has to go by whether there is a `side`, not by the way.
    /// A place that doesn't exist changes nothing.
    pub fn play(&mut self, way: Way) {
        if !matches!(way, Way::Only(i) | Way::Beside(i) if i >= self.places) {
            self.way = way;
        }
    }

    /// A place was tuned anew or lost its line: forget how clear it was.
    pub fn reset(&mut self, place: usize) {
        if place < self.places {
            self.clearness[place].reset();
            self.levels[place] = Level::default();
            self.turn[place] = self.turn[place].wrapping_add(1);
        }
    }

    /// Append one block to `out`, and to `side` half the difference between left and
    /// right if there are two channels. Doesn't allocate once the two are large enough.
    /// None if `inputs` are not as many or as long as they should be; nothing is added then.
    ///
    /// A place of [`Way::Only`] that is missing is silent, and one of [`Way::Beside`]
    /// leaves ours on both sides.
    pub fn run(&mut self, inputs: &[Input<'_>], out: &mut Vec<f32>, side: &mut Vec<f32>) -> Option<Mixed> {
        if inputs.len() != self.places || inputs.iter().any(|i| i.sound.len() != BLOCK) {
            return None;
        }
        let new = self.blocks;
        self.blocks += 1;
        self.take(new, inputs);
        self.compare(new);
        self.match_loudness();

        self.before = (self.plan.shares, self.plan.noise);
        let two_before = self.plan.side.is_some();
        self.plan.clear();
        let frame = new.checked_sub(AHEAD);
        if let Some(frame) = frame {
            self.decide(frame);
        }
        if two_before || self.plan.side.is_some() {
            self.side_lasts = RUNS_DRY + 1;
        }
        let (mut mixed, mut second) = ([0.0; BLOCK], [0.0; BLOCK]);
        self.lanes.mix(frame.unwrap_or(0), &self.plan, &mut mixed, &mut second);
        out.extend_from_slice(&mixed);
        self.side_lasts = self.side_lasts.saturating_sub(1);
        if self.side_lasts > 0 {
            side.extend_from_slice(&second);
        }
        Some(self.describe(frame))
    }

    fn take(&mut self, new: usize, inputs: &[Input<'_>]) {
        let moment = &mut self.moments.0[new % HELD];
        (moment.way, moment.turn) = (self.way, self.turn);
        for (i, input) in inputs.iter().enumerate() {
            let there = input.fit > Fit::Missing;
            self.lanes.push(i, new, there.then_some(input.sound));
            let clearness = &mut self.clearness[i];
            if there {
                clearness.push(input.sound);
            }
            moment.fit[i] = input.fit;
            moment.lost[i] = clearness.kind() == Kind::Lost;
            moment.speaking[i] = there && clearness.speaking();
        }
    }

    /// Learn how loud and how clear each place is, from the newest block.
    fn compare(&mut self, new: usize) {
        let moment = self.moments.at(new);
        let counts = |i: usize| moment.fit[i] >= Fit::Rough;
        let talk = (0..self.places).any(|i| counts(i) && self.clearness[i].hears());
        for (i, level) in self.levels.iter_mut().enumerate().take(self.places) {
            let clearness = &self.clearness[i];
            if moment.fit[i] == Fit::Missing || moment.lost[i] {
                continue;
            }
            level.powers = (level.powers + 1.0).min(SPEECH);
            level.power += (clearness.power() - level.power) / level.powers;
            if talk && counts(i) && clearness.noise().is_some() && clearness.kind() != Kind::Other {
                level.voices += 1.0;
                let (excess, noise) = (clearness.excess(), clearness.voice_noise().max(1e-20));
                // One loud moment is not the whole talk.
                let most = |usual: f32| if level.voices > 10.0 { 10.0 * usual } else { f32::MAX };
                let (voice, ratio) =
                    (excess.min(most(level.voice.max(noise))), (excess / noise).min(most(level.ratio.max(1.0))));
                level.voice += (voice - level.voice) / level.voices.min(SPEECH);
                level.ratio += (ratio - level.ratio) / level.voices.min(CLEAR_SPEECH);
            }
        }
        let compared = self.clear_db();
        let clear_db = std::array::from_fn(|i| compared[i].or_else(|| self.clearness.get(i)?.clear_db()));
        self.moments.0[new % HELD].clear_db = clear_db;
    }

    /// Make every place about as loud as ours: the voices if there are any, else all of it.
    fn match_loudness(&mut self) {
        for i in 1..self.places {
            let pair = [0, i];
            let voices = if pair.iter().all(|&p| self.levels[p].voices >= 10.0) {
                pair.map(|p| Some(self.levels[p].voice))
            } else {
                pair.map(|p| self.clearness[p].voice())
            };
            let [ours, theirs] = match voices {
                // One that can't be told from noise isn't made louder than that.
                [Some(ours), Some(theirs)] => {
                    [(ours, 0), (theirs, i)].map(|(voice, p)| voice.max(0.3 * self.clearness[p].voice_noise()))
                }
                _ => pair.map(|p| self.levels[p].power),
            };
            if ours <= 0.0 || theirs <= 0.0 {
                continue;
            }
            let aim = (ours / theirs).sqrt().clamp(1e-4, 1e4);
            let heard = self.plan.shares[i] > 0.0;
            self.gains[i] = if heard { aim.clamp(self.gains[i] / EASE, self.gains[i] * EASE) } else { aim };
        }
    }

    /// How clear each place is next to the others.
    fn clear_db(&self) -> [Option<f32>; MOST] {
        std::array::from_fn(|i| {
            let level = &self.levels[i];
            (level.voices >= 0.5 * SPEECH).then(|| self.clearness[i].db(level.ratio))
        })
    }

    /// Plan for this frame, which is made of block `frame` and the one before.
    fn decide(&mut self, frame: usize) {
        let first = frame.saturating_sub(1);
        let way = self.moments.at(frame).way;
        let db = self.clear_db();
        let around = frame.saturating_sub(2)..=frame + 1;
        // With a block to spare on both sides, as sound can end in the middle of one.
        let usable = std::array::from_fn(|i| self.moments.holds(i, around.clone(), Fit::Rough));
        let blended = way == Way::Blend && self.before.0.iter().all(|share| *share < 0.8);
        let leader = self.pick.choose(usable, db, if blended { LEADS_DB } else { CLEARER_DB });
        let there: [bool; MOST] = std::array::from_fn(|i| {
            self.moments.at(frame).fit[i] > Fit::Missing && self.moments.at(first).fit[i] > Fit::Missing
        });
        match way {
            Way::Only(i) => {
                if there[i] {
                    self.plan_flat(&[(i, 1.0)]);
                }
            }
            Way::Beside(i) => {
                if there[i] && i != 0 {
                    self.plan_flat(&[(0, 0.5), (i, 0.5)]);
                    let mut side = [0.0; MOST];
                    (side[0], side[i]) = (0.5, -0.5 * self.gains[i]);
                    self.plan.side = Some(side);
                } else {
                    self.plan_flat(&[(0, 1.0)]);
                    self.plan.side = Some([0.0; MOST]);
                }
            }
            Way::Best if there[leader] => self.plan_flat(&[(leader, 1.0)]),
            Way::Best | Way::Blend => {}
        }
        self.follow_phases(frame, leader, way, db);
        if way == Way::Blend && there[leader] {
            self.plan_blend(leader);
        }
        let shares = self.plan.shares;
        let mut noise = Some(0.0);
        for i in (0..self.places).filter(|&i| shares[i] > 0.0) {
            let clearness = &self.clearness[i];
            let part = self.plan.of(i).iter().enumerate().map(|(k, z)| z.norm_sqr() * clearness.noise_at(k)).sum();
            noise = noise.filter(|_| clearness.noise().is_some()).map(|n: f32| n + mean_power(part));
        }
        self.plan.noise = noise.filter(|_| shares.iter().any(|s| *s > 0.0));
    }

    /// These places, each with the same factor for the whole spectrum.
    fn plan_flat(&mut self, parts: &[(usize, f32)]) {
        for &(i, part) in parts {
            self.plan.of_mut(i).fill(Iq::new(part * self.gains[i], 0.0));
            self.plan.shares[i] = part;
        }
    }

    /// Find how the places that may be blended are turned against the leader.
    fn follow_phases(&mut self, frame: usize, leader: usize, way: Way, db: [Option<f32>; MOST]) {
        let first = frame.saturating_sub(1);
        for i in 0..self.places {
            // Leave before the line is lost, but go at once when it is.
            let now = |p: usize| self.moments.holds(p, first..=frame + 1, Fit::Close);
            let soon = |p: usize| self.moments.holds(p, first..=frame + JOINS, Fit::Close);
            if i == leader || way != Way::Blend || !now(i) || !now(leader) {
                self.wanted[i] = 0.0;
                self.phases[i].clear();
                continue;
            }
            let turns = self.moments.at(frame).turn;
            let with = (leader, turns[leader], turns[i]);
            if self.found_with[i] != with {
                self.found_with[i] = with;
                self.wanted[i] = 0.0;
                self.phases[i].clear();
            }
            let good = |at: usize| {
                let blocks = at.saturating_sub(1)..=at;
                [i, leader].iter().all(|&p| {
                    self.moments.at(at).turn[p] == turns[p] && self.moments.holds(p, blocks.clone(), Fit::Close)
                })
            };
            let noises = [&self.clearness[leader], &self.clearness[i]];
            let phases = &mut self.phases[i];
            phases.follow(&self.lanes, [leader, i], frame, good, noises);
            let known = noises.iter().all(|n| n.noise().is_some());
            let worse = db[leader].zip(db[i]).map_or(f32::MAX, |(a, b)| a - b);
            let near_enough = worse < if self.near_enough[i] { LEAVES_DB } else { RETURNS_DB };
            let step = if known && near_enough && soon(i) && soon(leader) && phases.together() { 1.0 } else { -1.0 };
            self.near_enough[i] = near_enough;
            self.wanted[i] = (self.wanted[i] + step / JOINS as f32).clamp(0.0, 1.0);
        }
    }

    /// Each place turned to the phase of the leader, by its voice over its noise, so that
    /// the voice comes out as loud as the leader's and with the least noise.
    fn plan_blend(&mut self, leader: usize) {
        let gain = self.gains[leader];
        let mut shares = [0.0; MOST];
        for k in 0..BINS {
            let noise = self.clearness[leader].noise_at(k).max(1e-20);
            let mut parts = [0.0; MOST];
            parts[leader] = 1.0;
            for i in (0..self.places).filter(|&i| self.wanted[i] > 0.0) {
                // Their voice is louder by this than the leader's.
                let louder = gain / self.gains[i];
                let trust = self.wanted[i] * self.phases[i].trust[k];
                parts[i] = trust * louder * louder * noise / self.clearness[i].noise_at(k).max(1e-20);
            }
            let all: f32 = parts.iter().sum();
            for i in (0..self.places).filter(|&i| parts[i] > 0.0) {
                let share = parts[i] / all;
                let factor = Iq::new(share * self.gains[i], 0.0);
                self.plan.of_mut(i)[k] = if i == leader { factor } else { factor * self.phases[i].turned[k].conj() };
                if VOICE.contains(&k) {
                    shares[i] += share / VOICE.len() as f32;
                }
            }
        }
        self.plan.shares = shares;
    }

    /// The block that is complete now, which the last two plans made.
    fn describe(&self, frame: Option<usize>) -> Mixed {
        let nothing = Mixed { shares: [0.0; MOST], clear_db: [None; MOST], noise: None, speaking: true };
        let Some(block) = frame.and_then(|f| f.checked_sub(1)) else { return nothing };
        let (before, now) = (self.before, &self.plan);
        let shares: [f32; MOST] = std::array::from_fn(|i| 0.5 * (before.0[i] + now.shares[i]));
        // Silence has no noise, so a fade out of it has that of the other half.
        let noise = match (before.1, now.noise) {
            (Some(a), Some(b)) => Some((0.5 * (a + b)).sqrt()),
            (Some(a), None) if now.shares == [0.0; MOST] => Some(a.sqrt()),
            (None, Some(b)) if before.0 == [0.0; MOST] => Some(b.sqrt()),
            _ => None,
        };
        let speaks = |i: usize| (block..=block + NOTICED).any(|b| self.moments.at(b).speaking[i]);
        Mixed {
            shares,
            clear_db: self.moments.at(block).clear_db,
            noise,
            speaking: (0..self.places).any(|i| shares[i] > 0.0 && speaks(i)),
        }
    }
}
