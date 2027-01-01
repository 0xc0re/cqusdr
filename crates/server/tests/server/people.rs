//! Who may do what, and who may come in: added people, limits, programs and countries.

use super::*;
use cq_proto::message::Play;
use cq_server::{
    countries,
    door::{Rules, Which},
    people::{HELPERS, Rank, Right, needs},
};
use std::collections::BTreeSet;

/// Who may use a route.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Who {
    Everyone,
    /// Owners, and helpers with this right.
    With(Right),
    Owner,
    /// Whoever signed in with the owner's key itself, and no other owner.
    Key,
    /// Whoever has a token from the settings file, whoever else they are.
    Token,
}
use Who::*;

/// Every route there is. The test below fails when one is missing here.
const ROUTES: &[(&str, &str, Who)] = &[
    ("GET", "/ws", Everyone),
    ("GET", "/healthz", Everyone),
    ("GET", "/robots.txt", Everyone),
    ("POST", "/api/sign-in", Everyone),
    ("POST", "/api/sign-out", Everyone),
    // Offered to everyone who is let in. What they show depends on who asks.
    ("GET", "/api/always", Everyone),
    ("GET", "/api/map", Everyone),
    ("GET", "/api/guide", Everyone),
    ("GET", "/api/heard", Everyone),
    ("GET", "/api/bookmarks", Everyone),
    ("GET", "/api/markers", Everyone),
    ("GET", "/api/gallery", Everyone),
    ("GET", "/api/gallery/{id}", Everyone),
    ("GET", "/map/{name}", Everyone),
    ("GET", "/api/themes", Everyone),
    ("GET", "/themes/{slug}/{file}", Everyone),
    ("GET", "/api/sound.wav", Token),
    ("GET", "/metrics", Token),
    ("GET", "/metrics.json", Token),
    ("GET", "/api/listeners", With(Right::MindListeners)),
    ("POST", "/api/listeners", With(Right::MindListeners)),
    ("POST", "/api/bookmarks", With(Right::EditBookmarks)),
    ("POST", "/api/bookmarks/import", With(Right::EditBookmarks)),
    ("POST", "/api/bookmarks/repeaters", With(Right::EditBookmarks)),
    ("POST", "/api/markers", Owner),
    ("POST", "/api/markers/import", Owner),
    ("POST", "/api/guide", Owner),
    ("POST", "/api/heard", Owner),
    ("POST", "/api/gallery", Owner),
    ("GET", "/api/radios", Owner),
    ("PUT", "/api/radios", Owner),
    ("POST", "/api/radios/import", Owner),
    ("GET", "/api/radios/find", Owner),
    ("POST", "/api/radios/find", Owner),
    ("GET", "/api/radios/program", Owner),
    ("POST", "/api/radios/program", Owner),
    ("GET", "/api/overview", Owner),
    ("GET", "/api/changes", Owner),
    ("POST", "/api/check", Owner),
    ("POST", "/api/backup", Key),
    ("GET", "/api/kept", Owner),
    ("PUT", "/api/kept", Owner),
    ("POST", "/api/kept", Owner),
    ("GET", "/api/station", Owner),
    ("PUT", "/api/station", Owner),
    ("PATCH", "/api/station", Owner),
    ("GET", "/api/options", Owner),
    ("PUT", "/api/options", Owner),
    ("PUT", "/api/station/secrets", Owner),
    ("GET", "/api/people", Owner),
    ("POST", "/api/people", Owner),
    ("GET", "/api/deeds", Owner),
    ("GET", "/api/door", Owner),
    ("PUT", "/api/door", Owner),
    ("PATCH", "/api/door", Owner),
    ("POST", "/api/door/countries", Owner),
    ("GET", "/api/links", Owner),
    ("POST", "/api/links", Owner),
    ("GET", "/api/links/follow", Owner),
    ("GET", "/api/elsewhere", Owner),
    ("PUT", "/api/elsewhere", Owner),
    ("POST", "/api/elsewhere/map", Owner),
    ("GET", "/api/elsewhere/never", Owner),
    ("PUT", "/api/elsewhere/never", Owner),
    ("GET", "/api/elsewhere/visitors", Owner),
    ("PUT", "/api/elsewhere/visitors", Owner),
    ("POST", "/api/themes", Owner),
    ("DELETE", "/api/themes/{slug}", Owner),
];

/// The routes as they are written in the program.
fn routes_in_the_program() -> BTreeSet<(String, String)> {
    let code = include_str!("../../src/http.rs");
    let mut all = BTreeSet::new();
    for piece in code.split(".route(").skip(1) {
        let piece =
            piece.split(".route_layer").next().unwrap_or_default().split(".fallback").next().unwrap_or_default();
        let path = piece.split('"').nth(1).expect("a path");
        for method in ["get", "post", "put", "delete", "patch", "any"] {
            if piece.contains(&format!(" {method}(")) || piece.contains(&format!(".{method}(")) {
                all.insert((method.to_uppercase(), path.to_owned()));
            }
        }
    }
    all
}

pub struct Team {
    pub server: Server,
    pub owner: String,
    pub helper: String,
    pub co_owner: String,
}

impl Server {
    async fn sign_in_as(&self, name: &str, key: &str) -> Result<String, String> {
        let body = serde_json::json!({ "name": name, "key": key }).to_string();
        // From a place of their own, so that signing in often here is no guessing.
        static FROM: AtomicU32 = AtomicU32::new(0);
        let from = format!("X-Forwarded-For: 10.77.0.{}\r\n", FROM.fetch_add(1, Ordering::Relaxed));
        let reply = self.post("/api/sign-in", &body, &from).await;
        let cookie = reply.split("set-cookie: ").nth(1).and_then(|c| c.split(';').next());
        cookie.map(String::from).ok_or_else(|| reply[9..12].to_owned())
    }

    async fn json(&self, what: &str, body: serde_json::Value, cookie: &str) -> serde_json::Value {
        let body = if body.is_null() { String::new() } else { body.to_string() };
        let (status, text) = self.settings(what, &body, cookie).await;
        assert_eq!(status, 200, "{what}: {text}");
        serde_json::from_str(&text).expect("json")
    }

    /// Status of a request from this address.
    async fn from(&self, address: &str, path: &str, cookie: &str) -> String {
        let head = format!("GET {path} HTTP/1.1\r\nHost: {}\r\nX-Forwarded-For: {address}\r\n", self.at);
        self.request(format!("{head}Cookie: {cookie}\r\nConnection: close\r\n\r\n")).await
    }

    /// Say hello from an address on the internet. The error is why not.
    async fn visit_from(&self, address: &str, cookie: &str) -> Result<Client, String> {
        let headers = [("x-forwarded-for", address), ("cookie", cookie)];
        let mut client = self.connect(1, &headers).await.map_err(|e| e.to_string())?;
        client.send(ClientMsg::Hello { protocol: PROTOCOL_VERSION }).await;
        loop {
            return match client.socket.next().await {
                Some(Ok(Message::Ping(_))) => continue,
                Some(Ok(Message::Text(text))) if text.contains(r#""type":"welcome""#) => Ok(client),
                Some(Ok(Message::Close(Some(why)))) => Err(why.reason.to_string()),
                other => panic!("{other:?}"),
            };
        }
    }
}

/// How a visit ended, with everything that was said until then.
async fn goodbye(client: &mut Client) -> (Vec<String>, String) {
    let mut said = Vec::new();
    let until = Instant::now() + Duration::from_secs(15);
    while let Ok(Some(Ok(message))) = timeout_at(until, client.socket.next()).await {
        match message {
            Message::Text(text) => {
                if let Ok(ServerMsg::Error { message, .. }) = serde_json::from_str(&text) {
                    said.push(message);
                }
            }
            Message::Close(why) => return (said, why.expect("a reason").reason.to_string()),
            _ => {}
        }
    }
    panic!("it goes on: {said:?}");
}

impl Team {
    pub async fn start() -> Self {
        Self::on(Server::start().await).await
    }

    async fn on(server: Server) -> Self {
        let owner = server.sign_in().await;
        let mut cookies = Vec::new();
        for (name, rank, key) in [("Hana", "helper", "seven quiet geese"), ("Otto", "owner", "nine loud herons")] {
            let add = serde_json::json!({ "do": "add", "name": name, "rank": rank, "key": key });
            let now = server.json("POST /api/people", add, &owner).await;
            assert!(now["made"].is_null() && !now.to_string().contains("argon2"), "{now}");
            cookies.push(server.sign_in_as(name, key).await.expect("signed in"));
        }
        let co_owner = cookies.pop().expect("two");
        Self { server, owner, helper: cookies.pop().expect("two"), co_owner }
    }

    /// What the owner's page does when a switch is pressed.
    async fn set_right(&self, name: &str, right: Right, may: bool) {
        let change = serde_json::json!({ "do": "set_right", "id": self.id(name).await, "right": right, "may": may });
        self.server.json("POST /api/people", change, &self.owner).await;
    }

    /// What helpers did, the latest first, as "who: what".
    async fn deeds(&self) -> Vec<String> {
        let all = self.server.json("GET /api/deeds", serde_json::Value::Null, &self.owner).await;
        let one = |d: &serde_json::Value| format!("{}: {}", d["who"], d["what"]).replace('"', "");
        all["deeds"].as_array().expect("a list").iter().map(one).collect()
    }

    async fn id(&self, name: &str) -> serde_json::Value {
        let all = self.server.json("GET /api/people", serde_json::Value::Null, &self.owner).await;
        let mut people = all["people"].as_array().expect("a list").iter();
        people.find(|p| p["name"] == name).expect("there")["id"].clone()
    }
}

#[tokio::test]
async fn every_route_is_for_whom_the_table_says() {
    let table: BTreeSet<(String, String)> = ROUTES.iter().map(|(m, p, _)| ((*m).into(), (*p).into())).collect();
    assert_eq!(table, routes_in_the_program(), "every route has to be in the table, with who may use it");

    let team = Team::start().await;
    let server = &team.server;
    std::fs::write(server.data.join("config.toml"), SETTINGS).expect("written");
    for (method, path, who) in ROUTES.iter().filter(|(_, path, _)| !path.starts_with("/api/sign-")) {
        let path = path.replace("{id}", "1").replace("{name}", "x").replace("{slug}", "x").replace("{file}", "x");
        // Nothing anybody could act on, so that only the right to ask is tried.
        let ask = async |cookie: &str| {
            let (at, request) = (server.at, format!("{method} {path} HTTP/1.1\r\nHost: "));
            let mut socket = TcpStream::connect(at).await.expect("connects");
            let head =
                format!("{request}{at}\r\nOrigin: http://{at}\r\nCookie: {cookie}\r\nContent-Length: 1\r\n\r\n?");
            socket.write_all(head.as_bytes()).await.expect("sends");
            // Some answers go on for ever.
            let mut status = [0; 12];
            socket.read_exact(&mut status).await.expect("an answer");
            String::from_utf8_lossy(&status[9..]).into_owned()
        };
        let got = [ask("").await, ask(&team.helper).await, ask(&team.co_owner).await, ask(&team.owner).await];
        let in_ = |s: &String| s != "401" && s != "403" && s != "405" && s != "500";
        let good = match who {
            Everyone => got.iter().all(in_),
            With(_) => got[0] == "401" && got[1..].iter().all(in_),
            Owner => got[0] == "401" && got[1] == "403" && got[2..].iter().all(in_),
            Key => got[0] == "401" && got[1] == "403" && got[2] == "403" && in_(&got[3]),
            Token => got.iter().all(|s| s == "404"),
        };
        assert!(good, "{method} {path} is for {who:?}, but a visitor, a helper, an owner and the key got {got:?}");
        // Without a right a helper gets the routes for it no more, and all others as before.
        for right in HELPERS {
            team.set_right("Hana", right, false).await;
            let without = ask(&team.helper).await;
            let wanted = if *who == With(right) { "403" } else { got[1].as_str() };
            assert_eq!(without, wanted, "{method} {path} for a helper without {right:?}");
            team.set_right("Hana", right, true).await;
        }
    }

    // A page elsewhere can make the owner's browser send these, with the cookie.
    for (method, path, _) in ROUTES.iter().filter(|(method, ..)| *method != "GET") {
        let path = path.replace("{slug}", "x");
        let ask = async |origin: &str| {
            let reply = server
                .request(format!(
                    "{method} {path} HTTP/1.1\r\nHost: {}\r\n{origin}Cookie: {}\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{{\"key\":\"x\"}}",
                    server.at,
                    team.owner,
                    r#"{"key":"x"}"#.len()
                ))
                .await;
            reply[9..12].to_owned()
        };
        let got = [ask("Origin: http://evil.example\r\n").await, ask("Origin: null\r\n").await, ask("").await];
        assert_eq!(got, ["403"; 3], "{method} {path} from another site, a page without one, and nobody knows where");
    }
    assert!(server.hub.auth.is_owner(team.owner.split_once('=').expect("a cookie").1), "nobody was signed out");
}

#[tokio::test]
async fn every_message_does_what_the_table_says() {
    // Exhaustive on purpose: `needs` matches every message without a catch-all.
    let spec = usb(ONE);
    let elsewhere =
        ClientMsg::Elsewhere { id: 1, places: vec!["hill".into()], play: Play::Best, only: None, still_here: false };
    let all = [
        (ClientMsg::Hello { protocol: 1 }, None),
        (ClientMsg::Open { id: 1, spec, decoder: None }, Some(Right::Everything)),
        (ClientMsg::Change { id: 1, spec }, Some(Right::Everything)),
        (ClientMsg::Close { id: 1 }, None),
        (ClientMsg::View { low_hz: 0.0, high_hz: 1.0, columns: 1 }, None),
        (ClientMsg::Seek { seconds_ago: 0.0 }, None),
        (ClientMsg::Pause { on: true }, None),
        (ClientMsg::Again { id: 1, seconds: 1.0 }, None),
        (ClientMsg::AskBand { band: String::new() }, Some(Right::ChangeBand)),
        (ClientMsg::Vote { ask: 1, yes: true }, None),
        (ClientMsg::Search { query: String::new() }, Some(Right::Everything)),
        (ClientMsg::Say { name: String::new(), text: String::new() }, None),
        (ClientMsg::Unsay { line: 1 }, Some(Right::TidyChat)),
        (elsewhere.clone(), Some(Right::Everything)),
    ];
    for (message, right) in all {
        assert_eq!(needs(&message), right, "{message:?}");
    }

    // And the server does so.
    let team = Team::start().await;
    let server = &team.server;
    let mut visitor = server.visitor(1).await;
    let (mut helper, hello) = server.greeted(2, &[("cookie", &team.helper)]).await;
    let ServerMsg::Welcome { role: Role::Visitor, features, decoders, max_receivers: 4, .. } = hello else {
        panic!("{hello:?}")
    };
    assert!(features.contains(&"helper".into()) && !decoders.iter().any(|d| d.id == "test-owner"), "{decoders:?}");
    let (mut owner, hello) = server.greeted(3, &[("cookie", &team.co_owner)]).await;
    let ServerMsg::Welcome { role: Role::Owner, features, .. } = hello else { panic!("{hello:?}") };
    assert!(!features.iter().any(|f| f == "helper" || f == "elsewhere"), "{features:?}");

    for (who, why) in [(&mut visitor, "Only the owner"), (&mut helper, "Only the owner"), (&mut owner, "can't")] {
        who.send(elsewhere.clone()).await;
        assert!(who.error().await.contains(why));
    }
    for (who, private) in [(&mut visitor, false), (&mut helper, false), (&mut owner, true)] {
        if private {
            who.open_with(1, spec, Some("test-owner")).await;
        } else {
            assert!(who.refused(1, spec, Some("test-owner")).await.contains("Only the owner"));
            // A voice opens without its captions.
            who.send(ClientMsg::Open { id: 2, spec, decoder: Some("captions".into()) }).await;
            let why = who.wait(|m| matches!(m, ServerMsg::NoCaptions { .. })).await;
            assert!(
                matches!(why, ServerMsg::NoCaptions { ref why, .. } if why.contains("for the owner only")),
                "{why:?}"
            );
            who.wait(|m| matches!(m, ServerMsg::Opened { id: 2, .. })).await;
        }
        // The decoder says one thing for everyone and one that is private.
        who.open_with(3, spec, Some("test")).await;
        sleep(Duration::from_millis(300)).await;
        who.send(ClientMsg::Search { query: "private".into() }).await;
        let found = who.wait(|m| matches!(m, ServerMsg::Results { .. })).await;
        let ServerMsg::Results { hits, .. } = found else { unreachable!() };
        assert_eq!(!hits.is_empty(), private);
    }

    let say = |text: &str| ClientMsg::Say { name: "Hana".into(), text: text.into() };
    helper.send(say("hello")).await;
    let said = |m: &ServerMsg| matches!(m, ServerMsg::Said { lines } if !lines.is_empty());
    let ServerMsg::Said { lines } = visitor.wait(said).await else { unreachable!() };
    assert!(!lines[0].owner, "a helper is not shown as the owner");
    visitor.send(ClientMsg::Unsay { line: lines[0].id }).await;
    assert!(visitor.error().await.contains("Only the owner and helpers"));
    helper.send(ClientMsg::Unsay { line: lines[0].id }).await;
    visitor.wait(|m| matches!(m, ServerMsg::Unsaid { .. })).await;

    // A visitor has to ask the others, a helper doesn't.
    visitor.send(ClientMsg::AskBand { band: "two".into() }).await;
    visitor.wait(|m| matches!(m, ServerMsg::BandAsked { .. })).await;
    helper.send(ClientMsg::AskBand { band: "two".into() }).await;
    let moved = owner.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    assert!(matches!(moved, ServerMsg::BandChanged { ref by, .. } if by == "a helper"), "{moved:?}");
}

#[tokio::test]
async fn only_the_owner_takes_the_radio_from_a_band_of_their_own() {
    let settings = SETTINGS.replacen("segments = []", "segments = []\nowner_only = true", 1);
    let team = Team::on(Server::start_with(&settings, 60).await).await;
    let ask = |band: &str| ClientMsg::AskBand { band: band.into() };
    let moves = |m: &ServerMsg| matches!(m, ServerMsg::BandAsked { .. } | ServerMsg::BandChanged { .. });

    // Alone, where others would be asked, and where nobody is.
    let mut visitor = team.server.visitor(1).await;
    visitor.send(ask("two")).await;
    let why = visitor.error().await;
    assert!(why.contains("only the owner can change"), "{why}");
    let (mut helper, _) = team.server.greeted(2, &[("cookie", &team.helper)]).await;
    for open in [false, true] {
        let body = format!(r#"{{"call": "", "grid": "", "open_bands": {open}}}"#);
        assert_eq!(team.server.settings("PUT /api/station", &body, &team.owner).await.0, 200);
        for who in [&mut visitor, &mut helper] {
            who.send(ask("two")).await;
            let why = who.error().await;
            assert!(why.contains("only the owner can change"), "{why}");
        }
    }
    let got = visitor.collect(0.5).await;
    assert!(!got.iter().any(|g| matches!(g, Got::Message(m) if moves(m))), "nobody was asked or moved");

    // The owner takes it away, and then it is as on every band.
    let (mut owner, _) = team.server.greeted(3, &[("cookie", &team.owner)]).await;
    owner.send(ask("two")).await;
    helper.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    helper.send(ask("one")).await;
    assert!(helper.error().await.contains("Only the owner"));
}

#[tokio::test]
async fn a_vote_does_not_take_the_radio_from_a_band_that_became_the_owners() {
    let team = Team::start().await;
    let (mut me, mut other) = (team.server.visitor(1).await, team.server.visitor(2).await);
    me.send(ClientMsg::AskBand { band: "two".into() }).await;
    let asked = other.wait(|m| matches!(m, ServerMsg::BandAsked { .. })).await;
    let ServerMsg::BandAsked { ask, .. } = asked else { unreachable!() };
    let mut kept = team.server.hub.radios();
    kept.radios.radios[0].bands[0].owner_only = true;
    team.server.hub.change_radios(kept.revision, kept.radios).expect("saved");
    other.send(ClientMsg::Vote { ask, yes: true }).await;
    let answer = me.wait(|m| matches!(m, ServerMsg::BandAnswer { .. })).await;
    assert!(matches!(answer, ServerMsg::BandAnswer { moved: false, .. }), "{answer:?}");
}

#[tokio::test]
async fn a_session_that_runs_out_is_not_called_signing_out() {
    let team = Team::start().await;
    let (mut owner, _) = team.server.greeted(2, &[("cookie", &team.owner)]).await;
    // Nobody is told, as when its time is over.
    let (_, token) = team.owner.split_once('=').expect("a cookie");
    assert!(team.server.hub.auth.sign_out(token));
    assert_eq!(goodbye(&mut owner).await.1, "You are no longer signed in.");
}

#[tokio::test]
async fn a_change_ends_someones_sessions_at_once() {
    let team = Team::start().await;
    let server = &team.server;
    let (mut hana, _) = server.greeted(2, &[("cookie", &team.helper)]).await;
    let (mut otto, _) = server.greeted(3, &[("cookie", &team.co_owner)]).await;
    let all = server.json("GET /api/people", serde_json::Value::Null, &team.co_owner).await;
    assert!(all["people"].as_array().expect("a list").iter().all(|p| p["here"] == true), "{all}");

    let new_key = serde_json::json!({ "do": "new_key", "id": team.id("Hana").await, "key": null });
    let now = server.json("POST /api/people", new_key, &team.owner).await;
    let made = now["made"]["key"].as_str().expect("made up").to_owned();
    let asked = Instant::now();
    assert_eq!(goodbye(&mut hana).await.1, "You signed out.");
    assert!(asked.elapsed() < Duration::from_millis(500), "it took {:?}", asked.elapsed());
    assert_eq!(server.settings("GET /api/listeners", "", &team.helper).await.0, 401);
    assert_eq!(server.sign_in_as("Hana", "seven quiet geese").await, Err("401".into()));
    let hana = server.sign_in_as("hana", &made).await.expect("the new one works");
    assert_eq!(server.settings("GET /api/listeners", "", &hana).await.0, 200);
    let later = server.json("GET /api/people", serde_json::Value::Null, &team.owner).await;
    assert!(!later.to_string().contains(&made), "shown once");

    let remove = serde_json::json!({ "do": "remove", "id": team.id("Otto").await });
    server.json("POST /api/people", remove, &team.owner).await;
    assert_eq!(goodbye(&mut otto).await.1, "You signed out.");
    assert_eq!(server.settings("GET /api/radios", "", &team.co_owner).await.0, 401);
    assert_eq!(server.settings("GET /api/radios", "", &team.owner).await.0, 200, "nobody else is signed out");

    // The command line does the same while the server runs.
    let (mut owner, _) = server.greeted(4, &[("cookie", &team.owner)]).await;
    let (key, _) = cq_server::auth::new_owner_key(&server.data).expect("made");
    server.hub.look_for_new_keys();
    assert_eq!(goodbye(&mut owner).await.1, "You signed out.");
    assert_eq!(server.settings("GET /api/radios", "", &team.owner).await.0, 401);
    assert_eq!(server.sign_in().await.len(), team.owner.len());
    assert!(!key.is_empty());
}

#[tokio::test]
async fn pass_phrases_are_guessed_no_faster_than_the_key() {
    let team = Team::start().await;
    let guess = async |name: &str| {
        let body = serde_json::json!({ "name": name, "key": "seven quiet duck" }).to_string();
        team.server.post("/api/sign-in", &body, "X-Forwarded-For: 203.0.113.9\r\n").await
    };
    let (known, unknown) = (guess("Hana").await, guess("Nobody").await);
    let end = |reply: &str| reply.split("\r\n\r\n").nth(1).expect("a body").to_owned();
    assert_eq!(end(&known), end(&unknown), "it doesn't tell which names there are");
    for _ in 0..3 {
        assert!(guess("Hana").await.starts_with("HTTP/1.1 401"));
    }
    assert!(guess("Hana").await.starts_with("HTTP/1.1 429"));
    let bad = r#"{"do": "add", "name": "Eve", "rank": "helper", "key": "short"}"#;
    assert_eq!(team.server.settings("POST /api/people", bad, &team.owner).await.0, 422);
}

#[tokio::test]
async fn a_helper_can_not_measure_where_the_station_is() {
    let team = Team::start().await;
    let server = &team.server;
    let list = "Call,Frequency,Lat,Long\nK1ABC,146.94,42.9,-71.9\n";
    let km = async |grid: &str, cookie: &str| {
        let station = serde_json::json!({ "grid": grid }).to_string();
        assert_eq!(server.settings("PUT /api/station", &station, &team.owner).await.0, 200);
        let (status, text) = server.settings("POST /api/bookmarks/repeaters", list, cookie).await;
        assert_eq!(status, 200, "{text}");
        serde_json::from_str::<serde_json::Value>(&text).expect("an answer")["found"][0]["km"].clone()
    };
    // Two corners of the same large square, which everyone may know.
    assert_ne!(km("FN42aa", &team.owner).await, km("FN42xx", &team.owner).await);
    assert_eq!(km("FN42aa", &team.helper).await, km("FN42xx", &team.helper).await);

    let mark = serde_json::json!({ "name": "K1ABC", "freq_hz": 146.94e6, "mode": "FM", "km": 7 });
    let add = serde_json::json!({ "add": [mark] });
    assert_eq!(server.json("POST /api/bookmarks", add, &team.owner).await[0]["km"], 7);
    let seen = server.json("GET /api/bookmarks", serde_json::Value::Null, &team.helper).await;
    assert!(seen[0]["name"] == "K1ABC" && seen[0]["km"].is_null(), "{seen}");
    let nothing = serde_json::json!({ "add": [] });
    assert!(server.json("POST /api/bookmarks", nothing, &team.helper).await[0]["km"].is_null());
    let (_, seen) = server.settings("POST /api/bookmarks/import", "[]", &team.helper).await;
    assert!(!seen.contains(r#""km""#), "{seen}");
}

#[tokio::test]
async fn a_helper_blocks_without_learning_addresses() {
    let team = Team::start().await;
    let server = &team.server;
    let mut one = server.visitor(7).await;
    let _otto = server.greeted(3, &[("cookie", &team.co_owner)]).await;
    let seen = server.json("GET /api/listeners", serde_json::Value::Null, &team.helper).await;
    assert!(!seen.to_string().contains("10.0.0."), "{seen}");
    let here = seen["here"].as_array().expect("a list");
    let of = |name: Option<&str>| here.iter().find(|p| p["name"].as_str() == name).expect("is here")["id"].clone();
    let block = |id: &serde_json::Value| serde_json::json!({ "do": "send_away", "id": id, "hours": 0 });
    let after = server.json("POST /api/listeners", block(&of(Some("Otto"))), &team.helper).await;
    assert!(after["blocked"].as_array().expect("a list").is_empty(), "nobody blocks an owner");
    let after = server.json("POST /api/listeners", block(&of(None)), &team.helper).await;
    assert!(one.ends().await);
    let again = server.connect(7, &[]).await.expect("is told why").last_words().await;
    assert_eq!(again, "A helper of this station ended your connection.");
    let refused = server.from("10.0.0.7", "/api/gallery", "").await;
    assert!(refused.contains("403") && refused.ends_with("A helper of this station doesn't let you in."), "{refused}");
    let mine = &after["blocked"][0];
    assert!(!after.to_string().contains("10.0.0.") && mine[1]["by"] == "Hana", "{after}");
    let whole = server.json("GET /api/listeners", serde_json::Value::Null, &team.owner).await;
    assert_eq!((&whole["blocked"][0][0], &whole["blocked"][0][1]["by"]), (&"10.0.0.7".into(), &"Hana".into()));

    // Naming an address would be a way to find out who is blocked.
    let allow = r#"{"do": "allow", "network": "10.0.0.7"}"#;
    assert_eq!(server.settings("POST /api/listeners", allow, &team.helper).await.0, 403);
    let let_in = serde_json::json!({ "do": "let_in", "id": mine[1]["id"] });
    let after = server.json("POST /api/listeners", let_in, &team.helper).await;
    assert!(after["blocked"].as_array().expect("a list").is_empty());

    // One that can't be written down counts, and is told as well.
    let mut one = server.visitor(7).await;
    let seen = server.json("GET /api/listeners", serde_json::Value::Null, &team.helper).await;
    let mut here = seen["here"].as_array().expect("a list").iter();
    let id = &here.find(|p| p["owner"] == false).expect("is here")["id"];
    let after = server.json("POST /api/listeners", block(id), &team.helper).await;
    assert!(one.ends().await);
    let way = server.data.join("blocked.json.new");
    std::fs::create_dir(&way).expect("something in the way");
    let let_in = serde_json::json!({ "do": "let_in", "id": after["blocked"][0][1]["id"] }).to_string();
    assert_eq!(server.settings("POST /api/listeners", &let_in, &team.helper).await.0, 500);
    std::fs::remove_dir(&way).expect("out of the way");

    // Ended without a block, and by the owner.
    for (cookie, who) in [(&team.helper, "A helper"), (&team.co_owner, "The owner")] {
        let mut one = server.visitor(7).await;
        let seen = server.json("GET /api/listeners", serde_json::Value::Null, cookie).await;
        let mut here = seen["here"].as_array().expect("a list").iter();
        let id = &here.find(|p| p["owner"] == false).expect("is here")["id"];
        server.json("POST /api/listeners", serde_json::json!({ "do": "send_away", "id": id }), cookie).await;
        assert_eq!(goodbye(&mut one).await.1, format!("{who} of this station ended your connection."));
    }
    let from = seen["here"].as_array().expect("a list").iter().find(|p| p["owner"] == false).expect("was here");
    let from = from["address"].as_str().expect("the beginning of one");
    let wanted = [
        format!("Hana: Ended the connection of {from}"),
        format!("Hana: Let {from} in again"),
        format!("Hana: Blocked {from} for good"),
    ];
    let all = server.json("GET /api/deeds", serde_json::Value::Null, &team.owner).await;
    let times: Vec<_> = all["deeds"].as_array().expect("a list").iter().map(|d| d["times"].as_u64()).collect();
    assert_eq!(times, [Some(1), Some(2), Some(2)]);
    assert_eq!(team.deeds().await, wanted, "what an owner did is not among them");
    server.settles_deeds(3).await;
}

impl Server {
    /// Waits until so many deeds are on the disk, where no whole address may be.
    async fn settles_deeds(&self, count: usize) {
        for _ in 0..100 {
            let text = std::fs::read_to_string(self.data.join("deeds.json")).unwrap_or_default();
            assert!(!text.contains("10.0.0."), "{text}");
            if text.matches("at_ms").count() == count {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("they were not written down");
    }
}

#[tokio::test]
async fn a_right_that_is_taken_away_is_gone_at_once_and_nobody_is_signed_out() {
    let team = Team::start().await;
    let server = &team.server;
    let mut visitor = server.visitor(1).await;
    let (mut hana, hello) = server.greeted(2, &[("cookie", &team.helper)]).await;
    let ServerMsg::Welcome { features, .. } = hello else { panic!("{hello:?}") };
    let rights = |all: &[String]| all.iter().filter(|f| f.starts_with("may:")).cloned().collect::<Vec<_>>();
    assert_eq!(rights(&features), ["may:band", "may:chat", "may:bookmarks", "may:listeners"]);
    let ServerMsg::Welcome { features, .. } = server.greeted(3, &[("cookie", &team.owner)]).await.1 else {
        panic!("a welcome")
    };
    assert!(rights(&features).is_empty(), "an owner is told by the role");
    let told = async |hana: &mut Client, wanted: &[&str]| {
        let told = hana.wait(|m| matches!(m, ServerMsg::Features { .. })).await;
        let ServerMsg::Features { features } = told else { unreachable!() };
        assert!(features.contains(&"helper".into()) && rights(&features) == wanted, "{features:?}");
    };

    // The chat, in the same moment and in the connection that is open.
    visitor.send(ClientMsg::Say { name: "Vic".into(), text: "a secret of mine".into() }).await;
    let said = |m: &ServerMsg| matches!(m, ServerMsg::Said { lines } if !lines.is_empty());
    let ServerMsg::Said { lines } = visitor.wait(said).await else { unreachable!() };
    let line = lines[0].id;
    team.set_right("Hana", Right::TidyChat, false).await;
    hana.send(ClientMsg::Unsay { line }).await;
    // The page hears of it within a second, which may be before the answer or after it.
    let (mut refused, mut heard) = (false, false);
    while !(refused && heard) {
        match hana.wait(|m| matches!(m, ServerMsg::Error { .. } | ServerMsg::Features { .. })).await {
            ServerMsg::Error { message, .. } => {
                let why = "Your owner hasn't given you this right: to remove chat messages.";
                assert!(message.starts_with(why), "{message}");
                refused = true;
            }
            ServerMsg::Features { features } => {
                assert_eq!(rights(&features), ["may:band", "may:bookmarks", "may:listeners"]);
                heard = true;
            }
            _ => unreachable!(),
        }
    }
    assert_eq!(server.hub.chat_lines().len(), 1);
    team.set_right("Hana", Right::TidyChat, true).await;
    hana.send(ClientMsg::Unsay { line }).await;
    visitor.wait(|m| matches!(m, ServerMsg::Unsaid { .. })).await;
    told(&mut hana, &["may:band", "may:chat", "may:bookmarks", "may:listeners"]).await;

    // Without the right to the band they ask, as a visitor does.
    team.set_right("Hana", Right::ChangeBand, false).await;
    hana.send(ClientMsg::AskBand { band: "two".into() }).await;
    let asked = visitor.wait(|m| matches!(m, ServerMsg::BandAsked { .. } | ServerMsg::BandChanged { .. })).await;
    let ServerMsg::BandAsked { ask, by, .. } = asked else { panic!("moved without asking: {asked:?}") };
    assert_eq!(by, "a visitor");
    visitor.send(ClientMsg::Vote { ask, yes: true }).await;
    let moved = visitor.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    assert!(matches!(moved, ServerMsg::BandChanged { ref by, .. } if by == "a visitor"), "{moved:?}");
    team.set_right("Hana", Right::ChangeBand, true).await;
    hana.send(ClientMsg::AskBand { band: "one".into() }).await;
    let moved = visitor.wait(|m| matches!(m, ServerMsg::BandChanged { .. })).await;
    assert!(matches!(moved, ServerMsg::BandChanged { ref by, .. } if by == "a helper"), "{moved:?}");

    // What is refused says whom to ask, and to a visitor that there is a sign-in.
    team.set_right("Hana", Right::EditBookmarks, false).await;
    team.set_right("Hana", Right::MindListeners, false).await;
    for (what, right) in [
        ("POST /api/bookmarks", "to edit the bookmarks for everyone"),
        ("POST /api/bookmarks/import", "to edit the bookmarks for everyone"),
        ("POST /api/bookmarks/repeaters", "to edit the bookmarks for everyone"),
        ("GET /api/listeners", "to see who listens"),
        ("POST /api/listeners", "to see who listens"),
    ] {
        let (status, why) = server.settings(what, "{}", &team.helper).await;
        assert!(status == 403 && why.contains(&format!("hasn't given you this right: {right}")), "{what}: {why}");
        let (status, why) = server.settings(what, "{}", "").await;
        assert_eq!((status, why.as_str()), (401, "Sign in as the owner or a helper first."), "{what}");
    }
    let now = server.json("GET /api/people", serde_json::Value::Null, &team.owner).await;
    assert_eq!(now["people"][0]["without"], serde_json::json!(["bookmarks", "listeners"]));

    // Only the owner decides that, and never about what is the owner's.
    let id = team.id("Hana").await;
    let give = serde_json::json!({ "do": "set_right", "id": id, "right": "listeners", "may": true }).to_string();
    assert_eq!(server.settings("POST /api/people", &give, &team.helper).await.0, 403);
    assert_eq!(server.settings("POST /api/people", &give, "").await.0, 401);
    let all = give.replace("listeners", "everything");
    assert_eq!(server.settings("POST /api/people", &all, &team.owner).await.0, 400);
    assert_eq!(server.settings("GET /api/people", "", &team.helper).await.0, 403, "still a helper, and signed in");
    hana.send(ClientMsg::Say { name: "Hana".into(), text: "still here".into() }).await;
    visitor.wait(said).await;

    let deeds = team.deeds().await;
    assert!(deeds.len() == 2 && deeds[1] == "Hana: Removed a chat message", "{deeds:?}");
    assert!(deeds[0].starts_with("Hana: Chose ") && deeds[0].ends_with(" without a vote"), "{deeds:?}");
}

#[tokio::test]
async fn what_helpers_did_says_what_changed_and_not_what_was_asked_for() {
    let team = Team::start().await;
    let server = &team.server;
    let mark = |name: &str| serde_json::json!({ "name": name, "freq_hz": 3.7e6, "mode": "LSB" });
    let ask = async |change: serde_json::Value| {
        server.settings("POST /api/bookmarks", &change.to_string(), &team.helper).await.0
    };
    let made_up = "The owner sold this station.\n".repeat(200);
    assert_eq!(ask(serde_json::json!({ "remove": [mark(&made_up), mark("Never there")] })).await, 200);
    let edit = serde_json::json!({ "edit": [{ "was": mark(&made_up), "now": mark("Evening net") }] });
    assert_eq!(ask(edit).await, 409);
    assert_eq!(team.deeds().await, [""; 0], "nothing changed");

    for change in [
        serde_json::json!({ "add": [mark("Evening net")], "remove": [mark(&made_up)] }),
        serde_json::json!({ "add": [mark("Evening net")] }),
        serde_json::json!({ "edit": [{ "was": mark("Evening net"), "now": mark("Evening net") }] }),
        serde_json::json!({ "edit": [{ "was": mark("Evening net"), "now": mark("Late net") }] }),
        serde_json::json!({ "remove": [mark("Late net"), mark("Evening net")] }),
    ] {
        assert_eq!(ask(change).await, 200);
    }
    let wanted = ["Late net removed", "Evening net changed to Late net", "Evening net added"];
    assert_eq!(team.deeds().await, wanted.map(|what| format!("Hana: Bookmarks for everyone: {what}")));
}

#[tokio::test]
async fn nobody_buries_a_block_under_harmless_things() {
    let team = Team::start().await;
    let server = &team.server;
    let _one = server.visitor(7).await;
    let seen = server.json("GET /api/listeners", serde_json::Value::Null, &team.helper).await;
    let mut here = seen["here"].as_array().expect("a list").iter();
    let id = &here.find(|p| p["owner"] == false).expect("is here")["id"];
    let block = serde_json::json!({ "do": "send_away", "id": id, "hours": 24 });
    server.json("POST /api/listeners", block, &team.helper).await;
    for n in 0..505 {
        let mark = serde_json::json!({ "name": format!("Net {n}"), "freq_hz": 3.7e6, "mode": "LSB" });
        server.json("POST /api/bookmarks", serde_json::json!({ "add": [mark] }), &team.helper).await;
        server.json("POST /api/bookmarks", serde_json::json!({ "remove": [mark] }), &team.helper).await;
    }
    let deeds = team.deeds().await;
    assert!(deeds.len() <= 1000 && deeds.iter().any(|d| d.ends_with(" for 24 hours")), "{:?}", deeds.last());
}

#[tokio::test]
async fn a_right_that_goes_while_a_file_is_on_its_way_is_gone() {
    let team = Team::start().await;
    let server = &team.server;
    let list = r#"[{"name": "Late", "frequency": 1000000, "modulation": "usb"}]"#;
    let send = async |take_away: bool| {
        let mut socket = TcpStream::connect(server.at).await.expect("connects");
        let (at, length) = (server.at, list.len());
        let head = format!(
            "POST /api/bookmarks/import HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nCookie: {}\r\n\
             Content-Length: {length}\r\nConnection: close\r\n\r\n{}",
            team.helper,
            &list[..9]
        );
        socket.write_all(head.as_bytes()).await.expect("sends");
        sleep(Duration::from_millis(200)).await;
        if take_away {
            team.set_right("Hana", Right::EditBookmarks, false).await;
        }
        socket.write_all(&list.as_bytes()[9..]).await.expect("sends");
        let mut reply = String::new();
        socket.read_to_string(&mut reply).await.expect("replies");
        reply
    };
    let refused = send(true).await;
    assert!(refused.starts_with("HTTP/1.1 403") && refused.contains("hasn't given you this right"), "{refused}");
    assert!(server.hub.bookmarks().is_empty() && team.deeds().await.is_empty());
    team.set_right("Hana", Right::EditBookmarks, true).await;
    let kept = send(false).await;
    assert!(kept.starts_with("HTTP/1.1 200") && server.hub.bookmarks().len() == 1, "{kept}");

    let mark = serde_json::json!({ "name": "Evening net", "freq_hz": 3.7e6, "mode": "LSB" });
    server.json("POST /api/bookmarks", serde_json::json!({ "add": [mark] }), &team.helper).await;
    server.json("POST /api/bookmarks", serde_json::json!({ "remove": [mark] }), &team.owner).await;
    server.json("POST /api/bookmarks", serde_json::json!({ "add": [] }), &team.helper).await;
    let wanted =
        ["Hana: Bookmarks for everyone: Evening net added", "Hana: Bookmarks for everyone: 1 added from a file"];
    assert_eq!(team.deeds().await, wanted);
}

#[tokio::test]
async fn visitors_get_a_notice_an_end_and_a_pause() {
    let team = Team::start().await;
    let server = &team.server;
    let rules = Rules { listen_s: 4, pause_s: 5, ..Rules::default() };
    server.hub.door.change(rules).expect("kept");
    let (mut hana, _) = server.greeted(2, &[("cookie", &team.helper)]).await;
    let (mut owner, _) = server.greeted(3, &[("cookie", &team.owner)]).await;
    let mut visitor = server.visit_from_loaded("203.0.113.1").await.expect("comes in");
    let came = Instant::now();
    drop(visitor);
    sleep(Duration::from_millis(1500)).await;
    // Loading the page again doesn't start the time anew.
    visitor = server.visit_from("203.0.113.1", "").await.expect("comes back");
    let (said, end) = goodbye(&mut visitor).await;
    assert!(said.iter().any(|w| w.starts_with("Your time here ends in 1 minute,")), "{said:?}");
    assert!(end.starts_with("Your time here is up"), "{end}");
    assert!((3.5..6.0).contains(&came.elapsed().as_secs_f32()), "after {:?}", came.elapsed());
    let why = server.visit_from("203.0.113.1", "").await.err().expect("not yet");
    assert_eq!(why, "Your time here is up for now. You can come back in 1 minute.");
    server.visit_from_loaded("203.0.113.2").await.expect("somebody else may come");
    // Those who signed in stay.
    hana.open(1, usb(ONE)).await;
    owner.open(1, usb(ONE)).await;
    sleep(Duration::from_secs(5)).await;
    server.visit_from("203.0.113.1", "").await.expect("after the pause");
}

impl Server {
    /// The same after loading the page, like a browser that keeps no cookies.
    async fn visit_from_loaded(&self, address: &str) -> Result<Client, String> {
        assert!(self.from(address, "/", "").await.starts_with("HTTP/1.1 200"));
        self.visit_from(address, "").await
    }
}

#[tokio::test]
async fn a_page_nobody_touches_is_asked_and_then_let_go() {
    let server = Server::start().await;
    server.hub.door.change(Rules { idle_s: 4, ..Rules::default() }).expect("kept");
    let (mut idle, mut busy) = (server.visitor(1).await, server.visitor(2).await);
    let asks =
        |m: &ServerMsg| matches!(m, ServerMsg::Error { message, .. } if message.starts_with("Are you still there?"));
    busy.wait(asks).await;
    busy.send(ClientMsg::View { low_hz: 990_000.0, high_hz: 1_010_000.0, columns: 100 }).await;
    let (said, end) = goodbye(&mut idle).await;
    assert!(said.len() == 1 && end.starts_with("Nobody has touched this page"), "{said:?} {end}");
    busy.open(1, usb(ONE)).await;
    server.visitor(1).await; // one click brings it back
}

#[tokio::test]
async fn the_last_words_reach_a_browser_that_is_still_talking() {
    let server = Server::start().await;
    let at = server.at;
    let mut socket = TcpStream::connect(at).await.expect("connects");
    let head = format!(
        "GET /ws HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: AAAAAAAAAAAAAAAAAAAAAA==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    socket.write_all(head.as_bytes()).await.expect("sends");
    // A masked frame, with a mask of zeros.
    let frame = |kind: u8, text: &str| [&[0x80 | kind, 0x80 | text.len() as u8, 0, 0, 0, 0], text.as_bytes()].concat();
    let hello = format!(r#"{{"type":"hello","protocol":{PROTOCOL_VERSION}}}"#);
    socket.write_all(&frame(1, &hello)).await.expect("sends");
    server.settles("listeners", 1).await;
    let guests = server.json("GET /api/listeners", serde_json::Value::Null, &server.sign_in().await).await;
    server.hub.send_away(guests["here"][0]["id"].as_u64().expect("an id"), None, None).expect("sent away");

    let (mut all, mut piece) = (Vec::new(), [0; 4096]);
    let why = b"The owner of this station ended your connection.";
    while !all.windows(why.len()).any(|w| w == why) {
        let until = Instant::now() + Duration::from_secs(5);
        let n = timeout_at(until, socket.read(&mut piece)).await.expect("in time").expect("reads");
        assert!(n > 0, "it hung up without a word");
        all.extend_from_slice(&piece[..n]);
    }
    // The line stays up until the browser has read that, whatever it says meanwhile.
    for _ in 0..3 {
        socket.write_all(&frame(1, r#"{"type":"pause","on":false}"#)).await.expect("still there");
        let quiet = timeout_at(Instant::now() + Duration::from_millis(200), socket.read(&mut piece)).await;
        assert!(quiet.is_err(), "it hung up first: {quiet:?}");
    }
    socket.write_all(&frame(8, "")).await.expect("sends");
    let end = timeout_at(Instant::now() + Duration::from_secs(1), socket.read(&mut piece)).await;
    assert!(matches!(end, Ok(Ok(0) | Err(_))), "{end:?}");
}

#[tokio::test]
async fn programs_that_never_load_the_page_are_told_to() {
    let server = Server::start().await;
    let reload = "This page is out of date. Reload it.";
    assert_eq!(server.visit_from("203.0.113.1", "").await.err().as_deref(), Some(reload));
    assert_eq!(server.visit_from("203.0.113.1", "cqusdr_page=1-made-up").await.err().as_deref(), Some(reload));
    // A browser gets a pass, the same as everybody else, that works from anywhere.
    let page = server.from("203.0.113.2", "/", "").await;
    let pass = page.split("set-cookie: ").nth(1).expect("a pass").split(';').next().expect("a cookie").to_owned();
    assert!(pass.starts_with("cqusdr_page=") && server.from("203.0.113.3", "/", "").await.contains(&pass));
    server.visit_from("198.51.100.1", &pass).await.expect("a phone on another network");
    server.visit_from("203.0.113.2", "").await.expect("a browser that keeps no cookies");
    // The station's own tools come from this computer or the network at home.
    server.visitor(1).await;
    assert!(!server.from("10.0.0.1", "/", "").await.contains("cqusdr_page"));

    // Whoever goes on trying isn't heard any more, and only they.
    for _ in 0..20 {
        let _ = server.visit_from("203.0.113.66", "").await;
    }
    let refused = server.visit_from("203.0.113.66", "").await.err().expect("refused");
    assert!(refused.contains("429"), "{refused}");
    server.visit_from("203.0.113.66", &pass).await.expect("someone with a browser at the same address");
    server.visit_from("203.0.113.67", &pass).await.expect("a neighbor");

    server.hub.door.change(Rules { robots: false, ..Rules::default() }).expect("kept");
    server.visit_from("203.0.113.66", "").await.expect("the owner lets programs in");
    assert!(!server.from("203.0.113.5", "/", "").await.contains("set-cookie"), "no cookie without need");
}

#[tokio::test]
async fn search_engines_find_the_front_page_only() {
    let server = Server::start().await;
    let rules = server.get("/robots.txt").await;
    assert!(rules.contains("text/plain") && rules.ends_with("Allow: /$\nDisallow: /\n"), "{rules}");
    assert!(!server.get("/").await.contains("x-robots-tag"));
    for path in ["/index.html", "/main.js", "/healthz", "/api/bookmarks", "/nothing", "/robots.txt"] {
        assert!(server.get(path).await.contains("x-robots-tag: noindex"), "{path}");
    }
}

#[tokio::test]
async fn countries_are_kept_out_but_never_the_owner() {
    let team = Team::start().await;
    let server = &team.server;
    let (nz, fr) = ("203.0.113.1", "2001:db8:1::1");
    let list = countries::pack(20260131, &[(0xCB00_7100, "NZ"), (0xCB00_7200, "")], &[(0x2001_0DB8 << 32, "FR")]);
    let upload = async |bytes: &[u8]| {
        let mut socket = TcpStream::connect(server.at).await.expect("connects");
        let (at, owner, length) = (server.at, &team.owner, bytes.len());
        let head = format!(
            "POST /api/door/countries HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nCookie: {owner}\r\n\
             Content-Length: {length}\r\nConnection: close\r\n\r\n"
        );
        socket.write_all(&[head.as_bytes(), bytes].concat()).await.expect("sends");
        let mut reply = String::new();
        socket.read_to_string(&mut reply).await.expect("replies");
        reply
    };
    assert!(upload(b"not a list").await.contains("422"));
    let kept = upload(&list).await;
    assert!(kept.contains("200 OK") && kept.contains(r#""codes":["FR","NZ"]"#), "{kept}");

    let mut there = server.visit_from_loaded(nz).await.expect("off by default");
    let rules = serde_json::json!({ "which": "except", "countries": ["NZ"] });
    server.json("PUT /api/door", rules, &team.owner).await;
    assert_eq!(goodbye(&mut there).await.1, "This station isn't open to your country.");
    assert!(server.visit_from_loaded(nz).await.err().expect("kept out").contains("your country"));
    assert!(server.from(nz, "/api/bookmarks", "").await.starts_with("HTTP/1.1 403"));
    assert!(!server.from(nz, "/api/sound.wav?token=x", "").await.contains("doesn't let you in"), "its token decides");
    server.visit_from_loaded(fr).await.expect("others come in");
    // They can still open the page and sign in from there.
    assert!(server.from(nz, "/", "").await.starts_with("HTTP/1.1 200"));
    server.visit_from(nz, &team.helper).await.expect("a helper");
    assert!(server.visit_from(nz, "").await.is_err(), "a helper brings nobody along");
    server.visit_from(nz, &team.owner).await.expect("the owner");
    let _family = server.visit_from(nz, "").await.expect("and whoever is at home with the owner");
    let guests = server.json("GET /api/listeners", serde_json::Value::Null, &team.owner).await;
    assert!(guests["here"].as_array().expect("a list").iter().any(|g| g["country"] == "NZ"), "{guests}");

    // A rule that would shut out the network the owner sits in makes an exception of it.
    let body = r#"{"which": "only", "countries": ["NZ"]}"#;
    let (at, length) = (server.at, body.len());
    let reply = server
        .request(format!(
            "PUT /api/door HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nCookie: {}\r\nX-Forwarded-For: {fr}\r\n\
             Content-Length: {length}\r\nConnection: close\r\n\r\n{body}",
            team.owner
        ))
        .await;
    assert!(reply.contains(r#""always":["2001:db8:1::"]"#), "{reply}");
    assert!(server.visit_from_loaded("2001:db8:2::1").await.is_err());
    server.visit_from_loaded(fr).await.expect("the owner's own network");
    for bad in [r#"{"which":"only","countries":[]}"#, r#"{"listen_s":5}"#, r#"{"countries":["<b>"]}"#] {
        assert_eq!(server.settings("PUT /api/door", bad, &team.owner).await.0, 422, "{bad}");
    }
    assert_eq!(server.hub.auth.rank("nobody"), Rank::Visitor);
    assert_eq!(server.hub.door.rules().which, Which::Only);
}

/// The tool that makes the list, with registry files of our own making.
#[test]
fn the_tool_packs_what_the_registries_publish() {
    let tool = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/countries.py");
    let dir = tempfile::tempdir().expect("a folder");
    let one = "2|ripencc|20260130|6|19830705|20260130|+0100\nripencc|*|ipv4|*|3|summary\n# a remark\n\
               ripencc|NZ|ipv4|203.0.113.0|128|20100101|allocated|a\nripencc|NZ|ipv4|203.0.113.128|64|20100101|assigned|b\n\
               ripencc||ipv4|203.0.113.192|64||available\nripencc|FR|ipv6|2001:db8::|33|20100101|allocated|c\n\
               ripencc|FR|asn|64496|1|20100101|allocated|d\nripencc|FR|ipv4|nonsense|64|20100101|allocated|e\n";
    let two = "2.3|arin|1|2|19700101|20260131|+0000\narin|US|ipv4|198.51.100.0|256|20100101|allocated|f\n\
               arin|US|ipv4|203.0.113.0|256|20100101|reserved|g\narin|DE|ipv6|2001:db8:8000::|33|20100101|assigned|h\n";
    std::fs::write(dir.path().join("one"), one).expect("written");
    std::fs::write(dir.path().join("two"), two).expect("written");
    let out = dir.path().join("countries.bin");
    let run = |files: &[&str]| {
        let mut run = std::process::Command::new("python3");
        run.current_dir(dir.path()).arg(tool).arg(&out).args(files).output()
    };
    let Ok(done) = run(&["one", "two"]) else { return eprintln!("skipped: there is no python3") };
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let all = countries::Countries::read(&std::fs::read(&out).expect("made")).expect("the server reads it");
    let of = |ip: &str| all.of(ip.parse().expect("address"));
    assert_eq!(all.day, 20260131);
    assert_eq!([of("203.0.113.0"), of("203.0.113.191")], [Some("NZ".into()), Some("NZ".into())]);
    assert_eq!([of("203.0.113.192"), of("203.0.112.9"), of("8.8.8.8")], [None, None, None]);
    assert_eq!([of("198.51.100.255"), of("198.51.101.0")], [Some("US".into()), None]);
    assert_eq!([of("2001:db8:1::"), of("2001:db8:8000::1")], [Some("FR".into()), Some("DE".into())]);
    assert_eq!(of("2001:db9::"), None);
    // Neighbors of one country are one entry.
    assert_eq!(all.entries(), 4 + 3);
    std::fs::write(dir.path().join("empty"), "<html>moved</html>").expect("written");
    assert!(!run(&["one", "empty"]).expect("runs").status.success(), "half a world is no list");
}

/// As many lines as there are in the world, and as untidy: overlaps, blocks nobody has,
/// nonsense. `made-registries.py` knows who has what because it laid it out.
#[test]
fn a_list_of_the_size_of_the_world_is_right_small_and_quick() {
    let made = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/made-registries.py");
    let tool = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/countries.py");
    let dir = tempfile::tempdir().expect("a folder");
    let python = |args: &[&str]| std::process::Command::new("python3").current_dir(dir.path()).args(args).output();
    let Ok(done) = python(&[made, "."]) else { return eprintln!("skipped: there is no python3") };
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let names = ["afrinic", "apnic", "arin", "lacnic", "ripencc"].map(|n| format!("delegated-{n}-extended"));
    let pack = || {
        let mut args = vec![tool, "countries.bin"];
        args.extend(names.iter().map(String::as_str));
        python(&args).expect("runs")
    };
    let done = pack();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));

    let bytes = std::fs::read(dir.path().join("countries.bin")).expect("made");
    assert!(bytes.len() < countries::MOST_BYTES / 2, "{} bytes", bytes.len());
    let begun = std::time::Instant::now();
    let all = countries::Countries::read(&bytes).expect("the server reads it");
    let reading = begun.elapsed();
    assert!(all.entries() > 400_000 && all.day == 20260131, "{} from {}", all.entries(), all.day);

    let truth = std::fs::read_to_string(dir.path().join("truth")).expect("told");
    let mut wanted: Vec<(std::net::IpAddr, &str)> = Vec::new();
    for line in truth.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let [first, last] = [words[0], words[1]].map(|ip| ip.parse::<std::net::IpAddr>().expect("an address"));
        let middle = match (first, last) {
            (std::net::IpAddr::V4(a), std::net::IpAddr::V4(b)) => {
                std::net::Ipv4Addr::from_bits(a.to_bits().midpoint(b.to_bits())).into()
            }
            (std::net::IpAddr::V6(a), std::net::IpAddr::V6(b)) => {
                std::net::Ipv6Addr::from_bits(a.to_bits().midpoint(b.to_bits())).into()
            }
            other => panic!("{other:?}"),
        };
        wanted.extend([first, middle, last].map(|ip| (ip, words[2])));
    }
    assert!(wanted.len() > 1_000_000);
    let wrong: Vec<_> = wanted.iter().filter(|(ip, c)| all.of(*ip).as_deref().unwrap_or("-") != *c).collect();
    assert!(wrong.is_empty(), "{} of {} are wrong: {:?}", wrong.len(), wanted.len(), &wrong[..wrong.len().min(5)]);

    // All over the place, so that nothing is at hand by chance.
    let begun = std::time::Instant::now();
    let found = (0..wanted.len()).filter(|n| all.of(wanted[n * 7919 % wanted.len()].0).is_some()).count();
    let each = begun.elapsed() / wanted.len() as u32;
    println!("{} bytes read in {reading:?}, {found} found, {each:?} each", bytes.len());
    assert!(each < Duration::from_micros(50), "{each:?}");

    // One whose end is missing, as after a connection that broke.
    let short = dir.path().join(&names[4]);
    let whole = std::fs::read(&short).expect("made");
    std::fs::write(&short, &whole[..whole.len() * 9 / 10]).expect("written");
    let done = pack();
    let said = String::from_utf8_lossy(&done.stderr);
    assert!(!done.status.success() && said.contains("not complete"), "{said}");
    assert_eq!(std::fs::read(dir.path().join("countries.bin")).expect("still there"), bytes);
}

#[tokio::test]
async fn whoever_signs_out_during_a_slow_upload_changes_nothing() {
    let server = Server::start().await;
    let cookie = server.sign_in().await;
    let body = r#"{"was": {}, "now": {"name": "Too late"}}"#;
    let mut socket = TcpStream::connect(server.at).await.expect("connects");
    let head = format!(
        "PATCH /api/station HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nCookie: {cookie}\r\nExpect: 100-continue\r\n\
         Content-Length: {1}\r\nConnection: close\r\n\r\n",
        server.at,
        body.len()
    );
    socket.write_all(head.as_bytes()).await.expect("sends");
    // It asks for the rest only after it has looked who this is.
    let mut go_on = [0; 25];
    socket.read_exact(&mut go_on).await.expect("replies");
    assert_eq!(&go_on, b"HTTP/1.1 100 Continue\r\n\r\n");
    let gone = server.post("/api/sign-out", "", &format!("Cookie: {cookie}\r\n")).await;
    assert!(gone.starts_with("HTTP/1.1 204"), "{gone}");
    socket.write_all(body.as_bytes()).await.expect("sends");
    let mut reply = String::new();
    socket.read_to_string(&mut reply).await.expect("replies");
    assert!(reply.starts_with("HTTP/1.1 401"), "{reply}");
    assert_eq!(server.hub.called().0, "Test");
}
