use super::{
    made_up::{Channels, Do, Door, Plan, Site},
    *,
};
use crate::elsewhere::{
    Fail, Flaw,
    line::made_up::{Front, Shows},
    list::Kind,
};
use cq_proto::Mode;
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

const LSB: Tuning = Tuning { freq_hz: 7_200_000.0, mode: Mode::Lsb, low_hz: -2800.0, high_hz: -100.0 };

const QUICK: Limits = Limits {
    silence: Duration::from_secs(3),
    first: Duration::from_secs(3),
    settle: Duration::from_millis(150),
    muted: Duration::from_millis(200),
    stay: Duration::from_secs(60),
    status: Duration::from_secs(1),
};

struct Listener {
    remote: Option<Box<dyn Remote>>,
    events: UnboundedReceiver<Event>,
}

fn place(port: u16) -> Place {
    Place {
        id: "one".into(),
        name: "One".into(),
        kind: Kind::OpenWebRx,
        host: "receiver.example".into(),
        port,
        secure: false,
    }
}

fn listen_within(limits: Limits, port: u16, tuning: Tuning) -> Listener {
    listen_at(&place(port), limits, tuning)
}

fn listen_at(place: &Place, limits: Limits, tuning: Tuning) -> Listener {
    let (teller, events) = unbounded_channel();
    let remotes = OpenWebRx { reach: Reach::Here, limits };
    let tell = Box::new(move |event| drop(teller.send(event)));
    let remote = remotes.connect(&Handle::current(), place, tuning, tell);
    Listener { remote: Some(remote), events }
}

fn listen(site: &Site, tuning: Tuning) -> Listener {
    listen_within(QUICK, site.port, tuning)
}

impl Listener {
    async fn next(&mut self) -> Event {
        let next = timeout(Duration::from_secs(8), self.events.recv()).await;
        next.expect("in time").expect("no end without a last event")
    }

    async fn range(&mut self) -> Range {
        match self.next().await {
            Event::Range(range) => range,
            other => panic!("{other:?}"),
        }
    }

    /// The next this many samples, which have to follow each other.
    async fn sound(&mut self, count: usize) -> Vec<f32> {
        let mut all = Vec::new();
        while all.len() < count {
            match self.next().await {
                Event::Sound(sound) => all.extend(sound.samples),
                other => panic!("{other:?}"),
            }
        }
        all
    }

    /// What comes after the sound that is still on its way.
    async fn after_sound(&mut self) -> Event {
        loop {
            match self.next().await {
                Event::Sound(_) => {}
                other => return other,
            }
        }
    }

    async fn last(&mut self) -> Event {
        let last = loop {
            match self.next().await {
                Event::Range(_) | Event::Sound(_) | Event::Gap(_) => {}
                last => break last,
            }
        };
        let after = timeout(Duration::from_secs(3), self.events.recv()).await;
        assert_eq!(after.expect("it lets go"), None, "nothing after the last");
        last
    }

    fn tune(&self, number: u32, tuning: Tuning) {
        self.remote.as_ref().expect("still there").tune(number, tuning);
    }
}

async fn until(what: &str, is: impl Fn() -> bool) {
    for _ in 0..300 {
        if is() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

async fn open(plan: Plan) -> Site {
    Site::open(0, plan).await.expect("a port")
}

/// How strong this pitch is, 1.0 for a sine of full scale.
fn strength(samples: &[f32], hz: f64) -> f64 {
    let turn = std::f64::consts::TAU * hz / f64::from(RATE);
    let (mut re, mut im) = (0.0, 0.0);
    for (n, sample) in samples.iter().enumerate() {
        re += f64::from(*sample) * (turn * n as f64).cos();
        im += f64::from(*sample) * (turn * n as f64).sin();
    }
    2.0 * re.hypot(im) / samples.len() as f64
}

/// The last that was asked for.
fn params(site: &Site) -> Value {
    let said = site.said();
    let all = said.iter().filter_map(|text| serde_json::from_str::<Value>(text).ok());
    all.filter_map(|m| m.get("params").filter(|p| p.get("mod").is_some()).cloned()).next_back().expect("tuned")
}

#[tokio::test]
async fn a_normal_site_is_heard() {
    for (compression, cut) in [("adpcm", 256), ("adpcm", 7), ("none", 480), ("none", 333)] {
        let site = open(Plan { compression, cut, ..Plan::default() }).await;
        let mut listener = listen(&site, LSB);
        let range = listener.range().await;
        assert_eq!((range.low_hz, range.high_hz), (6_700_000.0, 7_700_000.0));
        assert_eq!(range.name, "Radio at 7200 kHz");
        let sound = listener.sound(12_000).await;
        let level = strength(&sound[2000..], 700.0);
        assert!((level - 0.3).abs() < 0.01, "{compression} {cut}: {level}");
        let said = site.said();
        assert_eq!(said[0], "SERVER DE CLIENT client=cqusdr type=receiver");
        let rates: Value = serde_json::from_str(&said[1]).expect("json");
        assert_eq!(
            (&rates["params"]["output_rate"], &rates["params"]["hd_output_rate"]),
            (&12_000.into(), &48_000.into())
        );
        assert_eq!((params(&site)["offset_freq"].as_i64(), params(&site)["mod"].as_str()), (Some(0), Some("lsb")));
        assert_eq!((said.len(), site.visits()), (4, 1));
    }
}

#[tokio::test]
async fn a_site_behind_https_is_heard_and_asked_if_its_certificate_is_good() {
    let site = open(Plan::default()).await;
    let good = || Shows::good_for("127.0.0.1");
    let secure = |front: &Front| Place { secure: true, ..place(front.port) };
    let front = Front::open(site.port, good()).await;
    let mut listener = listen_at(&secure(&front), QUICK, LSB);
    listener.range().await;
    let sound = listener.sound(12_000).await;
    assert!((strength(&sound[2000..], 700.0) - 0.3).abs() < 0.01);
    drop(listener);
    for (no_goodbye, times) in [(false, 1), (true, 2)] {
        let front = Front::open(site.port, Shows { no_goodbye, ..good() }).await;
        let asked = OpenWebRx::here().bands(&secure(&front), Box::new(|_| Ok(()))).await;
        assert_eq!((asked.map(|bands| bands.len()), site.asked()), (Ok(2), times));
    }

    let front = Front::open(site.port, Shows { years: (2001, 2002), ..good() }).await;
    let last = listen_at(&secure(&front), QUICK, LSB).last().await;
    assert_eq!(last, Event::Refused(Refusal::Certificate(Flaw::Expired)));
    // One that speaks no TLS at all.
    let last = listen_at(&Place { secure: true, ..place(site.port) }, QUICK, LSB).last().await;
    assert_eq!(last, Event::Refused(Refusal::Stranger));
    assert!(site.said().len() == 4, "nothing was said to either: {:?}", site.said());
}

/// The tone says what is tuned to, so sound of the wrong band can't pass for that of the right one.
fn telling() -> Plan {
    let voice = |n: u64, tuned: &made_up::Tuned| {
        let hz = 400.0 + (tuned.freq_hz / 1000.0).rem_euclid(1000.0);
        0.3 * (std::f64::consts::TAU * hz * n as f64 / 12_000.0).sin() as f32
    };
    Plan { voice: Arc::new(voice), compression: "none", ..Plan::default() }
}

#[tokio::test]
async fn tuning_goes_on_while_it_plays() {
    let site = open(telling()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    assert!(strength(&listener.sound(6000).await, 600.0) > 0.28);
    for (number, freq_hz) in [(1, 7_300_000.0), (2, 7_350_000.0)] {
        listener.tune(number, Tuning { freq_hz, mode: Mode::Sam, low_hz: -4000.0, high_hz: 4000.0 });
    }
    let mut new = Vec::new();
    while new.len() < 9000 {
        match listener.next().await {
            Event::Sound(sound) if sound.tuned == 2 => new.extend(sound.samples),
            Event::Sound(sound) => assert!(sound.tuned == 0 || new.is_empty()),
            other => panic!("{other:?}"),
        }
    }
    assert!(strength(&new[3000..], 750.0) > 0.28);
    assert_eq!((params(&site)["mod"].as_str(), params(&site)["low_cut"].as_i64()), (Some("sam"), Some(-4000)));
    listener.tune(3, Tuning { freq_hz: 3_800_000.0, ..LSB });
    assert!(matches!(listener.last().await, Event::Ended(End::OtherBand(range)) if range.low_hz == 6_700_000.0));
    until("it hung up", || site.here() == 0).await;
}

#[tokio::test]
async fn a_site_without_sam_uses_am() {
    let site = open(Plan { has_sam: false, ..Plan::default() }).await;
    let mut listener = listen(&site, Tuning { mode: Mode::Sam, low_hz: -4000.0, ..LSB });
    listener.range().await;
    listener.sound(100).await;
    assert_eq!(params(&site)["mod"], "am");
}

#[tokio::test]
async fn its_band_may_come_in_parts() {
    let site = open(Plan { in_parts: true, ..telling() }).await;
    let mut listener = listen(&site, LSB);
    assert_eq!(listener.range().await.name, "Radio at 7200 kHz");
    listener.sound(1000).await;
    // Halfway through, the old width around the new center would not hold us.
    site.order(Do::Band { center_hz: 7_900_000.0, rate_hz: 2_000_000.0 });
    let Event::Range(range) = listener.after_sound().await else { panic!("a band") };
    assert_eq!((range.low_hz, range.high_hz), (6_900_000.0, 8_900_000.0));
}

#[tokio::test]
async fn its_band_may_change_while_we_listen() {
    let site = open(telling()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(3000).await;
    site.order(Do::Band { center_hz: 7_000_000.0, rate_hz: 1_000_000.0 });
    let Event::Range(range) = listener.after_sound().await else { panic!("a band") };
    assert_eq!((range.high_hz, range.name.as_str()), (7_500_000.0, "Radio at 7000 kHz"));
    assert_eq!(listener.next().await, Event::Gap(None));
    // Never the sound of the old offset, which would be 7.0 MHz and so another tone.
    let sound = listener.sound(6000).await;
    assert!(strength(&sound, 600.0) > 0.28 && strength(&sound, 400.0) < 0.02);
    assert_eq!(params(&site)["offset_freq"], 200_000);

    // The same again changes nothing.
    let same = r#"{"type":"config","value":{"center_freq":7000000,"samp_rate":1000000.0}}"#;
    site.order(Do::Send(Message::text(same)));
    listener.sound(6000).await;

    site.order(Do::Band { center_hz: 14_200_000.0, rate_hz: 1_000_000.0 });
    let Event::Ended(End::OtherBand(range)) = listener.last().await else { panic!("another band") };
    assert_eq!((range.low_hz, range.name.as_str()), (13_700_000.0, "Radio at 14200 kHz"));
    until("it hung up", || site.here() == 0).await;
    assert_eq!(site.visits(), 1);
}

#[tokio::test]
async fn a_site_on_another_band_is_left_at_once() {
    let site = open(Plan { center_hz: 3_700_000.0, ..Plan::default() }).await;
    let mut listener = listen(&site, LSB);
    assert!(matches!(listener.next().await, Event::Ended(End::OtherBand(range)) if range.high_hz == 4_200_000.0));
    until("it hung up", || site.here() == 0).await;
    // It never asked for sound.
    assert_eq!(site.said().len(), 2);
}

#[tokio::test]
async fn its_compression_may_change() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(3000).await;
    for compression in ["none", "adpcm"] {
        site.order(Do::Compression(compression));
        assert_eq!(listener.after_sound().await, Event::Gap(None));
        let sound = listener.sound(8000).await;
        assert!((strength(&sound[2000..], 700.0) - 0.3).abs() < 0.01, "{compression}");
    }
    let odd = r#"{"type":"config","value":{"audio_compression":"opus"}}"#;
    site.order(Do::Send(Message::text(odd)));
    assert_eq!(listener.last().await, Event::Ended(End::Nonsense));
}

#[tokio::test]
async fn a_piece_left_out_is_a_gap() {
    let site = open(Plan { cut: 100, ..Plan::default() }).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(3000).await;
    // Cut off in a block, and another begins.
    site.order(Do::Send(Message::binary([&[2][..], &[7; 1500]].concat())));
    assert_eq!(listener.after_sound().await, Event::Gap(None));
    listener.sound(3000).await;
}

#[tokio::test]
async fn six_breaks_in_ten_seconds_end_it_and_four_do_not() {
    let site = open(Plan { cut: 100, ..Plan::default() }).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(3000).await;
    let junk = || site.order(Do::Send(Message::binary([&[2][..], &[7; 1500]].concat())));
    for _ in 0..4 {
        junk();
        assert_eq!(listener.after_sound().await, Event::Gap(None));
        listener.sound(3000).await;
    }
    junk();
    assert_eq!(listener.after_sound().await, Event::Gap(None));
    listener.sound(3000).await;
    junk();
    assert_eq!(listener.last().await, Event::Ended(End::Nonsense));
}

#[tokio::test]
async fn new_bands_and_packings_are_no_breaks() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(1000).await;
    for n in 1..=14 {
        if n > 7 {
            site.order(Do::Compression("none"));
            site.order(Do::Compression("adpcm"));
            assert_eq!(listener.after_sound().await, Event::Gap(None));
        } else {
            site.order(Do::Band { center_hz: 7_200_000.0 + f64::from(n), rate_hz: 1_000_000.0 });
            assert!(matches!(listener.after_sound().await, Event::Range(_)));
            assert_eq!(listener.next().await, Event::Gap(None));
        }
        listener.sound(1000).await;
    }
}

#[tokio::test]
async fn sound_of_two_channels_is_left_soon() {
    for (compression, channels) in
        [("none", Channels::ByTurns), ("adpcm", Channels::ByTurns), ("adpcm", Channels::TwoHeads)]
    {
        let site = open(Plan { compression, channels, ..Plan::default() }).await;
        let mut listener = listen(&site, LSB);
        let began = Instant::now();
        assert_eq!(listener.last().await, Event::Ended(End::Nonsense), "{compression} {channels:?}");
        // `last` waits for nothing after it, and the band takes a moment.
        assert!(began.elapsed() < Duration::from_secs(6), "{compression} {channels:?}: {:?}", began.elapsed());
    }
}

#[tokio::test]
async fn noise_as_loud_as_can_be_is_no_sound() {
    let tone = |loud: f32| -> made_up::Voice {
        Arc::new(move |n, _| {
            (loud * (std::f64::consts::TAU * 700.0 * n as f64 / 12_000.0).sin() as f32).clamp(-1.0, 1.0)
        })
    };
    // An eighth of it is cut off, as with a strong voice.
    let site = open(Plan { voice: tone(1.02), compression: "none", ..Plan::default() }).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(LOUD_FOR + 6000).await;
    // And half of it.
    let site = open(Plan { voice: tone(1.42), compression: "none", ..Plan::default() }).await;
    let mut listener = listen(&site, LSB);
    assert_eq!(listener.last().await, Event::Ended(End::Nonsense));
}

#[tokio::test]
async fn ways_to_be_turned_away() {
    let full = || "Too many users".to_owned();
    for (door, want) in [
        (Door::Full(full()), Refusal::Backoff(full())),
        (Door::FullAfterBand(full()), Refusal::Backoff(full())),
        (Door::Status(404), Refusal::Shut(404)),
        (Door::Status(403), Refusal::Shut(403)),
        (Door::Status(302), Refusal::Redirect(302)),
        (Door::Status(503), Refusal::Unreachable(Fail::Http(503))),
        (Door::Status(200), Refusal::Stranger),
        (Door::HangsUp, Refusal::HungUp),
        (Door::HangsUpAfterGreeting, Refusal::HungUp),
        (Door::Stranger, Refusal::Stranger),
    ] {
        let site = open(Plan { door: door.clone(), ..Plan::default() }).await;
        let mut listener = listen(&site, LSB);
        assert_eq!(listener.last().await, Event::Refused(want), "{door:?}");
        assert_eq!(site.visits(), 1, "{door:?}: never a second time");
    }
}

#[tokio::test]
async fn being_sent_away_later_is_no_lost_line() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(1000).await;
    site.order(Do::Backoff("Time is up".into()));
    assert_eq!(listener.last().await, Event::Ended(End::TimeUp(Limit::Sent("Time is up".into()))));

    // It leaves before a site that says how long anyone may stay would send it away.
    let site = open(Plan { session_timeout: Some(2.0), ..Plan::default() }).await;
    let began = Instant::now();
    let mut listener = listen(&site, LSB);
    assert_eq!(listener.last().await, Event::Ended(End::TimeUp(Limit::Site(Duration::from_secs(2)))));
    assert!(began.elapsed() < Duration::from_millis(3000), "{:?}", began.elapsed());

    let site = open(Plan::default()).await;
    let mut listener = listen_within(Limits { stay: Duration::from_secs(1), ..QUICK }, site.port, LSB);
    assert_eq!(listener.last().await, Event::Ended(End::TimeUp(Limit::Ours(Duration::from_secs(1)))));
}

#[tokio::test]
async fn nobody_there_and_an_address_that_may_not_be() {
    let port = open(Plan::default()).await.port;
    // The port is free again once its site is gone.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(listen_within(QUICK, port, LSB).last().await, Event::Refused(Refusal::Unreachable(Fail::Refused)));

    // The real one, with an address of the owner's network. Nothing is looked up or sent.
    let site = open(Plan::default()).await;
    let (teller, mut events) = unbounded_channel();
    let bad = Place { host: "127.0.0.1".into(), ..place(site.port) };
    let _remote =
        OpenWebRx::remotes().connect(&Handle::current(), &bad, LSB, Box::new(move |event| drop(teller.send(event))));
    assert!(matches!(events.recv().await, Some(Event::Refused(Refusal::Address(_)))));
    assert_eq!(site.visits(), 0);
}

#[tokio::test]
async fn a_lost_line_and_kinds_of_silence() {
    for (order, want) in [
        (Do::Break, End::Lost),
        (Do::Close, End::HungUp),
        (Do::Nothing, End::Lost),
        (Do::NoSound, End::Silent(QUICK.silence)),
    ] {
        let site = open(Plan::default()).await;
        let mut listener = listen(&site, LSB);
        listener.range().await;
        listener.sound(1000).await;
        site.order(order.clone());
        assert_eq!(listener.last().await, Event::Ended(want), "{order:?}");
        assert_eq!(site.visits(), 1);
    }
    // Before any sound it may be a refusal.
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    site.order(Do::Break);
    let last = listener.last().await;
    assert!(matches!(last, Event::Refused(Refusal::HungUp) | Event::Ended(End::Lost)), "{last:?}");
}

#[tokio::test]
async fn dropping_it_hangs_up_and_nothing_is_told_any_more() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(1000).await;
    assert_eq!(site.here(), 1);
    drop(listener.remote.take());
    let began = Instant::now();
    until("it hung up", || site.here() == 0).await;
    assert!(began.elapsed() < Duration::from_millis(500));
    while let Some(event) = listener.events.recv().await {
        assert!(matches!(event, Event::Sound(_)), "{event:?}");
    }

    // Also while it still knocks.
    let site = open(Plan { door: Door::SaysNothing, ..Plan::default() }).await;
    let mut listener = listen(&site, LSB);
    until("it came", || site.here() == 1).await;
    drop(listener.remote.take());
    until("it hung up", || site.here() == 0).await;
    assert_eq!(listener.events.recv().await, None);
}

#[tokio::test]
async fn a_normal_waterfall_is_no_flood() {
    // 16,384 points of 4 bytes, four times as fine as is usual and not compressed.
    let site = open(Plan { row: 65_536, ..Plan::default() }).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    let sound = listener.sound(6 * 12_000).await;
    assert!((strength(&sound[2000..], 700.0) - 0.3).abs() < 0.01);
}

#[tokio::test]
async fn far_too_much_ends_it() {
    let zeros = |count: usize| [&[2][..], &vec![0; count]].concat();
    let many = |message: Message, count: usize| vec![Do::Send(message); count];
    // In the middle of a message that never ends, there are pieces of nothing.
    let endless = [&[0x02, 0x00][..], &[0x00, 0x00].repeat(20_000)].concat();
    for (what, orders) in [
        ("waterfall", many(Message::binary(vec![1; 900_000]), 12)),
        ("small messages", many(Message::binary(vec![1]), 900).into_iter().cycle().take(9000).collect()),
        ("a huge message", many(Message::binary(vec![1; LARGEST_MESSAGE + 1]), 1)),
        ("sound of a minute", many(Message::binary(zeros(720_000)), 3)),
    ] {
        let site = open(Plan { compression: "none", ..Plan::default() }).await;
        let mut listener = listen(&site, LSB);
        listener.range().await;
        listener.sound(500).await;
        for some in orders.chunks(500) {
            some.iter().cloned().for_each(|order| site.order(order));
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        assert_eq!(listener.last().await, Event::Ended(End::Nonsense), "{what}");
    }
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(500).await;
    site.order(Do::Raw(endless));
    assert_eq!(listener.last().await, Event::Ended(End::Nonsense));
}

#[tokio::test]
async fn nonsense_never_hurts() {
    let text = |text: &str| Do::Send(Message::text(text));
    // One odd message is no reason to leave: some sites write numbers that JSON doesn't have.
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    for odd in [
        r#"{"type":"smeter","value":-Infinity}"#,
        "",
        "[[[[",
        r#"{"type":"config","value":7}"#,
        r#"{"type":"config","value":{"center_freq":[]}}"#,
        r#"{"type":"receiver_details","value":{"session_timeout":-5}}"#,
        r#"{"type":"receiver_details","value":{"session_timeout":1e300}}"#,
        r#"{"type":"something new","value":{}}"#,
        "CLIENT DE SERVER server=openwebrx",
    ] {
        site.order(text(odd));
    }
    site.order(Do::Send(Message::binary(vec![])));
    site.order(Do::Send(Message::binary(vec![2])));
    site.order(Do::Send(Message::binary(vec![99, 1, 2])));
    listener.sound(12_000).await;
    // Nothing else is.
    (0..200).for_each(|_| site.order(text("what?")));
    assert_eq!(listener.last().await, Event::Ended(End::Nonsense));

    for config in [
        r#"{"center_freq":-1e300,"samp_rate":1e300}"#,
        r#"{"center_freq":7200000,"samp_rate":0}"#,
        r#"{"center_freq":7200000,"samp_rate":-1000000}"#,
    ] {
        let site = open(Plan::default()).await;
        let mut listener = listen(&site, LSB);
        listener.range().await;
        listener.sound(500).await;
        site.order(text(&format!(r#"{{"type":"config","value":{config}}}"#)));
        assert_eq!(listener.last().await, Event::Ended(End::Nonsense), "{config}");
    }
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(500).await;
    // A frame of a kind that doesn't exist.
    site.order(Do::Raw(vec![0xff; 64]));
    assert_eq!(listener.last().await, Event::Ended(End::Nonsense));
}

#[tokio::test]
async fn a_site_can_not_keep_us_waiting_with_ever_new_bands() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    let bands = async {
        for n in 0..200 {
            site.order(Do::Band { center_hz: 7_200_000.0 + f64::from(n), rate_hz: 1_000_000.0 });
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let heard = async {
        let mut ranges = 0;
        while ranges < 5 {
            ranges += usize::from(matches!(listener.next().await, Event::Range(_)));
        }
    };
    tokio::select! {
        () = heard => {}
        () = bands => panic!("it never said where it is"),
    }
}

#[tokio::test]
async fn a_panic_is_the_end_of_one_connection_only() {
    let site = open(Plan::default()).await;
    let (teller, mut events) = unbounded_channel();
    let remotes = OpenWebRx { reach: Reach::Here, limits: QUICK };
    let tell = Box::new(move |event| {
        let first = matches!(event, Event::Range(_));
        let _ = teller.send(event);
        assert!(!first, "made to fail by a test");
    });
    let _remote = remotes.connect(&Handle::current(), &place(site.port), LSB, tell);
    assert!(matches!(events.recv().await, Some(Event::Range(_))));
    assert_eq!(events.recv().await, Some(Event::Ended(End::Nonsense)));
    assert_eq!(events.recv().await, None);
    until("it hung up", || site.here() == 0).await;
}

/// Everything that can happen, and then every word that was sent.
#[tokio::test]
async fn it_never_moves_the_radio_there() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.sound(1000).await;
    for (number, mode) in [(1, Mode::Usb), (2, Mode::Am), (3, Mode::Sam)] {
        listener.tune(number, Tuning { freq_hz: 7_100_000.0, mode, low_hz: -3000.0, high_hz: 3000.0 });
        listener.sound(4000).await;
    }
    site.order(Do::Band { center_hz: 7_000_000.0, rate_hz: 1_000_000.0 });
    assert!(matches!(listener.after_sound().await, Event::Range(_)));
    assert_eq!(listener.next().await, Event::Gap(None));
    listener.sound(1000).await;
    site.order(Do::Band { center_hz: 14_000_000.0, rate_hz: 1_000_000.0 });
    assert!(matches!(listener.last().await, Event::Ended(End::OtherBand(_))));
    site.change(|plan| plan.center_hz = 7_200_000.0);
    let mut listener = listen(&site, LSB);
    listener.range().await;
    listener.tune(1, Tuning { freq_hz: 14_200_000.0, ..LSB });
    assert!(matches!(listener.last().await, Event::Ended(End::OtherBand(_))));

    assert_eq!(site.moves(), Vec::<String>::new());
    let said = site.said();
    assert!(said.len() >= 10, "{said:?}");
    for text in said.iter().filter(|text| *text != "SERVER DE CLIENT client=cqusdr type=receiver") {
        let message: Value = serde_json::from_str(text).expect("json");
        let message = message.as_object().expect("an object");
        assert!(["connectionproperties", "dspcontrol"].contains(&message["type"].as_str().expect("a type")), "{text}");
        assert!(message.keys().all(|key| ["type", "action", "params"].contains(&key.as_str())), "{text}");
        let known = ["output_rate", "hd_output_rate", "offset_freq", "mod", "low_cut", "high_cut", "squelch_level"];
        let params = message.get("params").and_then(Value::as_object);
        assert!(params.is_none_or(|p| p.keys().all(|key| known.contains(&key.as_str()))), "{text}");
    }
}

/// Its radio goes from band to band, and there is never any sound.
#[tokio::test]
async fn one_that_only_changes_bands_is_not_waited_for() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site, LSB);
    listener.range().await;
    site.order(Do::NoSound);
    let began = Instant::now();
    let mut ranges = 0;
    while began.elapsed() < 4 * QUICK.first {
        for center_hz in [7_150_000.0, 7_250_000.0] {
            site.order(Do::Band { center_hz, rate_hz: 1e6 });
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        while let Ok(event) = listener.events.try_recv() {
            ranges += u32::from(matches!(event, Event::Range(_)));
            if matches!(event, Event::Ended(End::Silent(_))) {
                return;
            }
        }
    }
    panic!(
        "no sound for {:?}, limit {:?}, {ranges} bands, still connected: {}",
        began.elapsed(),
        QUICK.first,
        site.here()
    );
}
