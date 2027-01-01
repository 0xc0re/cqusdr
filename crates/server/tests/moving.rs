//! The real program from the outside: its first start without a radio, and moving a
//! station to another computer. Radios are made up and need no hardware.

mod seen;

use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

fn cqusdr(args: &[&str], data: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cqusdr"));
    // No programs for radios, whatever this machine has.
    command.args(args).arg("--data").arg(data).env("PATH", "/nowhere");
    command
}

struct Server {
    child: Child,
    at: String,
    cookie: String,
    log: Arc<Mutex<String>>,
}

impl Server {
    fn start(args: &[&str], data: &Path) -> Self {
        let mut child = cqusdr(args, data)
            .args(["--listen", "127.0.0.1:0", "--history-gb", "0.05"])
            .stderr(Stdio::piped())
            .spawn()
            .expect("the server starts");
        let mut lines = BufReader::new(child.stderr.take().expect("its log")).lines().map_while(Result::ok);
        let log = Arc::new(Mutex::new(String::new()));
        let kept = log.clone();
        let keep = move |line: &str| *kept.lock().expect("lock") += &format!("{line}\n");
        let found = lines.by_ref().find_map(|line| {
            keep(&line);
            Some(line.split_once("listening on http://")?.1.trim().to_owned())
        });
        thread::spawn(move || lines.for_each(|line| keep(&line)));
        let at = found.unwrap_or_else(|| panic!("it should listen: {}", log.lock().expect("lock")));
        Self { child, at, cookie: String::new(), log }
    }

    fn sign_in(&mut self, key: &str) {
        let (status, head, _) = self.raw("POST", "/api/sign-in", &json!({ "key": key }).to_string());
        assert_eq!(status, 204);
        let cookie = head.lines().find_map(|l| l.strip_prefix("set-cookie: ")).expect("a cookie");
        self.cookie = cookie.split(';').next().unwrap_or_default().into();
    }

    fn raw(&self, method: &str, path: &str, body: &str) -> (u16, String, String) {
        let mut socket = TcpStream::connect(&self.at).expect("connects");
        socket.set_read_timeout(Some(Duration::from_secs(20))).expect("set");
        write!(
            socket,
            "{method} {path} HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nCookie: {1}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {2}\r\n\r\n{body}",
            self.at,
            self.cookie,
            body.len()
        )
        .expect("sent");
        let mut answer = String::new();
        socket.read_to_string(&mut answer).expect("an answer");
        let (sent, (head, body)) = (body, answer.split_once("\r\n\r\n").expect("a head"));
        let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).expect("a status");
        seen::request(&format!("{method} {path}"), sent, status, body);
        (status, head.into(), body.into())
    }

    fn ask(&self, method: &str, path: &str, body: &str) -> Value {
        let (status, _, body) = self.raw(method, path, body);
        assert_eq!(status, 200, "{method} {path}: {body}");
        serde_json::from_str(&body).expect("JSON")
    }

    fn works_within(&self, seconds: u64) -> bool {
        let until = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < until {
            if self.raw("GET", "/healthz", "").0 == 200 {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The commands it got, by number.
type Told = Arc<Mutex<Vec<(u8, u32)>>>;

/// An rtl_tcp that sends silence at the rate it is told.
fn made_up_stick() -> (u16, Told) {
    let commands = Told::default();
    let keep = commands.clone();
    let socket = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = socket.local_addr().expect("an address").port();
    thread::spawn(move || {
        for client in socket.incoming().map_while(Result::ok) {
            let rate = Arc::new(Mutex::new(2_400_000u32));
            let (mut orders, told) = (client.try_clone().expect("a copy"), rate.clone());
            let keep = keep.clone();
            thread::spawn(move || {
                let mut order = [0; 5];
                while orders.read_exact(&mut order).is_ok() {
                    let value = u32::from_be_bytes([order[1], order[2], order[3], order[4]]);
                    keep.lock().expect("lock").push((order[0], value));
                    if order[0] == 2 {
                        *told.lock().expect("lock") = value;
                    }
                }
            });
            thread::spawn(move || {
                let mut client = client;
                let mut good = client.write_all(b"RTL0\0\0\0\x05\0\0\0\x1d").is_ok();
                while good {
                    thread::sleep(Duration::from_millis(10));
                    let rate = *rate.lock().expect("lock") as usize;
                    good = client.write_all(&vec![127; rate / 100 * 2]).is_ok();
                }
            });
        }
    });
    (port, commands)
}

fn key(data: &Path) -> String {
    fs::read_to_string(data.join("owner-key")).expect("a key").trim().into()
}

#[test]
fn the_first_start_needs_no_radio_and_leads_to_the_settings() {
    let data = tempfile::tempdir().expect("a folder");
    let mut server = Server::start(&[], data.path());
    // The page is there, and says that nothing works.
    assert_eq!(server.raw("GET", "/", "").0, 200);
    let (status, _, health) = server.raw("GET", "/healthz", "");
    assert_eq!(status, 503);
    assert!(health.contains("not working"), "{health}");
    thread::sleep(Duration::from_millis(200));
    let log = server.log.lock().expect("lock").clone();
    assert!(log.contains("no radio works yet") && log.contains("owner-key"), "{log}");

    // The owner adds a stick and switches it on in place of the radio that isn't there.
    server.sign_in(&key(data.path()));
    let mut now = server.ask("GET", "/api/radios", "");
    assert_eq!(now["running"][0]["not_set_up"], json!(true), "so the page leads to finding one");
    let radio = &mut now["radios"]["radios"][0];
    radio["kind"] = json!("rtl_sdr");
    radio.as_object_mut().expect("a radio").remove("antenna");
    radio["runs"] = json!({ "where": "there", "program": "rtl_tcp", "host": "127.0.0.1", "port": made_up_stick().0 });
    radio["rest"] = json!([]);
    radio["bands"] = json!([{ "id": "2m", "name": "2 m", "low_hz": 144e6, "high_hz": 146e6, "center_hz": 145e6,
        "rate": 2_400_000, "owner_only": false, "segments": [], "background": [], "recorders": [] }]);
    let body = json!({ "revision": now["revision"], "radios": now["radios"] }).to_string();
    server.ask("PUT", "/api/radios", &body);
    assert!(server.works_within(30), "it works without a new start: {}", server.log.lock().expect("lock"));
}

#[test]
fn a_stick_goes_below_24_mhz_and_back_when_its_owner_says_how() {
    let data = tempfile::tempdir().expect("a folder");
    let mut server = Server::start(&[], data.path());
    server.sign_in(&key(data.path()));
    let (port, told) = made_up_stick();
    let band = |hz: f64| {
        json!([{ "id": "one", "name": "One", "low_hz": hz - 1e5, "high_hz": hz + 1e5, "center_hz": hz, "rate": 1_024_000,
            "owner_only": false, "segments": [], "background": [], "recorders": [] }])
    };
    let change = |hz: f64, more: Value| {
        let mut now = server.ask("GET", "/api/radios", "");
        let radio = now["radios"]["radios"][0].as_object_mut().expect("a radio");
        for gone in ["antenna", "stick", "bias_tee"] {
            radio.remove(gone);
        }
        let runs = json!({ "where": "there", "program": "rtl_tcp", "host": "127.0.0.1", "port": port });
        radio.extend(
            [("kind", json!("rtl_sdr")), ("rest", json!([])), ("bands", band(hz)), ("runs", runs)]
                .map(|(name, value)| (name.to_owned(), value)),
        );
        radio.extend(more.as_object().expect("fields").clone());
        let body = json!({ "revision": now["revision"], "radios": now["radios"] }).to_string();
        server.raw("PUT", "/api/radios", &body)
    };
    // The last frequency it was told, and whether past the tuner.
    let is_at = |real: f64, hz: u32, direct: u32| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let all = told.lock().expect("lock").clone();
            let last = |number| all.iter().rev().find(|(n, _)| *n == number).map(|(_, value)| *value);
            if last(1) == Some(hz) && last(9).unwrap_or(0) == direct {
                break;
            }
            assert!(Instant::now() < until, "{hz} {direct}: {all:?}");
            thread::sleep(Duration::from_millis(50));
        }
        // The station is there only once its samples are, and calls it by its real frequency.
        while server.ask("GET", "/api/radios", "")["running"][0]["center_hz"] != json!(real) {
            assert!(Instant::now() < until, "it never gets to {real}");
            thread::sleep(Duration::from_millis(50));
        }
    };

    assert_eq!(change(146e6, json!({})).0, 200);
    is_at(146e6, 146_000_000, 0);
    assert!(told.lock().expect("lock").iter().all(|(n, _)| ![9, 14].contains(n)), "a usual stick hears nothing new");
    let (status, _, why) = change(7.1e6, json!({}));
    assert!(status == 422 && why.contains("Below 24 MHz"), "{status} {why}");
    for bad in [json!({ "stick": "v5" }), json!({ "stick": { "upconverter": 1e300 } }), json!({ "bias_tee": 1 })] {
        let (status, ..) = change(7.1e6, bad.clone());
        assert!((400..500).contains(&status), "{bad}: {status}");
    }
    assert_eq!(change(7.1e6, json!({ "stick": "direct" })).0, 200);
    is_at(7.1e6, 7_100_000, 2);
    assert_eq!(change(146e6, json!({ "stick": "direct" })).0, 200);
    is_at(146e6, 146_000_000, 0);
    assert_eq!(change(7.1e6, json!({ "stick": { "upconverter": 125e6 }, "bias_tee": true })).0, 200);
    is_at(7.1e6, 132_100_000, 0);
    assert!(server.works_within(20));
    assert!(told.lock().expect("lock").contains(&(14, 1)));
}

#[test]
fn a_radio_that_is_plugged_in_later_is_found() {
    let data = tempfile::tempdir().expect("a folder");
    // A port where nothing is yet.
    let port = TcpListener::bind("127.0.0.1:0").and_then(|s| s.local_addr()).expect("a port").port();
    let server = Server::start(&["--radio", &format!("rtl_tcp:127.0.0.1:{port}")], data.path());
    assert_eq!(server.raw("GET", "/healthz", "").0, 503);
    let socket = TcpListener::bind(("127.0.0.1", port)).expect("still free");
    thread::spawn(move || {
        let (mut client, _) = socket.accept().expect("it comes");
        let mut good = client.write_all(b"RTL0\0\0\0\x05\0\0\0\x1d").is_ok();
        while good {
            thread::sleep(Duration::from_millis(10));
            good = client.write_all(&[127; 48_000]).is_ok();
        }
    });
    assert!(server.works_within(30), "{}", server.log.lock().expect("lock"));
}

#[test]
fn a_speech_server_from_the_command_line_is_used_once_it_answers() {
    let data = tempfile::tempdir().expect("a folder");
    let port = TcpListener::bind("127.0.0.1:0").and_then(|s| s.local_addr()).expect("a port").port();
    let name = format!("localhost:{port}");
    let mut server = Server::start(&["--speech", &name], data.path());
    server.sign_in(&key(data.path()));
    let now = |server: &Server| {
        let all = server.ask("GET", "/api/options", "");
        (all["speech_given"].clone(), all["captions"].clone(), all["options"]["speech"].clone())
    };
    // Nobody is told that something is missing.
    assert_eq!(now(&server), (json!(name), Value::Null, Value::Null));
    let _socket = TcpListener::bind(("127.0.0.1", port)).expect("still free");
    let until = Instant::now() + Duration::from_secs(10);
    while now(&server).1 != json!(true) {
        assert!(Instant::now() < until, "nobody noticed");
        thread::sleep(Duration::from_millis(100));
    }
    // The page can't send anything elsewhere.
    let change = json!({ "set": "speech", "was": null, "now": "127.0.0.1:1" }).to_string();
    server.ask("PUT", "/api/options", &change);
    assert_eq!(now(&server), (json!(name), json!(true), json!("127.0.0.1:1")));
    let log = server.log.lock().expect("lock").clone();
    assert!(!log.contains("caption") && !log.contains("speech"), "{log}");

    let output = cqusdr(&["--speech", "203.0.113.9:8178"], data.path()).output().expect("runs");
    assert!(!output.status.success() && said(&output).contains("private"), "{}", said(&output));
}

#[test]
fn a_recording_that_is_not_there_is_told_at_once() {
    let data = tempfile::tempdir().expect("a folder");
    let output = cqusdr(&["--file", "/nowhere/80m-3750kHz-500k.cs16"], data.path()).output().expect("runs");
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!output.status.success() && said.contains("nothing can be played"), "{said}");
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_station_moves_to_another_computer() {
    let folder = tempfile::tempdir().expect("a folder");
    let (old, new) = (folder.path().join("old"), folder.path().join("new"));
    let recording = folder.path().join("80m-3750kHz-500k.cs16");
    fs::write(&recording, vec![0; 4 * 500_000]).expect("written");
    let play = ["--file", recording.to_str().expect("a name")];

    let mut first = Server::start(&play, &old);
    first.sign_in(&key(&old));
    let mut station = first.ask("GET", "/api/station", "")["station"].clone();
    station["call"] = json!("K1ABC");
    station["grid"] = json!("FN42");
    first.ask("PUT", "/api/station", &station.to_string());
    let (status, _, why) = first.raw("PUT", "/api/station/secrets", r#"{"mqtt_password":"a secret"}"#);
    assert_eq!(status, 200, "{why}");
    let mut radios = first.ask("GET", "/api/radios", "");
    radios["radios"]["radios"][0]["name"] = json!("Upstairs");
    let body = json!({ "revision": radios["revision"], "radios": radios["radios"] }).to_string();
    let radios = first.ask("PUT", "/api/radios", &body)["radios"].clone();
    let station = first.ask("GET", "/api/station", "")["station"].clone();

    // While it runs. A second server in its folder would undo its work, so that is refused.
    let file = folder.path().join("station.tar");
    let name = file.to_str().expect("a name");
    let done = cqusdr(&["--backup", name], &old).output().expect("runs");
    assert!(done.status.success(), "{}", said(&done));
    assert_eq!(fs::metadata(&file).expect("there").permissions().mode() & 0o777, 0o600);
    assert!(!cqusdr(&["--backup", name], &old).output().expect("runs").status.success(), "it is there already");
    for args in [&["--restore", name, "--overwrite"][..], &play[..]] {
        let done = cqusdr(args, &old).args(["--listen", "127.0.0.1:0"]).output().expect("runs");
        assert!(!done.status.success() && said(&done).contains("stop it first"), "{}", said(&done));
    }
    let owner = key(&old);
    drop(first);
    fs::remove_dir_all(&old).expect("the old computer is gone");

    let done = cqusdr(&["--restore", name], &new).output().expect("runs");
    assert!(done.status.success(), "{}", said(&done));
    assert!(!cqusdr(&["--restore", name], &new).output().expect("runs").status.success(), "there are settings now");
    let mut second = Server::start(&play, &new);
    second.sign_in(&owner);
    assert_eq!(second.ask("GET", "/api/radios", "")["radios"], radios);
    let there = second.ask("GET", "/api/station", "");
    assert_eq!((&there["station"], &there["secrets"]["mqtt_password"]), (&station, &json!(true)));

    // The same from the settings page.
    let (status, head, saved) = second.raw("POST", "/api/backup", "");
    assert!(status == 200 && head.contains("attachment; filename=\"cqusdr-settings-"), "{status}: {head}");
    let (page, fourth) = (folder.path().join("page.tar"), folder.path().join("fourth"));
    fs::write(&page, saved).expect("written");
    let done = cqusdr(&["--restore", page.to_str().expect("a name")], &fourth).output().expect("runs");
    assert!(done.status.success(), "{}", said(&done));
    let there = |dir: &Path| {
        let all = fs::read_dir(dir).expect("reads").map(|e| e.expect("reads").path()).filter(|p| p.is_file());
        let named = all.map(|p| (p.file_name().expect("a name").to_owned(), fs::read(&p).expect("reads")));
        named.filter(|(n, _)| n != "owner-sessions" && n != "in-use").collect::<std::collections::BTreeMap<_, _>>()
    };
    assert_eq!(there(&new).keys().collect::<Vec<_>>(), there(&fourth).keys().collect::<Vec<_>>());
    assert!(there(&new) == there(&fourth), "a file is another one");
    let log = second.log.lock().expect("lock").clone();
    assert!(!log.contains(&owner) && !log.contains("a secret"), "a key is in the log");
    let mut again = Server::start(&play, &fourth);
    again.sign_in(&owner);
    assert_eq!(again.ask("GET", "/api/radios", "")["radios"], radios);

    // The same through a pipe, as from a container.
    let output = cqusdr(&["--backup", "-"], &new).stdout(Stdio::piped()).output().expect("runs");
    let third = folder.path().join("third");
    let mut child = cqusdr(&["--restore", "-"], &third).stdin(Stdio::piped()).spawn().expect("runs");
    child.stdin.take().expect("a pipe").write_all(&output.stdout).expect("written");
    assert!(child.wait().expect("ends").success());
    assert_eq!(key(&third), owner);
}

#[test]
fn a_station_that_was_only_half_brought_back_does_not_start() {
    let data = tempfile::tempdir().expect("a folder");
    fs::write(data.path().join("restore-unfinished"), "/there/before-restore-1").expect("written");
    // Reading a file that is missing ends it, should it get that far.
    let done = cqusdr(&["--import-openwebrx", "/nowhere/settings.json"], data.path()).output().expect("runs");
    assert!(!done.status.success() && said(&done).contains("/there/before-restore-1"), "{}", said(&done));
    assert!(!data.path().join("config.toml").exists(), "it made a new station");
}

#[test]
fn a_new_key_ends_all_sessions_of_a_running_server() {
    let data = tempfile::tempdir().expect("a folder");
    let mut server = Server::start(&["--radio", "settings"], data.path());
    server.sign_in(&key(data.path()));
    assert_eq!(server.raw("GET", "/api/station", "").0, 200);
    assert!(cqusdr(&["--new-owner-key"], data.path()).output().expect("runs").status.success());
    // Nobody signs in meanwhile, which would make it look as well.
    let until = Instant::now() + Duration::from_secs(30);
    while server.raw("GET", "/api/station", "").0 == 200 {
        assert!(Instant::now() < until, "the old session still works");
        thread::sleep(Duration::from_millis(500));
    }
}

#[test]
fn it_knows_its_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_cqusdr")).arg("--version").output().expect("runs");
    let said = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    assert_eq!(said.split(" (").next(), Some(concat!("cqusdr ", env!("CARGO_PKG_VERSION"))), "{said}");
    assert!(said.contains("built 20") && said.lines().count() == 1, "{said}");
}

#[test]
fn it_keeps_the_settings_of_the_version_before() {
    let data = tempfile::tempdir().expect("a folder");
    drop(Server::start(&["--radio", "settings"], data.path()));
    let version = data.path().join("version");
    assert_eq!(fs::read_to_string(&version).expect("there").trim(), env!("CARGO_PKG_VERSION"));
    assert!(!data.path().join("before-updates").exists(), "nothing was there before");

    fs::write(&version, "0.0.9\n").expect("written");
    drop(Server::start(&["--radio", "settings"], data.path()));
    let kept = fs::read_dir(data.path().join("before-updates")).expect("there").flatten().map(|e| e.path());
    let kept: Vec<_> = kept.collect();
    assert!(kept.len() == 1 && kept[0].to_string_lossy().contains("/0.0.9-"), "{kept:?}");

    // A newer one was here, with settings this one can't read. The way back it tells works.
    fs::write(&version, "99.0.0\n").expect("written");
    let config = data.path().join("config.toml");
    fs::write(&config, format!("newer = 1\n{}", fs::read_to_string(&config).expect("there"))).expect("written");
    let done = cqusdr(&["--radio", "settings"], data.path()).output().expect("runs");
    let log = said(&done);
    assert!(!done.status.success() && log.contains("version 99.0.0 wrote the settings"), "{log}");
    let command = log.split_once("as the user it runs as:\n").expect("a way back").1.trim();
    let command = command.strip_prefix(env!("CARGO_BIN_EXE_cqusdr")).unwrap_or_else(|| panic!("not this: {command}"));
    let words: Vec<_> = command.split_whitespace().collect();
    let back = Command::new(env!("CARGO_BIN_EXE_cqusdr")).args(words).output().expect("runs");
    assert!(back.status.success(), "{}", said(&back));
    drop(Server::start(&["--radio", "settings"], data.path()));
}
