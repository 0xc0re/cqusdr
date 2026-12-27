//! Saving a backup from the settings page, which holds the owner's key.

use super::*;
use cq_server::backup::restore;
use std::path::Path;

const SAVE: &str = "POST /api/backup";

impl people::Team {
    /// With settings on the disk, as the real program always has them.
    async fn with_settings() -> Self {
        let team = Self::start().await;
        std::fs::write(team.server.data.join("config.toml"), SETTINGS).expect("written");
        team
    }
}

fn files(dir: &Path) -> Vec<String> {
    let all = std::fs::read_dir(dir).expect("reads").map(|e| e.expect("reads").file_name());
    let mut all: Vec<_> = all.map(|n| n.to_string_lossy().into_owned()).collect();
    all.sort();
    all
}

/// Asks and reads only the beginning of the answer.
async fn begin(server: &Server, cookie: &str) -> (TcpStream, String) {
    let (mut socket, at) = (TcpStream::connect(server.at).await.expect("connects"), server.at);
    let ask = format!(
        "{SAVE} HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nCookie: {cookie}\r\nContent-Length: 0\r\n\r\n"
    );
    socket.write_all(ask.as_bytes()).await.expect("sends");
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(socket.read_u8().await.expect("an answer"));
    }
    (socket, String::from_utf8(head).expect("text"))
}

#[tokio::test]
async fn only_the_owners_key_opens_it() {
    let team = people::Team::with_settings().await;
    let server = &team.server;
    let before = files(&server.data);
    let key = std::fs::read_to_string(server.data.join("page-key")).expect("there");
    let secrets = [server.data.join("owner-key"), server.data.join("page-key")];
    let secrets = secrets.map(|f| std::fs::read_to_string(f).expect("there").trim().to_owned());
    let page = server.get("/").await;
    let page = page.split("set-cookie: ").nth(1).and_then(|c| c.split(';').next()).unwrap_or_default().to_owned();
    let made_up = format!("cqusdr_session={}", key.trim());
    for (who, cookie, want) in [
        ("a visitor", "", 401),
        ("one who loaded the page", page.as_str(), 401),
        ("one with the page's key", made_up.as_str(), 401),
        ("a helper", team.helper.as_str(), 403),
        ("an owner by name, who could be removed", team.co_owner.as_str(), 403),
    ] {
        let (status, text) = server.settings(SAVE, "", cookie).await;
        assert_eq!(status, want, "{who}: {}", &text[..text.len().min(200)]);
        assert!(text.len() < 200 && !secrets.iter().any(|s| text.contains(s)), "{who}");
    }

    // The owner's browser, sent here by another page, or by a link.
    let (at, owner) = (server.at, &team.owner);
    for origin in ["Origin: http://evil.example\r\n", "Origin: null\r\n", ""] {
        let ask = format!(
            "{SAVE} HTTP/1.1\r\nHost: {at}\r\n{origin}Cookie: {owner}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let reply = server.request(ask).await;
        assert!(reply.starts_with("HTTP/1.1 403") && reply.len() < 1500, "{origin:?}: {}", &reply[..12]);
    }
    let link = server.settings("GET /api/backup", "", owner).await;
    assert_eq!(link.0, 405);

    assert_eq!(server.settings(SAVE, "", owner).await.0, 200);
    assert_eq!(server.post("/api/sign-out", "", &format!("Cookie: {owner}\r\n")).await[9..12], *"204");
    assert_eq!(server.settings(SAVE, "", owner).await.0, 401, "after signing out");
    assert_eq!(files(&server.data), before);
}

#[tokio::test]
async fn what_the_owner_saves_is_kept_nowhere_else_and_can_be_brought_back() {
    let team = people::Team::with_settings().await;
    let server = &team.server;
    let (mut socket, head) = begin(server, &team.owner).await;
    for line in [
        "HTTP/1.1 200 ",
        "cache-control: no-store\r\n",
        "x-content-type-options: nosniff\r\n",
        "content-type: application/x-tar\r\n",
        "content-disposition: attachment; filename=\"cqusdr-settings-20",
        "x-left-out: 0\r\n",
    ] {
        assert!(head.contains(line), "{line}: {head}");
    }
    let length = head.split("content-length: ").nth(1).and_then(|l| l.lines().next()).expect("a length");
    let mut bytes = vec![0; length.parse().expect("a number")];
    socket.read_exact(&mut bytes).await.expect("all of it");

    let away = tempfile::tempdir().expect("a folder");
    let (file, new) = (away.path().join("saved.tar"), away.path().join("new"));
    std::fs::write(&file, bytes).expect("written");
    restore(&file, &new, false).expect("restored");
    for name in ["config.toml", "owner-key", "people.json", "map/7-38-47.bin"] {
        let read = |dir: &Path| std::fs::read(dir.join(name)).expect(name);
        assert_eq!(read(&server.data), read(&new), "{name}");
    }
    for name in ["owner-sessions", "gallery", "heard"] {
        assert!(server.data.join(name).exists() && !new.join(name).exists(), "{name}");
    }
}

#[tokio::test]
async fn one_is_saved_at_a_time_and_nothing_stays_when_the_browser_goes_away() {
    let team = people::Team::with_settings().await;
    let server = &team.server;
    // More than the system holds for a connection.
    std::fs::write(server.data.join("map/7-1-1.bin"), vec![7; 40 << 20]).expect("written");
    let before = files(&server.data);
    let (socket, head) = begin(server, &team.owner).await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(files(&server.data), before, "it has no name even while it is sent");
    for _ in 0..3 {
        let (status, why) = server.settings(SAVE, "", &team.owner).await;
        assert_eq!((status, why.as_str()), (429, "A copy is being saved already. Try again in a moment."));
    }
    // Everyone else goes on.
    assert_eq!(server.health().await["ok"], true);
    drop(socket);
    let until = Instant::now() + Duration::from_secs(10);
    while begin(server, &team.owner).await.1.starts_with("HTTP/1.1 429") {
        assert!(Instant::now() < until, "its turn never ends");
        sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(files(&server.data), before);
}

#[tokio::test]
async fn only_the_owner_reads_which_version_this_is() {
    let team = people::Team::start().await;
    let server = &team.server;
    for (cookie, want) in [("", 401), (team.helper.as_str(), 403), (team.co_owner.as_str(), 200), (&team.owner, 200)] {
        for path in ["GET /api/overview", "GET /api/changes"] {
            let (status, text) = server.settings(path, "", cookie).await;
            assert_eq!(status, want, "{path}: {text}");
            let version = format!(r#""version":"{}""#, env!("CARGO_PKG_VERSION"));
            assert_eq!(text.contains(&version), want == 200, "{path}");
        }
    }
}
