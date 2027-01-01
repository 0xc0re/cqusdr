//! Two radios on at once: `a` has bands one, two and three; `b` has two and four.

use super::*;
use cq_server::{
    parts::{Opener, Radio, Wanted},
    radios::Device,
};
use std::sync::atomic::AtomicBool;

const THREE: f64 = 3_000_000.0;
const FOUR: f64 = 4_000_000.0;

fn band(id: &str, name: &str, center_hz: f64, more: &str) -> String {
    let (low, high) = (center_hz - 50_000.0, center_hz + 50_000.0);
    format!(
        "[[radios.bands]]\nid = \"{id}\"\nname = \"Band {name}\"\nlow_hz = {low:.1}\nhigh_hz = {high:.1}\n\
         center_hz = {center_hz:.1}\nrate = {RATE}\nsegments = [[{low:.1}, \"All\"]]\n{more}\n"
    )
}

fn radio(id: &str, more: &str, bands: &[String]) -> String {
    format!("[[radios]]\nid = \"{id}\"\nname = \"Radio {id}\"\nkind = \"other\"\non = true\n{more}\n{}", bands.concat())
}

struct Two {
    server: Server,
    a: Arc<SimRadio>,
    b: Arc<SimRadio>,
}

impl Two {
    async fn start() -> Self {
        Self::start_with(SETTINGS, "", "").await
    }

    /// With more in the settings of radio `a`, and of band four.
    async fn start_with(settings: &str, a_more: &str, four_more: &str) -> Self {
        let bands = [band("one", "one", ONE, ""), band("two", "two", TWO, ""), band("three", "three", THREE, "")];
        let text = radio("a", a_more, &bands)
            + &radio("b", "", &[band("four", "four", FOUR, four_more), band("two-b", "two", TWO, "")]);
        Self::start_on(settings, &text).await
    }

    /// With these radios `a` and `b`.
    async fn start_on(settings: &str, text: &str) -> Self {
        let sim =
            |center, first| Arc::new(SimRadio::tones(center, RATE, &[1000.0], Duration::from_secs(60)).numbered(first));
        let (a, b) = (sim(ONE, 1), sim(FOUR, 1000));
        let parts = stand_in::several(vec![("a", a.clone()), ("b", b.clone())]);
        let config = &settings[..settings.find("[[bands]]").expect("bands")];
        let server = Server::start_on(config, text, parts, a.setups.clone()).await;
        Self { server, a, b }
    }

    /// Someone on radio `b`, which takes somebody else on `a`.
    async fn on_four(&self, n: u8) -> Client {
        let mut client = self.server.visitor(n).await;
        client.go("four").await;
        client
    }

    async fn radios(&self) -> Vec<serde_json::Value> {
        self.server.health().await["radios"].as_array().expect("a list").clone()
    }

    /// Change the settings as the owner's page does.
    async fn change(&self, cookie: &str, change: impl Fn(&mut serde_json::Value)) {
        let (_, text) = self.server.settings("GET /api/radios", "", cookie).await;
        let mut now: serde_json::Value = serde_json::from_str(&text).expect("json");
        change(&mut now["radios"]["radios"]);
        let body = serde_json::json!({ "revision": now["revision"], "radios": now["radios"] }).to_string();
        let (status, text) = self.server.settings("PUT /api/radios", &body, cookie).await;
        assert_eq!(status, 200, "{text}");
    }
}

impl Client {
    async fn go(&mut self, band: &str) -> cq_proto::Epoch {
        self.send(ClientMsg::AskBand { band: band.into() }).await;
        self.arrives(band).await
    }

    async fn arrives(&mut self, wanted: &str) -> cq_proto::Epoch {
        let there = |m: &ServerMsg| matches!(m, ServerMsg::BandChanged { .. } | ServerMsg::Error { .. });
        match self.wait(there).await {
            ServerMsg::BandChanged { band, epoch, .. } if band == wanted => epoch,
            other => panic!("expected to get to {wanted}, got {other:?}"),
        }
    }

    /// Nothing about bands but which are on may arrive for a while.
    async fn left_in_peace(&mut self, seconds: f32) {
        for got in self.collect(seconds).await {
            if let Got::Message(m) = got {
                let news = matches!(
                    m,
                    ServerMsg::BandChanged { .. }
                        | ServerMsg::BandAsked { .. }
                        | ServerMsg::BandAnswer { .. }
                        | ServerMsg::Error { .. }
                        | ServerMsg::Closed { .. }
                );
                assert!(!news, "{m:?}");
            }
        }
    }

    /// Wait until these bands are on, and no others.
    async fn sees_on(&mut self, wanted: &[&str]) {
        self.wait(|m| matches!(m, ServerMsg::Bands { bands } if on(bands) == wanted)).await;
    }
}

fn on(bands: &[cq_proto::Band]) -> Vec<&str> {
    bands.iter().filter(|b| b.on).map(|b| b.id.as_str()).collect()
}

#[tokio::test]
async fn a_band_that_is_on_opens_for_whoever_picks_it_and_nobody_else() {
    let two = Two::start().await;
    let (mut me, welcome) = two.server.greeted(1, &[]).await;
    let mut other = two.server.visitor(2).await;
    let ServerMsg::Welcome { bands, band, epoch: first, .. } = welcome else { panic!("a welcome") };
    // The band both radios have is one button.
    assert_eq!(bands.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["one", "two", "three", "four"]);
    assert_eq!((band.as_str(), on(&bands)), ("one", vec!["one", "four"]));

    let (mine, theirs) = (me.open(1, usb(ONE)).await, other.open(1, usb(ONE)).await);
    let epoch = me.go("four").await;
    assert_eq!(epoch.center_hz, FOUR);
    assert_ne!(epoch.id, first.id, "or the page would mix up their times");
    assert!(me.audio(mine, 0.5).await.is_empty(), "it waits for its band");
    let stream = me.open(2, usb(FOUR)).await;
    let (sound, quiet) = tokio::join!(me.audio(stream, 1.0), other.audio(theirs, 1.0));
    assert!(sound.len() > 15 && unbroken(&sound), "{} frames", sound.len());
    assert!(quiet.len() > 15 && unbroken(&quiet), "the other one noticed something");
    other.left_in_peace(0.3).await;

    // Each goes back in time on their own radio.
    me.send(ClientMsg::Seek { seconds_ago: 1.0 }).await;
    let ServerMsg::Playhead { at, live: false, .. } = me.wait(|m| matches!(m, ServerMsg::Playhead { .. })).await else {
        panic!("should be in the past")
    };
    assert_eq!(at.epoch, epoch.id);
    assert!(!me.audio(stream, 0.5).await.is_empty());
    // And back, where the first receiver is still waiting. Changing band means live.
    let back = me.go("one").await;
    assert_eq!(back.id, first.id);
    assert!(me.audio(mine, 0.5).await.len() > 5);
    two.server.settles("extra_playheads", 0).await;
    two.server.settles("receivers_open", 3).await;
    drop((me, other));
    two.server.settles("receivers_open", 0).await;
    two.server.settles("live_channels", 0).await;
}

#[tokio::test]
async fn a_radio_nobody_uses_moves_without_a_question() {
    let two = Two::start().await;
    let (mut me, mut other) = (two.server.visitor(1).await, two.server.visitor(2).await);
    // Both radios have band two, and only the second is free.
    me.go("two").await;
    assert_eq!(two.radios().await.iter().map(|r| r["band"].clone()).collect::<Vec<_>>(), ["one", "two-b"]);
    other.sees_on(&["one", "two"]).await;
    // Now both are in use, so whoever is on the other one is asked, and nobody else.
    let mut third = two.server.visitor(3).await;
    third.go("two").await;
    third.send(ClientMsg::AskBand { band: "three".into() }).await;
    let ServerMsg::BandAsked { ask, band, .. } = other.wait(|m| matches!(m, ServerMsg::BandAsked { .. })).await else {
        unreachable!()
    };
    assert_eq!(band, "three");
    me.left_in_peace(0.5).await;
    other.send(ClientMsg::Vote { ask, yes: true }).await;
    third.wait(|m| matches!(m, ServerMsg::BandAnswer { moved: true, .. })).await;
    tokio::join!(other.arrives("three"), third.arrives("three"));
    me.left_in_peace(0.5).await;
}

#[tokio::test]
async fn a_no_leaves_everyone_where_they_are() {
    let two = Two::start().await;
    let (mut other, mut me) = (two.server.visitor(2).await, two.on_four(1).await);
    me.send(ClientMsg::AskBand { band: "three".into() }).await;
    let ServerMsg::BandAsked { ask, .. } = other.wait(|m| matches!(m, ServerMsg::BandAsked { .. })).await else {
        unreachable!()
    };
    other.send(ClientMsg::Vote { ask, yes: false }).await;
    me.wait(|m| matches!(m, ServerMsg::BandAnswer { moved: false, .. })).await;
    me.left_in_peace(0.5).await;
    assert_eq!(two.radios().await.iter().map(|r| r["band"].clone()).collect::<Vec<_>>(), ["one", "four"]);
}

#[tokio::test]
async fn where_anyone_may_change_the_band_only_one_radio_moves() {
    let two = Two::start().await;
    let cookie = two.server.sign_in().await;
    two.server.settings("PUT /api/station", r#"{"call": "", "grid": "", "open_bands": true}"#, &cookie).await;
    let (mut other, mut me) = (two.server.visitor(2).await, two.on_four(1).await);
    let mut third = two.on_four(3).await;
    // Band three is only on the other's radio, and they go along.
    me.go("three").await;
    other.arrives("three").await;
    third.left_in_peace(0.5).await;
    me.send(ClientMsg::AskBand { band: "one".into() }).await;
    assert!(me.error().await.contains("a moment ago"));
}

#[tokio::test]
async fn the_owner_is_never_asked_and_moves_only_those_on_that_radio() {
    let two = Two::start().await;
    let (mut other, mut me) = (two.server.visitor(2).await, two.on_four(1).await);
    let mut owner = two.server.owner().await;
    owner.go("three").await;
    other.arrives("three").await;
    me.left_in_peace(0.5).await;
}

#[tokio::test]
async fn turning_a_radio_off_and_on_moves_its_listeners() {
    let two = Two::start().await;
    let cookie = two.server.sign_in().await;
    let (mut other, mut me) = (two.server.visitor(2).await, two.on_four(1).await);
    let full = two.a.kept.load(Ordering::Relaxed) + two.b.kept.load(Ordering::Relaxed);
    assert_eq!(two.a.kept.load(Ordering::Relaxed), 1 << 29, "half of the memory");
    two.change(&cookie, |radios| radios[1]["on"] = false.into()).await;
    let ServerMsg::BandChanged { band, by, .. } = me.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await else {
        unreachable!()
    };
    assert_eq!((band.as_str(), by.as_str()), ("one", "the owner"));
    let why = me.error().await;
    assert!(why.contains("turned off the radio for Band four") && why.contains("are kept"), "{why}");
    other.sees_on(&["one"]).await;
    other.left_in_peace(0.3).await;
    assert_eq!(two.radios().await.len(), 1);
    assert_eq!(two.a.kept.load(Ordering::Relaxed), full, "all of it now");
    let stream = me.open(1, usb(ONE)).await;
    assert!(me.audio(stream, 0.5).await.len() > 5);
    two.server.settles("live_channels", 1).await;
    // Its bands can't be chosen any more.
    me.send(ClientMsg::AskBand { band: "four".into() }).await;
    assert!(me.error().await.contains("no such band"));

    two.change(&cookie, |radios| radios[1]["on"] = true.into()).await;
    me.sees_on(&["one", "four"]).await;
    me.go("four").await;
    let again = me.open(2, usb(FOUR)).await;
    assert!(me.audio(again, 0.5).await.len() > 5);
    assert_eq!(two.a.kept.load(Ordering::Relaxed), full / 2);
    // One has to stay on.
    let (_, text) = two.server.settings("GET /api/radios", "", &cookie).await;
    let mut now: serde_json::Value = serde_json::from_str(&text).expect("json");
    assert_eq!((now["running"][1]["id"].as_str(), now["running"][1]["band"].as_str()), (Some("b"), Some("four")));
    for n in [0, 1] {
        now["radios"]["radios"][n]["on"] = false.into();
    }
    let body = serde_json::json!({ "revision": now["revision"], "radios": now["radios"] }).to_string();
    let (status, why) = two.server.settings("PUT /api/radios", &body, &cookie).await;
    assert!(status == 422 && why.contains("one radio has to be on"), "{status} {why}");
}

#[tokio::test]
async fn a_radio_in_trouble_is_not_offered_and_the_other_goes_on() {
    let two = Two::start().await;
    let (mut other, mut me) = (two.server.visitor(2).await, two.on_four(1).await);
    let stream = other.open(1, usb(ONE)).await;
    *two.b.trouble.lock().expect("trouble") = Some("the plug fell out".into());
    other.sees_on(&["one"]).await;
    other.send(ClientMsg::AskBand { band: "four".into() }).await;
    let why = other.error().await;
    assert!(why.contains("Band four is not available right now") && !why.contains("plug"), "{why}");
    let mut owner = two.server.owner().await;
    owner.send(ClientMsg::AskBand { band: "four".into() }).await;
    assert!(owner.error().await.contains("the plug fell out"));
    // Those who listen to it hear about it after a while, once.
    let until = Instant::now() + Duration::from_secs(8);
    let mut told = 0;
    while Instant::now() < until {
        for got in me.collect(0.5).await {
            told += u32::from(
                matches!(got, Got::Message(ServerMsg::Error { message, .. }) if message.contains("comes back by itself")),
            );
        }
    }
    assert_eq!(told, 1);
    let health = two.server.health().await;
    assert_eq!((health["ok"].as_bool(), health["radio"]["trouble"].as_str()), (Some(true), None));
    assert_eq!(health["radios"][1]["trouble"], "not working", "the reason is for the owner");
    other.collect(0.1).await;
    assert!(unbroken(&other.audio(stream, 0.5).await));
    // A newcomer is not put there, and with both broken the station says so.
    let (_, welcome) = two.server.greeted(4, &[]).await;
    assert!(matches!(welcome, ServerMsg::Welcome { band, .. } if band == "one"));
    *two.a.trouble.lock().expect("trouble") = Some("this one too".into());
    assert!(two.server.get("/healthz").await.starts_with("HTTP/1.1 503"));
    *two.b.trouble.lock().expect("trouble") = None;
    other.sees_on(&["four"]).await;
    other.go("four").await;
}

#[tokio::test]
async fn a_radio_that_cannot_be_started_holds_up_nobody() {
    let two = Two::start().await;
    let cookie = two.server.sign_in().await;
    let mut me = two.server.visitor(1).await;
    // A third one, of which there is no sign.
    two.change(&cookie, |radios| {
        let mut third = radios[1].clone();
        (third["id"], third["name"]) = ("c".into(), "Radio c".into());
        third["bands"].as_array_mut().expect("bands").truncate(1);
        (third["bands"][0]["id"], third["bands"][0]["name"]) = ("five".into(), "Band five".into());
        radios.as_array_mut().expect("radios").push(third);
    })
    .await;
    let bands = |m: &ServerMsg| matches!(m, ServerMsg::Bands { bands } if bands.len() == 5);
    let ServerMsg::Bands { bands } = me.wait(bands).await else { unreachable!() };
    assert_eq!(on(&bands), ["one", "four"]);
    me.send(ClientMsg::AskBand { band: "five".into() }).await;
    assert!(me.error().await.contains("not available"));
    assert_eq!(two.radios().await[2]["trouble"], "not working");
    let (_, text) = two.server.settings("GET /healthz", "", &cookie).await;
    assert!(text.contains("there is no stand-in for it"), "{text}");
    me.go("four").await;

    // Another address means another radio, or the same one started again. Its listeners stay with it.
    two.change(&cookie, |radios| {
        radios[1]["runs"] =
            serde_json::json!({ "where": "there", "program": "soapy_connector", "host": "elsewhere", "port": 1234 })
    })
    .await;
    let ServerMsg::BandChanged { band, .. } = me.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await else {
        unreachable!()
    };
    assert_eq!(band, "four");
    assert!(me.error().await.contains("goes on from here"));
    let stream = me.open(1, usb(FOUR)).await;
    assert!(me.audio(stream, 0.5).await.len() > 5);
}

/// Radio `b` can't be found at first, and then looking for it takes very long.
struct FarAway {
    all: Arc<dyn Opener>,
    tries: AtomicU32,
    found: AtomicBool,
}

impl Opener for FarAway {
    fn wanted(&self, radios: &Radios) -> Vec<Wanted> {
        self.all.wanted(radios)
    }
    fn open(&self, device: &Device, way: &str, history_bytes: u64) -> Result<Arc<dyn Radio>, String> {
        if device.id == "b" {
            if self.tries.fetch_add(1, Ordering::Relaxed) == 0 {
                return Err("cannot find elsewhere".into());
            }
            // Not for ever, or a test that fails would never end.
            let end = Instant::now() + Duration::from_secs(15);
            while !self.found.load(Ordering::Relaxed) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        self.all.open(device, way, history_bytes)
    }
}

/// Takes the time until the server tries a radio again.
#[tokio::test]
async fn looking_for_one_radio_does_not_keep_us_from_minding_the_others() {
    let sim = |center| Arc::new(SimRadio::tones(center, RATE, &[1000.0], Duration::from_secs(60)));
    let (a, b) = (sim(ONE), Arc::new(SimRadio::tones(FOUR, RATE, &[], Duration::from_secs(60)).numbered(1000)));
    let parts = stand_in::several(vec![("a", a.clone()), ("b", b)]);
    let (tries, found) = (AtomicU32::new(0), AtomicBool::new(false));
    let opener = Arc::new(FarAway { all: parts.opener.clone(), tries, found });
    let parts = Parts { opener: opener.clone(), ..parts };
    let text = radio("a", "", &[band("one", "one", ONE, "")]) + &radio("b", "", &[band("four", "four", FOUR, "")]);
    let settings = &SETTINGS[..SETTINGS.find("[[bands]]").expect("bands")];
    let server = Server::start_on(settings, &text, parts, a.setups.clone()).await;
    let until = async |what: &str, seconds: u64, done: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(seconds);
        while !done() {
            assert!(Instant::now() < end, "waited for {what}");
            sleep(Duration::from_millis(20)).await;
        }
    };
    let well = |n: usize| server.hub.tuners()[n].is_well();
    until("another try", 40, &|| opener.tries.load(Ordering::Relaxed) == 2).await;
    assert!(well(0) && !well(1));
    *a.trouble.lock().expect("lock") = Some("unplugged".into());
    until("someone to notice", 5, &|| !well(0)).await;
    *a.trouble.lock().expect("lock") = None;
    opener.found.store(true, Ordering::Relaxed);
    until("both", 10, &|| well(0) && well(1)).await;
    assert_eq!(opener.tries.load(Ordering::Relaxed), 2, "one try at a time");
}

#[tokio::test]
async fn each_radio_rests_on_a_band_of_its_own() {
    let two = Two::start_with(SETTINGS, "rest = [[0, \"three\"], [720, \"two\"]]", "").await;
    let mut me = two.on_four(1).await;
    let bands =
        async || two.radios().await.iter().map(|r| r["band"].as_str().expect("a band").to_owned()).collect::<Vec<_>>();
    two.server.hub.rest_at(5 * 60_000, Duration::from_secs(300));
    sleep(Duration::from_millis(300)).await;
    assert_eq!(bands().await, ["one", "four"], "it was in use a moment ago");
    two.server.hub.rest_at(5 * 60_000, Duration::ZERO);
    me.sees_on(&["three", "four"]).await;
    two.server.hub.rest_at(800 * 60_000, Duration::ZERO);
    me.sees_on(&["two", "four"]).await;
    me.left_in_peace(0.2).await;
}

#[tokio::test]
async fn what_is_decoded_all_the_time_is_for_those_on_that_radio() {
    let two = Two::start_with(SETTINGS, "", "background = [[\"test\", 4000000.0]]").await;
    let (mut other, mut me) = (two.server.visitor(2).await, two.on_four(1).await);
    me.wait(|m| matches!(m, ServerMsg::Decoded { id: None, .. })).await;
    for got in other.collect(1.0).await {
        assert!(!matches!(got, Got::Message(ServerMsg::Decoded { .. })), "that is another band");
    }
    for (client, found) in [(&mut me, true), (&mut other, false)] {
        client.send(ClientMsg::Search { query: "public".into() }).await;
        let ServerMsg::Results { hits, .. } = client.wait(|m| matches!(m, ServerMsg::Results { .. })).await else {
            unreachable!()
        };
        assert_eq!(!hits.is_empty(), found);
    }
    let always = async |query: &str| two.server.settings(&format!("GET /api/always{query}"), "", "").await.1;
    assert_eq!(always("").await, "[]");
    assert_eq!(always("?band=four").await, r#"[{"decoder":"test","freq_hz":4000000.0}]"#);
    assert_eq!(always("?band=three").await, "[]");
    assert_eq!(always("?band=%00nowhere").await, "[]");
}

#[tokio::test]
async fn visitors_do_not_find_a_band_that_is_for_the_owner() {
    let two = Two::start_with(SETTINGS, "", "owner_only = true").await;
    let (mut me, welcome) = two.server.greeted(1, &[]).await;
    let ServerMsg::Welcome { bands, .. } = welcome else { panic!("a welcome") };
    assert_eq!(bands.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);
    for id in ["four", "nowhere"] {
        me.send(ClientMsg::AskBand { band: id.into() }).await;
        me.error().await;
    }
    let mut owner = two.server.owner().await;
    owner.go("four").await;
    me.left_in_peace(0.3).await;
    // The radio stays there when the owner leaves it, so the others are asked about theirs.
    owner.go("one").await;
    me.send(ClientMsg::AskBand { band: "two".into() }).await;
    owner.wait(|m| matches!(m, ServerMsg::BandAsked { .. })).await;
    assert_eq!(two.server.hub.tuners()[1].bands.heading(), "four");
}

#[tokio::test]
async fn hopping_to_and_fro_is_held_back() {
    let two = Two::start().await;
    let mut me = two.server.visitor(1).await;
    let _other = two.on_four(2).await;
    let _third = two.server.visitor(3).await;
    for n in 0..30 {
        me.send(ClientMsg::AskBand { band: if n % 2 == 0 { "four" } else { "one" }.into() }).await;
    }
    let all = me.collect(2.0).await;
    let moves = all.iter().filter(|g| matches!(g, Got::Message(ServerMsg::BandChanged { .. }))).count();
    assert!((1..=8).contains(&moves), "{moves}");
}

#[tokio::test]
async fn others_are_seen_on_their_own_band_only() {
    let two = Two::start().await;
    let mut other = two.server.visitor(2).await;
    let mut me = two.on_four(1).await;
    me.open(1, usb(FOUR)).await;
    let tuned = |m: &ServerMsg| matches!(m, ServerMsg::Tuned { .. });
    for got in other.collect(1.5).await {
        assert!(!matches!(got, Got::Message(m) if tuned(&m)), "that is another band");
    }
    other.go("four").await;
    for _ in 0..2 {
        let ServerMsg::Tuned { spots } = other.wait(tuned).await else { unreachable!() };
        assert_eq!(spots.iter().map(|s| (s.freq_hz, s.count)).collect::<Vec<_>>(), [(FOUR, 1)]);
        // The page forgets them with the band, so it is told again on coming back.
        other.go("one").await;
        sleep(Duration::from_millis(1100)).await;
        other.go("four").await;
    }
}

#[tokio::test]
async fn each_radio_has_numbers_of_its_own() {
    let settings = format!("metrics_token = \"0123456789abcdef\"\n{SETTINGS}");
    let two = Two::start_with(&settings, "", "background = [[\"test\", 4000000.0]]").await;
    let mut me = two.on_four(1).await;
    me.wait(|m| matches!(m, ServerMsg::Decoded { id: None, .. })).await;
    *two.a.trouble.lock().expect("trouble") = Some("unplugged".into());
    let at = two.server.at;
    let get = |path: &str| {
        let token = "Authorization: Bearer 0123456789abcdef";
        two.server.request(format!("GET {path} HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n{token}\r\n\r\n"))
    };
    let text = get("/metrics").await;
    for line in ["cqusdr_radio_up{radio=\"a\"} 0", "cqusdr_radio_up{radio=\"b\"} 1", "cqusdr_listeners 1"] {
        assert!(text.contains(&format!("\n{line}\n")), "{line} is missing in {text}");
    }
    assert!(text.contains("\ncqusdr_decoded_total{radio=\"b\",decoder=\"test\"} "), "{text}");
    assert!(!text.contains("cqusdr_decoded_total{radio=\"a\""), "{text}");
    assert_eq!(text.matches("\ncqusdr_skipped_samples_total{radio=").count(), 2);
    let json = get("/metrics.json").await;
    let json: serde_json::Value = serde_json::from_str(json.split("\r\n\r\n").nth(1).expect("body")).expect("json");
    assert_eq!((&json["cqusdr_radio_up"]["a"], &json["cqusdr_radio_up"]["b"]), (&0.0.into(), &1.0.into()));
    assert!(json["cqusdr_decoded_total"]["b"]["test"].as_f64().is_some_and(|n| n > 0.0), "{json}");
}

#[tokio::test]
async fn a_radio_that_hangs_holds_up_nobody_who_asks_for_its_bands() {
    let two = Two::start().await;
    let mut me = two.server.visitor(1).await;
    *two.b.trouble.lock().expect("trouble") = Some("unplugged".into());
    me.sees_on(&["one"]).await;
    // From now on it doesn't even say what is wrong.
    let (b, (held, holds)) = (two.b.clone(), std::sync::mpsc::channel());
    let hung = std::thread::spawn(move || {
        let _busy = b.trouble.lock().expect("trouble");
        held.send(()).expect("told");
        std::thread::sleep(Duration::from_secs(3));
    });
    holds.recv().expect("held");
    let asked = Instant::now();
    me.send(ClientMsg::AskBand { band: "four".into() }).await;
    assert!(me.error().await.contains("not available"));
    assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
    hung.join().expect("ends");
}

#[tokio::test]
async fn the_owner_never_pauses_and_their_choice_stands_on_a_free_radio_too() {
    let two = Two::start().await;
    let (mut me, mut other) = (two.on_four(1).await, two.server.visitor(2).await);
    let mut owner = two.server.owner().await;
    // Radio `a` is free each time.
    for band in ["three", "four", "two", "four", "three"] {
        sleep(Duration::from_millis(300)).await;
        owner.go(band).await;
    }
    me.go("three").await;
    other.go("three").await;
    me.send(ClientMsg::AskBand { band: "one".into() }).await;
    let why = me.error().await;
    assert!(why.contains("The owner chose this band"), "{why}");
}

#[tokio::test]
async fn a_band_whose_radio_broke_can_be_had_from_the_other() {
    let two = Two::start().await;
    let mut me = two.server.visitor(1).await;
    assert!(me.go("two").await.id > 1000, "the free one took it");
    me.send(ClientMsg::AskBand { band: "two".into() }).await;
    assert!(me.error().await.contains("already on Band two"));
    *two.b.trouble.lock().expect("trouble") = Some("unplugged".into());
    me.sees_on(&["one"]).await;
    assert!(me.go("two").await.id < 1000, "and now the other");
}

#[tokio::test]
async fn a_band_change_takes_no_history_from_the_other_radio() {
    let wide = band("three", "three", THREE, "").replace(&format!("rate = {RATE}"), &format!("rate = {}", 2 * RATE));
    let text =
        radio("a", "", &[band("one", "one", ONE, ""), wide]) + &radio("b", "", &[band("four", "four", FOUR, "")]);
    let two = Two::start_on(SETTINGS, &text).await;
    let kept = || [&two.a, &two.b].map(|r| r.kept.load(Ordering::Relaxed));
    let before = kept();
    assert_eq!(before[1], (1 << 30) / 3);
    let mut me = two.server.visitor(1).await;
    me.go("three").await;
    sleep(Duration::from_millis(1200)).await;
    assert_eq!(kept(), before);
}

/// Radio `a` with bands one to three, and `b` on band four, which only the owner may choose.
async fn with_a_hidden_band() -> Two {
    Two::start_with(SETTINGS, "", "owner_only = true").await
}

/// Everything about bands until this one comes, which none of `never` may do.
async fn arrives_without(client: &mut Client, wanted: &str, never: &str) {
    loop {
        match client.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await {
            ServerMsg::BandChanged { band, .. } if band == wanted => return,
            ServerMsg::BandChanged { band, .. } => assert_ne!(band, never),
            _ => unreachable!(),
        }
    }
}

#[tokio::test]
async fn nobody_lands_on_the_owners_band_when_their_radio_goes() {
    let two = with_a_hidden_band().await;
    let cookie = two.server.sign_in().await;
    // A public band in trouble is still better for a newcomer.
    *two.a.trouble.lock().expect("trouble") = Some("unplugged".into());
    sleep(Duration::from_millis(1700)).await;
    let (mut me, welcome) = two.server.greeted(1, &[]).await;
    assert!(matches!(welcome, ServerMsg::Welcome { band, .. } if band == "one"));
    *two.a.trouble.lock().expect("trouble") = None;
    // The other radio stays on the owner's band, also while the owner isn't listening.
    two.change(&cookie, |radios| radios[0]["on"] = false.into()).await;
    arrives_without(&mut me, "~waiting", "four").await;
    me.error().await;
    me.left_in_peace(2.5).await;
    let (mut owner, _) = two.server.greeted(200, &[("cookie", &cookie)]).await;
    owner.go("two-b").await;
    arrives_without(&mut me, "two-b", "four").await;
    let stream = me.open(1, usb(TWO)).await;
    assert!(me.audio(stream, 0.5).await.len() > 5);
}

#[tokio::test]
async fn while_the_last_radio_is_on_a_band_of_the_owner_the_others_wait() {
    let two = with_a_hidden_band().await;
    let cookie = two.server.sign_in().await;
    let mut me = two.server.visitor(1).await;
    let (mut owner, _) = two.server.greeted(200, &[("cookie", &cookie)]).await;
    owner.go("four").await;
    me.open(7, usb(ONE)).await;
    two.change(&cookie, |radios| radios[0]["on"] = false.into()).await;
    arrives_without(&mut me, "~waiting", "four").await;
    let why = me.error().await;
    assert!(why.contains("the owner keeps it") && why.contains("Your windows for Band one are kept"), "{why}");
    me.left_in_peace(2.5).await;
    assert_eq!(two.radios().await[0].get("band"), None);
    drop(owner);
    me.left_in_peace(2.5).await;
    // Their own band comes back, and so does the window for it.
    two.change(&cookie, |radios| radios[0]["on"] = true.into()).await;
    arrives_without(&mut me, "one", "four").await;
    two.server.settles("receivers_open", 1).await;
}

#[tokio::test]
async fn visitors_are_not_taken_along_to_a_band_of_the_owner() {
    let two = with_a_hidden_band().await;
    let cookie = two.server.sign_in().await;
    let hide_three =
        |hide: bool| move |radios: &mut serde_json::Value| radios[0]["bands"][2]["owner_only"] = hide.into();
    two.change(&cookie, hide_three(true)).await;
    let (mut owner, _) = two.server.greeted(200, &[("cookie", &cookie)]).await;
    owner.go("four").await;
    let mut me = two.server.visitor(1).await;
    me.open(1, usb(ONE)).await;
    // The owner takes their radio too, and both stay there until the owner moves one.
    owner.go("three").await;
    arrives_without(&mut me, "~waiting", "three").await;
    me.error().await;
    me.left_in_peace(2.5).await;
    owner.go("two").await;
    arrives_without(&mut me, "two", "three").await;
    let stream = me.open(2, usb(TWO)).await;
    assert!(me.audio(stream, 0.5).await.len() > 5);
    // A band that visitors are on becomes the owner's, and no radio moves.
    two.change(&cookie, hide_three(false)).await;
    me.go("three").await;
    two.change(&cookie, hide_three(true)).await;
    me.arrives("two").await;
    let why = me.error().await;
    assert!(why.starts_with("The owner needs the radio for Band three. This is Band two."), "{why}");
}

#[tokio::test]
async fn a_newcomer_waits_until_a_radio_is_free_of_the_owners_bands() {
    let two = with_a_hidden_band().await;
    let cookie = two.server.sign_in().await;
    let (mut owner, _) = two.server.greeted(200, &[("cookie", &cookie)]).await;
    two.change(&cookie, |radios| radios[0]["bands"][0]["owner_only"] = true.into()).await;
    owner.go("four").await;
    let (mut me, welcome) = two.server.greeted(1, &[]).await;
    let ServerMsg::Welcome { band, bands, .. } = welcome else { unreachable!() };
    assert_eq!(band, "~waiting");
    assert!(bands.iter().all(|b| b.id != "one" && b.id != "four"), "{bands:?}");
    assert!(me.error().await.contains("the owner keeps it"));
    // Asking doesn't help, and neither does waiting. The owner does.
    me.send(ClientMsg::AskBand { band: "two".into() }).await;
    let why = me.error().await;
    assert!(why.contains("only the owner can change"), "{why}");
    me.left_in_peace(2.5).await;
    owner.go("two").await;
    arrives_without(&mut me, "two", "one").await;
}

#[tokio::test]
async fn who_was_refused_does_not_ask_everybody_else_in_turn() {
    let two = Two::start().await;
    let (mut other, mut far) = (two.server.visitor(2).await, two.on_four(3).await);
    let mut me = two.server.visitor(1).await;
    let ask = ClientMsg::AskBand { band: "two".into() };
    me.send(ask.clone()).await;
    let asked = |m: &ServerMsg| matches!(m, ServerMsg::BandAsked { .. });
    let ServerMsg::BandAsked { ask: number, .. } = other.wait(asked).await else { unreachable!() };
    // One question at a time.
    me.send(ask.clone()).await;
    let why = me.error().await;
    assert!(why.contains("already"), "{why}");
    other.send(ClientMsg::Vote { ask: number, yes: false }).await;
    me.wait(|m| matches!(m, ServerMsg::BandAnswer { moved: false, .. })).await;
    me.send(ask).await;
    let why = me.error().await;
    assert!(why.contains("The others said no"), "{why}");
    far.left_in_peace(0.5).await;
    // Someone else may ask the ones who were not bothered yet.
    let mut third = two.server.visitor(4).await;
    third.send(ClientMsg::AskBand { band: "two".into() }).await;
    far.wait(asked).await;
}

#[tokio::test]
async fn a_band_that_came_on_during_the_vote_moves_only_the_one_who_asked() {
    let two = Two::start().await;
    let (mut other, mut far) = (two.server.visitor(2).await, two.on_four(3).await);
    let mut me = two.server.visitor(1).await;
    me.send(ClientMsg::AskBand { band: "two".into() }).await;
    let ServerMsg::BandAsked { ask, .. } = other.wait(|m| matches!(m, ServerMsg::BandAsked { .. })).await else {
        unreachable!()
    };
    far.go("two").await;
    other.send(ClientMsg::Vote { ask, yes: true }).await;
    me.wait(|m| matches!(m, ServerMsg::BandAnswer { moved: true, .. })).await;
    assert!(me.arrives("two").await.id > 1000);
    other.wait(|m| matches!(m, ServerMsg::BandAnswer { moved: false, .. })).await;
    other.left_in_peace(0.5).await;
    assert_eq!(two.radios().await[0]["band"], "one");
}

#[tokio::test]
async fn whoever_chose_something_else_is_not_taken_along() {
    let two = Two::start().await;
    let (mut other, _far) = (two.server.visitor(2).await, two.on_four(3).await);
    let mut me = two.server.visitor(1).await;
    me.send(ClientMsg::AskBand { band: "three".into() }).await;
    let ServerMsg::BandAsked { ask, .. } = other.wait(|m| matches!(m, ServerMsg::BandAsked { .. })).await else {
        unreachable!()
    };
    me.go("four").await;
    other.send(ClientMsg::Vote { ask, yes: true }).await;
    other.arrives("three").await;
    me.wait(|m| matches!(m, ServerMsg::BandAnswer { .. })).await;
    me.left_in_peace(0.7).await;
}

#[tokio::test]
async fn a_band_that_becomes_the_owners_on_the_way_is_not_for_visitors_on_arrival() {
    let two = Two::start().await;
    let mut visitor = two.server.visitor(1).await;
    let tuner = two.server.hub.tuners().remove(0);
    // Nothing waits in between, so the radio can't get there first.
    tuner.bands.expect(&tuner.bands.find("three").expect("a band"), "a visitor");
    let mut kept = two.server.hub.radios();
    let bands = &mut kept.radios.radios[0].bands;
    bands.iter_mut().find(|b| b.id == "three").expect("a band").owner_only = true;
    two.server.hub.change_radios(kept.revision, kept.radios).expect("saved");
    two.a.tune(THREE, RATE).expect("moves");
    for _ in 0..50 {
        if tuner.bands.now().epoch.center_hz == THREE {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let now = tuner.bands.now();
    assert!(now.epoch.center_hz == THREE && now.band.owner_only && tuner.bands.is_hidden(&now.epoch), "{now:?}");
    assert!(two.radios().await[0]["band"].is_null(), "strangers aren't told");
    visitor.arrives("four").await;
}

#[tokio::test]
async fn a_question_ends_with_its_radio() {
    let two = Two::start().await;
    let cookie = two.server.sign_in().await;
    let (mut other, mut me) = (two.server.visitor(2).await, two.on_four(1).await);
    me.send(ClientMsg::AskBand { band: "three".into() }).await;
    other.wait(|m| matches!(m, ServerMsg::BandAsked { .. })).await;
    let since = Instant::now();
    two.change(&cookie, |radios| radios[0]["on"] = false.into()).await;
    me.wait(|m| matches!(m, ServerMsg::BandAnswer { moved: false, .. })).await;
    assert!(since.elapsed() < Duration::from_secs(5), "not only when the time is up");
}

#[tokio::test]
async fn strangers_learn_nothing_about_the_owners_band_or_what_is_wrong() {
    let two = Two::start_with(SETTINGS, "", "owner_only = true\nbackground = [[\"test\", 4000000.0]]").await;
    let cookie = two.server.sign_in().await;
    *two.b.trouble.lock().expect("trouble") = Some("cannot reach radio.example.lan:4590".into());
    let (_, text) = two.server.settings("GET /healthz", "", "").await;
    assert!(!text.contains("example") && !text.contains("four") && !text.contains("4000000"), "{text}");
    let radios = two.radios().await;
    assert_eq!((radios[0]["band"].as_str(), radios[0]["center_hz"].as_f64()), (Some("one"), Some(ONE)));
    assert_eq!(radios[1]["trouble"], "not working");
    for field in ["skipped_samples", "history_s", "busy"] {
        assert!(radios[1][field].is_number(), "{field}");
    }
    let (_, text) = two.server.settings("GET /healthz", "", &cookie).await;
    assert!(text.contains("radio.example.lan") && text.contains(r#""band":"four""#), "{text}");

    let always =
        async |query: &str, cookie: &str| two.server.settings(&format!("GET /api/always{query}"), "", cookie).await.1;
    assert_eq!(always("?band=four", "").await, "[]");
    assert!(always("?band=four", &cookie).await.contains("test"));
    // The only radio there is: everybody hears it anyway.
    *two.b.trouble.lock().expect("trouble") = None;
    two.change(&cookie, |radios| radios[0]["on"] = false.into()).await;
    for _ in 0..50 {
        if always("", "").await.contains("test") {
            return;
        }
        sleep(Duration::from_millis(100)).await;
    }
    panic!("nothing is told on a station with one radio");
}

#[tokio::test]
async fn an_engine_that_crashes_starts_again_and_only_its_listeners_notice() {
    let two = Two::start().await;
    let (mut me, mut reader, mut other) =
        (two.server.visitor(1).await, two.server.visitor(2).await, two.on_four(3).await);
    let (mine, theirs) = (me.open(1, usb(ONE)).await, other.open(1, usb(FOUR)).await);
    reader.send(ClientMsg::Open { id: 1, spec: usb(ONE), decoder: Some("test".into()) }).await;
    assert!(!me.audio(mine, 0.5).await.is_empty());
    other.audio(theirs, 0.2).await;

    // It crashes, and once more as soon as it is started again.
    two.a.crashes.store(2, Ordering::Relaxed);
    let quiet = other.audio(theirs, 1.6).await;
    assert!(quiet.len() > 25 && unbroken(&quiet), "the other radio plays on");
    let cookie = two.server.sign_in().await;
    let (_, text) = two.server.settings("GET /healthz", "", &cookie).await;
    let health: serde_json::Value = serde_json::from_str(&text).expect("json");
    assert_eq!(health["ok"], true);
    assert_eq!(health["radios"][0]["trouble"], "the engine crashed and starts again within 2 s");
    assert_eq!((&health["radios"][0]["crashes"], &health["radios"][1]["crashes"]), (&2.into(), &0.into()));
    assert_eq!(two.radios().await[0]["trouble"], "not working");

    // Nobody has to do anything to hear and read it again, once each.
    sleep(Duration::from_millis(1700)).await;
    me.collect(0.1).await;
    let sound = me.audio(mine, 1.0).await;
    assert!(sound.len() > 15 && sound.len() < 30 && unbroken(&sound), "{} frames", sound.len());
    reader.collect(0.1).await;
    reader.wait(|m| matches!(m, ServerMsg::Decoded { id: Some(1), .. })).await;
    let radios = two.radios().await;
    assert!(radios[0]["trouble"].is_null() && radios[0]["crashes"] == 2, "{radios:?}");
    other.left_in_peace(0.3).await;

    // Tuning goes on as well.
    me.send(ClientMsg::Change { id: 1, spec: usb(ONE + 1000.0) }).await;
    assert!(!me.audio(mine, 0.5).await.is_empty());
}

#[tokio::test]
async fn an_engine_can_be_stopped_and_given_other_work_while_it_waits() {
    let two = Two::start().await;
    let cookie = two.server.sign_in().await;
    let mut me = two.server.visitor(1).await;
    two.a.crashes.store(1, Ordering::Relaxed);
    sleep(Duration::from_millis(300)).await;
    // The new decoder is not lost, and a receiver opened now sounds later.
    two.change(&cookie, |r| r[0]["bands"][0]["background"] = serde_json::json!([["test", ONE]])).await;
    let stream = me.open(1, usb(ONE)).await;
    sleep(Duration::from_millis(900)).await;
    assert!(!me.audio(stream, 0.6).await.is_empty());
    me.wait(|m| matches!(m, ServerMsg::Decoded { id: None, .. })).await;

    two.a.crashes.store(1, Ordering::Relaxed);
    sleep(Duration::from_millis(300)).await;
    let began = Instant::now();
    two.server.hub.stop_engine();
    assert!(began.elapsed() < Duration::from_millis(500), "it doesn't wait for its turn first");
}

#[tokio::test]
async fn who_is_back_in_time_when_that_crashes_goes_to_live() {
    let two = Two::start().await;
    let mut me = two.server.visitor(1).await;
    let stream = me.open(1, usb(ONE)).await;
    sleep(Duration::from_millis(1500)).await;
    me.send(ClientMsg::Seek { seconds_ago: 1.0 }).await;
    me.wait(|m| matches!(m, ServerMsg::Playhead { live: false, .. })).await;
    // Both engines of this radio read from it; whichever comes first.
    two.a.crashes.store(2, Ordering::Relaxed);
    me.wait(|m| matches!(m, ServerMsg::Playhead { live: true, .. })).await;
    sleep(Duration::from_millis(1200)).await;
    me.collect(0.1).await;
    assert!(!me.audio(stream, 0.5).await.is_empty());
}

#[tokio::test]
async fn who_was_heard_stays_known_as_far_as_anyone_may_know() {
    let two = Two::start_with(SETTINGS, "", "owner_only = true").await;
    let (server, cookie) = (&two.server, two.server.sign_in().await);
    // Made-up call signs, from a decoder of the radio they are heard with.
    let hears = |radio: usize, call: &str, topic| {
        let tuner = &server.hub.tuners()[radio];
        let now = tuner.bands.now();
        let at = cq_proto::At { epoch: now.epoch.id, sample: tuner.bench.radio.span().1.sample };
        let place = cq_proto::decoder::Position { lat: 42.5, lon: -71.0, radius_km: 99.0, altitude_ft: None };
        let payload = Payload::Message {
            text: format!("CQ {call} FN42"),
            from: Some(call.into()),
            to: None,
            position: Some(place),
        };
        let (decoder, freq_hz) = ("ft8".into(), now.epoch.center_hz);
        let item = cq_proto::Decoded { decoder, at, freq_hz, snr_db: Some(-9.0), drift: None, topic, payload };
        tuner.memory.keep(&item, now.epoch.rate);
        item
    };
    let ask = async |what: &str, cookie: &str| {
        let (status, text) = server.settings(&format!("GET /api/heard{what}"), "", cookie).await;
        assert_eq!(status, 200, "{what}: {text}");
        text
    };
    let late = hears(0, "K1ABC", Topic::HamContact);
    hears(1, "W9XYZ", Topic::HamContact);
    hears(0, "K7AIR", Topic::Aircraft);
    let first = ask("", "").await;
    assert!(first.contains("K1ABC") && first.contains("Band one"), "{first}");
    assert!(!first.contains("W9XYZ") && !first.contains("four") && !first.contains("K7AIR"), "{first}");
    let whole = ask("?since=0", &cookie).await;
    assert!(whole.contains("W9XYZ") && whole.contains("Band four") && !whole.contains("K7AIR"), "{whole}");

    // Long enough to have been listening there.
    sleep(Duration::from_millis(1200)).await;
    // The band changes, and a decoder is only now done with what it heard before.
    let mut owner = server.greeted(200, &[("cookie", &cookie)]).await.0;
    owner.send(ClientMsg::AskBand { band: "three".into() }).await;
    owner.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    sleep(Duration::from_millis(700)).await;
    let mut late = late;
    late.payload = Payload::Message { text: "CQ N0CALL".into(), from: Some("N0CALL".into()), to: None, position: None };
    server.hub.tuners()[0].memory.keep(&late, RATE);
    sleep(Duration::from_secs(6)).await;
    let json: serde_json::Value = serde_json::from_str(&ask("", "").await).expect("json");
    let one = json["bands"].as_array().expect("a list").iter().position(|b| b[0] == "one").expect("known");
    let bands: Vec<_> =
        json["heard"].as_array().expect("a list").iter().map(|h| (h[5].clone(), h[2].clone())).collect();
    assert_eq!(bands, [("K1ABC".into(), one.into()), ("N0CALL".into(), one.into())]);
    assert!(json["on"].as_array().expect("a list").len() >= 2, "the radio was on two bands: {json}");

    // The owner takes one band for themselves and opens the other. That counts at once.
    two.change(&cookie, |radios| {
        radios[0]["bands"][0]["owner_only"] = true.into();
        radios[1]["bands"][0]["owner_only"] = false.into();
    })
    .await;
    let after = ask("", "").await;
    assert!(!after.contains("K1ABC") && !after.contains("Band one") && after.contains("W9XYZ"), "{after}");

    for bad in
        ["?since=", "?since=-1", "?since=1e400", "?since=now", "?since=99999999999999999999999", "?since=1&since=2"]
    {
        assert_eq!(server.settings(&format!("GET /api/heard{bad}"), "", "").await.0, 400, "{bad}");
    }
    ask("?since=18446744073709551615", "").await;

    let forget = r#"{"do":"forget"}"#;
    assert_eq!(server.settings("POST /api/heard", forget, "").await.0, 401);
    assert_eq!(server.settings("POST /api/heard", "{}", &cookie).await.0, 400);
    let elsewhere = format!(
        "POST /api/heard HTTP/1.1\r\nHost: {}\r\nOrigin: http://elsewhere\r\nCookie: {cookie}\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{forget}",
        server.at,
        forget.len()
    );
    assert!(server.request(elsewhere).await.starts_with("HTTP/1.1 403"));
    assert!(ask("", "").await.contains("W9XYZ"));
    assert_eq!(server.settings("POST /api/heard", forget, &cookie).await.0, 200);
    assert!(!ask("", &cookie).await.contains("W9XYZ"));
    // Not at all, by the settings, and then again.
    let station = |forget: bool| format!(r#"{{"forget_heard":{forget}}}"#);
    for (off, kept) in [(true, false), (false, true)] {
        assert_eq!(server.settings("PUT /api/station", &station(off), &cookie).await.0, 200);
        hears(1, "W9XYZ", Topic::HamContact);
        sleep(Duration::from_millis(5100)).await;
        assert_eq!(ask("", "").await.contains("W9XYZ"), kept);
    }
    server.hub.stop_engine();
    let files: Vec<_> = std::fs::read_dir(server.data.join("heard")).expect("a folder").collect();
    assert_eq!(files.len(), 1, "written when it stops");
}
