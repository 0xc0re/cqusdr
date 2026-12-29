use super::*;
use crate::elsewhere::{Found, list::Kind};
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt, sync::Mutex as Lock, time::Duration};
use tokio::{sync::Semaphore, time::timeout};

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
/// Of both sites.
const ADDRESS: &str = "223.255.255.255";
const START: u64 = 1_798_420_320_000;
const M40: (f64, f64) = (7e6, 7.3e6);
const M80: (f64, f64) = (3.5e6, 4e6);

/// Both sites. They answer once they are let.
struct Sites {
    book: Lock<Result<String, Trouble>>,
    kiwis: Lock<Result<String, Trouble>>,
    asked: Lock<Vec<Sheet>>,
    open: Semaphore,
}

impl Fetch for Sites {
    fn fetch(&self, sheet: Sheet, claim: Claim) -> BoxFuture<'static, Result<Vec<u8>, Trouble>> {
        // By its name it is no problem, and by its address it may be.
        let found = Found { ip: ADDRESS.parse().expect("an address"), site: ADDRESS.into() };
        if claim(vec![found]).is_err() {
            return Box::pin(async { Err(Trouble::Never) });
        }
        self.asked.lock().expect("asked").push(sheet);
        let site = if sheet.source == Source::Receiverbook { &self.book } else { &self.kiwis };
        let answer = site.lock().expect("an answer").clone().map(String::into_bytes);
        let wait = self.open.available_permits() == 0;
        Box::pin(async move {
            if wait {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            answer
        })
    }
}

fn no_answer() -> Trouble {
    Trouble::NoAnswer("HTTP 502".into())
}

struct Station {
    dir: tempfile::TempDir,
    sites: Arc<Sites>,
    now: Arc<AtomicU64>,
    /// Milliseconds that really went by.
    went_by: Arc<AtomicU64>,
    never: Arc<Never>,
    directory: Arc<Directory>,
}

fn book(host: &str) -> String {
    let receiver =
        json!({ "label": "Hill", "type": "OpenWebRX", "version": "1.2.134", "url": format!("http://{host}/") });
    let site = json!([{ "label": "", "location": { "coordinates": [-84.3, 40.1] }, "receivers": [receiver] }]);
    format!("var receivers = {site};")
}

fn kiwis(host: &str, bands: &str) -> String {
    let receiver = json!({
        "offline": "no", "status": "active", "ext_api": "4", "freq_offset": "0.000", "gps": "(41.2, -81.6)",
        "bands": bands, "url": format!("http://{host}:8073"), "name": "Pond", "users": "1", "users_max": "4",
    });
    format!("var kiwisdr_com = [{receiver},];")
}

impl Station {
    fn start() -> Self {
        let sites = Sites {
            book: Lock::new(Ok(book("hill.receiver.example"))),
            kiwis: Lock::new(Ok(kiwis("pond.receiver.example", "0-30000000"))),
            asked: Lock::default(),
            open: Semaphore::new(1),
        };
        let (dir, sites) = (tempfile::tempdir().expect("a folder"), Arc::new(sites));
        let now = Arc::new(AtomicU64::new(START));
        let went_by = Arc::default();
        let never = Arc::new(Never::open(dir.path()).expect("opens"));
        let directory = Self::open(&dir, &sites, &never, &now, &went_by);
        Self { dir, sites, now, went_by, never, directory }
    }

    fn open(
        dir: &tempfile::TempDir,
        sites: &Arc<Sites>,
        never: &Arc<Never>,
        now: &Arc<AtomicU64>,
        went_by: &Arc<AtomicU64>,
    ) -> Arc<Directory> {
        let (began, now, went_by) = (Instant::now(), now.clone(), went_by.clone());
        let before = went_by.load(Ordering::Relaxed);
        let clock = Box::new(move || Now {
            ms: now.load(Ordering::Relaxed),
            at: began + Duration::from_millis(went_by.load(Ordering::Relaxed) - before),
        });
        Arc::new(Directory::open_with(dir.path(), Some(sites.clone()), never.clone(), clock))
    }

    fn restart(&mut self) {
        self.directory = Self::open(&self.dir, &self.sites, &self.never, &self.now, &self.went_by);
    }

    fn pass(&self, ms: u64) {
        self.now.fetch_add(ms, Ordering::Relaxed);
        self.went_by.fetch_add(ms, Ordering::Relaxed);
    }

    /// Somebody sets the clock, and no time passes.
    fn set_clock(&self, days: i64) {
        self.now.store(self.now().wrapping_add_signed(days * DAY as i64), Ordering::Relaxed);
    }

    fn now(&self) -> u64 {
        self.now.load(Ordering::Relaxed)
    }

    fn book_says(&self, answer: Result<String, Trouble>) {
        *self.sites.book.lock().expect("a site") = answer;
    }

    fn kiwis_say(&self, answer: Result<String, Trouble>) {
        *self.sites.kiwis.lock().expect("a site") = answer;
    }

    /// Who was asked since the last time, in the order of the sources.
    fn asked(&self) -> (usize, usize) {
        let asked = std::mem::take(&mut *self.sites.asked.lock().expect("asked"));
        let book = asked.iter().filter(|sheet| sheet.source == Source::Receiverbook).count();
        (book, asked.len() - book)
    }

    async fn lists(&self, (low, high): (f64, f64)) -> Shown {
        self.directory.lists(low, high).await
    }

    /// The states and the ages in minutes.
    async fn states(&self, band: (f64, f64)) -> [(State, Option<u64>); 2] {
        let lists = self.lists(band).await.lists;
        assert_eq!([lists[0].source, lists[1].source], [Source::Receiverbook, Source::Linkfanel]);
        [0, 1].map(|n| (lists[n].state, lists[n].at_ms.map(|at| (self.now() - at) / MINUTE)))
    }

    fn file(&self) -> serde_json::Value {
        let text = fs::read(self.dir.path().join(FILE)).expect("a file");
        serde_json::from_slice(&text).expect("json")
    }
}

#[tokio::test]
async fn both_lists_come_and_their_places_are_found_by_id() {
    let station = Station::start();
    let shown = station.lists(M40).await;
    let good = |source| Told { source, state: State::Good, at_ms: Some(START), why: None, again_ms: None };
    assert_eq!(shown.lists, [good(Source::Receiverbook), good(Source::Linkfanel)]);
    let sheets = std::mem::take(&mut *station.sites.asked.lock().expect("asked"));
    assert!(sheets.contains(&Sheet { source: Source::Receiverbook, band: Some("40m") }), "{sheets:?}");
    assert!(sheets.contains(&Sheet { source: Source::Linkfanel, band: None }) && sheets.len() == 2);
    let kinds: Vec<Kind> = shown.entries.iter().map(|entry| entry.place.kind).collect();
    assert_eq!(kinds, [Kind::OpenWebRx, Kind::KiwiSdr]);
    for entry in &shown.entries {
        assert_eq!(station.directory.place(&entry.place.id).as_ref(), Some(&entry.place));
    }
    for unknown in ["", "at:", "at:0123456789abcdef", "hill.receiver.example", "http://hill.receiver.example/"] {
        assert_eq!(station.directory.place(unknown), None);
    }
    assert_eq!(station.asked(), (0, 0), "to look for one asks nobody");
    let about = fs::metadata(station.dir.path().join(FILE)).expect("a file");
    assert_eq!(about.permissions().mode() & 0o777, 0o600);
}

#[tokio::test]
async fn a_copy_is_good_for_a_day_or_an_hour() {
    let mut station = Station::start();
    station.lists(M40).await;
    assert_eq!(station.asked(), (1, 1));
    station.pass(HOUR - 1);
    station.lists(M40).await;
    station.restart();
    assert_eq!(station.states(M40).await, [(State::Good, Some(59)); 2]);
    assert_eq!(station.asked(), (0, 0));
    station.pass(1);
    assert_eq!(station.states(M40).await, [(State::Good, Some(60)), (State::Good, Some(0))]);
    assert_eq!(station.asked(), (0, 1));
    station.pass(23 * HOUR - 1);
    station.lists(M40).await;
    assert_eq!(station.asked(), (0, 1));
    station.pass(1);
    station.lists(M40).await;
    assert_eq!(station.asked(), (1, 0));
}

#[tokio::test]
async fn a_site_is_asked_every_15_minutes_at_most_whatever_happens() {
    let mut station = Station::start();
    station.book_says(Err(no_answer()));
    station.kiwis_say(Ok("<html>".into()));
    assert_eq!(station.states(M40).await, [(State::Missing, None); 2]);
    assert_eq!(station.asked(), (1, 1));
    station.book_says(Ok(book("hill.receiver.example")));
    station.kiwis_say(Ok(kiwis("pond.receiver.example", "0-30000000")));
    station.pass(15 * MINUTE - 1);
    // Neither for another band nor after a restart.
    assert_eq!(station.states(M80).await, [(State::Later, None); 2]);
    station.restart();
    assert_eq!(station.states(M40).await, [(State::Later, None); 2]);
    assert_eq!(station.asked(), (0, 0));
    station.pass(1);
    assert_eq!(station.states(M40).await, [(State::Good, Some(0)); 2]);
    assert_eq!(station.states(M80).await[0], (State::Later, None));
    assert_eq!(station.asked(), (1, 1));
    station.pass(15 * MINUTE);
    assert_eq!(station.states(M80).await, [(State::Good, Some(0)), (State::Good, Some(15))]);
    assert_eq!(station.asked(), (1, 0));
    assert_eq!(station.states(M40).await[0], (State::Good, Some(15)), "both bands are kept");
}

#[tokio::test]
async fn it_is_written_down_before_a_site_is_asked() {
    let station = Station::start();
    station.sites.open.forget_permits(1);
    let directory = station.directory.clone();
    let asking = tokio::spawn(async move { directory.lists(M40.0, M40.1).await });
    timeout(Duration::from_secs(5), async {
        while station.sites.asked.lock().expect("asked").len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("asked");
    let file = station.file();
    assert_eq!(file["asked_ms"], json!({ "receiverbook": START, "linkfanel": START }));
    assert_eq!(file["lists"], json!([]), "nothing came yet");
    // The page goes away, and what was asked for is kept all the same.
    asking.abort();
    timeout(Duration::from_secs(5), async {
        while station.file()["lists"].as_array().expect("lists").len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("kept");
}

#[tokio::test]
async fn if_that_cannot_be_written_nobody_is_asked() {
    let station = Station::start();
    station.lists(M40).await;
    assert_eq!(station.asked(), (1, 1));
    station.pass(DAY);
    // Not even root can write a file where a folder stands.
    let new = station.dir.path().join(format!("{FILE}.new"));
    fs::create_dir(&new).expect("a folder");
    assert_eq!(station.states(M40).await, [(State::Old, Some(DAY / MINUTE)); 2]);
    assert_eq!(station.asked(), (0, 0));
    fs::remove_dir(&new).expect("removed");
    assert_eq!(station.states(M40).await, [(State::Good, Some(0)); 2], "and it doesn't count as asked");
}

#[tokio::test]
async fn two_at_once_ask_once_and_get_the_same() {
    for is_good in [true, false] {
        let station = Station::start();
        station.sites.open.forget_permits(1);
        if !is_good {
            station.book_says(Err(no_answer()));
            station.kiwis_say(Err(no_answer()));
        }
        let began = std::time::Instant::now();
        let (one, two, other) = tokio::join!(station.states(M40), station.states(M40), station.states(M80));
        let want = if is_good { (State::Good, Some(0)) } else { (State::Missing, None) };
        assert_eq!((one, two), ([want; 2], [want; 2]));
        assert_eq!(other, [(State::Later, None), want], "another band may not be asked for right after");
        assert_eq!(station.asked(), (1, 1));
        assert!(began.elapsed() < Duration::from_millis(590), "both sites at the same time");
    }
}

#[tokio::test]
async fn a_no_counts_for_a_day_or_as_long_as_it_says() {
    for (says, rest) in [(None, DAY), (Some(1), DAY), (Some(3 * DAY / 1000), 3 * DAY), (Some(u64::MAX), 30 * DAY)] {
        let mut station = Station::start();
        station.book_says(Err(Trouble::NotNow(429, says.map(Duration::from_secs))));
        assert_eq!(station.states(M40).await[0], (State::Missing, None));
        station.book_says(Ok(book("hill.receiver.example")));
        station.restart();
        station.pass(rest - 1);
        assert_eq!(station.states(M80).await[0], (State::Later, None), "{says:?}");
        assert_eq!(station.asked().0, 1);
        station.pass(1);
        assert_eq!(station.states(M80).await[0], (State::Good, Some(0)), "{says:?}");
    }
}

#[tokio::test]
async fn a_copy_outlives_failures_but_not_30_days() {
    let mut station = Station::start();
    let first = station.lists(M40).await.entries;
    assert_eq!(station.asked(), (1, 1));
    let trouble = [no_answer(), Trouble::Unreadable, Trouble::NotNow(429, None)];
    for (n, trouble) in trouble.into_iter().enumerate() {
        station.pass(DAY);
        station.book_says(Err(trouble.clone()));
        station.kiwis_say(Err(trouble));
        let age = Some((n as u64 + 1) * 24 * 60);
        assert_eq!(station.states(M40).await, [(State::Old, age); 2]);
        assert_eq!(station.states(M40).await, [(State::Old, age); 2], "also when it is too soon");
        assert_eq!(station.lists(M40).await.entries, first);
        assert_eq!(station.asked(), (1, 1));
    }
    station.book_says(Ok("var receivers = [5]".into()));
    station.pass(27 * DAY - 1);
    assert_eq!(station.states(M40).await[0].0, State::Old);
    assert!(station.directory.place(&first[0].place.id).is_some());
    station.pass(1);
    assert_eq!(station.directory.place(&first[0].place.id), None);
    station.restart();
    assert_eq!(station.states(M40).await, [(State::Later, None); 2]);
}

#[tokio::test]
async fn a_kiwi_is_shown_only_for_what_it_hears() {
    let station = Station::start();
    station.kiwis_say(Ok(kiwis("pond.receiver.example", "5000000-30000000")));
    let kinds = async |band| station.lists(band).await.entries.iter().map(|e| e.place.kind).collect::<Vec<_>>();
    assert_eq!(kinds(M80).await, [Kind::OpenWebRx]);
    station.pass(15 * MINUTE);
    assert_eq!(kinds(M40).await, [Kind::OpenWebRx, Kind::KiwiSdr]);
    station.pass(DAY);
    station.asked();
    let shown = station.lists((50e6, 54e6)).await;
    assert_eq!((shown.lists.len(), shown.entries.len()), (1, 1));
    assert_eq!(station.asked(), (1, 0), "none of them hears that, so that site isn't asked");
}

#[tokio::test]
async fn there_is_an_end_to_what_is_kept() {
    let station = Station::start();
    let bands = [1.9, 3.75, 5.3, 7.1, 10.12, 14.2, 18.1, 21.2, 24.9, 28.5, 52.0, 145.0, 435.0].map(|mhz| mhz * 1e6);
    for middle in bands {
        station.lists((middle - 1000.0, middle + 1000.0)).await;
        station.pass(15 * MINUTE);
    }
    assert_eq!(station.asked().0, 13);
    let file = station.file();
    let kept: Vec<_> = file["lists"].as_array().expect("lists").iter().map(|list| &list["band"]).collect();
    assert_eq!(kept.iter().filter(|band| band.is_string()).count(), 12);
    assert!(!kept.contains(&&json!("160m")), "the oldest goes first");
}

#[tokio::test]
async fn a_damaged_file_is_an_empty_one_that_was_just_asked_for() {
    let mut station = Station::start();
    for text in ["", "{", "[]", "{\"asked_ms\":5}", &"[".repeat(1_000_000), &" ".repeat(17_000_000)] {
        fs::write(station.dir.path().join(FILE), text).expect("written");
        station.restart();
        assert_eq!(station.states(M40).await, [(State::Later, None); 2], "{:.20}", text);
        assert_eq!(station.asked(), (0, 0));
    }
    station.pass(15 * MINUTE);
    assert_eq!(station.states(M40).await, [(State::Good, Some(0)); 2]);
}

#[tokio::test]
async fn the_file_is_checked_and_a_time_to_come_is_now() {
    let mut station = Station::start();
    station.lists(M40).await;
    let mut file = station.file();
    let far = START + 1000 * DAY;
    file["asked_ms"] = json!({ "receiverbook": far, "linkfanel": far });
    file["lists"][0]["at_ms"] = json!(far);
    for list in [0, 1] {
        // Somebody put another address there. Its id would be that of the right one.
        let mut other = file["lists"][list]["entries"][0].clone();
        other["place"]["host"] = json!("127.0.0.1");
        file["lists"][list]["entries"].as_array_mut().expect("entries").push(other);
    }
    let mut unknown = file["lists"][0].clone();
    unknown["band"] = json!("40m&type=kiwisdr");
    file["lists"].as_array_mut().expect("lists").push(unknown);
    fs::write(station.dir.path().join(FILE), file.to_string()).expect("written");
    station.restart();
    let shown = station.lists(M40).await;
    assert_eq!(shown.entries.len(), 2);
    assert!(shown.lists.iter().all(|l| l.state == State::Good && l.at_ms.is_some_and(|at| at <= START)));
    station.pass(DAY);
    assert_eq!(station.states(M40).await, [(State::Good, Some(0)); 2], "asked again in time");
}

#[tokio::test]
async fn the_file_has_a_largest_size() {
    let station = Station::start();
    let name = "\u{1f4fb}".repeat(60);
    let site = |n: usize| {
        let url = format!("http://{}.r{n}.receiver.example/", "a-long-name".repeat(5));
        let receiver = json!({ "label": name, "type": "OpenWebRX", "version": "1.2.134", "url": url });
        json!({ "label": "", "location": { "coordinates": [-84.3, 40.1] }, "receivers": [receiver] })
    };
    let all: Vec<_> = (0..reading::MOST).map(site).collect();
    station.book_says(Ok(format!("var receivers = {}", json!(all))));
    for middle in [1.9, 3.75, 5.3, 7.1, 10.12, 14.2, 18.1, 21.2, 24.9, 28.5].map(|mhz| mhz * 1e6) {
        assert_eq!(station.lists((middle - 1000.0, middle + 1000.0)).await.lists[0].state, State::Good);
        station.pass(15 * MINUTE);
    }
    let size = fs::metadata(station.dir.path().join(FILE)).expect("a file").len();
    assert!((6_000_000..=8_000_000).contains(&size), "{size}");
    let file = station.file();
    let bands: Vec<_> =
        file["lists"].as_array().expect("lists").iter().filter_map(|list| list["band"].as_str()).collect();
    assert!(bands.ends_with(&["12m", "10m"]) && !bands.contains(&"160m"), "the oldest went first: {bands:?}");
}

/// A computer without a clock of its own starts in the past and is put right a minute later, or
/// its clock is wrong for a moment. No time passes by that.
#[tokio::test]
async fn setting_the_clock_makes_nobody_asked_sooner() {
    for days in [[2, 0], [-1, 1], [-60, 60], [60, -60], [-60, 90]] {
        let mut station = Station::start();
        station.book_says(Err(Trouble::NotNow(429, Some(Duration::from_secs(20 * DAY / 1000)))));
        station.kiwis_say(Err(no_answer()));
        station.lists(M40).await;
        assert_eq!(station.asked(), (1, 1));
        for days in days {
            station.set_clock(days);
            station.pass(1000);
            station.lists(M40).await;
            assert_eq!(station.asked(), (0, 0), "{days} days");
        }
        // Nor is it forgotten what the site said, if the server starts again after that.
        station.set_clock(-days[0] - days[1]);
        station.restart();
        station.pass(19 * DAY);
        station.lists(M40).await;
        assert_eq!(station.asked(), (0, 1), "{days:?}");
        station.pass(DAY);
        station.lists(M40).await;
        assert_eq!(station.asked(), (1, 1), "{days:?}");
    }
}

#[tokio::test]
async fn a_site_on_the_list_never_use_is_not_asked() {
    for never in ["receiverbook.de", ADDRESS] {
        let station = Station::start();
        station.never.set(station.dir.path(), &[never]);
        let kiwis = if never == ADDRESS { State::Never } else { State::Good };
        let lists = station.lists(M40).await.lists;
        assert_eq!([lists[0].state, lists[1].state], [State::Never, kiwis], "{never}");
        assert_eq!(station.asked().0, 0);
        if never != ADDRESS {
            // By its name it isn't even looked up, so nothing is noted as asked.
            assert_eq!(station.lists(M80).await.lists[0].state, State::Never);
            assert!(station.file()["asked_ms"].get("receiverbook").is_none());
        }
    }
    // What it said before is still there, with its age.
    let station = Station::start();
    station.lists(M40).await;
    station.never.set(station.dir.path(), &["linkfanel.net", "receiverbook.de"]);
    station.pass(DAY);
    assert_eq!(station.states(M40).await, [(State::Never, Some(24 * 60)); 2]);
    assert_eq!(station.asked(), (1, 1));
}

#[tokio::test]
async fn it_is_told_why_no_list_came_and_when_to_ask_again() {
    let mut station = Station::start();
    station.book_says(Err(Trouble::NotNow(403, None)));
    station.kiwis_say(Err(no_answer()));
    let day = (Some("HTTP 403".to_string()), Some(START + DAY));
    let quarter = (Some("HTTP 502".to_string()), Some(START + 15 * MINUTE));
    let told = async |station: &Station, band| {
        let lists = station.lists(band).await.lists;
        [0, 1].map(|n| (lists[n].state, (lists[n].why.clone(), lists[n].again_ms)))
    };
    assert_eq!(told(&station, M40).await, [(State::Missing, day.clone()), (State::Missing, quarter.clone())]);
    station.pass(5 * MINUTE);
    assert_eq!(told(&station, M80).await, [(State::Later, day.clone()), (State::Later, quarter)], "for all bands");
    // What came of it isn't written down, and when to ask again is.
    station.restart();
    assert_eq!(told(&station, M40).await[0], (State::Later, (None, day.1)));

    // Asked for another band a moment ago, with success.
    let station = Station::start();
    station.lists(M40).await;
    let [book, kiwis] = told(&station, M80).await;
    assert_eq!(book, (State::Later, (None, Some(START + 15 * MINUTE))));
    assert_eq!(kiwis, (State::Good, (None, None)));

    // Whoever is never used by its address was noted as asked. Then that is why.
    let station = Station::start();
    station.never.set(station.dir.path(), &[ADDRESS]);
    assert_eq!(told(&station, M40).await[0], (State::Never, (None, None)));
    let [(state, (why, again_ms)), _] = told(&station, M40).await;
    assert_eq!((state, again_ms), (State::Later, Some(START + 15 * MINUTE)));
    assert_eq!(why.as_deref(), Some("Its address was on this station's list “Never use”"));
}
