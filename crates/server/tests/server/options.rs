use super::*;
use cq_proto::{Clarity, Decoder, DecoderInfo, Epoch};
use cq_server::{
    countries,
    door::{Rules, Which},
    parts::{Decoders, stand_in::TestDecoders},
};
use std::sync::atomic::AtomicBool;

/// Captions that say what the test decoder says, while their server answers.
#[derive(Default)]
struct Speech(AtomicBool);

impl Decoders for Speech {
    fn all(&self) -> Vec<DecoderInfo> {
        let mut all = TestDecoders.all();
        all.push(DecoderInfo { id: "captions", ..all[0].clone() });
        all
    }
    fn unavailable(&self, id: &str) -> Option<String> {
        (id == "captions" && !self.0.load(Ordering::Relaxed)).then(|| "nothing answers".into())
    }
    fn create(&self, _: &str, freq_hz: f64, epoch: Epoch) -> Result<Box<dyn Decoder>, String> {
        TestDecoders.create("test", freq_hz, epoch)
    }
}

struct Kept {
    server: Server,
    cookie: String,
}

impl Kept {
    async fn start() -> Self {
        let server = Server::start().await;
        let file = SETTINGS.replace("origins = []", "origins = [] # what people type\nlater = 1");
        std::fs::write(server.data.join("config.toml"), file).expect("written");
        let cookie = server.sign_in().await;
        Self { server, cookie }
    }

    async fn set(&self, one: &str, was: &str, now: &str) -> (u16, serde_json::Value) {
        let body = format!(r#"{{"set":"{one}","was":{was},"now":{now}}}"#);
        let (status, text) = self.server.settings("PUT /api/options", &body, &self.cookie).await;
        (status, serde_json::from_str(&text).unwrap_or(text.into()))
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.server.data.join("config.toml")).expect("read")
    }

    /// The same request as if it came from this page, through the proxy.
    async fn from(&self, origin: &str, body: &str) -> String {
        self.server
            .request(format!(
                "PUT /api/options HTTP/1.1\r\nHost: {}\r\nOrigin: {origin}\r\nCookie: {}\r\nX-Forwarded-For: 9.9.9.9\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                self.server.at,
                self.cookie,
                body.len()
            ))
            .await
    }
}

#[tokio::test]
async fn the_chat_is_switched_off_and_on_for_everyone_here() {
    let kept = Kept::start().await;
    let mut me = kept.server.visitor(1).await;
    let say = |text: &str| ClientMsg::Say { name: "Ann".into(), text: text.into() };
    me.send(say("hello")).await;
    me.wait(|m| matches!(m, ServerMsg::Said { lines } if lines.len() == 1)).await;
    assert_eq!(kept.set("chat", "true", "false").await.0, 200);
    let has_chat = |m: &ServerMsg, has: bool| matches!(m, ServerMsg::Features { features } if features.contains(&"chat".into()) == has);
    me.wait(|m| has_chat(m, false)).await;
    me.send(say("still there?")).await;
    assert_eq!(me.error().await, "There is no chat here.");
    let file = kept.file();
    assert!(file.contains("chat = false") && file.contains("later = 1") && file.contains("# what people type"));
    // What was written before is forgotten.
    assert_eq!(kept.set("chat", "false", "true").await.0, 200);
    me.wait(|m| has_chat(m, true)).await;
    me.wait(|m| matches!(m, ServerMsg::Said { lines } if lines.is_empty())).await;
}

#[tokio::test]
async fn captions_begin_and_end_in_receivers_that_are_open() {
    let radio = Arc::new(SimRadio::tones(ONE, RATE, &[1000.0], Duration::from_secs(60)));
    let speech = Arc::new(Speech::default());
    let parts = Parts { decoders: speech.clone(), ..stand_in::several(vec![("", radio.clone())]) };
    let server = Server::start_on(SETTINGS, "", parts, radio.setups.clone()).await;
    std::fs::write(server.data.join("config.toml"), SETTINGS).expect("written");
    let cookie = server.sign_in().await;
    let kept = Kept { server, cookie };
    let mut me = kept.server.greeted(1, &[("cookie", &kept.cookie)]).await.0;
    let (low_hz, high_hz) = Mode::Usb.default_passband();
    let spec = RxSpec {
        freq_hz: ONE,
        mode: Mode::Usb,
        low_hz,
        high_hz,
        quiet_gaps: false,
        clarity: Clarity::RAW,
        stereo: false,
    };
    me.send(ClientMsg::Open { id: 1, spec, decoder: Some("captions".into()) }).await;
    me.wait(|m| matches!(m, ServerMsg::NoCaptions { .. })).await;
    // A net is nothing the pages have to hear of.
    assert_eq!(kept.set("net", "null", r#"{"name":"x","freq_hz":1e6}"#).await.0, 200);
    sleep(Duration::from_millis(1500)).await;

    speech.0.store(true, Ordering::Relaxed);
    assert_eq!(kept.set("speech", "null", r#""127.0.0.1:1""#).await.0, 200);
    let has = |m: &ServerMsg, has: bool| matches!(m, ServerMsg::Features { features } if features.contains(&"captions".into()) == has);
    let first = me.wait(|m| matches!(m, ServerMsg::Features { .. })).await;
    assert!(has(&first, true), "{first:?}");
    me.wait(|m| matches!(m, ServerMsg::Decoded { id: Some(1), .. })).await;

    speech.0.store(false, Ordering::Relaxed);
    assert_eq!(kept.set("speech", r#""127.0.0.1:1""#, "null").await.0, 200);
    me.wait(|m| matches!(m, ServerMsg::NoCaptions { id: 1, .. })).await;
    me.wait(|m| has(m, false)).await;
}

#[tokio::test]
async fn an_owner_from_abroad_is_not_shut_out_by_listing_their_proxy() {
    let kept = Kept::start().await;
    let trusted = kept.set("trusted_proxies", r#"["127.0.0.1"]"#, "[]").await;
    assert_eq!(trusted.0, 200, "from home, without a proxy: {}", trusted.1);
    let door = &kept.server.hub.door;
    let (abroad, other) = ("9.9.9.9".parse().expect("address"), "8.8.8.8".parse().expect("address"));
    let list = countries::pack(20260131, &[(0x0808_0808, "FR"), (0x0909_090A, "")], &[]);
    let mut socket = TcpStream::connect(kept.server.at).await.expect("connects");
    let head = format!(
        "POST /api/door/countries HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nCookie: {1}\r\nContent-Length: {2}\r\n\
         Connection: close\r\n\r\n",
        kept.server.at,
        kept.cookie,
        list.len()
    );
    socket.write_all(&[head.as_bytes(), &list].concat()).await.expect("sends");
    let mut reply = String::new();
    socket.read_to_string(&mut reply).await.expect("replies");
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    door.change(Rules { which: Which::Except, countries: ["FR".to_owned()].into(), ..Rules::default() }).expect("kept");
    assert!(door.shuts_out(abroad) && door.shuts_out(other));
    let here = format!("http://{}", kept.server.at);
    let mine = r#"{"set":"trusted_proxies","was":[],"now":["127.0.0.1"]}"#;
    assert!(kept.from(&here, mine).await.starts_with("HTTP/1.1 200"));
    assert!(!door.shuts_out(abroad) && door.shuts_out(other), "only where the owner is");
}

#[tokio::test]
async fn two_owners_lose_nothing() {
    let kept = Kept::start().await;
    let net = |name: &str| format!(r#"{{"name":"{name}","freq_hz":1000000}}"#);
    let (one, two) = (net("One"), net("Two"));
    let (a, b) = tokio::join!(kept.set("net", "null", &one), kept.set("net", "null", &two));
    assert_eq!((a.0, b.0), (200, 200));
    let (_, both) = kept.set("chat", "true", "true").await;
    assert_eq!(both["options"]["nets"].as_array().expect("nets").len(), 2, "{both}");
    assert_eq!(kept.set("origins", "[]", r#"["a.example"]"#).await.0, 200);
    assert_eq!(kept.set("origins", "[]", r#"["b.example"]"#).await.0, 409);
    assert!(kept.file().contains(r#"origins = ["https://a.example"] # what people type"#), "{}", kept.file());

    // The same for the station: each says what it changes and what that was.
    let part = async |was: &str, now: &str| {
        let body = format!(r#"{{"was":{was},"now":{now}}}"#);
        kept.server.settings("PATCH /api/station", &body, &kept.cookie).await
    };
    assert_eq!(part("{}", r#"{"name":"Hill top"}"#).await.0, 200);
    assert_eq!(part(r#"{"call":""}"#, r#"{"call":"K1ABC"}"#).await.0, 200);
    assert_eq!(part(r#"{"name":""}"#, r#"{"name":"Valley"}"#).await.0, 409);
    // On a slow line a switch is pressed twice.
    for _ in 0..2 {
        assert_eq!(part(r#"{"open_bands":false}"#, r#"{"open_bands":true}"#).await.0, 200);
    }
    let (_, all) = kept.server.settings("GET /api/station", "", &kept.cookie).await;
    assert!(all.contains("Hill top") && all.contains("K1ABC"), "{all}");
    assert_eq!(part("{}", r#"{"nothing":1}"#).await.0, 422);
    assert_eq!(part("{}", r#"{"grid":7}"#).await.0, 422);
    // Undo of the first name there ever was: nothing is what it was.
    assert_eq!(part(r#"{"name":"Hill top"}"#, r#"{"name":null}"#).await.0, 200);
    let (_, all) = kept.server.settings("GET /api/station", "", &kept.cookie).await;
    assert!(!all.contains("Hill top") && all.contains("K1ABC"), "{all}");

    // And the rules for visitors.
    let rule = async |was: &str, now: &str| {
        let body = format!(r#"{{"was":{was},"now":{now}}}"#);
        kept.server.settings("PATCH /api/door", &body, &kept.cookie).await
    };
    assert_eq!(rule(r#"{"listen_s":0}"#, r#"{"listen_s":3600}"#).await.0, 200);
    assert_eq!(rule(r#"{"robots":true}"#, r#"{"robots":false}"#).await.0, 200);
    assert_eq!(rule(r#"{"listen_s":0}"#, r#"{"listen_s":1800}"#).await.0, 409);
    assert_eq!(rule(r#"{"countries":[]}"#, r#"{"countries":["FR","NZ"]}"#).await.0, 200);
    assert_eq!(rule(r#"{"countries":["FR"]}"#, r#"{"countries":["DE","FR"]}"#).await.0, 409);
    for bad in [r#"{"listen_s":5}"#, r#"{"countries":["<b>"]}"#, r#"{"robots":"x"}"#, r#"{"which":null,"always":7}"#] {
        assert!(
            matches!(rule(r#"{"listen_s":3600,"robots":false,"countries":["FR","NZ"]}"#, bad).await.0, 409 | 422),
            "{bad}"
        );
    }
    let rules = kept.server.hub.door.rules();
    assert!(rules.listen_s == 3600 && !rules.robots && rules.countries.len() == 2, "{rules:?}");
}

#[tokio::test]
async fn a_net_that_comes_back_goes_where_it_was() {
    let kept = Kept::start().await;
    let net = |name: &str| format!(r#"{{"name":"{name}","freq_hz":1000000}}"#);
    for name in ["One", "Two", "Three"] {
        assert_eq!(kept.set("net", "null", &net(name)).await.0, 200);
    }
    for (name, at) in [("One", 0), ("Two", 1), ("Three", 2), ("Three", 99)] {
        assert_eq!(kept.set("net", &net(name), "null").await.0, 200);
        let (status, all) = kept.set("net", "null", &format!(r#"{},"at":{at}"#, net(name))).await;
        let names: Vec<_> =
            all["options"]["nets"].as_array().expect("nets").iter().map(|n| n["name"].clone()).collect();
        assert_eq!((status, names), (200, vec!["One".into(), "Two".into(), "Three".into()]), "{name}");
    }
}

#[tokio::test]
async fn limits_can_be_set_where_the_file_says_nothing_of_them() {
    let kept = Kept::start().await;
    std::fs::write(kept.server.data.join("config.toml"), "station = \"x\"\n").expect("written");
    let (_, all) = kept.set("chat", "true", "true").await;
    let was = all["options"]["limits"].to_string();
    assert_eq!(kept.set("limits", &was, r#"{"listeners":7,"receivers":2}"#).await.0, 200);
    assert!(kept.file().contains("[limits]") && kept.file().contains("listeners = 7"), "{}", kept.file());
}

#[tokio::test]
async fn what_was_written_by_hand_stays_and_waits_for_a_restart() {
    let kept = Kept::start().await;
    let show = async || {
        let (_, text) = kept.server.settings("GET /api/options", "", &kept.cookie).await;
        serde_json::from_str::<serde_json::Value>(&text).expect("json")
    };
    let all = show().await;
    assert!(all["restart"] == false && all["mistake"].as_str().is_some_and(|m| m.contains("later")), "{all}");
    let file = kept.file().replace("later = 1", "chat = false");
    std::fs::write(kept.server.data.join("config.toml"), &file).expect("written");
    let all = show().await;
    assert!(all["restart"] == true && all["mistake"].is_null() && all["options"]["chat"] == false, "{all}");
    // Another change leaves it alone, in the file and in what runs.
    assert_eq!(kept.set("trusted_proxies", r#"["127.0.0.1"]"#, r#"["127.0.0.1","10.0.0.9"]"#).await.0, 200);
    assert!(kept.file().contains("chat = false") && kept.server.hub.options().chat);
    // A file with a mistake is not touched.
    let broken = kept.file() + "\n[[nets";
    std::fs::write(kept.server.data.join("config.toml"), &broken).expect("written");
    let (status, why) = kept.set("chat", "false", "true").await;
    assert!(status == 422 && why.as_str().is_some_and(|w| w.contains("nothing was changed")), "{why}");
    assert_eq!(kept.file(), broken);
    assert!(show().await["mistake"].is_string());
}

#[tokio::test]
async fn a_new_proxy_counts_at_once_and_ones_own_can_not_be_lost() {
    let settings = SETTINGS.replace(r#"trusted_proxies = ["127.0.0.1"]"#, "trusted_proxies = []");
    let server = Server::start_with(&settings, 60).await;
    std::fs::write(server.data.join("config.toml"), &settings).expect("written");
    let cookie = server.sign_in().await;
    let kept = Kept { server, cookie };
    let _someone = kept.server.visitor(1).await;
    let (_, all) = kept.set("chat", "true", "true").await;
    assert_eq!(all["unlisted"], "127.0.0.1", "someone came through it: {all}");
    let (_, all) = kept.set("trusted_proxies", "[]", r#"["127.0.0.1"]"#).await;
    assert!(all["unlisted"].is_null(), "{all}");
    let _far = kept.server.visitor(7).await;
    assert!(kept.server.hub.guests().iter().any(|g| g.address == "10.0.0.7"));

    let here = format!("http://{}", kept.server.at);
    let gone = r#"{"set":"trusted_proxies","was":["127.0.0.1"],"now":[]}"#;
    let reply = kept.from(&here, gone).await;
    assert!(reply.starts_with("HTTP/1.1 422") && reply.contains("so it has to stay"), "{reply}");
    // The page that is open at the public address needs that in the list.
    assert_eq!(kept.set("origins", "[]", r#"["radio.example"]"#).await.0, 200);
    let gone = r#"{"set":"origins","was":["https://radio.example"],"now":[]}"#;
    let reply = kept.from("https://radio.example", gone).await;
    assert!(reply.starts_with("HTTP/1.1 422") && reply.contains("You are at"), "{reply}");
    assert!(kept.from(&here, gone).await.starts_with("HTTP/1.1 200"));
    assert!(kept.from("https://radio.example", gone).await.starts_with("HTTP/1.1 403"));
    assert!(kept.file().contains("origins = []"));
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(kept.server.data.join("config.toml")).expect("there").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[tokio::test]
async fn fewer_receivers_and_listeners_count_at_once() {
    let kept = Kept::start().await;
    let (_, all) = kept.set("chat", "true", "true").await;
    let was = all["options"]["limits"].to_string();
    assert_eq!(kept.set("limits", &was, r#"{"listeners":1,"receivers":0}"#).await.0, 422);
    let (status, all) = kept.set("limits", &was, r#"{"listeners":2,"receivers":1}"#).await;
    assert_eq!((status, &all["options"]["limits"]["receivers"]), (200, &1.into()));
    assert!(kept.file().contains("listeners = 2") && kept.file().contains("receivers = 1"), "{}", kept.file());
    let mut me = kept.server.visitor(1).await;
    me.open(1, usb(ONE)).await;
    assert_eq!(me.refused(2, usb(ONE), None).await, "You can have one receiver at a time.");
}
