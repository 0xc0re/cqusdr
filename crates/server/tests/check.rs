//! `cqusdr --check` from the outside: the real program with made-up radios. The `PATH` has
//! nothing in it but what a test puts there, so no real radio can be touched.

mod seen;

use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::{Duration, Instant},
};

const RATE: u32 = 1_024_000;

/// Stands in for `rtl_tcp`: sends this byte at so many samples a second, and counts who connects.
fn stick(rate: u32, byte: u8) -> (SocketAddr, Arc<AtomicUsize>) {
    let listen = TcpListener::bind("127.0.0.1:0").expect("a port");
    let (at, seen) = (listen.local_addr().expect("bound"), Arc::new(AtomicUsize::new(0)));
    let count = seen.clone();
    thread::spawn(move || {
        for mut stream in listen.incoming().flatten() {
            count.fetch_add(1, SeqCst);
            thread::spawn(move || {
                let _ = stream.write_all(b"RTL0\0\0\0\x05\0\0\0\x1d");
                let (began, mut sent) = (Instant::now(), 0);
                loop {
                    let due = (began.elapsed().as_secs_f64() * f64::from(rate)) as usize;
                    if stream.write_all(&vec![byte; (due - sent) * 2]).is_err() {
                        break;
                    }
                    sent = due;
                    thread::sleep(Duration::from_millis(10));
                }
            });
        }
    });
    (at, seen)
}

/// One radio of the settings, on 2 m.
fn radio(id: &str, runs: &str) -> String {
    format!(
        "[[radios]]\nid = \"{id}\"\nname = \"The {id} one\"\nkind = \"rtl_sdr\"\non = true\n[radios.runs]\n{runs}\n\
         [[radios.bands]]\nid = \"{id}-2m\"\nname = \"2 m\"\nlow_hz = 145600000.0\nhigh_hz = 146400000.0\n\
         center_hz = 146000000.0\nrate = {RATE}\n"
    )
}

fn there(id: &str, at: SocketAddr) -> String {
    radio(id, &format!("where = \"there\"\nprogram = \"rtl_tcp\"\nhost = \"127.0.0.1\"\nport = {}", at.port()))
}

struct Checked {
    status: Option<i32>,
    lines: Vec<String>,
}

impl Checked {
    /// The one line that is about this.
    fn line(&self, what: &str) -> &str {
        let found: Vec<_> = self.lines.iter().filter(|l| l[9..].starts_with(&format!("{what}: "))).collect();
        assert_eq!(found.len(), 1, "{what} in {:#?}", self.lines);
        found[0]
    }

    fn is(&self, what: &str, state: &str, words: &str) {
        let line = self.line(what);
        assert!(line.starts_with(&format!("{state:<8} ")) && line.contains(words), "{state}, {words}: {line}");
    }

    fn has_wrong(&self) -> bool {
        self.lines.iter().any(|l| l.starts_with("wrong "))
    }
}

fn check(data: &Path, path: &Path, args: &[&str]) -> Checked {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cqusdr"));
    let run = command.arg("--check").args(args).arg("--data").arg(data).env("PATH", path).output().expect("it runs");
    let text = String::from_utf8(run.stdout).expect("text");
    let checked = Checked { status: run.status.code(), lines: text.lines().map(String::from).collect() };
    assert!(run.stderr.is_empty(), "{}", String::from_utf8_lossy(&run.stderr));
    for line in &checked.lines {
        let state = line.split_whitespace().next().unwrap_or_default();
        assert!(["ok", "missing", "wrong", "skipped"].contains(&state) && line.ends_with('.'), "{line}");
    }
    assert_eq!(checked.status, Some(i32::from(checked.has_wrong())), "{:#?}", checked.lines);
    checked
}

fn free_address() -> String {
    TcpListener::bind("127.0.0.1:0").expect("a port").local_addr().expect("bound").to_string()
}

fn install(folder: &Path, name: &str, content: &str) {
    let path = folder.join(name);
    fs::write(&path, content).expect("written");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("made to run");
}

/// Where a program of this machine is, to be the only one that is seen.
fn real(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|folder| folder.join(name)).find(|p| p.is_file())
}

/// `None`, saying so, on a machine that lacks one.
fn with_programs(folder: &Path, names: &[&str]) -> Option<()> {
    for name in names {
        let Some(path) = real(name) else {
            println!("skipped: {name} is not installed");
            return None;
        };
        symlink(path, folder.join(name)).expect("a link");
    }
    Some(())
}

fn station(radios: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a folder");
    fs::write(folder.path().join("radios.toml"), radios).expect("written");
    fs::write(folder.path().join("config.toml"), include_str!("../src/default-config.toml")).expect("written");
    folder
}

struct Server {
    child: Child,
    at: String,
    cookie: String,
}

impl Server {
    fn start(data: &Path, path: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cqusdr"))
            .args(["--listen", "127.0.0.1:0", "--history-gb", "0.05", "--data"])
            .arg(data)
            .env("PATH", path)
            .stderr(Stdio::piped())
            .spawn()
            .expect("the server starts");
        let mut lines = BufReader::new(child.stderr.take().expect("its log")).lines().map_while(Result::ok);
        let at = lines.find_map(|line| Some(line.split_once("listening on http://")?.1.trim().to_owned()));
        // It would stop if nobody read on.
        thread::spawn(move || lines.for_each(drop));
        let mut server = Self { child, at: at.expect("it listens"), cookie: String::new() };
        let key = fs::read_to_string(data.join("owner-key")).expect("a key");
        let (status, head, _) = server.raw("POST", "/api/sign-in", &json!({ "key": key.trim() }).to_string());
        assert_eq!(status, 204);
        let cookie = head.lines().find_map(|l| l.strip_prefix("set-cookie: ")).expect("a cookie");
        server.cookie = cookie.split(';').next().unwrap_or_default().into();
        server
    }

    fn raw(&self, method: &str, path: &str, body: &str) -> (u16, String, String) {
        let mut socket = TcpStream::connect(&self.at).expect("connects");
        socket.set_read_timeout(Some(Duration::from_secs(30))).expect("set");
        let (at, cookie, length) = (&self.at, &self.cookie, body.len());
        write!(
            socket,
            "{method} {path} HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nCookie: {cookie}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
        )
        .expect("sent");
        let mut answer = String::new();
        socket.read_to_string(&mut answer).expect("an answer");
        let (sent, (head, body)) = (body, answer.split_once("\r\n\r\n").expect("a head"));
        let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).expect("a status");
        seen::request(&format!("{method} {path}"), sent, status, body);
        (status, head.into(), body.into())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_new_station_is_not_wrong_and_nothing_is_written() {
    let folder = tempfile::tempdir().expect("a folder");
    let data = folder.path().join("data");
    let seen = check(&data, Path::new("/nowhere"), &["--listen", &free_address()]);
    seen.is("Data folder", "missing", "The server makes it");
    seen.is("Settings", "missing", "no config.toml yet");
    seen.is("Address", "ok", "is free");
    seen.is("Program jt9", "missing", "sudo apt install");
    seen.is("Program digital-voice", "missing", "no digital voice");
    assert!(seen.lines.iter().any(|l| l.starts_with("missing  Radio ") && l.contains("Not set up yet")));
    assert_eq!(seen.status, Some(0));
    assert!(!data.exists());
}

#[test]
fn radios_are_measured_and_what_is_off_is_wrong() {
    let ((good, _), (slow, _), (loud, _)) = (stick(RATE, 130), stick(RATE * 9 / 10, 130), stick(RATE, 255));
    // It connects and sends nothing but its greeting.
    let (silent, _) = stick(0, 0);
    let gone = free_address().parse().expect("one");
    let all = [("good", good), ("slow", slow), ("loud", loud), ("silent", silent), ("gone", gone)];
    let radios: String = all.into_iter().map(|(id, at)| there(id, at)).collect();
    let data = station(&radios);
    let seen = check(data.path(), Path::new("/nowhere"), &["--listen", &free_address()]);
    seen.is("Settings", "ok", "5 radios are in use");
    seen.is("Radio The good one", "ok", "where 1,024,000 are set");
    seen.is("Radio The slow one", "wrong", "more than 2 % off");
    seen.is("Radio The loud one", "wrong", "100.00 % of them were at full scale");
    seen.is("Radio The silent one", "wrong", "no samples for 3 seconds");
    seen.is("Radio The gone one", "wrong", "refused");
    assert_eq!(seen.status, Some(1));

    let data = station(&there("good", good));
    let seen = check(data.path(), Path::new("/nowhere"), &["--listen", &free_address()]);
    assert_eq!(seen.status, Some(0), "{:#?}", seen.lines);
    // The same way the server is told on the command line, before it has ever run.
    let new = tempfile::tempdir().expect("a folder");
    let at = format!("rtl_tcp:{good}");
    let seen = check(new.path(), Path::new("/nowhere"), &["--radio", &at, "--listen", &free_address()]);
    // It takes any rate it is set to for 1,024,000, and the first band of a stick has more.
    seen.is("Radio RTL-SDR", "wrong", "where 2,400,000 are set");
    assert!(fs::read_dir(new.path()).expect("reads").next().is_none(), "nothing is written");
}

#[test]
fn a_band_that_the_stick_cannot_reach_is_named() {
    let (at, _) = stick(RATE, 130);
    let on_40m = |more: &str| {
        let text = there("good", at).replace("on = true\n", &format!("on = true\n{more}")).replace("2 m", "40 m");
        text.replace("145600000", "7000000").replace("146400000", "7200000").replace("146000000", "7100000")
    };
    let look = |more: &str| check(station(&on_40m(more)).path(), Path::new("/nowhere"), &["--listen", &free_address()]);
    let usual = look("");
    usual.is("Settings", "wrong", "40 m: this stick covers 24 to 1766 MHz, and the center is 7.1 MHz");
    usual.is("Settings", "wrong", "“Below 24 MHz”");
    look("stick = \"direct\"\n").is("Radio The good one", "ok", "measured for");
    look("stick = { upconverter = 5.0 }\n").is("Settings", "wrong", "from 24 to 1700 MHz");
}

#[test]
fn a_radio_that_the_server_has_is_left_alone() {
    let (at, connections) = stick(RATE, 130);
    let data = station(&there("busy", at));
    let server = Server::start(data.path(), Path::new("/nowhere"));
    let until = Instant::now() + Duration::from_secs(20);
    while server.raw("GET", "/healthz", "").0 != 200 {
        assert!(Instant::now() < until, "it never works");
        thread::sleep(Duration::from_millis(50));
    }
    let before = connections.load(SeqCst);

    let seen = check(data.path(), Path::new("/nowhere"), &["--listen", &server.at]);
    seen.is("Address", "ok", "with 200");
    seen.is("Radio The busy one", "skipped", "It says: it works on 2 m, set to 1,024,000");
    // Whoever forgets where it listens doesn't disturb it either.
    let seen = check(data.path(), Path::new("/nowhere"), &["--listen", &free_address()]);
    seen.is("Address", "skipped", "--listen");
    seen.is("Radio The busy one", "skipped", "has it");
    // Nor does somebody with another folder, who can't have the address.
    let other = station(&there("other", at));
    let seen = check(other.path(), Path::new("/nowhere"), &["--listen", &server.at]);
    seen.is("Address", "wrong", "doesn't use");
    assert!(seen.lines.iter().all(|l| !l.starts_with("wrong    Radio")));

    let (status, _, body) = server.raw("POST", "/api/check", "{}");
    assert_eq!(status, 200, "{body}");
    let report: Value = serde_json::from_str(&body).expect("JSON");
    let line = |what: &str| -> Value {
        let lines = report["lines"].as_array().expect("lines");
        lines.iter().find(|l| l["what"] == what).unwrap_or_else(|| panic!("{what}: {body}")).clone()
    };
    assert!(line("Address")["state"] == "ok" && line("Data folder")["state"] == "ok", "{body}");
    assert!(line("Settings")["state"] == "ok" && line("Program jt9")["state"] == "missing", "{body}");
    let radio = line("Radio The busy one");
    assert!(radio["state"] == "skipped" && radio["why"].as_str().is_some_and(|w| w.contains("it works")), "{radio}");

    assert_eq!(server.raw("GET", "/healthz", "").0, 200);
    assert_eq!(connections.load(SeqCst), before, "nobody else came to the radio");
}

#[test]
fn a_folder_nobody_may_look_into_keeps_its_radio() {
    let (at, connections) = stick(RATE, 130);
    let data = station(&there("busy", at));
    let lock = data.path().join("in-use");
    fs::write(&lock, "").expect("written");
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o000)).expect("set");
    if fs::read(&lock).is_ok() {
        println!("skipped: root can read anything");
        return;
    }
    let seen = check(data.path(), Path::new("/nowhere"), &["--listen", &free_address()]);
    seen.is("Radio The busy one", "skipped", "Look as the user who runs the server");
    assert_eq!(connections.load(SeqCst), 0);
}

#[test]
fn a_program_is_started_for_its_radio_and_ended() {
    let folder = tempfile::tempdir().expect("a folder");
    if with_programs(folder.path(), &["python3", "env", "sh", "setpriv"]).is_none() {
        return;
    }
    let data = station(&radio("own", "where = \"here\"\nprogram = \"soapy_connector\""));
    let listen = free_address();
    let look = || check(data.path(), folder.path(), &["--listen", &listen]);
    look().is("Radio The own one", "wrong", "cqusdr-soapy is not in the PATH");

    install(folder.path(), "soapy_connector", "#!/bin/sh\necho 'No such radio' >&2\nexit 3\n");
    look().is("Radio The own one", "wrong", "No such radio");

    install(folder.path(), "soapy_connector", include_str!("stand-in-connector.py"));
    let seen = look();
    seen.is("Radio The own one", "ok", "where 1,024,000 are set");
    let started = fs::read_to_string(folder.path().join("started")).expect("it was started");
    let pid = started.split(' ').next().expect("its number");
    let runs = fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z"));
    assert!(!runs, "its program ended with the check");
}

#[test]
fn programs_say_their_version_and_what_never_ends_holds_nobody_up() {
    let folder = tempfile::tempdir().expect("a folder");
    if with_programs(folder.path(), &["sh", "sleep", "setpriv"]).is_none() {
        return;
    }
    install(folder.path(), "rtl_433", "#!/bin/sh\n[ \"$1\" = -V ] && echo 'rtl_433 version 99.1 made up' >&2\n");
    install(folder.path(), "dumphfdl", "#!/bin/sh\nsleep 600\n");
    let data = tempfile::tempdir().expect("a folder");
    let began = Instant::now();
    let seen = check(data.path(), folder.path(), &["--listen", &free_address()]);
    seen.is("Program rtl_433", "ok", "says it is rtl_433 version 99.1 made up");
    seen.is("Program dumphfdl", "ok", "It is there, for");
    assert!(began.elapsed() < Duration::from_secs(20));
}

#[test]
fn mistakes_in_settings_and_a_taken_address_are_wrong() {
    let data = station("nonsense");
    let taken = TcpListener::bind("127.0.0.1:0").expect("a port");
    let at = taken.local_addr().expect("bound").to_string();
    thread::spawn(move || {
        for mut stream in taken.incoming().flatten() {
            let _ = stream.read(&mut [0; 1000]);
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\n\r\nhello");
        }
    });
    let seen = check(data.path(), Path::new("/nowhere"), &["--listen", &at]);
    seen.is("Address", "wrong", "not cqusdr");
    seen.is("Settings", "wrong", "radios.toml");
    seen.is("Radios", "skipped", "can't be read");
}

#[test]
fn the_page_tells_of_a_voice_program_that_says_nothing_and_checks_one_at_a_time() {
    let folder = tempfile::tempdir().expect("a folder");
    if with_programs(folder.path(), &["sh", "sleep", "setpriv"]).is_none() {
        return;
    }
    install(folder.path(), "digital-voice", "#!/bin/sh\nsleep 2\necho\n");
    let data = station(&there("gone", free_address().parse().expect("one")));
    let server = Server::start(data.path(), folder.path());
    let answers: Vec<_> = thread::scope(|all| {
        let two: Vec<_> = (0..2).map(|_| all.spawn(|| server.raw("POST", "/api/check", "{}"))).collect();
        two.into_iter().map(|one| one.join().expect("an answer")).collect()
    });
    let of = |status| answers.iter().find(|a| a.0 == status).unwrap_or_else(|| panic!("no {status}: {answers:?}"));
    assert!(of(503).2.contains("being checked already"));
    let report: Value = serde_json::from_str(&of(200).2).expect("JSON");
    let lines = report["lines"].as_array().expect("lines");
    let voice = lines.iter().find(|l| l["what"] == "Program digital-voice").expect("a line");
    assert!(voice["state"] == "wrong" && voice["why"].as_str().is_some_and(|w| w.contains("says nothing")), "{voice}");
    assert_eq!(server.raw("POST", "/api/check", "{}").0, 200, "the turn is given back");
}

/// The command in the `Dockerfile` that tells Docker whether the server is well.
#[test]
fn docker_asks_whether_the_server_answers_and_not_whether_the_radio_works() {
    if ["bash", "head", "grep"].iter().any(|name| real(name).is_none()) {
        println!("skipped: bash, head and grep are not all installed");
        return;
    }
    let file = include_str!("../../../Dockerfile");
    let line = file.lines().find(|l| l.starts_with("HEALTHCHECK")).expect("a health check");
    let command: Vec<String> = serde_json::from_str(line.split_once("CMD ").expect("a command").1).expect("a list");
    let is_well = |status: Option<&'static str>| {
        let listen = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listen.local_addr().expect("bound").port().to_string();
        if let Some(status) = status {
            thread::spawn(move || {
                let mut stream = listen.accept().expect("somebody asks").0;
                let _ = stream.read(&mut [0; 1000]);
                let _ = write!(stream, "HTTP/1.0 {status}\r\nretry-after: 200\r\n\r\n{{}}");
            });
        } else {
            drop(listen);
        }
        let mut words = command.iter().map(|word| word.replace("8095", &port));
        let mut asks = Command::new(words.next().expect("a program"));
        asks.args(words).stdout(Stdio::null()).stderr(Stdio::null()).status().expect("it runs").success()
    };
    assert!(is_well(Some("200 OK")) && is_well(Some("503 Service Unavailable")));
    assert!(!is_well(Some("500 Internal Server Error")) && !is_well(Some("404 Not Found")) && !is_well(None));
}
