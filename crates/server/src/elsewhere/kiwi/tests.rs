use super::{
    made_up::{AFRESH, COMPRESSED, Do, Door, Plan, Site, Tuned},
    *,
};
use crate::elsewhere::{Fail, line::made_up::padded, list::Kind};
use cq_proto::Mode;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

const LSB: Tuning = Tuning { freq_hz: 7_200_000.0, mode: Mode::Lsb, low_hz: -2800.0, high_hz: -100.0 };

const QUICK: Limits =
    Limits { silence: Duration::from_secs(2), first: Duration::from_secs(3), stay: Duration::from_secs(60) };

struct Listener {
    remote: Option<Box<dyn Remote>>,
    events: UnboundedReceiver<Event>,
}

fn place(port: u16) -> Place {
    let (id, name, host) = ("one".into(), "One".into(), "receiver.example".into());
    Place { id, name, kind: Kind::KiwiSdr, host, port, secure: false }
}

fn listen_claiming(limits: Limits, port: u16, tuning: Tuning, claim: Claim) -> Listener {
    let (teller, events) = unbounded_channel();
    let remotes = KiwiSdr { reach: Reach::Here, limits };
    let tell = Box::new(move |event| drop(teller.send(event)));
    let remote = remotes.connect_claiming(&Handle::current(), &place(port), tuning, claim, tell);
    Listener { remote: Some(remote), events }
}

fn listen_within(limits: Limits, port: u16, tuning: Tuning) -> Listener {
    listen_claiming(limits, port, tuning, Box::new(|_| Ok(())))
}

fn listen(site: &Site) -> Listener {
    listen_within(QUICK, site.port, LSB)
}

impl Listener {
    async fn next(&mut self) -> Event {
        let next = timeout(Duration::from_secs(8), self.events.recv()).await;
        next.expect("in time").expect("no end without a last event")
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

    /// Let in, and the first sound was here.
    async fn begins(&mut self) {
        assert_eq!(self.next().await, Event::Range(Range { low_hz: 10e3, high_hz: 30e6, name: String::new() }));
        self.sound(500).await;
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

fn at_the_door(door: Door) -> Plan {
    Plan { door, ..Plan::default() }
}

fn text(text: &str) -> Do {
    Do::Send(Message::text(text))
}

/// A frame of sound with this number and these flags.
fn frame(number: u32, flags: u8, bytes: usize) -> Do {
    Do::Send(Message::binary([&b"SND"[..], &[flags], &number.to_le_bytes(), &[0, 0], &vec![0; bytes]].concat()))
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

/// The tone says what is tuned to.
fn telling() -> Plan {
    let voice = |time: f64, tuned: &Tuned| {
        let hz = 400.0 + (tuned.freq_hz / 1000.0).rem_euclid(1000.0);
        0.3 * (std::f64::consts::TAU * hz * time).sin() as f32
    };
    Plan { voice: Arc::new(voice), ..Plan::default() }
}

#[tokio::test]
async fn sound_has_the_right_pitch_whatever_the_rate_and_order_of_bytes() {
    for (audio_rate, rate, little) in [(12_000.0, 12_001.3, false), (20_250.0, 20_250.0, true)] {
        let site = open(Plan { little, ..Plan::at(audio_rate, rate) }).await;
        let mut listener = listen(&site);
        listener.begins().await;
        let sound = listener.sound(24_000).await;
        let level = strength(&sound[..24_000], 700.0);
        // Two seconds tell pitches apart that are half a hertz from each other.
        assert!((level - 0.3).abs() < 0.01, "{rate}: {level}");
        assert!(strength(&sound[..24_000], 700.5) < 0.05, "{rate}");
    }
}

#[tokio::test]
async fn all_that_is_said_in_a_whole_visit() {
    let site = open(telling()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    assert!(strength(&listener.sound(6000).await, 600.0) > 0.28);
    let next = [
        (1, Tuning { freq_hz: 7_300_000.0, mode: Mode::Sam, low_hz: -4000.0, high_hz: 4000.0 }),
        (2, Tuning { freq_hz: 14_250_123.0, mode: Mode::Usb, low_hz: 99.6, high_hz: 2800.4 }),
    ];
    for (number, tuning) in next {
        listener.tune(number, tuning);
        let mut new = Vec::new();
        while new.len() < 9000 {
            match listener.next().await {
                Event::Sound(sound) if sound.tuned == number => new.extend(sound.samples),
                Event::Sound(sound) => assert!(sound.tuned == number - 1 && new.is_empty()),
                other => panic!("{other:?}"),
            }
        }
        let pitch = 400.0 + (tuning.freq_hz / 1000.0).rem_euclid(1000.0);
        assert!(strength(&new[3000..], pitch) > 0.28, "{number}");
    }
    drop(listener);
    until("it hung up", || site.here() == 0).await;

    let said = site.said();
    let (alive, said): (Vec<_>, Vec<_>) = said.iter().partition(|text| *text == "SET keepalive");
    assert_eq!(
        said,
        [
            "SET auth t=kiwi p=",
            "SET AR OK in=12000 out=44100",
            "SET ident_user=cqusdr",
            "SET compression=0",
            "SET agc=1 hang=0 thresh=-100 slope=6 decay=1000 manGain=50",
            "SET mod=lsb low_cut=-2800 high_cut=-100 freq=7200.000",
            "SET mod=sam low_cut=-4000 high_cut=4000 freq=7300.000",
            "SET mod=usb low_cut=100 high_cut=2800 freq=14250.123",
        ]
    );
    assert!(!alive.is_empty());
    let paths = site.paths();
    let number = paths[0].strip_prefix('/').and_then(|p| p.strip_suffix("/SND")).expect("the path of a program");
    assert!(now_ms() / 1000 - number.parse::<u64>().expect("seconds") < 60);
    assert_eq!((paths.len(), site.visits()), (1, 1));
}

#[tokio::test]
async fn it_says_every_second_that_it_is_there() {
    // Also while it waits for a site that takes its time.
    for plan in [Plan::default(), Plan { greeting: vec!["MSG badp=0".into()], ..Plan::default() }] {
        let site = open(Plan { patience: Duration::from_millis(1500), ..plan }).await;
        let _listener = listen_within(LIMITS, site.port, LSB);
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert_eq!(site.here(), 1);
        let alive = site.said().iter().filter(|text| *text == "SET keepalive").count();
        assert!((3..=4).contains(&alive), "{alive}");
    }
}

#[tokio::test]
async fn nothing_is_sent_before_the_claim_allows_it() {
    let site = open(Plan::default()).await;
    let (allow, allowed) = std::sync::mpsc::channel::<()>();
    let claim: Claim = Box::new(move |_| allowed.recv().map_err(|_| Refusal::InUse));
    let mut listener = listen_claiming(QUICK, site.port, LSB, claim);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(site.visits(), 0);
    allow.send(()).expect("it waits");
    listener.begins().await;

    let site = open(Plan::default()).await;
    let mut listener = listen_claiming(QUICK, site.port, LSB, Box::new(|_| Err(Refusal::InUse)));
    assert_eq!(listener.last().await, Event::Refused(Refusal::InUse));
    assert_eq!(site.visits(), 0);
}

#[tokio::test]
async fn what_it_says_before_the_first_sound_and_after_it() {
    let full = || Refusal::Backoff(String::new());
    for (words, before, after) in [
        ("too_busy=8", full(), End::NoPlace),
        ("exclusive_use", full(), End::NoPlace),
        ("badp=5", Refusal::SameAddress, End::HungUp),
        ("badp=1", Refusal::Password, End::HungUp),
        // What we don't know is no password, and is told as it came.
        ("badp=6", Refusal::Code("badp=6".into()), End::HungUp),
        ("badp=x", Refusal::Code("badp=x".into()), End::HungUp),
        ("badp", Refusal::Code("badp=".into()), End::HungUp),
        ("password_timeout", Refusal::Password, End::HungUp),
        ("reason_disabled=Back%20at%2010 down=0", Refusal::Off("Back at 10".into()), End::HungUp),
        ("down=1", Refusal::Off(String::new()), End::HungUp),
        ("wb_only", Refusal::Off(String::new()), End::HungUp),
        ("redirect=http%3a%2f%2f127.0.0.1%3a1", Refusal::Redirect(0), End::HungUp),
        ("ip_limit=60,192.0.2.1", Refusal::DayUsed, End::DayUsed),
        ("inactivity_timeout=30", full(), End::TimeUp(Limit::Site(Duration::from_secs(1800)))),
        ("inactivity_timeout=x", full(), End::TimeUp(Limit::Sent(String::new()))),
    ] {
        let words = format!("MSG a=1 {words}");
        // The second hangs up while we still say what we want to hear.
        for door in [Door::Says(words.clone()), Door::SaysAndDrops(words.clone())] {
            let site = open(at_the_door(door)).await;
            assert_eq!(listen(&site).last().await, Event::Refused(before.clone()), "{words}");
            assert_eq!(site.visits(), 1, "{words}: never a second time");
        }
        let site = open(Plan::default()).await;
        let mut listener = listen(&site);
        listener.begins().await;
        site.order(text(&words));
        assert_eq!(listener.last().await, Event::Ended(after), "{words}");
        until("it hung up", || site.here() == 0).await;
    }
}

#[tokio::test]
async fn other_ways_to_be_turned_away() {
    for (door, want) in [
        (Door::Status(404), Refusal::Shut(404)),
        (Door::Status(302), Refusal::Redirect(302)),
        (Door::Status(503), Refusal::Unreachable(Fail::Http(503))),
        (Door::Status(200), Refusal::Stranger),
        (Door::HangsUp, Refusal::HungUp),
        (Door::HangsUpAfterGreeting, Refusal::HungUp),
        (Door::Stranger, Refusal::Stranger),
    ] {
        let site = open(at_the_door(door.clone())).await;
        assert_eq!(listen(&site).last().await, Event::Refused(want), "{door:?}");
        assert_eq!(site.visits(), 1, "{door:?}: never a second time");
    }
}

#[tokio::test]
async fn rates_that_can_not_be() {
    for bad in ["10999", "21000.1", "NaN", "inf", "-12000", "x", ""] {
        for name in ["audio_rate", "sample_rate"] {
            let site = open(Plan { greeting: vec![format!("MSG {name}={bad}")], ..Plan::default() }).await;
            assert_eq!(listen(&site).last().await, Event::Refused(Refusal::Stranger), "{name}={bad}");
            let site = open(Plan::default()).await;
            let mut listener = listen(&site);
            listener.begins().await;
            site.order(text(&format!("MSG {name}={bad}")));
            assert_eq!(listener.last().await, Event::Ended(End::Nonsense), "{name}={bad}");
        }
    }
}

#[tokio::test]
async fn it_asks_as_soon_as_it_knows_the_rate_by_name() {
    let site = open(Plan { greeting: vec!["MSG sample_rate=12001.3".into()], ..Plan::default() }).await;
    let mut listener = listen(&site);
    until("it came", || !site.said().is_empty()).await;
    // A new tuning meanwhile goes with the rest, once.
    listener.tune(1, Tuning { freq_hz: 7_100_000.0, ..LSB });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(site.said(), ["SET auth t=kiwi p="]);
    // Sound that nobody asked for yet, in whatever form, is passed over.
    site.order(frame(0, 0, 1024));
    site.order(frame(1, COMPRESSED, 1024));
    site.order(text("MSG audio_rate=12000"));
    assert!(matches!(listener.next().await, Event::Range(_)));
    assert!(matches!(listener.next().await, Event::Sound(sound) if sound.tuned == 1));
    let tunings: Vec<_> = site.said().into_iter().filter(|text| text.starts_with("SET mod=")).collect();
    assert_eq!(tunings, ["SET mod=lsb low_cut=-2800 high_cut=-100 freq=7100.000"]);
}

#[tokio::test]
async fn the_measured_rate_may_come_after_our_answer_or_never() {
    let greeting = vec!["MSG badp=0".into(), "MSG audio_init=0 audio_rate=12000".into()];
    let site = open(Plan { greeting, ..Plan::default() }).await;
    let mut listener = listen(&site);
    listener.begins().await;
    assert!(site.said().iter().any(|text| text == "SET AR OK in=12000 out=44100"));
    listener.sound(6000).await;
    // 108 millionths are more than a correction.
    site.order(Do::Rate(12_001.3));
    assert_eq!(listener.after_sound().await, Event::Gap(None));
    listener.sound(6000).await;
}

#[tokio::test]
async fn a_new_rate_is_followed() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    // The same again changes nothing.
    site.order(text("MSG audio_rate=12000 sample_rate=12001.300000"));
    listener.sound(3000).await;
    site.order(Do::Rate(13_000.0));
    assert_eq!(listener.after_sound().await, Event::Gap(None));
    assert!((strength(&listener.sound(12_000).await[..12_000], 700.0) - 0.3).abs() < 0.01);
    // But not for ever.
    for n in 0..2 * MOST_RATES {
        site.order(text(&format!("MSG sample_rate={}", 12_000 + 100 * (n % 2))));
        site.order(frame(n, 0, 1024));
    }
    assert_eq!(listener.last().await, Event::Ended(End::Nonsense));
}

#[tokio::test]
async fn frames_left_out_repeated_and_begun_anew() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    site.order(Do::Skip(3));
    let Event::Gap(Some(gap)) = listener.after_sound().await else { panic!("a gap that is known") };
    // Three frames, and the 16 samples that the filter still had.
    let ms = gap.as_secs_f64() * 1000.0;
    assert!((ms - 1000.0 * (3.0 * 512.0 + 16.0) / 12_001.3).abs() < 0.2, "{ms}");
    listener.sound(3000).await;
    for order in [
        // 700 frames are 30 s less a little, 710 a little more.
        Do::Skip(710),
        // One again, and all of them.
        Do::Skip(u32::MAX),
        Do::Number(0),
        Do::Flags(AFRESH),
    ] {
        site.order(order.clone());
        assert_eq!(listener.after_sound().await, Event::Gap(None), "{order:?}");
        listener.sound(2000).await;
    }
    site.order(Do::Skip(700));
    assert!(matches!(listener.after_sound().await, Event::Gap(Some(gap)) if gap.as_secs() == 29));
    // The numbers begin again at 0 by themselves after the last.
    site.order(Do::Number(u32::MAX - 1));
    assert_eq!(listener.after_sound().await, Event::Gap(None));
    listener.sound(6000).await;
}

#[tokio::test]
async fn sound_in_another_form_than_asked_for() {
    for (flags, form) in [(COMPRESSED, "compressed"), (0x08, "two-channel")] {
        // Some may have been on its way when we asked, and is left out.
        let site = open(Plan { frame: 1 << 30, ..Plan::default() }).await;
        let mut listener = listen(&site);
        assert!(matches!(listener.next().await, Event::Range(_)));
        site.order(frame(0, flags, 1024));
        site.order(frame(1, 0, 1024));
        assert!(matches!(listener.next().await, Event::Sound(_)));
        site.order(frame(2, flags, 1024));
        site.order(frame(3, 0, 1024));
        assert!(matches!(listener.next().await, Event::Gap(Some(_))));
        assert!(matches!(listener.next().await, Event::Sound(_)));
        // If it goes on, that is said, also if there is little of it.
        (0..=MOST_UNASKED).for_each(|n| site.order(frame(n, flags, 1024)));
        assert_eq!(listener.last().await, Event::Ended(End::Unasked(form)));
    }
    let site = open(Plan { frame: 1 << 30, ..Plan::default() }).await;
    let mut listener = listen(&site);
    assert!(matches!(listener.next().await, Event::Range(_)));
    let talk = async {
        loop {
            site.order(frame(0, COMPRESSED, 1024));
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    };
    tokio::select! {
        last = listener.last() => assert_eq!(last, Event::Ended(End::Unasked("compressed"))),
        () = talk => {}
    }
}

#[tokio::test]
async fn frames_that_can_not_be_read() {
    let odd = [frame(0, 0, 0), frame(0, 0, 77), frame(0, 0, 8194), text(""), text("what?"), text("SND")];
    // Some are no reason to leave, and neither is what we don't know.
    let site = open(Plan::default()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    for order in odd.iter().cloned().chain([text("EXT x"), text("MSG"), text("MSG "), text("MSG =%%% new=1 x")]) {
        site.order(order);
    }
    (0..500).for_each(|_| site.order(text("W/F ")));
    listener.sound(12_000).await;
    // Too many are.
    odd.iter().cycle().take(100).for_each(|order| site.order(order.clone()));
    assert_eq!(listener.last().await, Event::Ended(End::Nonsense));
}

#[tokio::test]
async fn long_settings_are_no_reason_to_leave() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    site.order(text(&format!("MSG load_cfg={}", "%7b".repeat(50_000))));
    listener.sound(12_000).await;
}

#[tokio::test]
async fn far_too_much_ends_it() {
    // In the middle of a message that never ends, there are pieces of nothing.
    let endless = [&[0x02, 0x00][..], &[0x00, 0x00].repeat(20_000)].concat();
    for (what, orders) in [
        ("sound of a minute", vec![frame(0, AFRESH, 8192); 200]),
        ("small messages", vec![text("W/F "); 9000]),
        ("large messages", vec![text(&format!("MSG a={}", "x".repeat(200_000))); 12]),
        ("a huge message", vec![text(&format!("MSG a={}", "x".repeat(LARGEST_MESSAGE)))]),
        ("no websocket", vec![Do::Raw(vec![0xff; 64])]),
        ("an endless message", vec![Do::Raw(endless)]),
    ] {
        let site = open(Plan::default()).await;
        let mut listener = listen(&site);
        listener.begins().await;
        orders.into_iter().for_each(|order| site.order(order));
        assert_eq!(listener.last().await, Event::Ended(End::Nonsense), "{what}");
    }
}

#[tokio::test]
async fn a_stalled_line_may_catch_up() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    // 25 seconds at once.
    (0..586).for_each(|_| site.order(frame(0, AFRESH, 1024)));
    let mut count = 0;
    while count < 25 * 12_000 - 586 * 20 {
        match listener.next().await {
            Event::Sound(sound) => count += sound.samples.len(),
            Event::Gap(_) => {}
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test]
async fn a_lost_line_and_kinds_of_silence() {
    for (order, want) in [(Do::Break, End::Lost), (Do::Close, End::HungUp), (Do::Nothing, End::Lost)] {
        let site = open(Plan::default()).await;
        let mut listener = listen(&site);
        listener.begins().await;
        site.order(order.clone());
        assert_eq!(listener.last().await, Event::Ended(want), "{order:?}");
        assert_eq!(site.visits(), 1);
    }
    // It talks, but there is no sound, later or from the start.
    let site = open(Plan::default()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    site.order(Do::NoSound);
    let talk = async {
        loop {
            site.order(text("MSG a=1"));
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    };
    tokio::select! {
        last = listener.last() => assert_eq!(last, Event::Ended(End::Silent(QUICK.silence))),
        () = talk => {}
    }
    let site = open(Plan { greeting: vec!["MSG badp=0".into()], ..Plan::default() }).await;
    let mut listener = listen(&site);
    let talk = async {
        loop {
            site.order(text("MSG a=1"));
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    };
    tokio::select! {
        last = listener.last() => assert_eq!(last, Event::Refused(Refusal::NoRate(QUICK.first))),
        () = talk => {}
    }
    // It is we who hang up on one that falls silent, and what it left out is said.
    let both = "MSG audio_rate=12000 sample_rate=12001.3";
    for (greeting, want) in [("MSG badp=0", Refusal::NoRate(QUICK.silence)), (both, Refusal::Quiet(QUICK.silence))] {
        let site = open(Plan { greeting: vec![greeting.into()], frame: 1 << 30, ..Plan::default() }).await;
        assert_eq!(listen(&site).last().await, Event::Refused(want));
    }
    // One that never says a word may be anything.
    let site = open(Plan { greeting: Vec::new(), ..Plan::default() }).await;
    assert_eq!(listen(&site).last().await, Event::Refused(Refusal::Stranger));
}

#[tokio::test]
async fn nobody_stays_for_ever() {
    let site = open(Plan::default()).await;
    let stay = Duration::from_secs(1);
    let mut listener = listen_within(Limits { stay, ..QUICK }, site.port, LSB);
    assert_eq!(listener.last().await, Event::Ended(End::TimeUp(Limit::Ours(stay))));
    until("it hung up", || site.here() == 0).await;
}

#[tokio::test]
async fn beyond_what_it_hears() {
    // Nobody is asked for what no KiwiSDR has. A part of the filter outside is enough.
    for (freq_hz, mode) in [(50_100_000.0, Mode::Usb), (30_000_000.0, Mode::Usb), (11_000.0, Mode::Lsb)] {
        let site = open(Plan::default()).await;
        let (low_hz, high_hz) = if mode == Mode::Usb { (100.0, 2800.0) } else { (-2800.0, -100.0) };
        let mut listener = listen_within(QUICK, site.port, Tuning { freq_hz, mode, low_hz, high_hz });
        assert_eq!(listener.last().await, Event::Ended(End::OtherBand(hears())), "{freq_hz}");
        assert_eq!(site.visits(), 0);
    }
    let site = open(Plan::default()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    listener.tune(1, Tuning { freq_hz: 50_100_000.0, ..LSB });
    assert_eq!(listener.last().await, Event::Ended(End::OtherBand(hears())));
    until("it hung up", || site.here() == 0).await;
    assert_eq!(site.said().iter().filter(|text| text.starts_with("SET mod=")).count(), 1);
}

#[tokio::test]
async fn dropping_it_hangs_up_and_nothing_is_told_any_more() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    assert_eq!(site.here(), 1);
    drop(listener.remote.take());
    let began = Instant::now();
    until("it hung up", || site.here() == 0).await;
    assert!(began.elapsed() < Duration::from_secs(1));
    while let Some(event) = listener.events.recv().await {
        assert!(matches!(event, Event::Sound(_)), "{event:?}");
    }
    // Also while it still knocks.
    let site = open(at_the_door(Door::SaysNothing)).await;
    let mut listener = listen(&site);
    until("it came", || site.here() == 1).await;
    drop(listener.remote.take());
    until("it hung up", || site.here() == 0).await;
    assert_eq!(listener.events.recv().await, None);
}

#[tokio::test]
async fn the_real_one_goes_to_no_private_address_and_to_no_relay() {
    let site = open(Plan::default()).await;
    for host in ["127.0.0.1", "receiver.proxy.kiwisdr.com"] {
        let (teller, mut events) = unbounded_channel();
        let bad = Place { host: host.into(), ..place(site.port) };
        let tell = Box::new(move |event| drop(teller.send(event)));
        let _remote = KiwiSdr::remotes().connect(&Handle::current(), &bad, LSB, tell);
        assert!(matches!(events.recv().await, Some(Event::Refused(Refusal::Address(_)))), "{host}");
    }
    assert_eq!(site.visits(), 0);
}

#[tokio::test]
async fn a_panic_is_the_end_of_one_connection_only() {
    let site = open(Plan::default()).await;
    let (teller, mut events) = unbounded_channel();
    let remotes = KiwiSdr { reach: Reach::Here, limits: QUICK };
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

#[tokio::test]
async fn all_of_them_hear_the_same() {
    let bands = KiwiSdr::remotes().bands(&place(8073), Box::new(|_| panic!("nobody is asked"))).await;
    assert_eq!(bands, Ok(vec![(10e3, 30e6)]));
}

#[tokio::test(flavor = "multi_thread")]
async fn padding_in_tls_is_counted() {
    let (port, sent) = padded(|asked| {
        let key = asked.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key: ")).expect("a key");
        let accept = tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes());
        let words = format!("MSG a={}", "x".repeat(119));
        let message = [&[0x81, words.len() as u8][..], words.as_bytes()].concat();
        (format!("HTTP/1.1 101 Yes\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"), message)
    });
    let (teller, mut events) = unbounded_channel();
    let remotes = KiwiSdr { reach: Reach::Here, limits: LIMITS };
    let tell = Box::new(move |event| drop(teller.send(event)));
    let _remote = remotes.connect(&Handle::current(), &Place { secure: true, ..place(port) }, LSB, tell);
    let last = timeout(Duration::from_secs(8), events.recv()).await.expect("an end");
    assert_eq!(last, Some(Event::Ended(End::Nonsense)));
    // What lies in the buffers of the line is not much more.
    let sent = sent.load(std::sync::atomic::Ordering::Relaxed);
    assert!(sent < 3 * LINE.at_once + (12 << 20), "{} MB", sent >> 20);
}

/// Its clock is measured again now and then, by less than a millionth.
#[tokio::test]
async fn a_rate_may_be_measured_as_often_as_it_likes() {
    let site = open(Plan::default()).await;
    let mut listener = listen(&site);
    listener.begins().await;
    for n in 0..30 {
        site.order(text(&format!("MSG sample_rate={:.6}", 12_001.3 + 0.001 * f64::from(n % 7))));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    while let Ok(event) = listener.events.try_recv() {
        assert!(matches!(event, Event::Sound(_)), "{event:?}");
    }
}

/// Frames too short to make a sample of, each begun anew.
#[tokio::test]
async fn sound_that_never_comes_is_not_waited_for() {
    let site = open(Plan { frame: 1 << 30, ..Plan::default() }).await;
    let mut listener = listen(&site);
    assert!(matches!(listener.next().await, Event::Range(_)));
    let began = Instant::now();
    while began.elapsed() < 3 * QUICK.first {
        site.order(frame(0, AFRESH, 2));
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Ok(event) = listener.events.try_recv() {
            assert_eq!(event, Event::Ended(End::Silent(QUICK.first)));
            return;
        }
    }
    panic!("no sound for {:?}, limit {:?}, and still connected: {}", began.elapsed(), QUICK.first, site.here());
}
