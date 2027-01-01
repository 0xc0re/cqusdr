//! Themes over real sockets: uploaded by the owner, chosen by all, taken away again.

mod seen;

use cq_server::{
    config::Config,
    hub::Hub,
    parts::stand_in::{self, SimRadio},
    serving,
};
use std::{net::SocketAddr, path::Path, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

const SETTINGS: &str = r#"
station = "Test"
trusted_proxies = ["127.0.0.1"]
origins = []
[limits]
listeners = 20
listeners_per_address = 5
receivers = 4
owner_receivers = 6
receivers_total = 50
receivers_per_address = 9
messages_per_second = 40
playheads = 2
playheads_per_address = 2
decoders = 4
[[bands]]
id = "one"
name = "Band one"
low_hz = 950000.0
high_hz = 1050000.0
center_hz = 1000000.0
rate = 96000
segments = []
"#;
const BORDERS: &str = "__BORDER __BGN\n__NAME DEFAULT\n__BORDER_SIZE_TOP 20\n__BORDER_PART __BGN\n__ICLASS TOP\n__FLAGS __FLAG_TITLE\n\
    __BOTTOMRIGHT_X_PERCENTAGE 1024\n__BOTTOMRIGHT_Y_ABSOLUTE 19\n__END\n__END";
const LOOKS: &str = "__ICLASS __BGN\n__NAME TOP\n__NORMAL top.xpm\n__NORMAL_ACTIVE gone.png\n__END";
const PICTURE: &str = r##"/* XPM */ static char *p[] = { "2 1 1 1", "a c #204060", "aa" };"##;

fn etheme(borders: &str) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut tar = tar::Builder::new(gz);
    for (name, content) in [("borders.cfg", borders), ("imageclasses.cfg", LOOKS), ("top.xpm", PICTURE)] {
        let mut header = tar::Header::new_ustar();
        header.set_size(content.len() as u64);
        tar.append_data(&mut header, name, content.as_bytes()).expect("a file");
    }
    tar.into_inner().and_then(flate2::write::GzEncoder::finish).expect("an archive")
}

struct Station {
    at: SocketAddr,
    hub: Arc<Hub>,
    cookie: String,
}

struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into()
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).expect("json")
    }
}

impl Station {
    async fn start(data: &Path) -> Self {
        let radio = SimRadio::tones(1e6, 96_000, &[1000.0], Duration::from_secs(10));
        let hub = Hub::start(Config::parse(SETTINGS).expect("settings"), stand_in::parts(radio), data).expect("hub");
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("socket");
        let at = socket.local_addr().expect("address");
        tokio::spawn(serving::serve(socket, hub.clone(), std::future::pending()));
        let mut station = Self { at, hub, cookie: String::new() };
        let key = std::fs::read_to_string(data.join("owner-key")).expect("key");
        let answer =
            station.ask_from("", "POST /api/sign-in", format!(r#"{{"key":"{}"}}"#, key.trim()).as_bytes()).await;
        station.cookie =
            answer.head.split("set-cookie: ").nth(1).and_then(|c| c.split(';').next()).expect("cookie").into();
        station
    }

    async fn ask_from(&self, cookie: &str, what: &str, body: &[u8]) -> Answer {
        let (at, length) = (self.at, body.len());
        let mut socket = TcpStream::connect(at).await.expect("connects");
        let head = format!(
            "{what} HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\n\
             Content-Length: {length}\r\nConnection: close\r\n\r\n"
        );
        socket.write_all(head.as_bytes()).await.expect("sends");
        // Whoever is turned away needn't be heard out.
        let _ = socket.write_all(body).await;
        let mut reply = Vec::new();
        let _ = socket.read_to_end(&mut reply).await;
        let end = reply.windows(4).position(|w| w == b"\r\n\r\n").expect("an answer");
        let head = String::from_utf8_lossy(&reply[..end]).into_owned();
        let answer = Answer { status: head[9..12].parse().expect("status"), head, body: reply[end + 4..].into() };
        // A theme is no text.
        seen::request(what, "", answer.status, &String::from_utf8_lossy(&answer.body));
        answer
    }

    async fn owner(&self, what: &str, body: &[u8]) -> Answer {
        self.ask_from(&self.cookie, what, body).await
    }

    async fn visitor(&self, what: &str) -> Answer {
        self.ask_from("", what, b"").await
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        self.hub.stop_engine();
    }
}

#[tokio::test]
async fn the_owner_uploads_and_everyone_can_choose() {
    let data = tempfile::tempdir().expect("a folder");
    let station = Station::start(data.path()).await;
    let theme = etheme(BORDERS);
    assert_eq!(station.visitor("GET /api/themes").await.text(), "[]");
    assert_eq!(station.ask_from("", "POST /api/themes?name=x.etheme", &theme).await.status, 401);
    assert_eq!(station.visitor("DELETE /api/themes/x").await.status, 401);

    let answer = station.owner("POST /api/themes?name=My%20Theme.etheme", &theme).await;
    assert_eq!(answer.status, 200, "{}", answer.text());
    let answer = answer.json();
    assert_eq!((&answer["slug"], &answer["themes"][0]["name"]), (&"my-theme".into(), &"My Theme".into()));
    assert!(answer["notes"][0].as_str().is_some_and(|n| n.starts_with("1 picture is missing")), "{answer}");

    let list = station.visitor("GET /api/themes").await.json();
    assert_eq!(list, answer["themes"]);
    let version = list[0]["version"].as_str().expect("a version");
    let found = station.visitor(&format!("GET /themes/my-theme/theme.json?v={version}")).await;
    assert!(
        found.head.contains("content-type: application/json") && found.head.contains("immutable"),
        "{}",
        found.head
    );
    let picture = found.json()["parts"][0]["img"]["normal"][0].as_str().expect("a picture").to_owned();
    let found = station.visitor(&format!("GET /themes/my-theme/{picture}?v=old")).await;
    assert!(found.head.contains("content-type: image/png") && found.head.contains("no-store"), "{}", found.head);
    assert!(found.head.contains("nosniff") && found.body.starts_with(b"\x89PNG"));
    for nothing in [
        "my-theme/theme.js",
        "my-theme/top.xpm",
        "other/theme.json",
        "my-theme/..%2f..%2fowner-key",
        "%2e%2e/owner-key",
    ] {
        assert_eq!(station.visitor(&format!("GET /themes/{nothing}")).await.status, 404, "{nothing}");
    }

    // It outlives a restart, and a better one takes its place.
    drop(station);
    let station = Station::start(data.path()).await;
    assert_eq!(station.visitor("GET /api/themes").await.json(), list);
    let better = etheme(&BORDERS.replace("__BORDER_SIZE_TOP 20", "__BORDER_SIZE_TOP 30"));
    let again = station.owner("POST /api/themes?name=My%20Theme.etheme", &better).await.json();
    assert_eq!(again["themes"].as_array().map(Vec::len), Some(1));
    assert_ne!(again["themes"][0]["version"], list[0]["version"]);

    assert_eq!(station.owner("DELETE /api/themes/..%2f..%2f", b"").await.status, 200, "there is no such theme");
    assert!(data.path().join("owner-key").exists());
    assert_eq!(station.owner("DELETE /api/themes/my-theme", b"").await.text(), "[]");
    assert_eq!(station.visitor("GET /themes/my-theme/theme.json").await.status, 404);
    assert_eq!(std::fs::read_dir(data.path().join("themes")).expect("the folder").count(), 0);
}

#[tokio::test]
async fn what_is_not_a_theme_is_refused_in_plain_words() {
    let data = tempfile::tempdir().expect("a folder");
    let station = Station::start(data.path()).await;
    let answer = station.owner("POST /api/themes?name=cat.png", b"\x89PNG").await;
    assert!(
        answer.status == 422 && answer.text().starts_with("That is not an Enlightenment theme"),
        "{}",
        answer.text()
    );
    let answer = station.owner("POST /api/themes?name=x", &etheme("")).await;
    assert!(answer.status == 422 && answer.text().contains("no window frame"), "{}", answer.text());
    assert_eq!(station.owner("POST /api/themes", &vec![0; (20 << 20) + 1]).await.status, 413);
    assert_eq!(station.visitor("GET /api/themes").await.text(), "[]");
}
