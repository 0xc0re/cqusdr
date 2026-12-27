//! A radio whose clock is wrong, over days that take no time.

use super::*;

const RATE: u32 = 1000;
const HOUR: f64 = 3600.0;
const DAY: f64 = 24.0 * HOUR;
/// At the start of a time slot.
const BEGAN_MS: f64 = 1_800_000_000_000.0;

/// What came out of it.
#[derive(Default)]
struct Told {
    /// The most the count was off by, in seconds.
    worst: f64,
    /// How often some samples were left out or some silence was put in, and how many in all.
    times: u32,
    out: u64,
    silent: u64,
    longest: u64,
    /// Seconds into two minutes at which that began.
    moments: Vec<f64>,
    gaps: u32,
    epochs: u32,
}

/// What can go wrong, by the seconds since the start.
struct Radio {
    ppm: f64,
    /// Seconds by which samples that are ready come later.
    delay: fn(f64) -> f64,
    /// Seconds by which the time of day is wrong.
    wrong: fn(f64) -> f64,
}

const EXACT: Radio = Radio { ppm: 0.0, delay: |_| 0.0, wrong: |_| 0.0 };

/// `seconds` of a radio that hands over its samples five times a second.
/// `judged` says from when on it counts how far off it is.
fn listen(radio: &Radio, seconds: f64, judged: f64) -> Told {
    let base = Instant::now();
    let len = (RATE / 5) as usize;
    let took = len as f64 / (f64::from(RATE) * (1.0 + radio.ppm / 1e6));
    let (mut told, mut arrived, mut taken) = (Told::default(), 0.0f64, 0.0);
    let mut of_time: Option<OnTime> = None;
    let mut expected = 0;
    let mut correcting = false;
    while taken < seconds {
        taken += took;
        // In order, whatever the delay.
        arrived = (taken + (radio.delay)(taken)).max(arrived);
        let now = Now {
            steady: base + Duration::from_secs_f64(arrived),
            wall_ms: (BEGAN_MS + (arrived + (radio.wrong)(arrived)) * 1000.0) as u64,
        };
        if of_time.as_ref().is_none_or(OnTime::is_over) {
            told.epochs += 1;
            expected = 0;
            of_time = Some(OnTime::new(told.epochs, 7e6, RATE, len, now));
        }
        let clock = of_time.as_mut().expect("just made");
        let mut silent = 0;
        while let Some(chunk) = clock.silence() {
            assert_eq!(chunk.first, expected, "silence leaves no gap");
            expected += chunk.samples.len() as u64;
            silent += chunk.samples.len() as u64;
        }
        let chunk = clock.place(vec![Iq::new(1.0, 0.0); len], now);
        let out = (len - chunk.samples.len()) as u64;
        if !chunk.samples.is_empty() {
            assert!(chunk.first >= expected, "the count went back");
            told.gaps += u32::from(chunk.first > expected);
            expected = chunk.first + chunk.samples.len() as u64;
        }
        if out + silent > 0 {
            if !correcting {
                told.times += 1;
                told.moments.push((BEGAN_MS / 1000.0 + taken - took) % 120.0);
                told.longest = told.longest.max(silent);
            }
            told.out += out;
            told.silent += silent;
        }
        correcting = out > 0;
        if !correcting && taken >= judged {
            let count = chunk.epoch.started_ms as f64 + expected as f64 * 1000.0 / f64::from(RATE);
            let off = (count - BEGAN_MS) / 1000.0 - taken - (radio.wrong)(arrived);
            told.worst = told.worst.max(off.abs());
        }
    }
    told
}

/// Prompt most of the time, up to 80 ms late, and now and then by seconds.
fn bursts(t: f64) -> f64 {
    let small = (t * 7.3).sin().abs() * 0.08;
    // For 20 s in every 10 minutes nothing comes, then all of it at once. In one of
    // every 50 minutes everything is 0.4 s late.
    let stall = if t % 600.0 > 580.0 { 600.0 - t % 600.0 } else { 0.0 };
    let slow = if t % 3000.0 > 1000.0 && t % 3000.0 < 1060.0 { 0.4 } else { 0.0 };
    small + stall + slow
}

#[test]
fn a_wrong_clock_stays_within_the_limit_for_days() {
    // About five minutes and then up to two more pass before a drift is corrected, in which
    // it goes on. The second limit is for samples that come in bursts.
    let cases = [
        (1.0, 4.0, [0.26, 0.26]),
        (-1.0, 4.0, [0.26, 0.26]),
        (20.0, 2.0, [0.27, 0.27]),
        (-20.0, 2.0, [0.27, 0.27]),
        (100.0, 2.0, [0.30, 0.31]),
        (-100.0, 2.0, [0.30, 0.31]),
        (1000.0, 0.5, [0.75, 0.80]),
        (-1000.0, 0.5, [0.75, 0.80]),
    ];
    let run = |(ppm, days, limits): (f64, f64, [f64; 2])| {
        let mut good = true;
        for (delay, limit) in [EXACT.delay, bursts].into_iter().zip(limits) {
            let told = listen(&Radio { ppm, delay, ..EXACT }, days * DAY, 0.0);
            println!(
                "{ppm} ppm for {days} days: {:.3} s off at most, {} corrections, {} ms left out, {} ms of silence",
                told.worst, told.times, told.out, told.silent
            );
            good &= told.worst < limit && told.gaps == 0 && told.epochs == 1;
        }
        good
    };
    let good = std::thread::scope(|s| {
        let all = cases.map(|case| s.spawn(move || run(case)));
        all.into_iter().all(|one| one.join().expect("runs"))
    });
    assert!(good, "the numbers are above");
}

#[test]
fn corrections_are_small_rare_and_between_time_slots() {
    for ppm in [100.0, -100.0] {
        let told = listen(&Radio { ppm, ..EXACT }, DAY, 0.0);
        // 8.64 seconds a day, a quarter of a second at a time.
        assert!((28..=35).contains(&told.times), "{}", told.times);
        assert!(told.longest <= 300, "{}", told.longest);
        assert!(if ppm > 0.0 { told.silent == 0 } else { told.out == 0 });
        // In chunks of a fifth of a second, one may begin just before and one end after.
        assert!(told.moments.iter().all(|m| (118.0..119.8).contains(m)), "{:?}", told.moments);
    }
}

#[test]
fn nothing_is_done_to_a_radio_that_is_right() {
    for delay in [EXACT.delay, bursts] {
        let told = listen(&Radio { delay, ..EXACT }, 3.0 * DAY, 0.0);
        assert_eq!((told.times, told.gaps, told.epochs), (0, 0, 1));
        assert!(told.worst < 0.1, "{}", told.worst);
    }
}

#[test]
fn a_clock_that_is_set_is_followed_once_it_stays_so() {
    // Wrong for three minutes only.
    let told =
        listen(&Radio { wrong: |t| if (HOUR..HOUR + 180.0).contains(&t) { 7.0 } else { 0.0 }, ..EXACT }, DAY, DAY);
    assert_eq!((told.times, told.gaps, told.epochs), (0, 0, 1));

    let set = |wrong| listen(&Radio { wrong, ..EXACT }, 3.0 * HOUR, HOUR + 600.0);
    // By a little either way: left out, or put in.
    let told = set(|t| if t > HOUR { -0.4 } else { 0.0 });
    assert_eq!((told.out, told.silent, told.gaps, told.epochs), (400, 0, 0, 1));
    let told = set(|t| if t > HOUR { 0.4 } else { 0.0 });
    assert_eq!((told.out, told.silent, told.gaps, told.epochs), (0, 400, 0, 1));
    // Two seconds back.
    let told = set(|t| if t > HOUR { -2.0 } else { 0.0 });
    assert!((1750..=2000).contains(&told.out) && told.epochs == 1, "{}", told.out);
    assert!(told.worst < LIMIT, "{}", told.worst);
    // Two seconds forward, as when the radio's program lost some: a gap, as after an outage.
    let told = set(|t| if t > HOUR { 2.0 } else { 0.0 });
    assert_eq!((told.out, told.silent, told.gaps, told.epochs), (0, 0, 1, 1));
    assert!(told.worst < LIMIT, "{}", told.worst);
    // By hours, as after a start without a network.
    for wrong in [(|t| if t > HOUR { -7200.0 } else { 0.0 }) as fn(f64) -> f64, |t| if t > HOUR { 7200.0 } else { 0.0 }]
    {
        let told = set(wrong);
        assert_eq!((told.times, told.gaps, told.epochs), (0, 0, 2));
        assert!(told.worst < LIMIT, "{}", told.worst);
    }
}

#[test]
fn an_outage_puts_the_count_right() {
    let base = Instant::now();
    let now =
        |s: f64| Now { steady: base + Duration::from_secs_f64(s), wall_ms: BEGAN_MS as u64 + (s * 1000.0) as u64 };
    let second = || vec![Iq::default(); RATE as usize];
    let mut clock = OnTime::new(3, 7e6, RATE, second().len(), now(1.0));
    assert_eq!(clock.place(second(), now(1.0)).first, 0);
    clock.interrupt();
    // The radio is back after ten seconds, and has sent for one.
    assert_eq!(clock.place(second(), now(12.0)).first, 11_000);
    // It never goes back, not even when nothing was missed.
    clock.interrupt();
    assert_eq!(clock.place(second(), now(12.1)).first, 12_001);
}
