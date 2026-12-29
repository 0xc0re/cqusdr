//! Hearing places that are on no list of the owner's, but on those for the map.

use super::*;
use serde_json::{Value, json};
use std::sync::{Mutex, atomic::AtomicUsize};

const BAND: &str = r#"{"low_hz":950000,"high_hz":1050000}"#;
const POND: &str = "pond.receiver.example";
/// The start of what `printf 'kiwisdr http pond.receiver.example 8073' | sha256sum` says.
const POND_ID: &str = "at:9fcf575da48a32e6";

/// The two sites with the lists.
struct Lists {
    kiwis: Mutex<Vec<&'static str>>,
    asked: AtomicUsize,
    raw: Mutex<Option<String>>,
}

impl Fetch for Lists {
    fn fetch(&self, sheet: Sheet, _: Claim) -> BoxFuture<'static, Result<Vec<u8>, Trouble>> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let receiver = |host: &&str| {
            json!({
                "offline": "no", "status": "active", "ext_api": "4", "freq_offset": "0", "gps": "(41.2, -81.6)",
                "bands": "0-30000000", "url": format!("http://{host}:8073"), "name": host[..4],
            })
        };
        let kiwis: Vec<Value> = self.kiwis.lock().expect("hosts").iter().map(receiver).collect();
        let text = match sheet.band {
            None => {
                let raw = self.raw.lock().expect("text").clone();
                raw.unwrap_or_else(|| format!("var kiwisdr_com = {}", json!(kiwis)))
            }
            Some(_) => "var receivers = []".into(),
        };
        Box::pin(async move { Ok(text.into_bytes()) })
    }
}

struct Map {
    station: Station,
    lists: Arc<Lists>,
    cookie: String,
}

impl Map {
    async fn start() -> Self {
        let lists = Arc::new(Lists {
            kiwis: Mutex::new(vec![POND, "lark.receiver.example"]),
            asked: AtomicUsize::new(0),
            raw: Mutex::default(),
        });
        let station = Station::start_with(|parts| Parts { directory: Some(lists.clone()), ..parts }).await;
        let cookie = station.server.sign_in().await;
        Self { station, lists, cookie }
    }

    async fn json(&self, what: &str, body: &str) -> Value {
        let (status, text) = self.station.server.settings(what, body, &self.cookie).await;
        assert_eq!(status, 200, "{what}: {text}");
        serde_json::from_str(text.trim()).expect("json")
    }

    /// Open the map, and what it calls these hosts.
    async fn ids(&self, hosts: &[&str]) -> Vec<String> {
        let map = self.json("POST /api/elsewhere/map", BAND).await;
        let id = |host: &&str| {
            let place = map["places"].as_array().expect("places").iter().find(|p| p["host"] == **host);
            place.unwrap_or_else(|| panic!("no {host}"))["id"].as_str().expect("an id").to_string()
        };
        hosts.iter().map(id).collect()
    }

    /// Put the pond on the owner's list, as `Keep` does.
    async fn keep(&self, name: &str) {
        let mut now = self.json("GET /api/elsewhere", "").await;
        let new = json!({ "name": name, "kind": "kiwisdr", "host": POND, "port": 8073 });
        now["places"].as_array_mut().expect("places").push(new);
        let change = json!({ "revision": now["revision"], "places": now["places"] });
        self.json("PUT /api/elsewhere", &change.to_string()).await;
    }

    async fn never(&self, hosts: &[&str]) {
        let now = self.json("GET /api/elsewhere/never", "").await;
        let change = json!({ "revision": now["revision"], "hosts": hosts });
        self.json("PUT /api/elsewhere/never", &change.to_string()).await;
    }

    fn visits(&self) -> (usize, usize) {
        (self.station.places.visits(POND), self.station.places.here(POND))
    }
}

#[tokio::test]
async fn a_place_from_the_map_is_heard_by_its_id_alone() {
    let map = Map::start().await;
    let mut owner = map.station.listening().await;
    let unknown = "at:0123456789abcdef";
    let long = format!("at:{}", "x".repeat(3000));
    for (id, words) in [
        (unknown, "no longer on the map"),
        (&*long, "no longer on the map"),
        (POND, "not on the list"),
        ("http://pond.receiver.example:8073/", "not on the list"),
    ] {
        owner.send(ask(1, &[id], Play::Best, None)).await;
        let said = owner.error().await;
        assert!(said.contains(words) && said.len() < 200, "{said}");
    }
    let ids = map.ids(&[POND, "lark.receiver.example"]).await;
    let (pond, lark) = (ids[0].as_str(), ids[1].as_str());
    owner.send(ask(1, &[pond; 4], Play::Best, None)).await;
    assert!(owner.error().await.contains("3 other places"));
    owner.send(ask(1, &[pond], Play::Best, Some(lark))).await;
    assert!(owner.error().await.contains("none of the places"));
    assert_eq!(map.visits(), (0, 0));

    owner.send(ask(1, &[pond, pond], Play::Best, Some(pond))).await;
    let now = owner.told(|now| now.late_ms > 0 && now.at(pond).share > 0.9).await;
    assert_eq!((now.places.len(), map.visits()), (2, (1, 1)));
    // One of the owner's list beside it, and the first goes on.
    owner.send(ask(1, &[pond, "hill"], Play::Best, None)).await;
    owner.told(|now| now.places.len() == 3 && now.at("hill").state == PlaceState::LiningUp).await;
    assert_eq!(map.visits(), (1, 1));
}

#[tokio::test]
async fn kept_while_it_is_heard_it_goes_on_under_its_new_name() {
    let map = Map::start().await;
    let mut owner = map.station.listening().await;
    let pond = &*map.ids(&[POND]).await.remove(0);
    owner.send(ask(1, &[pond], Play::Best, Some(pond))).await;
    owner.told(|now| now.late_ms > 0 && now.at(pond).share > 0.9).await;
    map.keep("My pond").await;
    // At once, when the page still has the id of before.
    owner.send(ask(1, &[pond], Play::Blend, Some(pond))).await;
    let now = owner.told(|now| now.play == Some(Play::Blend) && now.places.iter().any(|p| p.id == "my-pond")).await;
    assert_eq!(now.at("my-pond").share, 1.0, "it is still the only one: {now:?}");
    // And later, by either.
    for id in [pond, "my-pond"] {
        owner.send(ask(1, &[id], Play::Best, Some(id))).await;
        owner.told(|now| now.play == Some(Play::Best) && now.at("my-pond").share == 1.0).await;
        owner.send(ask(1, &[id], Play::Blend, Some(OURS))).await;
        owner.told(|now| now.play == Some(Play::Blend) && now.at(OURS).share == 1.0).await;
    }
    assert_eq!(map.visits(), (1, 1));
    // Taken off again, as Undo does, it is as it was before, and nobody hangs up.
    let mut now = map.json("GET /api/elsewhere", "").await;
    now["places"].as_array_mut().expect("places").retain(|p| p["host"] != POND);
    let change = json!({ "revision": now["revision"], "places": now["places"] });
    map.json("PUT /api/elsewhere", &change.to_string()).await;
    let now = owner.told(|now| now.places.iter().any(|p| p.id == pond)).await;
    assert_eq!((now.places.len(), &*now.at(pond).name), (2, "pond"));
    owner.send(ask(1, &[pond], Play::Best, Some(pond))).await;
    owner.told(|now| now.play == Some(Play::Best) && now.at(pond).share == 1.0).await;
    assert_eq!(map.visits(), (1, 1));
}

#[tokio::test]
async fn a_new_list_without_it_ends_nothing() {
    let old = 2 * 3_600_000;
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("after 1970").as_millis() as u64;
    let lists = Arc::new(Lists {
        kiwis: Mutex::new(vec!["lark.receiver.example"]),
        asked: AtomicUsize::new(0),
        raw: Mutex::default(),
    });
    // From before a restart.
    let id = POND_ID;
    let place = json!({ "id": id, "name": "Pond", "kind": "kiwisdr", "host": POND, "port": 8073 });
    let entry = json!({ "place": place, "lat": 41.2, "lon": -81.6, "note": "", "free": null, "most": null, "hears": [0.0, 3e7] });
    let file = json!({
        "asked_ms": { "linkfanel": now - old }, "not_before_ms": {},
        "lists": [{ "source": "linkfanel", "band": null, "at_ms": now - old, "entries": [entry] }],
    });
    let radio = SimRadio::tones(ONE, RATE, &[OURS_HZ], Duration::from_secs(60)).on_for(Duration::from_secs(20));
    let (setups, places) = (radio.setups.clone(), Arc::new(Places::default()));
    let parts = Parts { elsewhere: Some(places.clone()), directory: Some(lists.clone()), ..stand_in::parts(radio) };
    let file = file.to_string();
    let server = Server::start_on_with(SETTINGS, "", parts, setups, &[("elsewhere-map.json", &file)]).await;
    let cookie = server.sign_in().await;
    let map = Map { station: Station { server, places }, lists, cookie };

    let mut owner = map.station.listening().await;
    owner.send(ask(1, &[id], Play::Best, Some(id))).await;
    owner.told(|now| now.late_ms > 0 && now.at(id).share > 0.9).await;
    assert_eq!(map.lists.asked.load(Ordering::Relaxed), 0, "listening asks for no list");
    let new = map.json("POST /api/elsewhere/map", BAND).await;
    assert_eq!((new["places"].as_array().expect("places").len(), &new["places"][0]["name"]), (1, &json!("lark")));
    // It goes on, and can be played another way.
    sleep(Duration::from_millis(1500)).await;
    owner.send(ask(1, &[id], Play::Blend, Some(id))).await;
    owner.told(|now| now.play == Some(Play::Blend) && now.at(id).share > 0.9).await;
    assert_eq!(map.visits(), (1, 1));
    // Once it was left it is gone.
    owner.send(ask(1, OFF, Play::Best, None)).await;
    owner.off().await;
    owner.send(ask(1, &[id], Play::Best, None)).await;
    assert!(owner.error().await.contains("no longer on the map"));
}

#[tokio::test]
async fn whom_not_to_use_is_left_at_once_and_not_visited_again() {
    let map = Map::start().await;
    let mut owner = map.station.listening().await;
    let pond = &*map.ids(&[POND]).await.remove(0);
    owner.send(ask(1, &[pond, "hill", "coast"], Play::Best, Some("hill"))).await;
    owner
        .told(|now| now.places.len() == 4 && now.at("hill").share > 0.9 && now.at(pond).state == PlaceState::LiningUp)
        .await;
    map.never(&["receiver.example", "coast.example"]).await;
    let began = Instant::now();
    let is_over = |now: &Now, id: &str| {
        let why = now.at(id).why.as_deref().is_some_and(|why| why.contains("“Never use” now, disconnected."));
        now.at(id).state == PlaceState::Refused && why
    };
    let now = owner.told(|now| is_over(now, pond) && is_over(now, "coast")).await;
    assert!(began.elapsed() < Duration::from_secs(2) && now.at("hill").share > 0.9, "{now:?}");
    for host in [POND, "coast.example"] {
        map.station.nobody_there(host).await;
    }
    // Those that are still shown are in nobody's way, but once they were left nobody gets there.
    owner.send(ask(1, &["hill", pond], Play::Blend, None)).await;
    owner.told(|now| now.play == Some(Play::Blend) && now.places.len() == 3 && is_over(now, pond)).await;
    owner.send(ask(1, &["hill"], Play::Best, None)).await;
    owner.told(|now| now.places.len() == 2).await;
    for id in [pond, "coast"] {
        owner.send(ask(1, &["hill", id], Play::Best, None)).await;
        assert!(owner.error().await.contains("“Never use”"));
    }
    assert_eq!((map.visits(), map.station.places.here("hill.example")), ((1, 0), 1));
    assert_eq!(map.json("POST /api/elsewhere/map", BAND).await["places"], json!([]));
    map.never(&["hill.example"]).await;
    owner.told(|now| is_over(now, "hill")).await;
    map.station.nobody_there("hill.example").await;
}

#[tokio::test]
async fn only_the_owner_makes_us_ask_for_the_lists() {
    let map = Map::start().await;
    let server = &map.station.server;
    let what = "POST /api/elsewhere/map";
    let person = json!({ "do": "add", "name": "Hana", "rank": "helper", "key": "seven quiet geese" });
    assert_eq!(server.settings("POST /api/people", &person.to_string(), &map.cookie).await.0, 200);
    let helper = server.post("/api/sign-in", r#"{"name":"Hana","key":"seven quiet geese"}"#, "").await;
    let helper = helper.split("set-cookie: ").nth(1).and_then(|c| c.split(';').next()).expect("a cookie");
    assert_eq!(server.settings(what, BAND, "").await.0, 401);
    assert_eq!(server.settings(what, BAND, helper).await.0, 403);
    assert_eq!(server.settings(what, r#"{"low_hz":2,"high_hz":1}"#, &map.cookie).await.0, 400);
    assert_eq!(server.settings("GET /api/elsewhere/map", "", &map.cookie).await.0, 405);
    let foreign = format!(
        "{what} HTTP/1.1\r\nHost: {}\r\nOrigin: http://evil.example\r\nCookie: {}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{BAND}",
        server.at,
        map.cookie,
        BAND.len()
    );
    assert!(server.request(foreign).await.starts_with("HTTP/1.1 403"));
    // Nor does listening, or the rest of the page.
    let mut owner = map.station.listening().await;
    owner.send(ask(1, &["hill"], Play::Best, None)).await;
    owner.told(|_| true).await;
    map.json("GET /api/elsewhere?choosing", "").await;
    assert_eq!(map.lists.asked.load(Ordering::Relaxed), 0);
    map.json(what, BAND).await;
    assert_eq!(map.lists.asked.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn never_use_holds_for_the_sites_with_the_lists_too() {
    let map = Map::start().await;
    map.never(&["receiverbook.de", "linkfanel.net"]).await;
    let shown = map.json("POST /api/elsewhere/map", BAND).await;
    assert!(shown["lists"].as_array().expect("lists").iter().all(|l| l["state"] == "never" && l["at_ms"].is_null()));
    assert_eq!(map.lists.asked.load(Ordering::Relaxed), 0, "they are on the list of whom never to connect to");
}

/// The page keeps a receiver by the name that the map gave it.
#[tokio::test]
async fn one_without_a_name_can_be_kept() {
    let map = Map::start().await;
    let host = "a-receiver-with-quite-a-long-name-in-the-hills.receiver.example";
    let list = json!({ "offline": "no", "status": "active", "ext_api": "4", "freq_offset": "0", "gps": "(41.2, -81.6)",
        "bands": "0-30000000", "url": format!("http://{host}:8073"), "name": "" });
    *map.lists.raw.lock().expect("text") = Some(format!("var kiwisdr_com = {}", json!([list])));
    let shown = map.json("POST /api/elsewhere/map", BAND).await;
    let place = &shown["places"][0];
    let mut now = map.json("GET /api/elsewhere", "").await;
    let new =
        json!({ "id": "", "name": place["name"], "kind": place["kind"], "host": place["host"], "port": place["port"] });
    now["places"].as_array_mut().expect("places").push(new);
    let change = json!({ "revision": now["revision"], "places": now["places"] });
    let (status, said) = map.station.server.settings("PUT /api/elsewhere", &change.to_string(), &map.cookie).await;
    assert_eq!(status, 200, "{said}");
}

impl Map {
    async fn visitors(&self, open: bool, shared: &[&str]) {
        let now = self.json("GET /api/elsewhere/visitors", "").await;
        let change = json!({ "revision": now["revision"], "open": open, "shared": shared });
        self.json("PUT /api/elsewhere/visitors", &change.to_string()).await;
    }

    /// What somebody without the owner's key gets.
    async fn stranger(&self, what: &str, body: &str) -> (u16, Value) {
        let (status, text) = self.station.server.settings(what, body, "").await;
        (status, serde_json::from_str(text.trim()).unwrap_or(Value::Null))
    }
}

/// What the welcome or a later word says that a page has.
async fn is_offered(page: &mut Client) -> bool {
    let has = |features: &[String]| features.iter().any(|f| f == "elsewhere");
    match page.wait(|m| matches!(m, ServerMsg::Features { .. })).await {
        ServerMsg::Features { features } => has(&features),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn visitors_hear_what_is_shared_and_never_learn_of_the_rest() {
    const LARK: &str = "lark.receiver.example";
    let map = Map::start().await;
    let ids = map.ids(&[POND, LARK]).await;
    let (pond, lark) = (ids[0].as_str(), ids[1].as_str());
    // The pond is the owner's own business, although it is on a public list.
    map.keep("My pond").await;
    let asks = [("GET /api/elsewhere", ""), ("POST /api/elsewhere/map", BAND)];
    for (what, body) in asks {
        assert_eq!(map.stranger(what, body).await.0, 401, "{what}");
    }
    let mut visitor = map.station.server.visitor(1).await;
    visitor.send(ClientMsg::Open { id: 1, spec: RxSpec::new(ONE, Mode::Usb), decoder: None }).await;
    visitor.wait(|m| matches!(m, ServerMsg::Opened { id: 1, .. })).await;
    visitor.send(ask(1, &[lark], Play::Best, None)).await;
    assert!(visitor.error().await.contains("Only the owner"));

    map.visitors(true, &["hill"]).await;
    assert!(is_offered(&mut visitor).await);
    let list = map.stranger("GET /api/elsewhere", "").await.1;
    let all = map.stranger("POST /api/elsewhere/map", BAND).await.1;
    let hosts = |of: &Value| -> Vec<String> {
        of["places"].as_array().expect("places").iter().map(|p| p["host"].as_str().expect("a host").into()).collect()
    };
    assert_eq!((hosts(&list), &list["most_at_once"]), (vec!["hill.example".to_string()], &1.into()));
    assert_eq!(hosts(&all), [LARK]);
    for text in [list.to_string(), all.to_string()] {
        assert!(!text.to_lowercase().contains("pond") && !text.contains("coast"), "{text}");
    }
    // Neither by its id on the list nor by the one on the map, and it sounds as if it weren't there.
    for (id, words) in [("my-pond", "not on the list"), ("coast", "not on the list"), (pond, "no longer on the map")] {
        visitor.send(ask(1, &[id], Play::Best, None)).await;
        assert!(visitor.error().await.contains(words), "{id}");
    }
    visitor.send(ask(1, &["hill", lark], Play::Best, None)).await;
    assert!(visitor.error().await.contains("1 other place at most"));
    // What only the owner may do stays so.
    for (what, body) in [
        ("GET /api/elsewhere/visitors", ""),
        ("GET /api/elsewhere/never", ""),
        ("PUT /api/elsewhere", r#"{"revision":1,"places":[]}"#),
        ("PUT /api/elsewhere/visitors", r#"{"revision":1,"open":true,"shared":[]}"#),
    ] {
        assert_eq!(map.stranger(what, body).await.0, 401, "{what}");
    }
    let other = r#"{"low_hz":7000000,"high_hz":7300000}"#;
    let asked = map.lists.asked.load(Ordering::Relaxed);
    assert_eq!(map.stranger("POST /api/elsewhere/map", other).await.0, 400, "a band of nobody here");
    assert_eq!(map.lists.asked.load(Ordering::Relaxed), asked);

    visitor.send(ask(1, &[lark], Play::Best, Some(lark))).await;
    visitor.told(|now| now.late_ms > 0 && now.at(lark).share > 0.9).await;
    // Another one from the same home has to wait, and the owner doesn't.
    let mut second = map.station.server.visitor(1).await;
    second.send(ClientMsg::Open { id: 1, spec: RxSpec::new(ONE, Mode::Usb), decoder: None }).await;
    second.wait(|m| matches!(m, ServerMsg::Opened { id: 1, .. })).await;
    second.send(ask(1, &["hill"], Play::Best, None)).await;
    assert!(second.error().await.contains("One receiver from elsewhere for each visitor"));
    let _owner = map.station.on_the_hill().await;

    map.visitors(false, &["hill"]).await;
    assert!(visitor.off().await.why.expect("a reason").contains("closed listening from elsewhere to visitors"));
    assert_eq!(map.stranger("GET /api/elsewhere", "").await.0, 401);
}

#[tokio::test]
async fn a_visitor_is_left_with_ours_when_a_place_is_no_longer_shared() {
    let map = Map::start().await;
    map.visitors(true, &["hill"]).await;
    let mut visitor = map.station.server.visitor(1).await;
    visitor.send(ClientMsg::Open { id: 1, spec: RxSpec::new(ONE, Mode::Usb), decoder: None }).await;
    visitor.wait(|m| matches!(m, ServerMsg::Opened { id: 1, .. })).await;
    visitor.send(ask(1, &["hill"], Play::Best, Some("hill"))).await;
    visitor.told(|now| now.late_ms > 0 && now.at("hill").share > 0.9).await;
    map.visitors(true, &["coast"]).await;
    assert!(visitor.off().await.why.expect("a reason").contains("on the list any more"));
    map.station.nobody_there("hill.example").await;
}
