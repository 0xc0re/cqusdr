//! What happens when places or our own radio get worse while it plays, and what is said of it.

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_is_held_while_our_radio_is_silent() {
    let station = Station::start(12.0, &[hill(12.0)]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    station.dead.store(true, Relaxed);
    let silent = Instant::now();
    let end = async {
        loop {
            let Message::Text(text) = me.socket.next().await.expect("still there").expect("a message") else {
                continue;
            };
            if let ServerMsg::Elsewhere { play: None, why, .. } = serde_json::from_str(&text).expect("a message") {
                return why.expect("a reason");
            }
        }
    };
    let why = timeout(Duration::from_secs(20), end).await.expect("it ends");
    println!("ended after {:.1?}: {why}", silent.elapsed());
    assert!(why.contains("No samples from our own radio for 10 s") && silent.elapsed() > Duration::from_secs(9));
    let gone = async {
        while station.sites[0].here() > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(2), gone).await.expect("nobody is there any more");

    station.dead.store(false, Relaxed);
    let from = me.frames.len();
    assert!(me.listen(5.0, |me| me.frames.len() > from + 25).await, "the live sound comes back");
    assert_eq!(station.sites[0].visits(), 1, "but the place is not asked again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_the_latest_place_all_is_less_late() {
    let far = There { late_s: 3.2, ..coast(12.0) };
    let station = Station::start(12.0, &[hill(12.0), far]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a", "b"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    let late = |me: &Listener| me.now.as_ref().expect("told").late_ms;
    assert!(me.listen(15.0, |me| late(me) > 3500).await, "{:?}", me.now);
    let (with_both, from) = (late(&me), me.frames.len());
    me.ask(&["a"], Play::Best, None).await;
    assert!(me.listen(3.0, |me| (1..2500).contains(&late(me))).await, "{:?}", me.now);
    me.listen(3.0, |_| false).await;
    println!("{with_both} ms late with both, {} ms with one", late(&me));
    assert!((1..2500).contains(&late(&me)) && me.longest_wait(from) < Duration::from_millis(400));
    assert_eq!(station.sites[0].visits(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_that_gets_slower_is_not_followed_in_many_small_steps() {
    let station = Station::start(6.0, &[hill(12.0)]).await;
    // Later by a tenth of a second in each second.
    station.sites[0].change(|plan| plan.speed = 0.9);
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    let (from, before) = (me.frames.len(), me.now.as_ref().expect("told").late_ms);
    me.listen(16.0, |_| false).await;
    let after = me.now.as_ref().expect("told").late_ms;
    let steps: Vec<f64> = me.frames[from..]
        .windows(2)
        .filter(|w| w[1].first < w[0].first)
        .map(|w| (w[0].first - w[1].first) as f64 / f64::from(RADIO_RATE))
        .collect();
    println!("{before} ms late, then {after} ms, in steps of {steps:.2?} s");
    // Just what is needed would be 0.6 s at first, and then ever less.
    assert!(!steps.is_empty() && steps.iter().all(|s| *s > 0.7) && after > before);
}

/// Every different thing that was said of a place, in order.
fn said(told: &[Now], id: &str) -> Vec<String> {
    let mut all: Vec<_> = told.iter().map(|n| n.place(id).why.clone().unwrap_or_default()).collect();
    all.dedup();
    all
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_says_how_far_it_is_behind_and_how_far_off_its_tuning() {
    let station = Station::start(12.0, &[hill(12.0), coast(12.0)]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a", "b"], Play::Best, None).await;
    assert!(me.all_ready().await, "{:?}", me.now);
    let before = said(&me.told, "a");
    let waits = |why: &String| why.is_empty() || why.starts_with("Syncing: ") || why.starts_with("Synced: ");
    assert!(before.iter().any(|why| why.starts_with("Syncing: ")) && before.iter().all(waits), "{before:?}");
    me.listen(2.5, |_| false).await;
    let from = me.told.len();
    me.listen(12.0, |_| false).await;
    for (id, there) in [("a", hill(0.0)), ("b", coast(0.0))] {
        let all = said(&me.told[from..], id);
        println!("{id}: {all:?}");
        // Every 5 s at most, and not at all when it is the same.
        assert!(all.len() <= 4, "{all:?}");
        for why in all {
            let numbers = why.strip_prefix("Synced: ").and_then(|w| w.strip_suffix(" Hz off.")).expect(&why);
            let (ms, hz) = numbers.split_once(" ms behind ours, tuned ").expect(&why);
            let (ms, hz): (f64, f64) = (ms.replace(',', "").parse().expect("ms"), hz.parse().expect("Hz"));
            assert!((ms - 1000.0 * there.late_s).abs() <= 30.0 && (hz - there.tuning_hz.abs()).abs() <= 2.0, "{why}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn speech_that_does_not_match_is_told_from_no_speech() {
    // So late that it says something else all the time.
    let station = Station::start(12.0, &[There { late_s: 17.0, ..hill(12.0) }]).await;
    let mut me = station.listener(Mode::Lsb).await;
    me.ask(&["a"], Play::Best, None).await;
    let says = |me: &Listener, words: &str| {
        me.now.as_ref().is_some_and(|n| n.place("a").why.as_deref().is_some_and(|why| why.contains(words)))
    };
    assert!(me.listen(10.0, |me| says(me, "waiting for speech that both")).await, "{:?}", me.now);
    assert!(me.listen(20.0, |me| says(me, "speech heard, no match with ours yet")).await, "{:?}", me.now);
}
