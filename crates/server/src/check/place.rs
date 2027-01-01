//! Where the station lives: its folder, its settings, and the address it answers at.

use super::{Line, reasons};
use crate::{
    address::is_near,
    backup,
    config::Config,
    files::{self, LOCK},
    overview::{LITTLE, is_low},
    radios::{Kind, Radios},
};
use rustix::{fs::Access, process::geteuid};
use serde_json::Value;
use std::{
    fs::{self, File, TryLockError},
    io::{self, ErrorKind, Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream},
    os::unix::fs::MetadataExt,
    path::Path,
    time::{Duration, Instant},
};

const FOLDER: &str = "Data folder";
const ROOM: &str = "Disk";
const SETTINGS: &str = "Settings";
const ADDRESS: &str = "Address";
const PROXY: &str = "Proxy";
/// A server that is well answers at once.
const PATIENCE: Duration = Duration::from_secs(5);
const LARGEST_ANSWER: usize = 1 << 20;

// Whether a server is at work

/// Whether a server works in the data folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uses {
    No,
    Yes,
    /// This user may not look.
    Unknown,
    /// The disk has no locks, as some network folders. Only the address can tell.
    NoLocks,
}

/// What came from the address the server should have.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Nobody,
    /// cqusdr, with its status and what `/healthz` says.
    Ours(u16, Value),
    /// The connection was closed without a word, as cqusdr does when it is full.
    HangsUp,
    /// Something else, or nothing in time.
    Other(String),
}

pub struct Server {
    pub uses: Uses,
    pub answer: Answer,
}

impl Server {
    pub fn look(data: &Path, listen: SocketAddr) -> Self {
        Self { uses: uses(data), answer: ask(listen) }
    }

    /// For the server's own look at itself: whatever it can't do is wrong.
    pub fn itself() -> Self {
        Self { uses: Uses::No, answer: Answer::Nobody }
    }

    /// Whether one was seen at work, by either sign.
    fn runs(&self) -> bool {
        self.uses == Uses::Yes || matches!(self.answer, Answer::Ours(..))
    }
}

/// A server holds this file locked. Asks for a lock that others may have, too, so that two
/// looks don't take each other for a server, and gives it back at once.
fn uses(data: &Path) -> Uses {
    match File::open(data.join(LOCK)) {
        Ok(file) => match file.try_lock_shared() {
            Err(TryLockError::WouldBlock) => Uses::Yes,
            Err(TryLockError::Error(_)) => Uses::NoLocks,
            Ok(()) => Uses::No,
        },
        Err(e) if e.kind() == ErrorKind::PermissionDenied => Uses::Unknown,
        Err(_) => Uses::No,
    }
}

fn ask(listen: SocketAddr) -> Answer {
    if listen.port() == 0 {
        return Answer::Nobody;
    }
    // All addresses of this computer means also this one.
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    let at = SocketAddr::new(ip, listen.port());
    let Ok(mut stream) = TcpStream::connect_timeout(&at, Duration::from_secs(1)) else { return Answer::Nobody };
    match healthz(&mut stream, at) {
        Ok(reply) => read(&reply),
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            Answer::Other(format!("something takes connections there and doesn't answer in {} s", PATIENCE.as_secs()))
        }
        Err(_) => Answer::HangsUp,
    }
}

fn healthz(stream: &mut TcpStream, at: SocketAddr) -> io::Result<Vec<u8>> {
    let until = Instant::now() + PATIENCE;
    stream.set_write_timeout(Some(PATIENCE))?;
    // In one piece: some answer the first they get, and hang up on the rest.
    stream.write_all(format!("GET /healthz HTTP/1.0\r\nHost: {at}\r\n\r\n").as_bytes())?;
    let (mut reply, mut piece) = (Vec::new(), [0; 4096]);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut piece)? {
            0 => return Ok(reply),
            _ if reply.len() > LARGEST_ANSWER => return Ok(reply),
            n => reply.extend_from_slice(&piece[..n]),
        }
    }
}

fn read(reply: &[u8]) -> Answer {
    if reply.is_empty() {
        return Answer::HangsUp;
    }
    let text = String::from_utf8_lossy(reply);
    let ours = || {
        let (head, body) = text.split_once("\r\n\r\n")?;
        let status = head.strip_prefix("HTTP/1.")?.get(2..5)?.parse().ok()?;
        let health: Value = serde_json::from_str(body).ok()?;
        (health["radios"].is_array() && health["listeners"].is_u64()).then_some(Answer::Ours(status, health))
    };
    ours().unwrap_or_else(|| Answer::Other("another program answers there, not cqusdr".into()))
}

/// Whether the address is free, or has the right server.
pub fn address(listen: SocketAddr, data: &Path, server: &Server) -> Line {
    let dir = data.display();
    match (&server.answer, server.uses) {
        (Answer::Ours(..), Uses::No) => {
            Line::wrong(ADDRESS, format!("{listen} belongs to a cqusdr that doesn't use {dir}"))
                .todo("Name another address with --listen, or that station's folder with --data")
        }
        (Answer::Ours(status, _), _) => Line::ok(ADDRESS, format!("cqusdr answers at http://{listen}, with {status}")),
        (Answer::HangsUp, Uses::Yes) => {
            Line::skipped(ADDRESS, format!("{listen} hangs up without an answer, as cqusdr does when it is full"))
                .todo("Try again in a minute")
        }
        (Answer::HangsUp, _) => Line::wrong(ADDRESS, format!("{listen} is taken by something that hangs up at once"))
            .todo("End that program, or name another address with --listen"),
        (Answer::Other(what), _) => Line::wrong(ADDRESS, format!("{listen} is taken: {what}"))
            .todo("End that program, or name another address with --listen"),
        (Answer::Nobody, Uses::Yes) => {
            Line::skipped(ADDRESS, format!("A server uses {dir}, but doesn't answer at {listen}"))
                .todo("Give the --listen that it was started with")
        }
        (Answer::Nobody, _) => match TcpListener::bind(listen) {
            Ok(_) => Line::ok(ADDRESS, format!("{listen} is free")),
            Err(e) => {
                let todo = match e.kind() {
                    ErrorKind::PermissionDenied => "Ports below 1024 are for root. Choose a higher one with --listen",
                    ErrorKind::AddrNotAvailable => "Give --listen an address that this computer has",
                    _ => "End the program that has it, or name another address with --listen",
                };
                Line::wrong(ADDRESS, format!("cqusdr can't listen on {listen}: {e}")).todo(todo)
            }
        },
    }
}

// The folder

/// The user with this number, by name if this computer has one for it.
fn user(uid: u32) -> (String, bool) {
    let known = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let name = known.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (fields.nth(1)?.parse() == Ok(uid)).then(|| name.to_owned())
    });
    name.map_or_else(|| (format!("user {uid}"), false), |name| (name, true))
}

/// Whose folder it is, if not that of whoever looks.
fn owner(data: &Path) -> Option<u32> {
    let uid = fs::metadata(data).ok()?.uid();
    (uid != geteuid().as_raw()).then_some(uid)
}

/// How to look with the eyes of that user.
fn as_owner(uid: u32, data: &Path) -> String {
    let (name, is_known) = user(uid);
    let name = if is_known { name } else { format!("'#{uid}'") };
    format!("Look as the user the folder belongs to: `sudo --user {name} cqusdr --data '{}' --check`", data.display())
}

/// The folder itself, or where it would be made.
fn nearest(data: &Path) -> &Path {
    data.ancestors().find(|path| path.exists()).unwrap_or(Path::new("/"))
}

/// Writes a few bytes, since only that tells about a full disk, a quota or a disk that can only be
/// read. The file has no name by then. Its name ends in `.new`, so no backup takes along what a crash leaves.
fn try_to_write(data: &Path) -> io::Result<()> {
    let mut file = files::nameless(data, &format!("check-{}.new", std::process::id()))?;
    file.write_all(&[0; 4096])?;
    file.sync_all()
}

pub fn folder(data: &Path, server: &Server) -> Vec<Line> {
    let dir = data.display();
    let first = match fs::metadata(data) {
        Ok(about) if !about.is_dir() => {
            Line::wrong(FOLDER, format!("{dir} is a file")).todo("Name a folder with --data, or move that file away")
        }
        Ok(_) => written(data, server),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let place = nearest(data);
            match rustix::fs::access(place, Access::WRITE_OK | Access::EXEC_OK) {
                Ok(()) => Line::missing(FOLDER, format!("{dir} isn't there yet. The server makes it when it starts"))
                    .todo("If your station has settings already, name their folder with --data"),
                Err(e) => {
                    let (me, _) = user(geteuid().as_raw());
                    let why = format!(
                        "{dir} isn't there, and {me} can't make it in {}: {}",
                        place.display(),
                        io::Error::from(e)
                    );
                    Line::wrong(FOLDER, why).todo("Make it and give it to the user who runs the server")
                }
            }
        }
        Err(e) => {
            let line = if server.runs() { Line::skipped } else { Line::wrong };
            let (me, _) = user(geteuid().as_raw());
            line(FOLDER, format!("{me} can't look at {dir}: {e}")).todo("Look as the user who runs the server")
        }
    };
    let mut lines = vec![first];
    lines.extend(room(data));
    lines
}

fn written(data: &Path, server: &Server) -> Line {
    let (dir, (me, _)) = (data.display(), user(geteuid().as_raw()));
    match (try_to_write(data), owner(data)) {
        (Ok(()), None) => Line::ok(FOLDER, format!("{me} can write in {dir}")),
        (Ok(()), Some(uid)) => Line::ok(FOLDER, format!("{me} can write in {dir}, which belongs to {}", user(uid).0))
            .todo(format!(
                "This says nothing about the user who runs the server, if that is another. {}",
                as_owner(uid, data)
            )),
        // The server is at work there, so it can.
        (Err(e), Some(uid)) if server.runs() => Line::skipped(
            FOLDER,
            format!("{me} can't write in {dir}, which belongs to {} and is in use: {e}", user(uid).0),
        )
        .todo(as_owner(uid, data)),
        (Err(e), Some(uid)) => {
            Line::wrong(FOLDER, format!("{me} can't write in {dir}, which belongs to {}: {e}", user(uid).0)).todo(
                format!(
                    "If {me} runs the server, give {me} the folder with `chown -R`. Otherwise: {}",
                    as_owner(uid, data)
                ),
            )
        }
        (Err(e), None) => Line::wrong(FOLDER, format!("{me} can't write in {dir}: {e}")).todo(
            "Make room on the disk, or see whether it can only be read. Until then no settings, pictures and \
             recordings are kept",
        ),
    }
}

/// As the overview judges it, too.
fn room(data: &Path) -> Option<Line> {
    let s = rustix::fs::statvfs(nearest(data)).ok()?;
    let (free, size) = (s.f_bavail.saturating_mul(s.f_frsize), s.f_blocks.saturating_mul(s.f_frsize));
    Some(room_of(free, size))
}

fn room_of(free: u64, size: u64) -> Line {
    let gb = |bytes: u64| format!("{:.1} GB", bytes as f64 / 1e9);
    let why = format!("{} of {} are free", gb(free), gb(size));
    if is_low(free, size) {
        let least = LITTLE.min(size / 10);
        Line::wrong(ROOM, format!("{why}, and it should be at least {}", gb(least)))
            .todo("Make room, or keep less: Settings, What is kept")
    } else {
        Line::ok(ROOM, why)
    }
}

// The settings

pub struct Known {
    pub config: Config,
    pub radios: Radios,
}

/// Whether the server could read all of its settings, and those that later lines need. `first`
/// is the kind of radio that a new station is started for, which decides its bands.
pub fn settings(data: &Path, first: Option<Kind>) -> (Line, Option<Known>) {
    let known = |text: Option<&str>| {
        let config = text.map_or_else(|| Ok(Config::default()), Config::parse).ok()?;
        let radios = Radios::look(data, &config, first).ok()?;
        Some(Known { config, radios })
    };
    let text = match fs::read_to_string(data.join("config.toml")) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // With half of a backup brought back there may be none, too. The server reads the others all the same.
            let line = match backup::is_whole(data).and_then(|()| backup::check_beside(data)) {
                Ok(()) => Line::missing(SETTINGS, "There is no config.toml yet. The server makes one when it starts"),
                Err(e) => mistake(data, &e),
            };
            return (line, known(None));
        }
        Err(e) => return (mistake(data, &anyhow::Error::from(e).context("cannot read config.toml")), None),
    };
    let known = known(Some(&text));
    let line = match backup::is_whole(data).and_then(|()| backup::check(data)) {
        Ok(()) => {
            let count = known.as_ref().map_or(0, |k| k.radios.on().count());
            let radios = if count == 1 { "1 radio is".to_owned() } else { format!("{count} radios are") };
            Line::ok(SETTINGS, format!("All of them can be read, and {radios} in use"))
        }
        Err(e) => mistake(data, &e),
    };
    (line, known)
}

fn mistake(data: &Path, error: &anyhow::Error) -> Line {
    let denied = |e: &(dyn std::error::Error + 'static)| {
        e.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == ErrorKind::PermissionDenied)
    };
    let why = reasons(error);
    match owner(data) {
        // Nothing is known to be wrong then.
        Some(uid) if error.chain().any(denied) => Line::skipped(SETTINGS, why).todo(as_owner(uid, data)),
        _ => Line::wrong(SETTINGS, why).todo(format!(
            "The server doesn't start like this. Put it right in {}, or bring back a backup with --restore FILE --overwrite",
            data.display()
        )),
    }
}

// The proxy

/// Only where others than this computer can come in.
pub fn proxy(listen: SocketAddr, trusted: &[IpAddr]) -> Option<Line> {
    if !trusted.is_empty() {
        let all: Vec<String> = trusted.iter().map(IpAddr::to_string).collect();
        return Some(Line::ok(PROXY, format!("Visitors are told apart if they come through {}", super::joined(&all))));
    }
    let ip = listen.ip().to_canonical();
    (!ip.is_loopback()).then(|| {
        let who = if ip.is_unspecified() || !is_near(ip) { "Others" } else { "Your network" };
        Line::missing(
            PROXY,
            format!(
                "{who} can reach {listen}, and no proxy is listed. All who come through one share one person's limits"
            ),
        )
        .todo(
            "If you have one, list it under Settings, Connections, Address and proxy. Without https browsers play no \
             sound, except on this computer",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::State;
    use std::os::unix::fs::PermissionsExt;

    fn at(text: &str) -> SocketAddr {
        text.parse().expect("an address")
    }

    fn station() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a folder");
        let config = Config::load(dir.path()).expect("settings");
        Radios::open(dir.path(), &config).expect("radios");
        dir
    }

    fn idle() -> Server {
        Server { uses: Uses::No, answer: Answer::Nobody }
    }

    #[test]
    fn a_look_leaves_nothing_behind() {
        let dir = station();
        let names = || {
            let mut all: Vec<_> =
                fs::read_dir(dir.path()).expect("reads").map(|e| e.expect("one").file_name()).collect();
            all.sort();
            all
        };
        let before = names();
        let lines = folder(dir.path(), &idle());
        assert_eq!(lines[0].state, State::Ok, "{lines:?}");
        let (line, known) = settings(dir.path(), None);
        assert!(line.state == State::Ok && known.is_some(), "{line:?}");
        assert_eq!(names(), before);
        // Nor does it make the folder.
        let new = dir.path().join("a/b");
        assert_eq!(folder(&new, &idle())[0].state, State::Missing);
        let (line, known) = settings(&new, Some(Kind::RtlSdr));
        assert_eq!((line.state, known.expect("its own").radios.running().name.as_str()), (State::Missing, "RTL-SDR"));
        assert!(!new.exists() && !dir.path().join("a").exists());
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_wrong() {
        if geteuid().is_root() {
            println!("skipped: root can write anywhere");
            return;
        }
        let dir = station();
        let allow = |mode| fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).expect("set");
        allow(0o500);
        let line = folder(dir.path(), &idle()).remove(0);
        allow(0o700);
        assert!(line.state == State::Wrong && line.why.contains("ermission denied"), "{line:?}");
        // Somebody else's, such as the server's: it says as whom to look, and that nothing is known.
        let line = folder(Path::new("/"), &Server { uses: Uses::Yes, answer: Answer::Nobody }).remove(0);
        assert!(line.state == State::Skipped && line.todo.is_some_and(|t| t.contains("sudo --user root")));
        assert_eq!(folder(Path::new("/"), &idle())[0].state, State::Wrong);
        assert_eq!(folder(Path::new("/nowhere/at/all"), &idle())[0].state, State::Wrong);
        assert_eq!(folder(Path::new("/dev/null"), &idle())[0].state, State::Wrong);
    }

    #[test]
    fn somebody_elses_settings_are_no_mistake() {
        let denied = anyhow::Error::from(io::Error::from(ErrorKind::PermissionDenied)).context("cannot read x");
        if !geteuid().is_root() {
            let line = mistake(Path::new("/"), &denied);
            assert!(line.state == State::Skipped && line.why.contains("cannot read x"), "{line:?}");
        }
        let dir = station();
        assert_eq!(mistake(dir.path(), &denied).state, State::Wrong, "one's own");
    }

    #[test]
    fn a_mistake_in_any_file_is_told_and_the_rest_is_still_known() {
        let dir = station();
        fs::write(dir.path().join("people.json"), "nonsense").expect("written");
        let (line, known) = settings(dir.path(), None);
        assert!(line.state == State::Wrong && line.why.contains("people.json"), "{line:?}");
        assert!(known.is_some());
        fs::write(dir.path().join("radios.toml"), "nonsense").expect("written");
        let (line, known) = settings(dir.path(), None);
        assert!(line.state == State::Wrong && line.why.contains("radios.toml") && known.is_none(), "{line:?}");
        // The server makes a new config.toml, and then stumbles over the others.
        fs::remove_file(dir.path().join("config.toml")).expect("removed");
        let (line, _) = settings(dir.path(), None);
        assert!(line.state == State::Wrong && line.why.contains("radios.toml"), "{line:?}");
    }

    #[test]
    fn a_server_is_told_by_its_lock_and_two_looks_are_none() {
        let dir = station();
        assert_eq!(uses(dir.path()), Uses::No);
        let held = files::claim(dir.path()).expect("free");
        assert_eq!(uses(dir.path()), Uses::Yes);
        drop(held);
        let other = File::open(dir.path().join(LOCK)).expect("there");
        other.lock_shared().expect("free");
        assert_eq!(uses(dir.path()), Uses::No);
        if !geteuid().is_root() {
            fs::set_permissions(dir.path().join(LOCK), fs::Permissions::from_mode(0o000)).expect("set");
            assert_eq!(uses(dir.path()), Uses::Unknown);
        }
    }

    #[test]
    fn only_cqusdr_is_taken_for_cqusdr() {
        let ours = "HTTP/1.0 503 Service Unavailable\r\na: b\r\n\r\n{\"ok\":false,\"radios\":[],\"listeners\":0}";
        assert!(matches!(read(ours.as_bytes()), Answer::Ours(503, _)));
        for other in ["HTTP/1.1 200 OK\r\n\r\n{\"ok\":true}", "HTTP/1.1 200 OK\r\n\r\n<p>", "SSH-2.0", "HTTP/1.é", "{}"]
        {
            assert!(matches!(read(other.as_bytes()), Answer::Other(_)), "{other}");
        }
        assert_eq!(read(b""), Answer::HangsUp);
    }

    #[test]
    fn an_address_is_free_ours_or_somebody_elses() {
        let taken = TcpListener::bind("127.0.0.1:0").expect("a port");
        let here = taken.local_addr().expect("bound");
        let state = |answer: Answer, uses| address(here, Path::new("/d"), &Server { uses, answer }).state;
        let ours = || Answer::Ours(200, Value::Null);
        assert_eq!(
            [Uses::Yes, Uses::Unknown, Uses::NoLocks, Uses::No].map(|u| state(ours(), u)),
            [State::Ok, State::Ok, State::Ok, State::Wrong]
        );
        assert_eq!(state(Answer::Other("x".into()), Uses::Yes), State::Wrong);
        assert_eq!([Uses::Yes, Uses::No].map(|u| state(Answer::HangsUp, u)), [State::Skipped, State::Wrong]);
        assert_eq!([Uses::Yes, Uses::No].map(|u| state(Answer::Nobody, u)), [State::Skipped, State::Wrong]);
        drop(taken);
        assert_eq!(state(Answer::Nobody, Uses::No), State::Ok);
        let elsewhere = address(at("192.0.2.1:8095"), Path::new("/d"), &idle());
        assert!(elsewhere.state == State::Wrong && elsewhere.todo.is_some_and(|t| t.contains("this computer has")));
    }

    #[test]
    fn a_proxy_only_matters_where_others_come_in() {
        assert_eq!(proxy(at("127.0.0.1:1"), &[]), None);
        assert_eq!(proxy(at("[::1]:1"), &[]), None);
        for open in ["0.0.0.0:1", "[::]:1", "192.168.1.2:1"] {
            assert_eq!(proxy(at(open), &[]).map(|l| l.state), Some(State::Missing), "{open}");
        }
        let listed = proxy(at("127.0.0.1:1"), &["172.18.0.1".parse().expect("one")]).expect("a line");
        assert!(listed.state == State::Ok && listed.why.contains("172.18.0.1"));
    }

    #[test]
    fn a_small_disk_may_be_fuller() {
        let states = [(3.0, 500.0), (1.9, 500.0), (1.0, 8.0), (0.7, 8.0)]
            .map(|(free, size)| room_of((free * 1e9) as u64, (size * 1e9) as u64).state);
        assert_eq!(states, [State::Ok, State::Wrong, State::Ok, State::Wrong]);
    }
}
