use super::{voices::*, *};

#[test]
fn a_line_holds_before_and_after_its_own_sample() {
    let line = Line { ours: 1000, theirs: 400.5, tuning_hz: 3.0, drift: 0.0 };
    assert_eq!([0, 1000, 1240].map(|o| line.theirs_at(o)), [-599.5, 400.5, 640.5]);
}

#[test]
fn a_fast_clock_gets_ahead_after_the_sample_and_was_behind_before() {
    // Halves and quarters, so that nothing is rounded.
    let line = Line { ours: 1000, theirs: 400.0, tuning_hz: 0.0, drift: 0.25 };
    assert_eq!([0, 1000, 1240].map(|o| line.theirs_at(o)), [-850.0, 400.0, 700.0]);
    let slow = Line { drift: -0.5, ..line };
    assert_eq!([0, 1000, 1240].map(|o| slow.theirs_at(o)), [-100.0, 400.0, 520.0]);
}

/// What the first search is like: everything within 4 s and 200 Hz.
const SPAN: usize = 4 * RATE as usize;
const THEIRS: usize = WINDOW + SPAN;
/// A voice as strong as the noise in the same band, pauses included.
const EVEN: f32 = 0.1;

struct Pair {
    ours: Vec<f32>,
    theirs: Vec<f32>,
    way: Way,
}

/// The same voice at two places, fading at the other one, without any noise yet.
fn pair(seed: u64) -> Pair {
    let mut dice = Dice::new(seed + 77);
    let way = Way {
        delay: dice.within(100.0, SPAN as f64 - 100.0),
        tuning_hz: dice.within(-195.0, 195.0),
        drift: dice.within(-20e-6, 20e-6),
        fading_hz: dice.within(0.0, 2.0),
        seed,
    };
    let ours = voice(9.0, seed + 1000);
    Pair { theirs: way.take(&ours, THEIRS), ours, way }
}

impl Pair {
    fn noisy(mut self, loud: f32, seed: u64) -> Self {
        let (here, there) = (noise(self.ours.len(), loud, seed + 1), noise(self.theirs.len(), loud, seed + 2));
        add(&mut self.ours, &here);
        add(&mut self.theirs, &there);
        self
    }

    fn both(mut self, change: impl Fn(&mut [f32])) -> Self {
        change(&mut self.ours);
        change(&mut self.theirs);
        self
    }

    fn search(&self) -> Answer {
        let job = Job { ours: 0, theirs: 0..THEIRS as u64, tuning_hz: 0.0, reach_hz: WIDEST_HZ };
        Searcher::new().search(&job, &self.ours[..WINDOW], &self.theirs)
    }

    /// Milliseconds and hertz that the answer is off.
    fn errors(&self) -> Option<(f64, f64)> {
        let Answer::Found(line) = self.search() else { return None };
        let off = line.theirs - self.way.theirs_at(line.ours as f64);
        Some(((off / 12.0).abs(), (line.tuning_hz - self.way.tuning_hz).abs()))
    }
}

/// At least 95 of 100 within 4 ms and 2 Hz.
fn good(name: &str, runs: u64, pair: impl Fn(u64) -> Pair + Sync) {
    let errors = each(runs, |seed| pair(seed).errors());
    let count = |f: &dyn Fn(&(f64, f64)) -> bool| errors.iter().flatten().filter(|e| f(e)).count();
    let (found, delay, tuning) = (count(&|_| true), count(&|e| e.0 <= 4.0), count(&|e| e.1 <= 2.0));
    let both = count(&|e| e.0 <= 4.0 && e.1 <= 2.0);
    let far = errors.iter().flatten().fold((0f64, 0f64), |far, e| (far.0.max(e.0), far.1.max(e.1)));
    println!("{name}: of {runs} found {found}, delay good {delay}, tuning {tuning}, both {both}; furthest {far:.2?}");
    assert!(both as f64 >= 0.95 * runs as f64, "{name}");
}

/// Fewer than one in a hundred is taken for the same.
fn none(name: &str, runs: u64, pair: impl Fn(u64) -> Pair + Sync) {
    let answers = each(runs, |seed| pair(seed).search());
    let found = answers.iter().filter(|a| matches!(a, Answer::Found(_))).count();
    let missed = answers.iter().filter(|a| **a == Answer::Miss).count();
    println!("{name}: of {runs} found {found}, missed {missed}");
    assert!(100 * found < runs as usize, "{name}");
}

fn strangers(seed: u64) -> Pair {
    let pair = pair(seed);
    Pair { theirs: pair.way.take(&voice(9.0, seed + 5000), THEIRS), ..pair }
}

fn whistle(sound: &mut [f32]) {
    sound.iter_mut().enumerate().for_each(|(n, x)| *x += 0.3 * (n as f32 * 0.7).sin());
}

/// Bursts of static at moments of each place's own.
fn crashes(sound: &mut [f32]) {
    let mut dice = Dice::new(sound.len() as u64 + (sound[5000] * 1e6) as u64);
    for _ in 0..12 {
        let at = dice.within(0.0, sound.len() as f64 - 600.0) as usize;
        for (n, x) in sound[at..at + 600].iter_mut().enumerate() {
            *x += (dice.normal() * 2.0 * (1.0 - n as f64 / 600.0)) as f32;
        }
    }
}

/// A station that sends data with two tones, 850 Hz apart.
fn data(count: usize, seed: u64) -> Vec<f32> {
    let mut dice = Dice::new(seed);
    let (mut turn, mut hz) = (0.0f64, 1000.0);
    (0..count)
        .map(|n| {
            if n % 264 == 0 {
                hz = if dice.uniform() < 0.5 { 1000.0 } else { 1850.0 };
            }
            turn += hz / f64::from(RATE);
            0.1 * (turn * std::f64::consts::TAU).sin() as f32
        })
        .collect()
}

/// `CQ_RUNS` asks for more, to measure.
fn many(few: u64) -> u64 {
    std::env::var("CQ_RUNS").ok().and_then(|n| n.parse().ok()).unwrap_or(few)
}

#[test]
fn finds_a_voice_as_weak_as_the_noise() {
    good("fading", many(40), |seed| pair(seed).noisy(EVEN, seed));
}

#[test]
#[ignore = "only says what is left when the noise is stronger"]
fn how_weak_a_voice_may_be() {
    for (db, loud) in [(-3, 0.141), (-5, 0.178), (-8, 0.251)] {
        let answers = each(many(40), |seed| {
            let pair = pair(seed).noisy(loud, seed);
            (pair.search() == Answer::Miss, pair.errors())
        });
        let good = answers.iter().filter_map(|a| a.1).filter(|e| e.0 <= 4.0 && e.1 <= 2.0).count();
        let found = answers.iter().filter(|a| a.1.is_some()).count();
        let missed = answers.iter().filter(|a| a.0).count();
        println!("{db} dB: of {} found {found}, both good {good}, missed {missed}", answers.len());
    }
}

#[test]
fn finds_it_after_a_level_control_and_packing() {
    good("packed", many(40), |seed| {
        let pair = pair(seed).noisy(EVEN, seed);
        Pair { theirs: levelled_and_packed(&pair.theirs), ..pair }
    });
}

#[test]
fn finds_it_beside_a_whistle_and_in_static() {
    good("whistle", many(20), |seed| pair(seed).both(whistle).noisy(EVEN, seed));
    good("static", many(20), |seed| pair(seed).both(crashes).noisy(EVEN, seed));
}

#[test]
fn finds_it_when_both_hear_another_station_too() {
    good("data", many(20), |seed| {
        let ours = voice(9.0, seed + 1000).iter().zip(data(108_000, seed)).map(|(a, b)| a + b).collect::<Vec<_>>();
        let pair = pair(seed);
        Pair { theirs: pair.way.take(&ours, THEIRS), ours, ..pair }.noisy(EVEN, seed)
    });
}

#[test]
fn strangers_are_not_the_same() {
    none("strangers", many(100), |seed| strangers(seed).noisy(0.03, seed));
    none("strangers with a whistle", many(40), |seed| strangers(seed).both(whistle).noisy(0.03, seed));
}

#[test]
fn a_small_search_is_not_fooled_either() {
    let runs = many(400);
    let answers = each(runs, |seed| {
        let (ours, theirs) = (voice(4.1, seed + 1000), voice(4.5, seed + 9000));
        let job = Job { ours: 0, theirs: 0..52_800, tuning_hz: 0.0, reach_hz: 3.0 };
        Searcher::new().search(&job, &ours[..WINDOW], &theirs[..52_800])
    });
    let found = answers.iter().filter(|a| matches!(a, Answer::Found(_))).count();
    let missed = answers.iter().filter(|a| **a == Answer::Miss).count();
    println!("small: of {runs} found {found}, missed {missed}");
    assert!(100 * found < runs as usize && 10 * missed > 9 * runs as usize);
}

#[test]
fn noise_whistles_and_static_say_nothing() {
    let quiet = |seed| Pair { ours: vec![0.0; 108_000], theirs: vec![0.0; THEIRS], ..pair(seed) }.noisy(0.1, seed);
    let same = |answers: Vec<Answer>| assert!(answers.iter().all(|a| *a == Answer::NoSpeech), "{answers:?}");
    same(each(many(20), |seed| quiet(seed).search()));
    same(each(many(20), |seed| quiet(seed).both(whistle).search()));
    same(each(many(20), |seed| quiet(seed).both(crashes).search()));
    same(each(many(20), |seed| {
        let pair = quiet(seed);
        Pair { theirs: levelled_and_packed(&pair.theirs), ..pair }.search()
    }));
    same(vec![Pair { ours: vec![0.0; WINDOW], theirs: vec![0.0; THEIRS], ..pair(0) }.search()]);
}

#[test]
fn a_talker_heard_at_one_place_proves_nothing() {
    for here in [true, false] {
        let answers = each(many(20), |seed| {
            let mut pair = pair(seed);
            if here { &mut pair.theirs } else { &mut pair.ours }.fill(0.0);
            pair.noisy(0.05, seed).search()
        });
        assert!(answers.iter().all(|a| *a == Answer::NoSpeech), "{here}: {answers:?}");
    }
}

#[test]
fn a_known_tuning_of_none_stays_none() {
    for seed in 0..10 {
        let ours = voice(9.0, seed);
        let way = Way { delay: 7000.0, fading_hz: 0.0, seed, ..Way::default() };
        // As a detector gives it: the same wave, not turned.
        let mut theirs = vec![0.0; THEIRS];
        theirs[7000..].copy_from_slice(&ours[..THEIRS - 7000]);
        let pair = Pair { ours, theirs, way }.noisy(EVEN, seed);
        let job = Job { ours: 24_000, theirs: 24_000..84_000, tuning_hz: 0.0, reach_hz: 0.0 };
        match Searcher::new().search(&job, &pair.ours[24_000..72_000], &pair.theirs[24_000..84_000]) {
            Answer::Found(line) => {
                assert_eq!(line.tuning_hz, 0.0);
                assert!((line.theirs - way.theirs_at(line.ours as f64)).abs() < 12.0, "{line:?}");
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn sound_that_changes_place_near_the_end_is_no_match() {
    let answers = each(many(40), |seed| {
        let pair = pair(seed);
        let mut theirs = pair.theirs.clone();
        // Their last second belongs to 0.3 s later.
        let from = pair.way.delay as usize + WINDOW - RATE as usize;
        theirs.copy_within(from + 3600.., from);
        let line = Line { ours: 0, theirs: pair.way.delay, tuning_hz: 0.0, drift: 0.0 };
        match (Pair { theirs, ..pair }).noisy(0.03, seed).search() {
            Answer::Found(found) => (found.theirs - line.theirs_at(found.ours)).abs() < 1000.0,
            _ => false,
        }
    });
    let fooled = answers.iter().filter(|a| **a).count();
    println!("cut: {fooled} of {} still found", answers.len());
    assert!(5 * fooled <= answers.len());
}

#[test]
fn whatever_does_not_fit_is_refused() {
    let sound = voice(9.0, 1);
    let good = Job { ours: 0, theirs: 0..60_000, tuning_hz: 0.0, reach_hz: 3.0 };
    let try_it = |job: &Job, ours: &[f32], theirs: &[f32]| Searcher::new().search(job, ours, theirs);
    assert!(matches!(try_it(&good, &sound[..WINDOW], &sound[..60_000]), Answer::Found(_)));
    assert_eq!(try_it(&good, &sound[..WINDOW - 1], &sound[..60_000]), Answer::NoSpeech);
    assert_eq!(try_it(&good, &sound[..WINDOW], &sound[..59_999]), Answer::NoSpeech);
    assert_eq!(try_it(&good, &[], &[]), Answer::NoSpeech);
    for job in [
        Job { theirs: 0..48_000, ..good.clone() },
        Job { theirs: std::ops::Range { start: 9, end: 3 }, ..good.clone() },
        Job { tuning_hz: f64::NAN, ..good.clone() },
        Job { reach_hz: f64::INFINITY, ..good.clone() },
    ] {
        assert_eq!(try_it(&job, &sound[..WINDOW], &sound[..60_000]), Answer::NoSpeech);
    }
    let mut broken = sound[..60_000].to_vec();
    broken[30_000] = f32::NAN;
    assert_eq!(try_it(&good, &sound[..WINDOW], &broken), Answer::NoSpeech);
}

#[test]
#[ignore = "only says how long a search takes, in a release build"]
fn how_long_a_search_takes() {
    let pair = pair(3).noisy(EVEN, 3);
    for (name, span, reach_hz) in [("widest", 54_000, 200.0), ("near a lost line", 18_000, 10.0), ("held", 4_800, 3.0)]
    {
        let long = WINDOW + span;
        let mut theirs = pair.theirs.clone();
        theirs.resize(long, 0.0);
        let job = Job { ours: 0, theirs: 0..long as u64, tuning_hz: 0.0, reach_hz };
        let mut searcher = Searcher::new();
        let mut times: Vec<_> = (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(searcher.search(&job, &pair.ours[..WINDOW], &theirs));
                start.elapsed()
            })
            .collect();
        times.sort();
        println!("{name}: {:?} in the middle, {:?} at worst", times[2], times[4]);
    }
}
