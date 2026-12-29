use super::*;
use cq_proto::{At, decoder::Position, decoder::Word};
use std::os::unix::fs::symlink;

/// Some morning; the call signs are made up.
const NOW: u64 = 1_800_000_000 / PART_S * PART_S + 100;

fn item(decoder: &str, topic: Topic, payload: Payload) -> Decoded {
    let at = At { epoch: 1, sample: 0 };
    Decoded { decoder: decoder.into(), at, freq_hz: 7_075_000.0, snr_db: Some(-9.6), drift: None, topic, payload }
}
fn says(call: &str, place: Option<(f64, f64)>) -> Payload {
    let position = place.map(|(lat, lon)| Position { lat, lon, radius_km: 99.0, altitude_ft: None });
    Payload::Message { text: "CQ secret words".into(), from: Some(call.into()), to: None, position }
}
fn contact(call: &str) -> Decoded {
    item("ft8", Topic::HamContact, says(call, Some((42.5, -71.0))))
}
fn band(id: &str) -> Shown {
    Shown { id: id.into(), name: id.to_uppercase(), low_hz: 7e6, high_hz: 7.3e6 }
}
fn open(dir: &Path, now_s: u64) -> Heard {
    Heard::open_at(dir, true, now_s).expect("opens")
}
fn told(heard: &Heard, bands: &[&str], since: Option<u64>, now_s: u64) -> serde_json::Value {
    lock(&heard.answers).clear();
    let packed = heard.answer(since, bands.iter().map(|b| band(b)).collect(), now_s);
    serde_json::from_reader(GzDecoder::new(&*packed)).expect("json")
}
fn calls(told: &serde_json::Value) -> Vec<&str> {
    told["heard"].as_array().expect("a list").iter().map(|h| h[5].as_str().expect("a call")).collect()
}
fn files(dir: &Path) -> Vec<(String, String)> {
    let mut all: Vec<_> = fs::read_dir(dir)
        .expect("a folder")
        .map(|e| e.expect("an entry"))
        .map(|e| {
            (
                e.file_name().into_string().expect("a name"),
                String::from_utf8_lossy(&fs::read(e.path()).expect("read")).into(),
            )
        })
        .collect();
    all.sort();
    all
}

#[test]
fn everything_but_contacts_is_refused_when_writing() {
    let dir = tempfile::tempdir().expect("a folder");
    let heard = open(dir.path(), NOW);
    let private = [
        Topic::PublicSpeech,
        Topic::AmateurSpeech,
        Topic::PrivateSpeech,
        Topic::Aircraft,
        Topic::PositionReport,
        Topic::Pager,
        Topic::PublicService,
        Topic::Neighborhood,
    ];
    for topic in private {
        // Even if a decoder for contacts were to say so.
        heard.note(&item("ft8", topic, says("K1ABC", Some((1.0, 2.0)))), NOW * 1000, "40m");
    }
    let ham = |decoder, payload| item(decoder, Topic::HamContact, payload);
    let word = Word { at: At { epoch: 1, sample: 0 }, text: "hello".into(), sure: 1.0, pause: 0.0 };
    let nobody = Payload::Message { text: "TNX 73".into(), from: None, to: None, position: None };
    for refused in [
        ham("voice", says("K1ABC", None)),
        ham("aprs", says("K1ABC", None)),
        ham("ft8", Payload::Stream { text: "K1ABC".into() }),
        ham("ft8", Payload::Words { words: vec![word], draft: false }),
        ham("ft8", nobody),
        ham("js8", says("ANN AT HOME 5", None)),
        ham("js8", says("k1abc", None)),
        ham("ft8", says("K1ABCDEFGHIJKL", None)),
    ] {
        heard.note(&refused, NOW * 1000, "40m");
    }
    assert!(lock(&heard.waiting).is_empty());
    heard.note(&contact("K1ABC"), NOW * 1000, "40m");
    heard.enter();
    heard.write(NOW, false);
    let written = files(dir.path());
    assert!(written.len() == 1 && written[0].1.contains("K1ABC"), "{written:?}");
    assert!(!written[0].1.contains("secret"), "what they wrote is not kept: {written:?}");
    assert!(is_ours(&written[0].0), "{written:?}");
    let mode = |p: &Path| fs::metadata(p).expect("there").permissions().mode() & 0o777;
    assert_eq!((mode(dir.path()), mode(&dir.path().join(&written[0].0))), (0o700, 0o600));
}

#[test]
fn a_station_has_one_record_for_each_quarter_of_an_hour() {
    let heard = Heard::default();
    let weak = Decoded { snr_db: Some(-20.0), ..item("ft8", Topic::HamContact, says("K1ABC", None)) };
    heard.note(&contact("K1ABC"), NOW * 1000, "40m");
    heard.note(&weak, (NOW + 15) * 1000, "40m");
    heard.note(&weak, (NOW + 15) * 1000 + 20, "40m");
    heard.note(&weak, (NOW + PART_S) * 1000, "40m");
    heard.note(&weak, (NOW + 5) * 1000, "20m");
    let all = told(&heard, &["40m", "20m"], None, NOW + PART_S + 60);
    let since = NOW + PART_S + 60 - DAY_S;
    assert_eq!((all["since"].as_u64(), &all["decoders"]), (Some(since), &serde_json::json!(["ft8"])));
    let first = NOW - since;
    assert_eq!(
        all["heard"],
        serde_json::json!([
            [first, 15, 0, 0, 7_075_000, "K1ABC", 2, -10, [42.5, -71.0, 99.0]],
            [first + 5, 0, 1, 0, 7_075_000, "K1ABC", 1, -20, null],
            [first + PART_S, 0, 0, 0, 7_075_000, "K1ABC", 1, -20, null]
        ])
    );
    // Later on only what is new, from the beginning of the quarter.
    let late = told(&heard, &["40m"], Some(NOW + PART_S + 50), NOW + PART_S + 60);
    assert_eq!((calls(&late), &late["heard"][0][0]), (vec!["K1ABC"], &serde_json::json!(100)));
}

#[test]
fn survives_a_restart_and_forgets_after_a_day() {
    let dir = tempfile::tempdir().expect("a folder");
    let heard = open(dir.path(), NOW);
    heard.note(&contact("K1ABC"), NOW * 1000, "40m");
    lock(&heard.book).listens("one", "40m", 7_150_000, NOW);
    lock(&heard.book).listens("one", "40m", 7_150_000, NOW + 5);
    heard.enter();
    heard.write(NOW + 5, false);
    // The same one again, and another, go behind the first in the file.
    heard.note(&contact("K1ABC"), (NOW + 30) * 1000, "40m");
    heard.note(&contact("W9XYZ"), (NOW + 40) * 1000, "40m");
    lock(&heard.book).listens("one", "40m", 7_150_000, NOW + 15);
    lock(&heard.book).listens("one", "40m", 7_150_000, NOW + 60);
    heard.enter();
    heard.write(NOW + 60, false);
    assert_eq!(files(dir.path())[0].1.lines().count(), 6, "added, not written anew");
    let before = told(&heard, &["40m"], None, NOW + 70);
    assert_eq!(calls(&before), ["K1ABC", "W9XYZ"]);
    let from = DAY_S - 70;
    assert_eq!(before["on"], serde_json::json!([[from, from + 15, 0, 0], [from + 60, from + 60, 0, 0]]), "with a gap");
    drop(heard);

    let again = told(&open(dir.path(), NOW + 70), &["40m"], None, NOW + 70);
    assert_eq!((&again["heard"], &again["on"]), (&before["heard"], &before["on"]));

    // What is too old is not told, and gone from the disk within a quarter of an hour.
    let heard = open(dir.path(), NOW + 70);
    let late = NOW + DAY_S + 35;
    assert_eq!(calls(&told(&heard, &["40m"], None, late)), ["W9XYZ"]);
    heard.write(late, false);
    assert!(files(dir.path()).iter().all(|(_, text)| !text.contains("K1ABC")));
    heard.write(late + PART_S, false);
    assert!(files(dir.path()).is_empty(), "nothing left, not even a file");
    drop(heard);
    assert!(calls(&told(&open(dir.path(), late + PART_S), &["40m"], None, late + PART_S)).is_empty());
}

#[test]
fn two_moves_within_a_second_stay_two_after_a_restart() {
    let dir = tempfile::tempdir().expect("a folder");
    let heard = open(dir.path(), NOW);
    lock(&heard.book).listens("one", "40m", 7_150_000, NOW);
    for s in (0..600).step_by(10) {
        lock(&heard.book).listens("one", "20m", 7_250_000, NOW + s);
    }
    heard.enter();
    heard.write(NOW + 600, false);
    let before = told(&heard, &["40m", "20m"], None, NOW + 600);
    assert_eq!(before["on"].as_array().map(Vec::len), Some(2));
    drop(heard);
    let again = told(&open(dir.path(), NOW + 600), &["40m", "20m"], None, NOW + 600);
    assert_eq!(again["on"], before["on"]);
}

#[test]
fn others_never_hear_of_bands_they_may_not_know() {
    let heard = Heard::default();
    heard.note(&contact("K1ABC"), NOW * 1000, "40m");
    heard.note(&contact("W9XYZ"), NOW * 1000, "mine");
    lock(&heard.book).listens("secret-radio", "mine", 7_150_000, NOW);
    lock(&heard.book).listens("other", "40m", 7_150_000, NOW);
    let visitor = told(&heard, &["40m"], None, NOW).to_string();
    assert!(visitor.contains("K1ABC"));
    for hidden in ["W9XYZ", "mine", "MINE", "secret-radio", "other"] {
        assert!(!visitor.contains(hidden), "{visitor}");
    }
    assert_eq!(told(&heard, &["40m"], None, NOW)["on"][0][2], 0, "nor that there is a second radio");
    assert_eq!(calls(&told(&heard, &["40m", "mine"], None, NOW)), ["K1ABC", "W9XYZ"]);
    // A new band with the id of one that is gone.
    let new = Shown { low_hz: 14e6, high_hz: 14.3e6, ..band("mine") };
    let packed = heard.answer(None, vec![new], NOW);
    let all: serde_json::Value = serde_json::from_reader(GzDecoder::new(&*packed)).expect("json");
    assert!(calls(&all).is_empty() && all["on"] == serde_json::json!([]), "{all}");
}

#[test]
fn a_change_of_what_may_be_shown_counts_at_once() {
    let heard = Heard::default();
    heard.note(&contact("K1ABC"), NOW * 1000, "40m");
    let long = heard.answer(None, vec![band("40m")], NOW);
    heard.note(&contact("W9XYZ"), NOW * 1000, "40m");
    assert_eq!(heard.answer(None, vec![band("40m")], NOW + 1), long, "the same for a few seconds");
    assert_eq!(heard.answer(Some(NOW - 2 * HOUR_S), vec![band("40m")], NOW + 1), long, "whatever is asked for");
    assert_ne!(heard.answer(None, vec![], NOW + 1), long);
    for since in 0..5000 {
        heard.answer(Some(NOW - since), vec![band("40m")], NOW);
    }
    assert!(lock(&heard.answers).len() <= 7, "few different ones");
}

#[test]
fn it_never_grows_without_end() {
    let dir = tempfile::tempdir().expect("a folder");
    let heard = open(dir.path(), NOW);
    for n in 0..MOST as u64 + 500 {
        // The oldest first, over some hours.
        let at_s = NOW - 6 * HOUR_S + n;
        lock(&heard.book).enter(news(&contact(&format!("K1{n}A")), at_s, "40m").expect("a contact"));
    }
    assert_eq!(lock(&heard.book).contacts.len(), MOST);
    heard.write(NOW, true);
    let all = told(&heard, &["40m"], None, NOW);
    assert!(calls(&all).len() == MOST && calls(&all).last() == Some(&"K120499A"));
    let bytes: usize = files(dir.path()).iter().map(|(_, text)| text.len()).sum();
    assert!((bytes as u64) < LARGEST_FILE / 2, "{bytes}");
    // The same ones over and over make the files longer only for a while.
    let calls: Vec<_> = (0..MOST).map(|n| contact(&format!("W9{n}Z"))).collect();
    for round in 0..8 {
        for call in &calls {
            lock(&heard.book).enter(news(call, NOW + round, "40m").expect("a contact"));
        }
        heard.write(NOW + round, false);
        let bytes: usize = files(dir.path()).iter().map(|(_, text)| text.len()).sum();
        assert!((bytes as u64) < LARGEST_FILE, "{bytes}");
    }
    for n in 0..MOST_STAYS as u64 + 5 {
        lock(&heard.book).listens("one", if n % 2 == 0 { "40m" } else { "20m" }, 7_100_000, NOW + n);
    }
    assert_eq!(lock(&heard.book).stays.len(), MOST_STAYS);
}

#[test]
fn damaged_files_cost_only_what_is_damaged() {
    let dir = tempfile::tempdir().expect("a folder");
    let heard = open(dir.path(), NOW);
    heard.note(&contact("K1ABC"), NOW * 1000, "40m");
    heard.note(&contact("W9XYZ"), (NOW + 1) * 1000, "40m");
    heard.enter();
    heard.write(NOW, false);
    drop(heard);
    let (name, text) = files(dir.path()).remove(0);
    let path = dir.path().join(&name);
    let good = text.lines().next().expect("a line");
    let bad = [
        good.replace("K1ABC", "<script>"),
        good.replace("ft8", "adsb"),
        good.replace("\"count\":1", "\"count\":0"),
        good.replace("42.5", "1e39"),
        good.replace("42.5", "420.0"),
        good.replace(&NOW.to_string(), "99999999999999"),
        good.replace(&NOW.to_string(), "-5"),
        "{\"is\":\"stay\",\"radio\":\"a\",\"band\":\"b\",\"hz\":1,\"from\":9,\"to\":3}".into(),
        "[[[[".repeat(5000),
    ];
    let mut content = format!("{}\n", bad.join("\n")).into_bytes();
    content.extend([0xff, 0, 0xfe, b'\n', b'\n']);
    content.extend(text.as_bytes());
    // Cut off in the middle of a line, as after a crash.
    content.extend(&good.as_bytes()[..good.len() / 2]);
    fs::write(&path, &content).expect("written");
    fs::write(dir.path().join("notes.txt"), "the owner's").expect("written");
    fs::write(dir.path().join(format!("{name}.new")), "half").expect("written");
    fs::write(dir.path().join("2001-01-01.txt"), good).expect("written");
    let heard = open(dir.path(), NOW + 2);
    assert_eq!(calls(&told(&heard, &["40m"], None, NOW + 2)), ["K1ABC", "W9XYZ"]);
    let left: Vec<String> = files(dir.path()).into_iter().map(|(name, _)| name).collect();
    assert_eq!(left, [name.clone(), "notes.txt".into()], "old files go, others stay");
    assert_eq!(files(dir.path())[0].1.lines().count(), 2, "and the damage is gone");
    drop(heard);

    // Neither a link nor a folder in its place is followed.
    let elsewhere = dir.path().join("elsewhere");
    fs::write(&elsewhere, &text).expect("written");
    fs::remove_file(&path).expect("removed");
    symlink(&elsewhere, &path).expect("a link");
    let heard = open(dir.path(), NOW + 2);
    assert!(calls(&told(&heard, &["40m"], None, NOW + 2)).is_empty());
    assert_eq!(fs::read_to_string(&elsewhere).expect("there"), text);
    fs::create_dir(&path).expect("a folder");
    drop(heard);
    let heard = open(dir.path(), NOW + 2);
    heard.note(&contact("K1ABC"), NOW * 1000, "40m");
    heard.enter();
    heard.write(NOW + 2, false);
    fs::remove_dir(&path).expect("removed");
    heard.write(NOW + 3, false);
    assert_eq!(files(dir.path())[0].1.lines().count(), 1, "written once it can be");
}

#[test]
fn the_owner_can_have_it_forget() {
    let dir = tempfile::tempdir().expect("a folder");
    let heard = open(dir.path(), NOW);
    let fill = || {
        heard.note(&contact("K1ABC"), NOW * 1000, "40m");
        heard.enter();
        heard.write(NOW, false);
        heard.note(&contact("W9XYZ"), NOW * 1000, "40m");
    };
    fill();
    let volume = told(&heard, &["40m"], None, NOW)["volume"].clone();
    heard.forget();
    let after = told(&heard, &["40m"], None, NOW);
    assert!(calls(&after).is_empty() && after["volume"] != volume && files(dir.path()).is_empty());
    fill();
    assert_eq!(calls(&told(&heard, &["40m"], None, NOW)).len(), 2, "it goes on");
    heard.keep(false);
    fill();
    heard.listens("one", "40m", 7e6);
    assert!(calls(&told(&heard, &["40m"], None, NOW)).is_empty() && files(dir.path()).is_empty());
    heard.keep(true);
    fill();
    assert_eq!(files(dir.path()).len(), 1);
    drop(heard);
    let heard = Heard::open_at(dir.path(), false, NOW).expect("opens");
    assert!(files(dir.path()).is_empty() && lock(&heard.book).contacts.is_empty(), "switched off by hand");
}

#[test]
fn a_burst_holds_nobody_up() {
    let heard = Arc::new(Heard::default());
    let items: Vec<_> = (0..10_000).map(|n| contact(&format!("K{n}AB"))).collect();
    // Even while somebody else is busy with all that is kept.
    let busy = lock(&heard.book);
    let began = Instant::now();
    for item in &items {
        heard.note(item, NOW * 1000, "40m");
    }
    let took = began.elapsed();
    drop(busy);
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert_eq!(calls(&told(&heard, &["40m"], None, NOW)).len(), 10_000);
    for _ in 0..3 {
        items.iter().for_each(|i| heard.note(i, NOW * 1000, "40m"));
    }
    assert_eq!(lock(&heard.waiting).len(), MOST_WAITING);
}

#[test]
fn names_of_days() {
    assert_eq!(name_of(NOW / DAY_S), "2027-01-15.txt");
    for ours in ["2027-01-15.txt", "2027-01-15.txt.new"] {
        assert!(is_ours(ours));
    }
    for other in ["", ".txt", "notes.txt", "2027-01-15.png", "2027_01_15.txt", "2027-01-155.txt", "é027-01-15.txt"] {
        assert!(!is_ours(other), "{other}");
    }
    // A clock may say anything.
    let heard = Heard::default();
    heard.note(&contact("K1ABC"), u64::MAX, "40m");
    heard.enter();
    lock(&heard.book).drop_old(NOW);
    assert!(lock(&heard.book).contacts.is_empty());
}
