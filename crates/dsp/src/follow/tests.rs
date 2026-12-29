use super::{tracker::*, *};
use crate::lineup::{Answer, BLOCK, Job, Line, Searcher, WIDEST_HZ, WINDOW, voices::*};
use std::f64::consts::TAU;

const S: usize = RATE as usize;

fn line(ours: u64, theirs: f64) -> Line {
    Line { ours, theirs, tuning_hz: 0.0, drift: 0.0 }
}

fn wave(hz: f64, at: f64) -> f64 {
    (TAU * hz * at / f64::from(RATE)).cos()
}

/// Share of `x`, in dB, that isn't a steady tone of `hz`.
fn dirt_db(x: &[f32], hz: f64) -> f64 {
    let turn = |n: usize| num_complex::Complex::cis(-TAU * hz * n as f64 / f64::from(RATE));
    let sum: num_complex::Complex<f64> = x.iter().enumerate().map(|(n, x)| turn(n) * f64::from(*x)).sum();
    let tone = sum * 2.0 / x.len() as f64;
    let left: f64 = x.iter().enumerate().map(|(n, x)| (f64::from(*x) - (tone * turn(n).conj()).re).powi(2)).sum();
    10.0 * (left / x.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>()).log10()
}

fn play(follower: &mut Follower, from: u64, blocks: usize) -> (Vec<f32>, bool) {
    let mut out = vec![0.0; blocks * BLOCK];
    let mut all = true;
    for (n, block) in out.chunks_mut(BLOCK).enumerate() {
        all &= follower.read(from + (n * BLOCK) as u64, block);
    }
    (out, all)
}

#[test]
fn reads_between_samples_by_their_clock() {
    let mut follower = Follower::new(5 * S);
    follower.push(&(0..5 * S).map(|n| wave(1234.0, n as f64) as f32).collect::<Vec<_>>());
    let line = Line { drift: 150e-6, ..line(100, 1000.37) };
    follower.follow(line, false);
    let (out, all) = play(&mut follower, 0, 200);
    assert!(all);
    for (n, x) in out.iter().enumerate() {
        let want = wave(1234.0, line.theirs_at(n as u64));
        assert!((f64::from(*x) - want).abs() < 1e-3, "{n}: {x}, not {want}");
    }
}

#[test]
fn what_never_came_is_silent_however_long_it_is() {
    let sound: Vec<f32> = (0..7000).map(|n| wave(900.0, n as f64) as f32).collect();
    for missing in [0, 1, 100, 254, 255, 256, 1000, 2873, 6000, 60_000] {
        let [mut one, mut two] = [(); 2].map(|()| Follower::new(6000));
        for follower in [&mut one, &mut two] {
            follower.push(&sound);
        }
        one.skip(missing);
        two.push(&vec![0.0; missing as usize]);
        assert_eq!(one.kept(), two.kept());
        for follower in [&mut one, &mut two] {
            follower.push(&sound[..500]);
            follower.follow(Line { tuning_hz: 50.0, ..line(0, two_start(missing)) }, false);
        }
        assert_eq!(play(&mut one, 0, 40).0, play(&mut two, 0, 40).0, "{missing}");
    }
}

/// Where what is held then begins, and a little more.
fn two_start(missing: u64) -> f64 {
    (7500 + missing - 6000 + 20) as f64
}

#[test]
fn takes_the_difference_in_tuning_away() {
    for hz in [250.0, 1000.0, 2600.0] {
        for tuning_hz in [-150.0, -3.3, 0.7, 180.0] {
            let mut follower = Follower::new(3 * S);
            follower.push(&(0..3 * S).map(|n| wave(hz + tuning_hz, n as f64 + 0.2) as f32).collect::<Vec<_>>());
            follower.follow(Line { tuning_hz, ..line(0, 600.5) }, false);
            let (out, all) = play(&mut follower, 0, 100);
            assert!(all && (rms(&out) - 0.5f32.sqrt()).abs() < 0.01);
            let dirt = dirt_db(&out, hz);
            assert!(dirt < -40.0, "{hz} Hz, {tuning_hz} off: {dirt} dB");
        }
    }
}

#[test]
fn a_new_line_is_reached_without_a_step() {
    let hz = 400.0;
    let mut follower = Follower::new(20 * S);
    follower.push(&(0..20 * S).map(|n| wave(hz, n as f64) as f32).collect::<Vec<_>>());
    follower.follow(line(0, 1000.0), false);
    let steepest = (TAU * hz / f64::from(RATE)) as f32 * 1.001;
    let (mut out, _) = play(&mut follower, 0, 10);
    // 24 samples at 200 millionths take 10 s.
    let goal = line(0, 1024.0);
    for n in 10..700 {
        follower.follow(goal, true);
        let from = out.len();
        out.resize(from + BLOCK, 0.0);
        assert!(follower.read(n * BLOCK as u64, &mut out[from..]));
    }
    assert!(out.windows(2).all(|x| (x[1] - x[0]).abs() <= steepest));
    let off = |at: usize, line: Line| (f64::from(out[at]) - wave(hz, line.theirs_at(at as u64))).abs();
    let half = Line { theirs: 1012.0, ..goal };
    assert!(off(2400 + 60_000, half) < 2e-3 && off(2400 + 125_000, goal) < 2e-3);
}

#[test]
fn a_new_line_at_once_is_faded_and_the_same_again_changes_nothing() {
    let mut follower = Follower::new(5 * S);
    follower.push(&(0..5 * S).map(|n| wave(400.0, n as f64) as f32).collect::<Vec<_>>());
    follower.follow(line(0, 1000.0), false);
    let mut out = play(&mut follower, 0, 2).0;
    // Half a wave further on, where a plain cut would jump from top to bottom.
    let goal = line(0, 5015.0);
    follower.follow(goal, false);
    out.extend(play(&mut follower, 480, 2).0);
    follower.follow(goal, false);
    follower.follow(goal, true);
    out.extend(play(&mut follower, 960, 2).0);
    assert!(out.windows(2).all(|x| (x[1] - x[0]).abs() < 0.25));
    assert!((600..1440).all(|n| (f64::from(out[n]) - wave(400.0, n as f64 + 5015.0)).abs() < 1e-3));
}

#[test]
fn gives_silence_where_it_has_nothing() {
    let mut follower = Follower::new(1000);
    let mut out = [1.0; BLOCK];
    assert!(!follower.read(0, &mut out) && out == [0.0; BLOCK]);
    follower.push(&[0.5; 700]);
    follower.follow(line(0, 0.0), false);
    assert!(!follower.read(700, &mut out) && out == [0.0; BLOCK]);
    assert!(follower.read(200, &mut out));
    assert_eq!(follower.kept(), 0..700);
    follower.skip(100);
    follower.push(&[f32::NAN, 0.25]);
    assert_eq!(follower.kept(), 0..802);
    let mut copy = vec![9.0];
    assert!(!follower.copy(700..803, &mut copy) && copy.len() == 1);
    assert!(follower.copy(699..802, &mut copy));
    assert_eq!((copy[1], copy[2], copy[101], copy[102], copy[103]), (0.5, 0.0, 0.0, 0.0, 0.25));
    follower.skip(1 << 40);
    assert_eq!(follower.kept(), (1 << 40) + 802 - 1000..(1 << 40) + 802);
    assert!(!follower.read(200, &mut out) && out == [0.0; BLOCK]);
    for theirs in [f64::NAN, f64::INFINITY, -1e300, 1e300] {
        follower.follow(line(0, theirs), true);
        assert!(!follower.read(440, &mut out));
    }
}

/// What was believed at one moment, and how wrong it was, in milliseconds.
#[derive(Debug, Clone, Copy)]
struct Now {
    second: f64,
    fit: Fit,
    off_ms: f64,
    tuning_off: f64,
}

/// Their sound begins 2 s after ours and arrives `late` seconds after it.
struct Trial {
    ours: Vec<f32>,
    theirs: Vec<f32>,
    way: Way,
    late: f64,
}

const LATER: f64 = 2.0 * RATE as f64;

fn way(seed: u64) -> Way {
    let mut dice = Dice::new(seed);
    Way {
        delay: -LATER,
        tuning_hz: dice.within(-190.0, 190.0),
        drift: if seed.is_multiple_of(2) { 20e-6 } else { -20e-6 },
        fading_hz: dice.within(0.2, 2.0),
        seed,
    }
}

impl Trial {
    /// `seconds` of `here` at our place and `there` at theirs, each with noise of `loud`.
    fn new(here: &[f32], there: &[f32], loud: f32, seed: u64) -> Self {
        let way = way(seed);
        let mut ours = here.to_vec();
        let mut theirs = way.take(there, there.len() - LATER as usize);
        add(&mut ours, &noise(here.len(), loud, seed + 1));
        let there = noise(theirs.len(), loud, seed + 2);
        add(&mut theirs, &there);
        Self { ours, theirs, way, late: Dice::new(seed + 9).within(0.3, 3.0) }
    }

    /// A search takes a quarter of a second here.
    fn run(&self, tracker: &mut Tracker) -> Vec<Now> {
        let late = self.late * f64::from(RATE);
        let mut searcher = Searcher::new();
        let mut waiting: Option<(usize, Job, Answer)> = None;
        let mut out = Vec::new();
        for now in (BLOCK..self.ours.len()).step_by(BLOCK) {
            let come = self.way.theirs_at(now as f64 - late);
            if come < BLOCK as f64 {
                continue;
            }
            if tracker.line().is_none() {
                tracker.guess(line(now as u64, come));
            }
            let theirs = 0..(come as u64).min(self.theirs.len() as u64);
            let kept = |end: u64| end.saturating_sub(KEEP as u64)..end;
            if let Some((_, job, answer)) = waiting.take_if(|w| w.0 <= now) {
                tracker.answer(&job, answer);
            }
            if let Some(job) = tracker.job(kept(now as u64), kept(theirs.end)) {
                assert!(job.theirs.start >= kept(theirs.end).start && job.theirs.end <= theirs.end);
                assert!(job.ours >= kept(now as u64).start && job.ours + WINDOW as u64 <= now as u64);
                let ours = &self.ours[job.ours as usize..][..WINDOW];
                let answer =
                    searcher.search(&job, ours, &self.theirs[job.theirs.start as usize..job.theirs.end as usize]);
                waiting = Some((now + S / 4, job, answer));
            }
            let line = tracker.line().expect("a guess at least");
            let off = line.theirs_at(now as u64) - self.way.theirs_at(now as f64);
            out.push(Now {
                second: now as f64 / f64::from(RATE),
                fit: tracker.fit(),
                off_ms: off / 12.0,
                tuning_off: (line.tuning_hz - self.way.tuning_hz).abs(),
            });
        }
        out
    }
}

fn first_close(nows: &[Now], after: f64) -> Option<f64> {
    nows.iter().find(|n| n.second > after && n.fit == Fit::Close).map(|n| n.second - after)
}

/// Seconds in which it was close by its own word but not in truth.
fn wrong(nows: &[Now]) -> f64 {
    nows.iter().filter(|n| n.fit == Fit::Close && (n.off_ms.abs() > 4.0 || n.tuning_off > 2.0)).count() as f64 / 50.0
}

#[test]
fn finds_the_line_and_the_drift_and_stays_there() {
    for seed in 0..6 {
        let sound = voice(80.0, seed + 40);
        let trial = Trial::new(&sound, &sound, 0.1, seed);
        let mut tracker = Tracker::new(WIDEST_HZ);
        assert_eq!((tracker.fit(), tracker.line()), (Fit::Missing, None));
        let nows = trial.run(&mut tracker);
        let close = first_close(&nows, 2.0 + trial.late).expect("found");
        let late = &nows[nows.len() - 1000..];
        let off = late.iter().map(|n| n.off_ms.abs()).fold(0.0, f64::max);
        let drift = tracker.line().expect("a line").drift - trial.way.drift;
        println!("close after {close:.1} s, wrong {} s, {off:.2} ms and {:.1} ppm off", wrong(&nows), drift * 1e6);
        assert!(nows[0].fit == Fit::Guessed && close < 14.0 && wrong(&nows) == 0.0);
        assert!(late.iter().all(|n| n.fit == Fit::Close) && off < 2.0 && drift.abs() < 15e-6);
    }
}

#[test]
fn what_is_read_is_the_same_as_ours() {
    let sound = voice(30.0, 11);
    let trial = Trial::new(&sound, &sound, 0.05, 11);
    let mut tracker = Tracker::new(WIDEST_HZ);
    trial.run(&mut tracker);
    let mut follower = Follower::new(KEEP);
    let mut read = Vec::new();
    for (n, block) in trial.theirs.chunks(BLOCK).enumerate() {
        follower.push(block);
        // Ours is two seconds further on in theirs, and it is read half a second late.
        let ours = (n * BLOCK) as u64 + 3 * SECOND / 2;
        follower.follow(tracker.line().expect("a line"), true);
        let mut out = [0.0; BLOCK];
        if follower.read(ours, &mut out) {
            read.extend(out);
        } else {
            assert!(read.is_empty(), "a hole at {ours}");
        }
    }
    let from = trial.ours.len() - 2 * S - WINDOW;
    let first = trial.ours.len() / BLOCK * BLOCK - S / 2 - read.len();
    let job = Job { ours: 0, theirs: 0..(WINDOW + S) as u64, tuning_hz: 0.0, reach_hz: 5.0 };
    let answer = Searcher::new().search(&job, &trial.ours[from..], &read[from - S / 2 - first..]);
    let Answer::Found(line) = answer else { panic!("{answer:?}") };
    let off = line.theirs - (line.ours + SECOND / 2) as f64;
    assert!(off.abs() < 24.0 && line.tuning_hz.abs() < 1.5, "{off} samples and {} Hz", line.tuning_hz);
}

/// Seconds from a jump of ours until it was noticed, and until the new line was close,
/// counted from when their sound of that moment was there.
fn jump(seconds: f64, seed: u64) -> (f64, f64) {
    let sound = voice(55.0, seed + 60);
    let mut trial = Trial::new(&sound, &sound, 0.05, seed);
    let (at, step) = (30 * S, (seconds.abs() * S as f64) as usize);
    if seconds > 0.0 {
        trial.ours.drain(at..at + step);
    } else {
        trial.ours.splice(at..at, std::iter::repeat_n(0.0, step));
    }
    let mut nows = trial.run(&mut Tracker::new(WIDEST_HZ));
    // The true line moved with ours.
    nows.iter_mut().filter(|n| n.second > 30.0).for_each(|n| n.off_ms -= seconds * 1000.0);
    let before = nows.iter().rfind(|n| n.second < 30.0).expect("some").fit;
    let left = nows.iter().find(|n| n.second > 30.0 && n.fit < Fit::Close).expect("noticed").second - 30.0;
    let back = first_close(&nows, 30.0 + left).expect("found again") + left;
    assert!(before == Fit::Close && nows.iter().rev().take(300).all(|n| n.fit == Fit::Close));
    assert!(wrong(&nows) <= left + 0.05, "{} s wrong, noticed after {left}", wrong(&nows));
    (left - trial.late, back - trial.late)
}

#[test]
fn a_jump_in_ours_is_noticed_and_found() {
    let runs = each(12, |seed| jump([0.25, -0.25, 0.5, -0.5][seed as usize % 4], seed));
    let mut left: Vec<f64> = runs.iter().map(|r| r.0).collect();
    let mut back: Vec<f64> = runs.iter().map(|r| r.1).collect();
    left.sort_by(f64::total_cmp);
    back.sort_by(f64::total_cmp);
    println!("jumps noticed after {left:.1?}\nclose again after {back:.1?}");
    assert!(left[6] < 2.5 && left[11] < 5.0 && back[6] < 7.0 && back[11] < 15.0);
}

#[test]
fn a_pause_or_a_talker_at_one_place_loses_nothing() {
    for (seed, there) in [(0, false), (1, false), (0, true), (1, true)] {
        let mut here = voice(60.0, seed + 80);
        let quiet = 30 * S..40 * S;
        let mut far = here.clone();
        far[quiet.clone()].fill(0.0);
        if there {
            here[quiet.clone()].copy_from_slice(&voice(10.0, seed + 90));
        } else {
            here[quiet].fill(0.0);
        }
        let nows = Trial::new(&here, &far, 0.05, seed).run(&mut Tracker::new(WIDEST_HZ));
        let lost = nows.iter().filter(|n| n.second > 28.0 && n.fit < Fit::Close).count();
        let off = nows.iter().filter(|n| n.second > 28.0).map(|n| n.off_ms.abs()).fold(0.0, f64::max);
        println!("heard at one place {there}: {lost} blocks not close, {off:.2} ms off at most");
        assert!(lost == 0 && off < 4.0);
    }
}

#[test]
fn close_becomes_rough_in_a_very_long_pause_and_the_line_goes_on() {
    let sound = voice(20.0, 5);
    let trial = Trial::new(&sound, &sound, 0.03, 4);
    let mut tracker = Tracker::new(WIDEST_HZ);
    trial.run(&mut tracker);
    assert_eq!(tracker.fit(), Fit::Close);
    let line = tracker.line();
    let end = tracker.newest;
    let mut rough = None;
    for second in 0..600 {
        let ours = end + second * SECOND;
        let theirs = line.expect("a line").theirs_at(ours) as u64;
        if let Some(job) = tracker.job(ours - KEEP as u64..ours, theirs - KEEP as u64..theirs) {
            tracker.answer(&job, Answer::NoSpeech);
        }
        if tracker.fit() == Fit::Rough {
            rough.get_or_insert(second);
        }
    }
    println!("rough after {rough:?} s");
    assert!(rough.is_some_and(|s| (15..300).contains(&s)) && tracker.fit() == Fit::Rough && tracker.line() == line);
}

#[test]
fn strangers_never_get_close() {
    for seed in 0..4 {
        let nows = Trial::new(&voice(60.0, seed + 100), &voice(60.0, seed + 200), 0.03, seed)
            .run(&mut Tracker::new(WIDEST_HZ));
        assert!(nows.iter().all(|n| n.fit == Fit::Guessed), "{seed}");
    }
}

#[test]
fn a_jump_that_is_told_forgets_the_place_but_not_the_tuning() {
    let sound = voice(30.0, 7);
    let trial = Trial::new(&sound, &sound, 0.03, 3);
    for tuned in [false, true] {
        let mut tracker = Tracker::new(WIDEST_HZ);
        trial.run(&mut tracker);
        let old = tracker.line().expect("a line");
        assert_eq!(tracker.fit(), Fit::Close);
        let end = tracker.newest;
        let kept = |end: u64| end - KEEP as u64..end;
        let theirs = old.theirs_at(end) as u64;
        let pending = tracker.job(kept(end + SECOND), kept(theirs + SECOND)).or(tracker.pending.clone());
        tracker.jumped(tuned);
        assert_eq!((tracker.fit(), tracker.line()), (Fit::Guessed, Some(old)));
        // An answer from before says nothing.
        tracker.answer(&pending.expect("a search under way"), Answer::Found(line(end, 1.0)));
        assert_eq!((tracker.fit(), tracker.line()), (Fit::Guessed, Some(old)));
        let job = tracker.job(kept(end + 2 * SECOND), kept(theirs + 2 * SECOND)).expect("a search at once");
        assert_eq!((job.tuning_hz, job.reach_hz), (old.tuning_hz, if tuned { WIDEST_HZ } else { RETUNED_HZ }));
        // A new guess is better than the old line.
        tracker.jumped(tuned);
        let guess = line(end, theirs as f64 - 9000.0);
        tracker.guess(guess);
        assert_eq!(tracker.line(), Some(guess));
    }
}

#[test]
fn a_known_pitch_is_never_searched_for() {
    let mut tracker = Tracker::new(0.0);
    tracker.guess(line(0, 0.0));
    let mut searches = 0;
    for ours in (SECOND..60 * SECOND).step_by(BLOCK) {
        let kept = ours.saturating_sub(KEEP as u64)..ours;
        if let Some(job) = tracker.job(kept.clone(), kept) {
            assert_eq!((job.tuning_hz, job.reach_hz), (0.0, 0.0));
            tracker.answer(
                &job,
                if searches % 3 == 0 { Answer::Found(line(job.ours, job.ours as f64)) } else { Answer::Miss },
            );
            searches += 1;
        }
    }
    assert!(searches > 10);
}
