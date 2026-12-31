//! The voice and the noise of each place also go through the mixer by themselves, by the
//! very factors that were found for their sum. That gives the true ratio of the two, and
//! what became of the voice.

use super::{
    voices::{Take, crashes, noise, power, scaled, sum},
    *,
};
use crate::lineup::RATE;
use std::f32::consts::TAU;

const SECOND: usize = RATE as usize;
/// Blocks a second, and samples left out of a score until all is known.
const BLOCKS: usize = SECOND / BLOCK;
const BEGIN: usize = 5 * SECOND;
/// Loudness of the noise at our own place.
const HISS: f32 = 0.02;

struct Place {
    voice: Vec<f32>,
    noise: Vec<f32>,
}

impl Place {
    fn new(voice: Vec<f32>, db: f32, seed: u64) -> Self {
        let noise = noise(seed, voice.len());
        Self { voice: scaled(&voice, 10.0_f32.powf(db / 20.0)), noise }.louder(HISS)
    }

    fn louder(self, by: f32) -> Self {
        Self { voice: scaled(&self.voice, by), noise: scaled(&self.noise, by) }
    }

    fn sound(&self) -> Vec<f32> {
        sum(&self.voice, &self.noise)
    }
}

/// What came out, moved back by the delay.
struct Heard {
    sound: Vec<f32>,
    side: Vec<f32>,
    voice: Vec<f32>,
    noise: Vec<f32>,
    mixed: Vec<Mixed>,
    /// The place that leads.
    on: Vec<usize>,
}

impl Heard {
    fn switches(&self) -> Vec<usize> {
        (1..self.on.len()).filter(|&i| self.on[i] != self.on[i - 1]).collect()
    }

    /// The true voice of the place that led, block by block.
    fn truth(&self, places: &[Place]) -> Vec<f32> {
        let block = |(n, on): (usize, &usize)| places[*on].voice[n * BLOCK..(n + 1) * BLOCK].to_vec();
        self.on.iter().enumerate().flat_map(block).collect()
    }
}

/// Each block of each place goes in with what `fit` says, after `before` had its way.
fn listen(places: &[Place], fit: impl Fn(usize, usize) -> Fit, mut before: impl FnMut(usize, &mut Mixer)) -> Heard {
    let mut mixer = Mixer::new(places.len() - 1).expect("so many are possible");
    let sounds: Vec<_> = places.iter().map(Place::sound).collect();
    let mut alone = [Lanes::new(places.len()), Lanes::new(places.len())];
    let mut heard = Heard { sound: vec![], side: vec![], voice: vec![], noise: vec![], mixed: vec![], on: vec![] };
    for (n, at) in (0..sounds[0].len()).step_by(BLOCK).enumerate() {
        before(n, &mut mixer);
        let inputs: Vec<_> =
            sounds.iter().enumerate().map(|(i, s)| Input { sound: &s[at..at + BLOCK], fit: fit(n, i) }).collect();
        let mut side = Vec::new();
        let mixed = mixer.run(&inputs, &mut heard.sound, &mut side).expect("the inputs are right");
        side.resize(BLOCK, 0.0);
        heard.side.extend(side);
        heard.mixed.push(mixed);
        heard.on.push(mixer.pick.on);
        for (lanes, (out, voice)) in alone.iter_mut().zip([(&mut heard.voice, true), (&mut heard.noise, false)]) {
            for (i, p) in places.iter().enumerate() {
                let sound = if voice { &p.voice } else { &p.noise };
                lanes.push(i, n, (fit(n, i) > Fit::Missing).then_some(&sound[at..at + BLOCK]));
            }
            let mut block = [0.0; BLOCK];
            lanes.mix(n.saturating_sub(AHEAD), &mixer.plan, &mut block, &mut [0.0; BLOCK]);
            out.extend(block);
        }
    }
    let delay = mixer.delay();
    for all in [&mut heard.sound, &mut heard.side, &mut heard.voice, &mut heard.noise] {
        all.drain(..delay);
    }
    heard.mixed.drain(..delay / BLOCK);
    heard.on.drain(..delay / BLOCK);
    heard
}

fn all_the_time(way: Way) -> impl FnMut(usize, &mut Mixer) {
    move |_, mixer| mixer.play(way)
}

fn close(_: usize, _: usize) -> Fit {
    Fit::Close
}

fn ratio_db(voice: &[f32], noise: &[f32]) -> f32 {
    10.0 * (power(voice) / power(noise)).log10()
}

/// Voice over noise from the time on when all is known, up to the last full second.
fn clear(voice: &[f32], noise: &[f32]) -> f32 {
    let end = (voice.len() - 1) / SECOND * SECOND;
    ratio_db(&voice[BEGIN..end], &noise[BEGIN..end])
}

/// What is left of a voice when the best copy of the true one was taken away, in dB below
/// it, in pieces of half a second. The mean, and the piece that only a tenth are worse than.
fn spoiled(voice: &[f32], truth: &[f32]) -> (f32, f32) {
    let mut left: Vec<(f32, f32)> = voice[BEGIN..]
        .as_chunks::<{ SECOND / 2 }>()
        .0
        .iter()
        .zip(truth[BEGIN..].as_chunks::<{ SECOND / 2 }>().0)
        .filter(|(_, t)| power(&t[..]) > 0.05 * power(truth))
        .map(|(v, t)| {
            let same = v.iter().zip(t).map(|(a, b)| a * b).sum::<f32>() / t.len() as f32 / power(t);
            let rest: Vec<f32> = v.iter().zip(t).map(|(a, b)| a - same * b).collect();
            (power(&rest), power(v))
        })
        .collect();
    let mean = left.iter().map(|l| l.0).sum::<f32>() / left.iter().map(|l| l.1).sum::<f32>();
    left.sort_by(|a, b| (a.0 / a.1).total_cmp(&(b.0 / b.1)));
    let bad = left[left.len() * 9 / 10];
    (10.0 * mean.log10(), 10.0 * (bad.0 / bad.1).log10())
}

/// The worst tenth of the half seconds: how much clearer or less clear than `better`.
fn worst_tenth(voice: &[f32], noise: &[f32], better: &Place) -> f32 {
    let half = SECOND / 2;
    let mut gains: Vec<f32> = (BEGIN / half..voice.len() / half)
        .map(|i| i * half..(i + 1) * half)
        .filter(|r| power(&better.voice[r.clone()]) > 0.05 * power(&better.voice))
        .map(|r| ratio_db(&voice[r.clone()], &noise[r.clone()]) - ratio_db(&better.voice[r.clone()], &better.noise[r]))
        .collect();
    gains.sort_by(f32::total_cmp);
    gains[gains.len() / 10]
}

/// The marks a blend has to reach, by which a plain sum has to fail.
fn passes(voice: &[f32], noise: &[f32], truth: &[f32], better: &Place, least_db: f32) -> Result<(), String> {
    let gain = clear(voice, noise) - clear(&better.voice, &better.noise);
    let (mean, bad) = spoiled(voice, truth);
    let worst = worst_tenth(voice, noise, better);
    let said = format!("{gain:+.2} dB, worst tenth {worst:+.2}, spoiled by {mean:.1} dB, worst tenth {bad:.1}");
    if gain >= least_db && worst >= -0.5 && mean < -15.0 && bad < -12.0 { Ok(()) } else { Err(said.clone()) }
        .inspect(|()| println!("  {said}"))
}

/// Ours, and the same talk elsewhere, turned and off by `hz` and `late` samples.
fn pair(seed: u64, dbs: [f32; 2], late: usize, hz: f32, seconds: usize) -> [Place; 2] {
    let take = Take::new(seed, seconds * SECOND);
    let phase = seed as f32 * 1.7;
    [
        Place::new(take.plain(), dbs[0], 100 + seed),
        Place::new(take.heard(late, hz, phase), dbs[1], 200 + seed).louder(0.2),
    ]
}

#[test]
fn a_blend_is_clearer_than_the_better_place() {
    let mut failed = Vec::new();
    for (dbs, least) in [
        ([5.0, 5.0], 2.0),
        ([0.0, 0.0], 2.0),
        ([12.0, 12.0], 2.0),
        ([8.0, 5.0], 1.0),
        ([5.0, 8.0], 1.0),
        ([10.0, 4.0], -0.5),
        ([4.0, 10.0], -0.5),
        ([15.0, 3.0], -0.5),
        ([3.0, 15.0], -0.5),
    ] {
        for (seed, late, hz) in [(1, 0, 0.0), (2, 12, 0.3), (3, 24, -1.0), (4, 48, 2.0)] {
            println!("{dbs:?} dB, {late} samples, {hz} Hz");
            let places = pair(seed, dbs, late, hz, 25);
            let heard = listen(&places, close, all_the_time(Way::Blend));
            let better = &places[usize::from(dbs[1] > dbs[0])];
            if let Err(why) = passes(&heard.voice, &heard.noise, &heard.truth(&places), better, least) {
                failed.push(format!("{dbs:?} {late} {hz}: {why}"));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn a_plain_sum_fails_the_same_test() {
    for hz in [0.1, 0.3, 1.0, 2.0] {
        let [ours, theirs] = pair(2, [5.0, 5.0], 12, hz, 25);
        let voice = sum(&ours.voice, &scaled(&theirs.voice, 5.0));
        let noise = sum(&ours.noise, &scaled(&theirs.noise, 5.0));
        let why = passes(&voice, &noise, &ours.voice, &ours, 2.0).expect_err("no plain sum may pass");
        println!("{hz} Hz: {why}");
    }
}

#[test]
fn four_places_are_clearer_than_two() {
    let take = Take::new(7, 25 * SECOND);
    let mut places = vec![Place::new(take.plain(), 3.0, 1)];
    for i in 1..4_u8 {
        let i = f32::from(i);
        places.push(Place::new(take.heard(i as usize * 10, 0.4 * i - 1.0, i), 3.0, 1 + i as u64).louder(i));
    }
    let heard = listen(&places, close, all_the_time(Way::Blend));
    passes(&heard.voice, &heard.noise, &heard.truth(&places), &places[0], 4.0).expect("it passes");
}

#[test]
fn fading_places_help_each_other() {
    for (seed, hz) in [(1, 0.3), (2, 0.5), (3, 1.0)] {
        let take = Take::new(seed, 40 * SECOND);
        let places =
            [Place::new(take.faded(seed + 10, 12, hz), 8.0, 1), Place::new(take.faded(seed + 20, 7, hz), 8.0, 2)];
        let heard = listen(&places, close, all_the_time(Way::Blend));
        let each = places.each_ref().map(|p| clear(&p.voice, &p.noise));
        let gain = clear(&heard.voice, &heard.noise) - each[0].max(each[1]);
        println!("fading by {hz} Hz: {each:.1?} dB, blend {gain:+.2} dB over the better");
        assert!(gain > 1.0);
    }
}

#[test]
fn a_wrong_line_does_no_harm_once_it_is_known() {
    let late = SECOND / 50;
    let places = pair(1, [5.0, 5.0], late, 0.0, 25);
    let heard = listen(&places, |_, i| if i == 0 { Fit::Close } else { Fit::Rough }, all_the_time(Way::Blend));
    assert!(heard.switches().is_empty());
    let (mean, _) = spoiled(&heard.voice, &places[0].voice);
    let gain = clear(&heard.voice, &heard.noise) - clear(&places[0].voice, &places[0].noise);
    println!("known to be rough: {gain:+.2} dB, spoiled by {mean:.1} dB");
    assert!(gain.abs() < 0.01 && mean < -60.0);

    // It was right, then theirs jumped, and that is noticed after 2 s.
    let mut places = pair(1, [5.0, 5.0], 0, 0.0, 25);
    let jump = 12 * SECOND;
    let jumped = pair(1, [5.0, 5.0], late, 0.0, 25);
    places[1].voice[jump..].copy_from_slice(&jumped[1].voice[jump..]);
    let noticed = jump / BLOCK + 2 * BLOCKS;
    let fit = |n, i| if i == 1 && n >= noticed { Fit::Rough } else { Fit::Close };
    let heard = listen(&places, fit, all_the_time(Way::Blend));
    let after = noticed * BLOCK..;
    let left = sum(&heard.voice[after.clone()], &scaled(&places[0].voice[after], -1.0));
    assert!(power(&left) < 1e-6 * power(&places[0].voice));
    let blended = heard.mixed[..jump / BLOCK].iter().filter(|m| m.shares[1] > 0.3).count();
    assert!(blended > 5 * BLOCKS);

    // Even when nobody notices.
    for late in [SECOND / 50, SECOND / 20, SECOND / 2] {
        for db in [5.0, 15.0] {
            let places = pair(1, [db; 2], late, 0.5, 25);
            let heard = listen(&places, close, all_the_time(Way::Blend));
            let gain = clear(&heard.voice, &heard.noise) - clear(&places[0].voice, &places[0].noise);
            let (mean, bad) = spoiled(&heard.voice, &places[0].voice);
            println!("{late} samples off at {db} dB, not noticed: {gain:+.2} dB, spoiled by {mean:.1}, {bad:.1} dB");
            assert!(gain > -0.5 && mean < -15.0 && bad < -12.0);
        }
    }
}

#[test]
fn another_talker_there_is_left_out() {
    let places = [
        Place::new(Take::new(1, 25 * SECOND).plain(), 10.0, 1),
        Place::new(Take::new(2, 25 * SECOND).plain(), 10.0, 2),
    ];
    let heard = listen(&places, close, all_the_time(Way::Blend));
    let (mean, bad) = spoiled(&heard.voice, &places[0].voice);
    println!("spoiled by {mean:.1} dB, worst tenth {bad:.1}");
    assert!(heard.switches().is_empty() && mean < -15.0 && bad < -12.0);
}

#[test]
fn the_best_is_the_better_place() {
    for (dbs, hz) in [([5.0, 12.0], 0.5), ([12.0, 5.0], 0.5), ([0.0, 4.5], -1.0), ([-20.0, 8.0], 1.5)] {
        for seed in 1..4 {
            let places = pair(seed, dbs, 30, hz, 25);
            let heard = listen(&places, |_, _| Fit::Rough, all_the_time(Way::Best));
            let better = &places[usize::from(dbs[1] > dbs[0])];
            let gain = clear(&heard.voice, &heard.noise) - clear(&better.voice, &better.noise);
            println!("{dbs:?}: {gain:+.2} dB, switches at {:?}", heard.switches());
            assert!(gain > -1.0 && heard.switches().len() <= 1);
        }
    }
}

#[test]
fn equal_places_are_not_switched() {
    for seed in 1..9 {
        let places = pair(seed, [6.0, 6.0], 20, 0.5, 60);
        for way in [Way::Best, Way::Blend] {
            assert!(listen(&places, close, all_the_time(way)).switches().is_empty(), "{seed} {way:?}");
        }
    }
}

/// The voice at both places by turns, each time for `seconds`.
fn by_turns(seconds: usize) -> [Place; 2] {
    let mut places = pair(5, [12.0, 12.0], 20, 0.5, 60);
    for (i, p) in places.iter_mut().enumerate() {
        for (n, part) in p.voice.chunks_mut(seconds * SECOND).enumerate() {
            if n % 2 == i {
                part.iter_mut().for_each(|x| *x *= 0.1);
            }
        }
    }
    places
}

#[test]
fn it_follows_the_better_place_but_not_too_often() {
    for seconds in [1, 2, 10] {
        let places = by_turns(seconds);
        let heard = listen(&places, close, all_the_time(Way::Best));
        let at = heard.switches();
        println!("every {seconds} s: {at:?}");
        assert!(at.windows(2).all(|w| w[1] - w[0] >= 3 * BLOCKS));
        assert!(seconds < 10 || (4..=6).contains(&at.len()));
    }
}

#[test]
fn a_dropout_is_left_before_it_is_heard() {
    let gone = 10 * BLOCKS..11 * BLOCKS;
    for by_fit in [false, true] {
        let mut places = pair(3, [5.0, 15.0], 0, 0.3, 20);
        if !by_fit {
            let samples = gone.start * BLOCK + 100..gone.end * BLOCK + 100;
            places[1].voice[samples.clone()].fill(0.0);
            places[1].noise[samples].fill(0.0);
        }
        let fit = |n, i| if by_fit && i == 1 && gone.contains(&n) { Fit::Missing } else { Fit::Close };
        for way in [Way::Best, Way::Blend] {
            let heard = listen(&places, fit, all_the_time(way));
            assert_eq!(heard.on[gone.start - 5], 1);
            assert!(heard.mixed[gone.start..gone.end].iter().all(|m| m.shares[1] == 0.0 && m.shares[0] > 0.99));
            // Never quieter for a moment than the noise of the quieter place.
            let quietest = heard.sound[BEGIN..].chunks(60).map(power).fold(f32::MAX, f32::min);
            let usual = places[0].noise[BEGIN..].chunks(60).map(power).fold(f32::MAX, f32::min);
            println!("{way:?}: quietest 5 ms at {:.2} of those of the noise", quietest / usual);
            assert!(quietest > 0.05 * usual);
        }
    }
}

/// The largest step from one sample to the next.
fn largest_step(sound: &[f32]) -> f32 {
    sound.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn a_change_makes_no_click() {
    let places = pair(6, [15.0, 15.0], 25, 0.0, 40);
    let ways =
        [Way::Best, Way::Only(1), Way::Blend, Way::Beside(1), Way::Only(0), Way::Blend, Way::Only(1), Way::Beside(1)];
    // Many changes at many moments, as only some would give it away.
    let heard = listen(&places, close, |n, mixer| {
        if n % 17 == 0 {
            mixer.play(ways[n / 17 % ways.len()]);
        }
    });
    let sounds = [places[0].sound(), scaled(&places[1].sound(), 5.0)];
    let left = sum(&heard.sound, &heard.side);
    let right = sum(&heard.sound, &scaled(&heard.side, -1.0));
    // Each block next to what the places themselves have just there, in pauses too.
    let mut worst = 0.0_f32;
    for at in (BEGIN..left.len() - 2 * BLOCK).step_by(BLOCK) {
        let near = sounds.each_ref().map(|s| largest_step(&s[at - BLOCK..at + 2 * BLOCK]));
        for sound in [&heard.sound, &left, &right] {
            worst = worst.max(largest_step(&sound[at - 1..at + BLOCK]) / near[0].max(near[1]));
        }
    }
    println!("largest step is {worst:.2} of that of the places at the same time");
    assert!(worst < 1.3);
}

#[test]
fn static_at_one_place_does_not_make_it_the_better_one() {
    for seed in 1..5 {
        let mut places = pair(seed, [6.0, 6.0], 20, 0.5, 30);
        let stat = crashes(seed, 30 * SECOND, 15.0);
        places[1].noise = sum(&places[1].noise, &scaled(&stat, 0.2 * HISS));
        let heard = listen(&places, close, all_the_time(Way::Best));
        assert!(heard.switches().is_empty(), "{seed}: {:?}", heard.switches());
        // And nobody speaks there.
        places.iter_mut().for_each(|p| p.voice.fill(0.0));
        let heard = listen(&places, close, all_the_time(Way::Best));
        assert!(heard.switches().is_empty());
        assert!(heard.mixed.iter().all(|m| m.clear_db == [None; MOST]));
    }
}

/// As a receiver with a level control has it, which raises everything in a pause.
fn levelled(place: &mut Place) {
    let mut gain = 1.0_f32;
    for (v, n) in place.voice.iter_mut().zip(&mut place.noise) {
        let aim = 0.25 * HISS / (*v + *n).abs().max(1e-6);
        gain = if aim < gain { gain + (aim - gain) * 0.02 } else { (gain * 1.00005).min(1.0) };
        (*v, *n) = (*v * gain, *n * gain);
    }
}

#[test]
fn a_level_control_over_there_does_not_fool_it() {
    for (dbs, best) in [([10.0, 10.0], 0), ([16.0, 8.0], 0), ([8.0, 16.0], 1)] {
        let mut places = pair(4, dbs, 10, 0.4, 40);
        levelled(&mut places[1]);
        let heard = listen(&places, close, all_the_time(Way::Best));
        assert_eq!(*heard.on.last().expect("something came out"), best, "{dbs:?}");
        let heard = listen(&places, close, all_the_time(Way::Blend));
        let each = places.each_ref().map(|p| clear(&p.voice, &p.noise));
        let gain = clear(&heard.voice, &heard.noise) - each[0].max(each[1]);
        println!("{dbs:?}: truly {each:.1?}, blend {gain:+.2} dB over the better");
        assert!(gain > -0.5);
    }
}

/// One that has raised everything again a third of a second after the last word.
fn levelled_fast(place: &mut Place) {
    let mut level = 0.01_f32;
    for (v, n) in place.voice.iter_mut().zip(&mut place.noise) {
        let now = (*v + *n).abs();
        level += (if now > level { 0.02 } else { 0.0003 }) * (now - level);
        let gain = 0.25 / level.max(1e-4);
        (*v, *n) = (*v * gain, *n * gain);
    }
}

#[test]
fn a_pause_does_not_cost_the_better_place() {
    for seed in 1..4 {
        let mut places = pair(seed, [5.0, 18.0], 10, 0.4, 100);
        for at in (20..100).step_by(20) {
            places.iter_mut().for_each(|p| p.voice[at * SECOND..(at + 6) * SECOND].fill(0.0));
        }
        levelled_fast(&mut places[1]);
        for way in [Way::Best, Way::Blend] {
            let heard = listen(&places, close, all_the_time(way));
            let ours = heard.on[10 * BLOCKS..].iter().filter(|on| **on == 0).count();
            println!("{seed} {way:?}: ours led in {ours} blocks, switches at {:?}", heard.switches());
            assert_eq!(ours, 0);
        }
    }
}

#[test]
fn a_place_that_goes_deaf_is_left_and_not_called_clear() {
    for down_db in [10.0_f32, 20.0, 30.0] {
        let mut places = pair(1, [12.0, 18.0], 10, 0.4, 45);
        levelled_fast(&mut places[1]);
        let deaf = 20 * SECOND..40 * SECOND;
        let usual = power(&places[1].noise[10 * SECOND..deaf.start]).sqrt();
        let hiss = noise(77, deaf.len());
        places[1].voice[deaf.clone()].fill(0.0);
        places[1].noise[deaf.clone()].copy_from_slice(&scaled(&hiss, usual * 10.0_f32.powf(-down_db / 20.0)));
        let heard = listen(&places, close, all_the_time(Way::Best));
        let (from, to) = (deaf.start / BLOCK, deaf.end / BLOCK);
        assert_eq!(heard.on[from - 1], 1);
        let left = heard.on[from..].iter().position(|on| *on == 0).expect("it is left");
        let said = |n: usize| heard.mixed[n].clear_db.map(|db| db.unwrap_or(f32::MIN));
        let highest = (from..to).map(|n| said(n)[1]).fold(f32::MIN, f32::max);
        println!("{down_db} dB down: left after {left} blocks, before {:.1?}, at most {highest:.1}", said(from - 1));
        assert!(left < 5 * BLOCKS && heard.on[from + left..to].iter().all(|on| *on == 0));
        assert!(highest < said(from - 1)[1] + 6.0);
        assert!((from + 5 * BLOCKS..to).all(|n| said(n)[1] < said(n)[0]));
    }
}

/// The other way round it is wrong, and which of the two has the second talker can't be
/// told: see docs/features.md.
#[test]
fn a_second_talker_in_ours_alone_does_not_keep_us_there() {
    let mut places = pair(1, [8.0, 20.0], 10, 0.4, 40);
    let second = scaled(&Take::new(9, 40 * SECOND).plain(), 10.0_f32.powf(8.0 / 20.0) * HISS);
    places[0].noise = sum(&places[0].noise, &second);
    let heard = listen(&places, close, all_the_time(Way::Best));
    assert!(heard.on[10 * BLOCKS..].iter().all(|on| *on == 1), "{:?}", heard.switches());
}

#[test]
fn what_it_says_of_noise_and_speech_is_true() {
    let places = pair(9, [8.0, 8.0], 10, 0.4, 40);
    for way in [Way::Best, Way::Blend, Way::Beside(1), Way::Only(1)] {
        let heard = listen(&places, close, all_the_time(way));
        assert!(heard.mixed[..50].iter().all(|m| m.speaking));
        let said = heard.mixed[BEGIN / BLOCK..].iter().map(|m| m.noise.expect("known by now").powi(2)).sum::<f32>();
        let said = (said / (heard.mixed.len() - BEGIN / BLOCK) as f32).sqrt();
        let truth = power(&heard.noise[BEGIN..]).sqrt();
        println!("{way:?}: noise {said:.3}, truly {truth:.3}");
        assert!((20.0 * (said / truth).log10()).abs() < 1.0);
        let loud = |b: usize| power(&heard.voice[b * BLOCK..(b + 1) * BLOCK]) > 6.0 * HISS * HISS;
        let blocks: Vec<_> = (BEGIN / BLOCK..heard.mixed.len()).filter(|&b| loud(b)).collect();
        let missed = blocks.iter().filter(|&&b| !heard.mixed[b].speaking).count();
        println!("  {missed} of {} loud blocks missed", blocks.len());
        assert!(missed * 50 < blocks.len());
        assert!(heard.mixed.iter().any(|m| !m.speaking));
    }
}

#[test]
fn beside_and_alone_are_what_they_say() {
    let places = pair(1, [10.0, 10.0], 0, 0.0, 12);
    let heard = listen(&places, |_, i| if i == 0 { Fit::Close } else { Fit::Guessed }, all_the_time(Way::Beside(1)));
    let left = sum(&heard.sound, &heard.side);
    let right = sum(&heard.sound, &scaled(&heard.side, -1.0));
    let ours = places[0].sound();
    assert!(left[BEGIN..].iter().zip(&ours[BEGIN..]).all(|(a, b)| (a - b).abs() < 1e-3 * HISS));
    let louder = 10.0 * (power(&right[BEGIN..]) / power(&left[BEGIN..])).log10();
    println!("right is {louder:+.2} dB louder");
    assert!(louder.abs() < 1.0);

    let heard = listen(&places, |_, i| if i == 0 { Fit::Close } else { Fit::Missing }, all_the_time(Way::Beside(1)));
    assert!(heard.sound[BEGIN..].iter().zip(&ours[BEGIN..]).all(|(a, b)| (a - b).abs() < 1e-3 * HISS));
    assert!(heard.side.iter().all(|x| *x == 0.0));
    let heard = listen(&places, |_, i| if i == 0 { Fit::Close } else { Fit::Missing }, all_the_time(Way::Only(1)));
    assert!(heard.sound.iter().all(|x| *x == 0.0) && heard.mixed.iter().all(|m| m.shares == [0.0; MOST]));
}

#[test]
fn two_channels_end_when_they_have_run_dry() {
    let mut mixer = Mixer::new(1).expect("so many are possible");
    let sound = [0.1; BLOCK];
    let inputs = [Input { sound: &sound, fit: Fit::Close }; 2];
    let (mut out, mut side) = (Vec::new(), Vec::new());
    let mut with_side = Vec::new();
    for n in 0..100 {
        mixer.play(if (20..40).contains(&n) { Way::Beside(1) } else { Way::Best });
        let before = side.len();
        mixer.run(&inputs, &mut out, &mut side).expect("the inputs are right");
        assert!([0, BLOCK].contains(&(side.len() - before)));
        with_side.extend((side.len() > before).then_some(n));
    }
    assert_eq!(with_side, (20 + AHEAD..40 + AHEAD + RUNS_DRY).collect::<Vec<_>>());
}

#[test]
fn wrong_inputs_are_refused_and_nonsense_does_not_last() {
    assert!([0, MOST, usize::MAX].iter().all(|n| Mixer::new(*n).is_none()));
    let mut mixer = Mixer::new(1).expect("so many are possible");
    let (good, bad) = ([0.0; BLOCK], [f32::NAN; BLOCK]);
    let of = |sound| Input { sound, fit: Fit::Close };
    let (mut out, mut side) = (Vec::new(), Vec::new());
    assert!(mixer.run(&[of(&good)], &mut out, &mut side).is_none());
    assert!(mixer.run(&[of(&good), of(&good[1..])], &mut out, &mut side).is_none());
    assert!(out.is_empty() && side.is_empty());
    mixer.play(Way::Only(2));
    mixer.reset(9);
    assert_eq!(mixer.way, Way::Best);
    mixer.play(Way::Blend);
    let hiss = scaled(&noise(1, 6 * SECOND), 0.1);
    for block in hiss.as_chunks::<BLOCK>().0 {
        mixer.run(&[of(&bad), of(block)], &mut out, &mut side).expect("the inputs are right");
    }
    for block in hiss.as_chunks::<BLOCK>().0 {
        mixer.run(&[of(block), of(&bad)], &mut out, &mut side).expect("the inputs are right");
    }
    assert!(out.iter().all(|x| x.is_finite()));
    assert!((0.005..0.02).contains(&power(&out[out.len() - SECOND..])));
}

#[test]
fn what_comes_out_fits_in_what_was_given() {
    let take = Take::new(1, 10 * SECOND);
    let places =
        [0.0, 1.0, 2.0, 3.0].map(|i| Place::new(take.heard(0, 0.1 * i, TAU * 0.1 * i), 10.0, i as u64).sound());
    let mut mixer = Mixer::new(3).expect("so many are possible");
    mixer.play(Way::Blend);
    let (mut out, mut side) = (Vec::with_capacity(BLOCK), Vec::with_capacity(BLOCK));
    let begin = std::time::Instant::now();
    for at in (0..10 * SECOND).step_by(BLOCK) {
        out.clear();
        side.clear();
        let inputs = places.each_ref().map(|p| Input { sound: &p[at..at + BLOCK], fit: Fit::Close });
        mixer.run(&inputs, &mut out, &mut side).expect("the inputs are right");
        assert_eq!(out.capacity(), BLOCK);
    }
    println!("{:.0} us a block of 20 ms", begin.elapsed().as_secs_f64() * 1e6 / (10 * BLOCKS) as f64);
}
