//! The real server with made-up programs in its `PATH`: it starts a radio's
//! program, keeps it running, finds radios and reads repeater lists.
//!
//! The `PATH` has nothing else in it, so no real radio can be touched.

mod seen;

use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const RADIOS: &str = r#"
[[radios]]
id = "main"
name = "Made up"
kind = "sdrplay"
on = true
rest = [[{ sun = "rise", offset = -30 }, "forty"], [{ sun = "set" }, "forty"]]

[radios.runs]
where = "here"
program = "soapy_connector"
serial = "ONE"

[[radios.bands]]
id = "forty"
name = "40 m"
low_hz = 7050000.0
high_hz = 7250000.0
center_hz = 7150000.0
rate = 250000
"#;

const LISTING: &str = r#"#!/bin/sh
echo "$1" >> "$(dirname "$0")/looked"
case "$1" in
    *sdrplay) printf 'Found device 0\n  driver = sdrplay\n  label = SDRplay Dev0 RSP1A ONE\n  serial = ONE\n' ;;
    *hackrf) printf 'Found device 0\n  device = HackRF One\n  driver = hackrf\n  serial = 0077\n' ;;
    *lime) exit 3 ;;
    *) echo "No devices found! $1" ;;
esac
"#;

struct Server {
    child: Child,
    at: String,
    folder: tempfile::TempDir,
    cookie: String,
}

/// Where a program of this machine is, to be the only one the server sees.
fn real(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|folder| folder.join(name)).find(|p| p.is_file())
}

fn install(folder: &Path, name: &str, content: &str) {
    let path = folder.join(name);
    fs::write(&path, content).expect("written");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("made to run");
}

/// A folder with settings and programs. `None`, saying so, on a machine that can't run them.
fn prepared(radios: &str, connector: &str) -> Option<tempfile::TempDir> {
    let folder = tempfile::tempdir().expect("a folder");
    let (bin, data) = (folder.path().join("bin"), folder.path().join("data"));
    fs::create_dir_all(&bin).expect("a folder");
    fs::create_dir_all(&data).expect("a folder");
    for name in ["python3", "env", "sh", "dirname", "setpriv"] {
        let Some(path) = real(name) else {
            println!("skipped: {name} is not installed");
            return None;
        };
        symlink(path, bin.join(name)).expect("a link");
    }
    install(&bin, "soapy_connector", connector);
    install(&bin, "SoapySDRUtil", LISTING);
    fs::write(data.join("radios.toml"), radios).expect("written");
    Some(folder)
}

fn server(folder: &Path, listen: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cqusdr"));
    command.args(["--radio", "settings", "--listen", listen, "--history-gb", "0.05", "--data"]);
    command.arg(folder.join("data")).env("PATH", folder.join("bin")).env("CQ_SECRET", "for the server alone");
    command
}

impl Server {
    /// `None`, saying so, on a machine that can't run the stand-in.
    fn start() -> Option<Self> {
        Self::start_with(RADIOS)
    }

    fn start_with(radios: &str) -> Option<Self> {
        let folder = prepared(radios, include_str!("stand-in-connector.py"))?;
        let data = folder.path().join("data");
        let mut child = server(folder.path(), "127.0.0.1:0").stderr(Stdio::piped()).spawn().expect("the server starts");
        let mut lines = BufReader::new(child.stderr.take().expect("its log")).lines();
        let at = lines.by_ref().map_while(Result::ok).find_map(|line| Some(line.split_once("http://")?.1.to_owned()));
        // It would stop if nobody read on.
        thread::spawn(move || lines.map_while(Result::ok).for_each(drop));
        let at = at.expect("it listens").trim().to_owned();
        let mut server = Self { child, at, folder, cookie: String::new() };
        let key = fs::read_to_string(data.join("owner-key")).expect("a key");
        let (status, head, _) = server.raw("POST", "/api/sign-in", &json!({ "key": key.trim() }).to_string());
        assert_eq!(status, 204);
        let cookie = head.lines().find_map(|l| l.strip_prefix("set-cookie: ")).expect("a cookie");
        server.cookie = cookie.split(';').next().unwrap_or_default().into();
        Some(server)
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

    fn program(&self) -> Value {
        self.ask("GET", "/api/radios/program", "")["main"].clone()
    }

    /// Number and arguments of each start of the stand-in.
    fn started(&self) -> Vec<(String, String)> {
        let text = fs::read_to_string(self.folder.path().join("bin/started")).unwrap_or_default();
        text.lines().filter_map(|l| l.split_once(' ')).map(|(a, b)| (a.into(), b.into())).collect()
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < until, "waited for {what}: {}", self.program());
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn hears(&self) -> bool {
        self.raw("GET", "/healthz", "").0 == 200
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn runs(pid: &str) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z"))
}

fn kill(pid: &str, signal: &str) {
    assert!(Command::new("sh").args(["-c", &format!("kill -{signal} {pid}")]).status().expect("a shell").success());
}

#[test]
fn starts_a_radios_program_and_keeps_it_running() {
    let Some(mut server) = Server::start() else { return };
    assert!(server.hears());
    let first = server.started().remove(0);
    assert!(first.1.starts_with("--device driver=sdrplay,serial=ONE --port "), "{}", first.1);
    let seen = server.program();
    assert_eq!(
        (&seen["program"], &seen["starts"], &seen["trouble"]),
        (&json!("soapy_connector"), &json!(1), &json!(null))
    );
    server.until("its words", || server.program()["log"].to_string().contains("<b>made up</b>"));

    // Nothing of the server's own environment, but for the ways to its parts. Python adds LC_CTYPE, a shell the rest.
    let given = fs::read_to_string(server.folder.path().join("bin/given")).expect("its environment");
    let known = ["PATH", "HOME", "LD_LIBRARY_PATH", "SOAPY_SDR_PLUGIN_PATH", "SOAPY_SDR_ROOT", "DOCKER_HOST"];
    let added = ["LC_CTYPE", "PWD", "OLDPWD", "SHLVL", "_"];
    let odd: Vec<_> = given.lines().filter(|name| !known.contains(name) && !added.contains(name)).collect();
    assert!(given.contains("PATH") && odd.is_empty(), "it was given {odd:?}");

    // It crashes: started again, and listeners hear on.
    kill(&first.0, "KILL");
    server.until("a second start", || server.started().len() == 2);
    server.until("samples", || server.hears());
    let log = server.program()["log"].to_string();
    assert!(log.contains("ended with signal: 9") && log.contains("Trying again in 1 s"), "{log}");

    // The owner picks another radio of the same kind: at once, on the same ports.
    let mut now = server.ask("GET", "/api/radios", "");
    now["radios"]["radios"][0]["runs"]["serial"] = json!("TWO");
    let change = json!({ "revision": now["revision"], "radios": now["radios"] }).to_string();
    server.ask("PUT", "/api/radios", &change);
    server.until("a third start", || server.started().len() == 3);
    server.until("samples", || server.hears());
    let (second, third) = (server.started().remove(1), server.started().remove(2));
    assert_eq!(third.1.replace("TWO", "ONE").split(" --frequency").next(), second.1.split(" --frequency").next());
    assert!(!runs(&second.0), "the one before let go first");
    // Something that is no serial number gets nowhere near a program.
    now = server.ask("GET", "/api/radios", "");
    now["radios"]["radios"][0]["runs"]["serial"] = json!("x,driver=remote");
    let change = json!({ "revision": now["revision"], "radios": now["radios"] }).to_string();
    assert_eq!(server.raw("PUT", "/api/radios", &change).0, 422);

    server.ask("POST", "/api/radios/program", r#"{"restart": "main"}"#);
    server.until("a fourth start", || server.started().len() == 4);
    assert_eq!(server.raw("POST", "/api/radios/program", r#"{"restart": "other"}"#).0, 404);

    // Not even a server that is killed leaves the radio taken.
    let last = server.started().remove(3);
    server.until("samples", || server.hears());
    assert!(runs(&last.0));
    server.child.kill().expect("killed");
    server.child.wait().expect("gone");
    let until = Instant::now() + Duration::from_secs(5);
    while runs(&last.0) {
        assert!(Instant::now() < until, "the program outlived its server");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn two_radios_have_a_program_each_and_do_not_disturb_one_another() {
    let second = RADIOS.replace("\"main\"", "\"spare\"").replace("ONE", "TWO").replace("\"forty\"", "\"forty-two\"");
    let Some(mut server) = Server::start_with(&format!("{RADIOS}{second}")) else { return };
    let health = |n: usize| -> Value {
        serde_json::from_str::<Value>(&server.raw("GET", "/healthz", "").2).expect("JSON")["radios"][n].clone()
    };
    let of = |serial: &str| -> Vec<String> {
        server.started().into_iter().filter(|(_, args)| args.contains(serial)).map(|(pid, _)| pid).collect()
    };
    let change = |what: &dyn Fn(&mut Value)| {
        let mut now = server.ask("GET", "/api/radios", "");
        what(&mut now["radios"]["radios"][1]);
        let body = json!({ "revision": now["revision"], "radios": now["radios"] }).to_string();
        server.ask("PUT", "/api/radios", &body);
    };
    server.until("both", || health(0)["trouble"].is_null() && health(1)["trouble"].is_null());
    let (first, epoch) = (of("ONE").remove(0), health(0)["epoch"].clone());

    kill(&of("TWO")[0], "KILL");
    server.until("another start", || of("TWO").len() == 2 && health(1)["trouble"].is_null());
    assert_eq!(server.ask("GET", "/api/radios/program", "")["spare"]["starts"], 2);

    change(&|radio| radio["on"] = json!(false));
    server.until("its end", || !runs(&of("TWO")[1]));
    assert!(server.ask("GET", "/api/radios/program", "")["spare"].is_null());
    change(&|radio| radio["on"] = json!(true));
    server.until("a third start", || of("TWO").len() == 3 && health(1)["trouble"].is_null());

    // Another program for it, which isn't there: the old one lets go, and that is said.
    change(&|radio| {
        radio["kind"] = json!("other");
        radio["runs"] = json!({ "where": "there", "program": "soapy_connector", "host": "127.0.0.1", "port": 9 });
    });
    server.until("its end", || !runs(&of("TWO")[2]));
    server.until("trouble", || !health(1)["trouble"].is_null());

    assert!(server.hears() && runs(&first) && of("ONE").len() == 1);
    assert_eq!(health(0)["epoch"], epoch, "the first never noticed");
    assert_eq!(health(0)["skipped_samples"], 0);
    // Both end with the server.
    change(&|radio| {
        radio["runs"] = json!({ "where": "here", "program": "soapy_connector", "driver": "x", "serial": "TWO" })
    });
    server.until("a fourth start", || of("TWO").len() == 4);
    let last = of("TWO").remove(3);
    kill(&server.child.id().to_string(), "TERM");
    assert!(server.child.wait().expect("stops").success());
    assert!(!runs(&first) && !runs(&last));
}

#[test]
fn ends_the_program_when_it_is_stopped() {
    let Some(mut server) = Server::start() else { return };
    let pid = server.started().remove(0).0;
    kill(&server.child.id().to_string(), "TERM");
    assert!(server.child.wait().expect("stops").success());
    assert!(!runs(&pid));
}

/// Sends nothing, and says when it was told to end.
const POLITE: &str = r#"#!/usr/bin/env python3
import pathlib, signal, sys
here = pathlib.Path(__file__).parent
def end(*_):
    (here / "ended").write_text("told")
    sys.exit()
signal.signal(signal.SIGTERM, end)
(here / "started").write_text("yes")
while True:
    signal.pause()
"#;

#[test]
fn a_program_is_told_to_end_also_when_the_server_never_got_to_listen() {
    let Some(folder) = prepared(RADIOS, POLITE) else { return };
    let (started, ended) = (folder.path().join("bin/started"), folder.path().join("bin/ended"));
    let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let at = taken.local_addr().expect("an address").to_string();
    assert!(!server(folder.path(), &at).status().expect("runs").success(), "somebody else has the port");
    assert!(started.exists() && ended.exists());

    // Stopped while it still waits for the radio.
    fs::remove_file(&started).expect("there");
    fs::remove_file(&ended).expect("there");
    let mut child = server(folder.path(), "127.0.0.1:0").spawn().expect("the server starts");
    let until = Instant::now() + Duration::from_secs(20);
    while !started.exists() && Instant::now() < until {
        thread::sleep(Duration::from_millis(10));
    }
    kill(&child.id().to_string(), "TERM");
    assert!(child.wait().expect("stops").success());
    assert!(ended.exists());
}

#[test]
fn finds_radios_without_touching_the_one_in_use() {
    let Some(server) = Server::start() else { return };
    let look = |agreed: &str| {
        server.ask("POST", "/api/radios/find", agreed);
        server.until("the list", || server.ask("GET", "/api/radios/find", "")["running"] == false);
        server.ask("GET", "/api/radios/find", "")
    };
    let looked = || fs::read_to_string(server.folder.path().join("bin/looked")).unwrap_or_default();
    let list = look("{}");
    assert!(!looked().contains("sdrplay") && looked().contains("--find=driver=hackrf\n"), "{}", looked());
    assert_eq!(list["in_use"], json!([{ "id": "main", "name": "Made up" }]));
    assert_eq!(list["found"].as_array().map(Vec::len), Some(1));
    let found = &list["found"][0];
    assert_eq!((&found["name"], &found["serial"]), (&json!("HackRF One"), &json!("0077")));

    let list = look(r#"{"interrupt": ["main"]}"#);
    assert!(looked().contains("sdrplay"));
    let play = list["found"].as_array().and_then(|f| f.iter().find(|f| f["kind"] == "sdrplay")).expect("found");
    assert_eq!(play["there"], "Made up");

    // What was found can be added as it is.
    let mut now = server.ask("GET", "/api/radios", "");
    now["radios"]["radios"].as_array_mut().expect("a list").push(found["device"].clone());
    let change = json!({ "revision": now["revision"], "radios": now["radios"] }).to_string();
    let kept = server.ask("PUT", "/api/radios", &change);
    let new = &kept["radios"]["radios"][1];
    assert_eq!(
        (&new["on"], &new["runs"]["serial"], &new["runs"]["where"]),
        (&json!(false), &json!("0077"), &json!("here"))
    );
}

/// One test, because where the station is counts for the whole server.
#[test]
fn a_station_elsewhere_has_its_own_band_plan_sunrise_and_repeaters() {
    let Some(mut server) = Server::start() else { return };
    let before = server.ask("GET", "/api/radios", "");
    assert!(before["sun"].is_null() && before["dials"].to_string().contains(r#"["aprs",144390000.0]"#));
    assert_eq!(before["installed"], json!({ "soapy_connector": true, "rtl_connector": false, "rtl_tcp": false }));

    let mut station = server.ask("GET", "/api/station", "")["station"].clone();
    station["grid"] = json!("JO62");
    let kept = server.ask("PUT", "/api/station", &station.to_string());
    assert_eq!((&kept["region_guess"], &kept["station"]["region"]), (&json!("europe_africa"), &json!(null)));
    let after = server.ask("GET", "/api/radios", "");
    assert!(after["dials"].to_string().contains(r#"["aprs",144800000.0]"#));
    assert!(after["sun"]["rise"].is_u64() && after["sun"]["day"] == "usual", "{}", after["sun"]);
    assert_eq!(after["radios"]["radios"][0]["rest"][0], json!([{ "sun": "rise", "offset": -30 }, "forty"]));
    station["region"] = json!("asia_oceania");
    server.ask("PUT", "/api/station", &station.to_string());
    assert!(server.ask("GET", "/api/radios", "")["dials"].to_string().contains("145175000.0"));

    let list = "Call,Frequency,Lat,Long\nDB0XX,439.075,52.5,13.0\nDB0YY,145.6125,53.5,13.0\nx,none,,\n";
    let seen = server.ask("POST", "/api/bookmarks/repeaters", list);
    assert_eq!((&seen["left_out"], &seen["found"][1]["km"]), (&json!(1), &json!(111)));
    assert_eq!(server.ask("GET", "/api/bookmarks", ""), json!([]), "nothing is added before the owner says so");
    let add = json!({ "add": [{ "name": "DB0XX", "freq_hz": 439_075_000.0, "mode": "FM", "km": 0 }], "remove": [] });
    assert_eq!(server.ask("POST", "/api/bookmarks", &add.to_string())[0]["km"], 0);
    let add = json!({ "add": [{ "name": "DB0YY", "freq_hz": 145_612_500.0, "mode": "FM", "km": 111 }], "remove": [] });
    assert_eq!(server.ask("POST", "/api/bookmarks", &add.to_string())[1]["km"], 111);
    let owner = std::mem::take(&mut server.cookie);
    let seen = server.ask("GET", "/api/bookmarks", "");
    assert!(seen[0]["name"] == "DB0YY" && seen[1]["name"] == "DB0XX", "in no order that tells where we are: {seen}");
    assert!(!seen.to_string().contains("km"), "{seen}");
    server.cookie = owner;
    let remove = json!({ "remove": [seen[0]] }).to_string();
    assert_eq!(server.ask("POST", "/api/bookmarks", &remove).as_array().map(Vec::len), Some(1));
    assert_eq!(server.raw("POST", "/api/bookmarks/repeaters", "nonsense").0, 422);

    // All of it is the owner's.
    server.cookie = String::new();
    for (method, path) in [
        ("GET", "/api/radios/find"),
        ("POST", "/api/radios/find"),
        ("GET", "/api/radios/program"),
        ("POST", "/api/radios/program"),
        ("POST", "/api/bookmarks/repeaters"),
    ] {
        assert_eq!(server.raw(method, path, "{}").0, 401, "{method} {path}");
    }
}
