use super::*;
use cq_proto::{At, Decoded};
use serde_json::{Value, json};

const RECORDED: Item = Item {
    id: 0,
    kind: ItemKind::Recording,
    decoder: String::new(),
    freq_hz: ONE,
    mode: None,
    at_ms: 0,
    seconds: 1.0,
    width: 0,
    height: 0,
    bytes: 0,
    topic: Topic::PrivateSpeech,
    asked: false,
    hidden: false,
};

fn days_ago(days: u64) -> u64 {
    cq_server::hub::now_ms() - days * 24 * 60 * 60 * 1000 - 1000
}

impl Server {
    async fn kept(&self, what: &str, body: Value, cookie: &str) -> Value {
        let body = if body.is_null() { String::new() } else { body.to_string() };
        let (status, text) = self.settings(&format!("{what} /api/kept"), &body, cookie).await;
        assert_eq!(status, 200, "{body}: {text}");
        serde_json::from_str(&text).expect("json")
    }

    async fn choose(&self, id: &str, was: &str, now: &str, cookie: &str) -> Value {
        self.kept("PUT", json!({ "id": id, "was": was, "now": now }), cookie).await
    }

    fn hears(&self, call: &str, seconds_ago: u64) {
        let tuner = &self.hub.tuners()[0];
        let (epoch, newest) = (tuner.bands.now().epoch, tuner.bench.radio.span().1);
        let at = At { sample: newest.sample.saturating_sub(seconds_ago * u64::from(epoch.rate)), ..newest };
        let payload =
            Payload::Message { text: format!("CQ {call} FN42"), from: Some(call.into()), to: None, position: None };
        let (decoder, topic) = ("ft8".into(), Topic::HamContact);
        let item = Decoded { decoder, at, freq_hz: epoch.center_hz, snr_db: None, drift: None, topic, payload };
        tuner.memory.keep(&item, epoch.rate);
    }

    fn gallery(&self) -> Vec<(ItemKind, u64)> {
        let all = self.hub.workshop.gallery.list(Role::Owner, u64::MAX, 99, |_| true);
        all.iter().rev().map(|i| (i.kind, i.at_ms)).collect()
    }
}

fn kind<'a>(all: &'a Value, id: &str) -> &'a Value {
    all["kinds"].as_array().expect("a list").iter().find(|k| k["id"] == id).expect("there")
}

fn texts(m: &ServerMsg) -> usize {
    if let ServerMsg::Earlier { items } = m { items.len() } else { 0 }
}

#[tokio::test]
async fn what_is_kept_is_the_owners_business() {
    let team = people::Team::start().await;
    let server = &team.server;
    server.hears("K1ABC", 0);
    let change = r#"{"id":"messages","was":"15m","now":"5m"}"#;
    let clear = r#"{"clear":["messages","heard","history","pictures","recordings"]}"#;
    for (cookie, want) in [("", 401), (team.helper.as_str(), 403)] {
        for (what, body) in [("GET", ""), ("PUT", change), ("POST", clear)] {
            assert_eq!(server.settings(&format!("{what} /api/kept"), body, cookie).await.0, want, "{what}");
        }
    }
    let elsewhere = |what: &str, body: &str| {
        let (at, length, cookie) = (server.at, body.len(), &team.owner);
        server.request(format!(
            "{what} /api/kept HTTP/1.1\r\nHost: {at}\r\nOrigin: http://evil.example\r\nCookie: {cookie}\r\n\
             Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        ))
    };
    assert!(elsewhere("PUT", change).await.starts_with("HTTP/1.1 403"));
    assert!(elsewhere("POST", clear).await.starts_with("HTTP/1.1 403"));

    for (what, body, want) in [
        ("PUT", r#"{"id":"messages","was":"15m","now":"1000000m"}"#, 422),
        ("PUT", r#"{"id":"messages","was":"15m","now":""}"#, 422),
        ("PUT", r#"{"id":"history","was":"1.073741824gb","now":"6gb"}"#, 422),
        ("PUT", r#"{"id":"heard","was":"24h","now":"5m"}"#, 422),
        ("PUT", r#"{"id":"messages","was":"60m","now":"5m"}"#, 409),
        ("PUT", r#"{"id":"bookmarks","was":"","now":""}"#, 400),
        ("PUT", r#"{"id":"messages","now":"5m"}"#, 400),
        ("PUT", r#"{"id":"messages","was":15,"now":5}"#, 400),
        ("POST", r#"{"clear":["messages","people"]}"#, 400),
        ("POST", r#"{"clear":"all"}"#, 400),
        ("POST", "[]", 400),
        ("POST", "", 400),
    ] {
        assert_eq!(server.settings(&format!("{what} /api/kept"), body, &team.owner).await.0, want, "{what} {body}");
    }
    let long = format!(r#"{{"clear":[{}"messages"]}}"#, r#""messages","#.repeat(200));
    assert_eq!(server.settings("POST /api/kept", &long, &team.owner).await.0, 413);

    let all = server.kept("GET", Value::Null, &team.co_owner).await;
    assert!(all["disk_free"].as_u64().is_some_and(|b| b > 0), "{all}");
    let ids: Vec<_> = all["kinds"].as_array().expect("a list").iter().map(|k| k["id"].clone()).collect();
    assert_eq!(ids, ["history", "messages", "heard", "pictures", "recordings"]);
    let messages = kind(&all, "messages");
    assert_eq!(
        (&messages["keep"], &messages["items"], &messages["restart"]),
        (&json!("15m"), &json!(1), &json!(false))
    );
    assert_eq!(messages["choices"][1], json!({ "value": "15m", "name": "15 minutes" }));
    let history = kind(&all, "history");
    assert!(history["reaches_s"].is_u64() && history["items"].is_null(), "{history}");
    assert_eq!(kind(&all, "heard")["items"], 1);
}

#[tokio::test]
async fn a_shorter_time_deletes_at_once_and_the_choice_lasts() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let gallery = &server.hub.workshop.gallery;
    for (kind, days) in
        [(ItemKind::Picture, 9), (ItemKind::Recording, 9), (ItemKind::Picture, 2), (ItemKind::Recording, 2)]
    {
        assert!(gallery.add(Item { kind, at_ms: days_ago(days), ..RECORDED }, b"something"));
    }
    let count = |kind| server.gallery().iter().filter(|(k, _)| *k == kind).count();
    let pictures = server.choose("pictures", "30d", "7d", &cookie).await;
    assert_eq!((count(ItemKind::Picture), count(ItemKind::Recording)), (1, 2));
    assert_eq!((&kind(&pictures, "pictures")["items"], &kind(&pictures, "pictures")["bytes"]), (&json!(1), &json!(9)));
    server.choose("recordings", "30d", "1d", &cookie).await;
    assert_eq!((count(ItemKind::Picture), count(ItemKind::Recording)), (1, 0));
    // Someone else chose first.
    let late = r#"{"id":"pictures","was":"30d","now":"1d"}"#;
    assert_eq!(server.settings("PUT /api/kept", late, &cookie).await.0, 409);
    assert_eq!(count(ItemKind::Picture), 1);

    // The other pages see it too: it is the same setting.
    server.hears("K1ABC", 0);
    let heard = server.choose("heard", "24h", "off", &cookie).await;
    assert_eq!((&kind(&heard, "heard")["keep"], &kind(&heard, "heard")["items"]), (&json!("off"), &json!(0)));
    assert!(server.settings("GET /api/station", "", &cookie).await.1.contains(r#""forget_heard":true"#));

    let memory = || server.hub.tuners()[0].history_bytes();
    assert_eq!(memory(), 1 << 30, "as the command line says");
    server.choose("history", "1.073741824gb", "0.5gb", &cookie).await;
    assert_eq!(memory(), 500_000_000);
    let radios = server.settings("GET /api/radios", "", &cookie).await.1;
    assert!(radios.contains(r#""history_bytes":500000000"#));
    server.choose("messages", "15m", "60m", &cookie).await;

    // After a restart.
    let radio = SimRadio::tones(ONE, RATE, &[1000.0], Duration::from_secs(60));
    let again = tempfile::tempdir().expect("a folder");
    for file in ["kept.toml", "station.toml"] {
        std::fs::copy(server.data.join(file), again.path().join(file)).expect("kept");
    }
    let config = Config::parse(SETTINGS).expect("settings");
    let hub = Hub::start(config, stand_in::parts(radio), again.path()).expect("starts");
    assert_eq!(hub.tuners()[0].history_bytes(), 500_000_000);
    let keeping = &hub.workshop.keeping;
    assert_eq!((keeping.message_seconds(), keeping.days(ItemKind::Picture)), (3600, 7));
    assert_eq!((hub.workshop.gallery.days(ItemKind::Picture), hub.workshop.gallery.days(ItemKind::Recording)), (7, 1));
    hub.stop_engine();
}

#[tokio::test]
async fn messages_go_when_their_time_is_up_and_not_with_the_history() {
    let radio = SimRadio::tones(ONE, RATE, &[1000.0], Duration::from_secs(60)).on_for(Duration::from_secs(3600));
    let setups = radio.setups.clone();
    let server = Server::start_on(SETTINGS, "", stand_in::parts(radio), setups).await;
    let cookie = server.sign_in().await;
    server.hears("K1ABC", 600);
    server.hears("W9XYZ", 60);
    server.hears("K7DEF", 1200);
    sleep(Duration::from_millis(700)).await;
    let all = server.kept("GET", Value::Null, &cookie).await;
    assert_eq!(kind(&all, "messages")["items"], 2, "15 minutes, though the radio is kept for one");
    assert_eq!(kind(&all, "history")["reaches_s"], 60);
    let mut early = server.visitor(1).await;
    early.wait(|m| texts(m) == 2).await;

    let all = server.choose("messages", "15m", "5m", &cookie).await;
    assert_eq!(kind(&all, "messages")["items"], 1);
    server.kept("POST", json!({ "clear": ["history"] }), &cookie).await;
    sleep(Duration::from_millis(700)).await;
    let all = server.kept("GET", Value::Null, &cookie).await;
    assert_eq!(kind(&all, "messages")["items"], 1, "it can't be played any more, but still be read");
    assert!(kind(&all, "history")["reaches_s"].as_u64().is_some_and(|s| s <= 5), "{all}");
    early.wait(|m| matches!(m, ServerMsg::History { seconds: 0..=5 })).await;
    let mut late = server.visitor(2).await;
    late.wait(|m| texts(m) == 1).await;
}

#[tokio::test]
async fn clearing_takes_only_what_was_asked_for_and_reaches_every_page() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let gallery = &server.hub.workshop.gallery;
    let fill = || {
        for kind in [ItemKind::Picture, ItemKind::Recording] {
            assert!(gallery.add(Item { kind, at_ms: days_ago(0), ..RECORDED }, b"something"));
        }
    };
    let kinds = || server.gallery().into_iter().map(|(k, _)| k).collect::<Vec<_>>();
    let files = || std::fs::read_dir(server.data.join("gallery")).expect("a folder").count();
    fill();
    let cleared = server.kept("POST", json!({ "clear": ["pictures"] }), &cookie).await;
    assert_eq!((kinds(), files()), (vec![ItemKind::Recording], 2));
    assert_eq!((&kind(&cleared, "pictures")["items"], &kind(&cleared, "recordings")["items"]), (&json!(0), &json!(1)));
    server.kept("POST", json!({ "clear": ["recordings"] }), &cookie).await;
    fill();
    server.kept("POST", json!({ "clear": ["recordings"] }), &cookie).await;
    assert_eq!((kinds(), files()), (vec![ItemKind::Picture], 2));

    let mark = r#"{"add":[{"name":"A net","freq_hz":1000000.0,"mode":"LSB"}]}"#;
    assert_eq!(server.settings("POST /api/bookmarks", mark, &cookie).await.0, 200);
    let settings = || {
        let mut all: Vec<_> = std::fs::read_dir(&server.data).expect("a folder").flatten().collect();
        all.retain(|e| e.path().is_file());
        all.sort_by_key(|e| e.file_name());
        all.iter().map(|e| (e.file_name(), std::fs::read(e.path()).expect("reads"))).collect::<Vec<_>>()
    };
    let before = settings();
    let volume = async || {
        let text = server.settings("GET /api/heard", "", "").await.1;
        serde_json::from_str::<Value>(&text).expect("json")["volume"].clone()
    };
    let old_volume = volume().await;

    let (mut visitor, mut owner) = (server.visitor(1).await, server.greeted(200, &[("cookie", &cookie)]).await.0);
    server.hears("K1ABC", 0);
    server.hears("W9XYZ", 0);
    // Not the first minute: such a page would load itself again too soon.
    let everything = json!({ "clear": ["history", "messages", "heard", "pictures", "recordings", "pictures"] });
    let all = server.kept("POST", everything, &cookie).await;
    for id in ["messages", "heard", "pictures", "recordings"] {
        assert_eq!(kind(&all, id)["items"], 0, "{id}");
    }
    assert_ne!(volume().await, old_volume, "pages that ask again forget who was heard");
    assert_eq!((settings(), files()), (before, 0));
    let short = |m: &ServerMsg| matches!(m, ServerMsg::History { seconds: 0..=2 });
    visitor.wait(short).await;
    owner.wait(short).await;
    assert_eq!(server.hub.listeners(), 2, "nobody is sent away in their first minute");
    server.hub.renew_pages(cq_server::hub::now_ms() + 66_000);
    assert_eq!(visitor.last_words().await, cq_server::hub::OUT_OF_DATE);
    owner.wait(|m| matches!(m, ServerMsg::History { .. })).await;
    // Those who come after that see nothing of it, and stay.
    let mut late = server.visitor(2).await;
    server.hub.renew_pages(cq_server::hub::now_ms() + 660_000);
    let got = late.collect(1.5).await;
    assert!(got.iter().all(|g| !matches!(g, Got::End)) && got.len() > 1);
    assert!(got.iter().all(|g| if let Got::Message(m) = g { texts(m) == 0 } else { true }));
}
