//! What the owner sees of how the station is, and what visitors see it called.

use super::*;
use cq_proto::{Decoder, DecoderInfo, Epoch};
use cq_server::{
    overview::{Lasting, Need},
    parts::{Decoders, stand_in::TestDecoders},
};
use std::sync::atomic::AtomicBool;

const ALWAYS: &str = "[[bands]]\nid = \"one\"";

/// Decoders whose programs can be taken away.
#[derive(Default)]
struct Fussy {
    no_program: AtomicBool,
    no_captions: AtomicBool,
    fails: AtomicBool,
}

impl Decoders for Fussy {
    fn all(&self) -> Vec<DecoderInfo> {
        TestDecoders.all()
    }
    fn unavailable(&self, id: &str) -> Option<String> {
        let gone = if id == "captions" { &self.no_captions } else { &self.no_program };
        gone.load(Ordering::Relaxed).then(|| "the program is not installed".into())
    }
    fn fails(&self, id: &str) -> bool {
        id == "test" && self.fails.load(Ordering::Relaxed)
    }
    fn create(&self, id: &str, freq_hz: f64, epoch: Epoch) -> Result<Box<dyn Decoder>, String> {
        TestDecoders.create(id, freq_hz, epoch)
    }
}

struct Watched {
    server: Server,
    radio: Arc<SimRadio>,
    decoders: Arc<Fussy>,
}

impl Watched {
    /// One that always decodes, has captions, and believes no proxy.
    async fn start() -> Self {
        let settings = format!("speech = \"127.0.0.1:1\"\n{SETTINGS}")
            .replace("trusted_proxies = [\"127.0.0.1\"]", "trusted_proxies = []")
            .replace(ALWAYS, &format!("{ALWAYS}\nbackground = [[\"test\", 1000000.0]]"));
        let radio = Arc::new(SimRadio::tones(ONE, RATE, &[1000.0], Duration::from_secs(60)));
        let decoders = Arc::new(Fussy::default());
        let parts = Parts { decoders: decoders.clone(), ..stand_in::several(vec![("", radio.clone())]) };
        let server = Server::start_on(&settings, "", parts, radio.setups.clone()).await;
        Self { server, radio, decoders }
    }

    /// What it would say if everything went on like now for so long.
    fn after(&self, seconds: u64) -> Vec<Need> {
        let (hub, now) = (&self.server.hub, std::time::Instant::now());
        let all: Vec<Lasting> = hub.overview.look(hub, now + Duration::from_secs(seconds));
        all.into_iter().map(|l| l.need).collect()
    }

    /// Nothing before so many seconds, something then, and nothing once it is over.
    fn told_after(&self, seconds: u64, over: impl FnOnce()) -> Need {
        assert_eq!(self.after(0), [], "too soon");
        assert_eq!(self.after(seconds - 2), [], "too soon");
        let mut needs = self.after(seconds + 1);
        assert_eq!(needs.len(), 1, "{needs:?}");
        over();
        needs.remove(0)
    }

    async fn is_over(&self) {
        for _ in 0..60 {
            if self.after(100_000).is_empty() {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("it goes on: {:?}", self.after(100_000));
    }
}

#[tokio::test]
async fn a_radio_that_stopped_needs_the_owner_until_it_is_back() {
    let w = Watched::start().await;
    assert_eq!(w.after(100_000), [], "all is well");
    let trouble = |why: Option<&str>| *w.radio.trouble.lock().expect("lock") = why.map(String::from);
    trouble(Some("nobody answers at 192.168.7.7"));
    w.server.hub.tuners()[0].look();
    let need = w.told_after(30, || trouble(None));
    assert!(matches!(&need, Need::Radio { .. }), "{need:?}");
    w.is_over().await;
}

#[tokio::test]
async fn a_program_that_is_missing_needs_the_owner_until_it_is_there() {
    let w = Watched::start().await;
    w.decoders.no_program.store(true, Ordering::Relaxed);
    let need = w.told_after(60, || w.decoders.no_program.store(false, Ordering::Relaxed));
    let Need::Program { band, decoders, .. } = &need else { panic!("{need:?}") };
    assert!(band == "one" && decoders.iter().eq(["test"]), "{need:?}");
    w.is_over().await;
}

#[tokio::test]
async fn a_program_that_only_fails_needs_the_owner_while_its_band_is_on() {
    let w = Watched::start().await;
    w.decoders.fails.store(true, Ordering::Relaxed);
    let need = w.told_after(180, || w.decoders.fails.store(false, Ordering::Relaxed));
    let Need::Failing { band, decoders, .. } = &need else { panic!("{need:?}") };
    assert!(band == "one" && decoders.iter().eq(["test"]), "{need:?}");
    w.is_over().await;
    // Nothing runs for a band that is off, so what was long ago means nothing.
    w.decoders.fails.store(true, Ordering::Relaxed);
    let tuner = w.server.hub.tuners().remove(0);
    let two = tuner.device().bands().into_iter().find(|b| b.id == "two").expect("another band");
    let wish = tuner.bands.expect(&two, "the owner");
    tokio::task::spawn_blocking(move || tuner.go(&two, wish)).await.expect("runs").expect("moves");
    w.is_over().await;
}

#[tokio::test]
async fn captions_that_do_not_answer_need_the_owner_until_they_do() {
    let w = Watched::start().await;
    w.decoders.no_captions.store(true, Ordering::Relaxed);
    let need = w.told_after(120, || w.decoders.no_captions.store(false, Ordering::Relaxed));
    assert_eq!(need, Need::Captions);
    w.is_over().await;
}

#[tokio::test]
async fn a_proxy_that_is_not_listed_needs_the_owner_while_people_come_through_it() {
    let w = Watched::start().await;
    // These say whom they come from, but this proxy isn't believed.
    let (one, two) = (w.server.visitor(1).await, w.server.visitor(2).await);
    let need = w.told_after(120, || drop((one, two)));
    assert_eq!(need, Need::Proxy);
    w.is_over().await;
    let listed = Server::start().await;
    let _one = listed.visitor(1).await;
    let later = std::time::Instant::now() + Duration::from_secs(1000);
    listed.hub.overview.look(&listed.hub, std::time::Instant::now());
    assert_eq!(listed.hub.overview.look(&listed.hub, later), [], "one that is listed is fine");
}

#[tokio::test]
async fn a_gallery_that_fills_up_needs_the_owner() {
    let settings = format!("gallery_gb = 0.00001\n{SETTINGS}"); // 10 kB
    let server = Server::start_with(&settings, 60).await;
    let gallery = &server.hub.workshop.gallery;
    let picture = Item {
        id: 0,
        kind: ItemKind::Picture,
        decoder: "test-picture".into(),
        freq_hz: ONE,
        mode: None,
        at_ms: 0,
        seconds: 1.0,
        width: 1,
        height: 1,
        bytes: 0,
        topic: Topic::HamContact,
        asked: false,
        hidden: false,
    };
    assert!(gallery.add(picture, &[0; 9500]));
    let look = |s| server.hub.overview.look(&server.hub, std::time::Instant::now() + Duration::from_secs(s));
    assert!(look(0).is_empty() && look(598).is_empty());
    let told = look(601);
    assert!(matches!(told[..], [Lasting { need: Need::Gallery, .. }]), "{told:?}");
    gallery.remove(&gallery.list(Role::Owner, u64::MAX, 9, |_| true).iter().map(|i| i.id).collect::<Vec<_>>());
    assert!(look(100_000).is_empty());
}

#[tokio::test]
async fn the_overview_is_for_the_owner_and_holds_no_secrets() {
    let w = Watched::start().await;
    let cookie = w.server.sign_in().await;
    let hush = r#"{"mqtt_password": "hush-hush"}"#;
    assert_eq!(w.server.settings("PUT /api/station/secrets", hush, &cookie).await.0, 200);
    let mine = r#"{"mqtt": true, "mqtt_host": "192.168.7.8", "mqtt_user": "somebody"}"#;
    assert_eq!(w.server.settings("PUT /api/station", mine, &cookie).await.0, 200);
    *w.radio.trouble.lock().expect("lock") = Some("nobody answers at 192.168.7.7".into());
    let _one = w.server.visitor(1).await;
    w.server.hub.tuners()[0].look();
    w.after(1000);

    assert_eq!(w.server.settings("GET /api/overview", "", "").await.0, 401);
    let helper = r#"{"do": "add", "name": "Hana", "rank": "helper", "key": "seven quiet geese"}"#;
    assert_eq!(w.server.settings("POST /api/people", helper, &cookie).await.0, 200);
    let body = r#"{"name": "Hana", "key": "seven quiet geese"}"#;
    let reply = w.server.post("/api/sign-in", body, "").await;
    let hana = reply.split("set-cookie: ").nth(1).and_then(|c| c.split(';').next()).expect("a cookie");
    assert_eq!(w.server.settings("GET /api/overview", "", hana).await.0, 403);

    let (status, text) = w.server.settings("GET /api/overview", "", &cookie).await;
    assert_eq!(status, 200, "{text}");
    let key = std::fs::read_to_string(w.server.data.join("owner-key")).expect("key");
    for secret in ["192.168", "127.0.0.1", "10.0.0.", "hush", "somebody", "Hana", key.trim()] {
        assert!(!text.contains(secret), "{secret} is in {text}");
    }
    let all: serde_json::Value = serde_json::from_str(&text).expect("json");
    assert_eq!((&all["visitors"], &all["radios"][0]["ok"]), (&1.into(), &false.into()), "{all}");
    assert_eq!((&all["radios"][0]["band"], &all["at_work"][0]), (&"Band one".into(), &"test".into()), "{all}");
    assert!(all["disk_free"].as_u64() > Some(0) && all["memory"].as_u64() > Some(0), "{all}");
}

#[tokio::test]
async fn it_says_what_each_decoder_found_on_each_band() {
    let w = Watched::start().await;
    let cookie = w.server.sign_in().await;
    for _ in 0..60 {
        let (_, text) = w.server.settings("GET /api/overview", "", &cookie).await;
        let all: serde_json::Value = serde_json::from_str(&text).expect("json");
        if all["found"]["one"]["test"][0].as_u64() > Some(1) {
            let ago = all["now_ms"].as_u64().expect("now") - all["found"]["one"]["test"][1].as_u64().expect("last");
            return assert!(ago < 10_000 && all["found"]["two"].is_null(), "{all}");
        }
        sleep(Duration::from_millis(100)).await;
    }
    panic!("nothing was found");
}

#[tokio::test]
async fn the_name_and_sentence_count_at_once_and_after_a_restart() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let name = |hello: ServerMsg| match hello {
        ServerMsg::Welcome { station, .. } => station,
        other => panic!("{other:?}"),
    };
    assert_eq!(name(server.greeted(1, &[]).await.1), "Test", "as in config.toml");
    assert!(server.get("/").await.contains("<title>Test</title>"));
    let mine = r#"{"name": " Hill  top ", "about": "A long wire above a barn."}"#;
    let (status, text) = server.settings("PUT /api/station", mine, &cookie).await;
    assert!(
        status == 200 && text.contains(r#""name":"Hill top""#) && text.contains(r#""usual_name":"Test""#),
        "{text}"
    );
    assert_eq!(name(server.greeted(1, &[]).await.1), "Hill top");
    let page = server.get("/").await;
    assert!(page.contains("<title>Hill top</title><p>A long wire above a barn."), "{page}");
    for bad in [r#"{"name": "a\u202eb"}"#.to_owned(), serde_json::json!({ "about": "x".repeat(141) }).to_string()] {
        assert_eq!(server.settings("PUT /api/station", &bad, &cookie).await.0, 422, "{bad}");
    }
    let kept = cq_server::reports::station::Station::open(&server.data).expect("read again");
    assert_eq!((&*kept.name, &*kept.about), ("Hill top", "A long wire above a barn."));
    assert_eq!(server.settings("PUT /api/station", "{}", &cookie).await.0, 200);
    assert!(server.get("/").await.contains("<title>Test</title>"), "without one, the old name is back");
}
