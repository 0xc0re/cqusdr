//! The program that drives a radio: connecting to one that runs elsewhere, or
//! starting it here and keeping it running.
//!
//! Only what the owner chose in the settings is started, by name from the
//! `PATH`, with its arguments as a list and never through a shell.

use crate::{
    hub::{Hub, now_ms},
    lock,
    parts::Radio,
    radios::{Device, Kind, Profile},
    settings,
};
use anyhow::{Context, ensure};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use cq_decoders::host::{ROOM, find_program, limited};
use cq_proto::source::Stick;
use cq_radio::ConnectorSource;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    env,
    io::{self, Read},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, ToSocketAddrs},
    os::{
        linux::net::SocketAddrExt,
        unix::{
            net::{self as unix, UnixListener},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ExitStatus, Stdio},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(crate) const FIRST_PAUSE: Duration = Duration::from_secs(1);
pub(crate) const LAST_PAUSE: Duration = Duration::from_secs(60);
/// After running this long it is trusted again, and the next pause is short.
pub(crate) const STEADY: Duration = Duration::from_secs(60);
/// How often to look whether it still runs.
const LOOK: Duration = Duration::from_millis(200);
/// It gets this long to let go of the radio before it is killed.
const FAREWELL: Duration = Duration::from_secs(3);
/// A program that runs but sends nothing for this long is started again.
/// SDRplay's service can hang without ending.
const SILENT: Duration = Duration::from_secs(40);
const MOST_LINES: usize = 200;
const LONGEST_LINE: usize = 200;
/// Below the ports Linux hands out by itself, so nobody takes ours while the
/// program is being started again.
const PORTS: std::ops::Range<u16> = 20_000..30_000;
const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadioProgram"))]
#[serde(rename_all = "snake_case")]
pub enum Program {
    /// For everything SoapySDR has a driver for: our own, or the one of OpenWebRX if only that
    /// is there. Both take the same arguments and commands.
    SoapyConnector,
    RtlConnector,
    RtlTcp,
}

impl Program {
    pub const ALL: [Self; 3] = [Self::SoapyConnector, Self::RtlConnector, Self::RtlTcp];

    /// What it is called, the one to prefer first.
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::SoapyConnector => &["cqusdr-soapy", "soapy_connector"],
            Self::RtlConnector => &["rtl_connector"],
            Self::RtlTcp => &["rtl_tcp"],
        }
    }

    pub fn name(self) -> &'static str {
        self.names()[0]
    }

    /// The first of them that is installed, and where.
    fn find(self) -> Result<(&'static str, PathBuf), String> {
        let found = |name: &&'static str| Some((*name, find_program(Path::new(name)).ok()?));
        self.names().iter().find_map(found).ok_or_else(|| {
            let names = self.names().join(" and ");
            format!("{names} {} not installed", if self.names().len() > 1 { "are" } else { "is" })
        })
    }

    pub fn drives(self, kind: Kind) -> bool {
        self == Self::SoapyConnector || kind == Kind::RtlSdr
    }

    pub fn is_installed(self) -> bool {
        self.find().is_ok()
    }
}

/// How the server gets at a radio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RadioRuns"))]
#[serde(tag = "where", rename_all = "snake_case", deny_unknown_fields)]
pub enum Runs {
    /// The server starts its program and keeps it running.
    Here {
        program: Program,
        /// SoapySDR's name for the driver, for a radio of another kind.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        driver: Option<String>,
        /// Which one, when there are several.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        serial: Option<String>,
    },
    /// Its program runs already, here or on another computer.
    There {
        program: Program,
        host: String,
        port: u16,
        /// The next port when left out. `rtl_tcp` has none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        control: Option<u16>,
    },
}

/// It becomes part of an argument, next to commas and equals signs that mean something there.
pub fn is_serial(serial: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
    (1..=64).contains(&serial.len()) && serial.bytes().all(plain) && serial.as_bytes()[0].is_ascii_alphanumeric()
}

pub fn is_driver(driver: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
    (1..=24).contains(&driver.len()) && driver.bytes().all(plain)
}

fn is_host(host: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b".-:_".contains(&b);
    (1..=100).contains(&host.len()) && host.bytes().all(plain) && !host.starts_with('-')
}

impl Runs {
    /// Changes when the radio has to be opened anew. A running program is told
    /// of all else, by [`Keeper::follow`].
    pub fn way(&self) -> String {
        match self {
            // Another stick is another radio: this one has to be left without voltage first.
            Self::Here { program: Program::RtlTcp, serial: Some(serial), .. } => {
                format!("{} started here for {serial}", Program::RtlTcp.name())
            }
            Self::Here { program, .. } => format!("{} started here", program.name()),
            Self::There { program, host, port, control } => format!("{} at {host}:{port}, {control:?}", program.name()),
        }
    }

    pub fn check(&self, kind: Kind) -> anyhow::Result<()> {
        let (Self::Here { program, .. } | Self::There { program, .. }) = self;
        ensure!(program.drives(kind), "{} is only for RTL-SDR sticks", program.name());
        match self {
            Self::Here { driver, serial, .. } => {
                match driver {
                    Some(driver) => {
                        ensure!(kind == Kind::Other, "its kind already says which driver it needs");
                        ensure!(is_driver(driver), "a driver's name has small letters, digits and _ only");
                    }
                    None => ensure!(kind != Kind::Other, "say which driver it needs, such as bladerf"),
                }
                let good = serial.as_ref().is_none_or(|s| is_serial(s));
                ensure!(good, "a serial number has letters, digits, dots and - only");
            }
            Self::There { host, port, control, .. } => {
                ensure!(is_host(host), "check the name of the computer its program runs on");
                ensure!(*port != 0 && *control != Some(0), "a port is a number from 1 to 65535");
            }
        }
        Ok(())
    }
}

/// Connect to the radio the way its settings say. A program started for it
/// ends when the second part is dropped.
pub fn reach(runs: &Runs, device: &Device, first: &Profile) -> anyhow::Result<(ConnectorSource, Option<Keeper>)> {
    runs.check(device.kind)?;
    let (program, host, port, control) = match runs {
        Runs::Here { program, .. } => {
            let ports = Ports::free()?;
            let (port, control) = ports.both;
            let keeper = Keeper::start(Launch::new(device, first, ports.both).context("nothing to start")?, ports)?;
            let source = connect(*program, (HERE, port).into(), (HERE, control).into(), device, first)?;
            return Ok((source, Some(keeper)));
        }
        Runs::There { program, host, port, control } => (*program, host, *port, *control),
    };
    let at = address(host, port)?;
    let control = match (program, control.or(port.checked_add(1))) {
        (Program::RtlTcp, _) => at,
        (_, control) => address(host, control.context("the control port is missing")?)?,
    };
    Ok((connect(program, at, control, device, first)?, None))
}

fn connect(
    program: Program,
    at: SocketAddr,
    control: SocketAddr,
    device: &Device,
    first: &Profile,
) -> anyhow::Result<ConnectorSource> {
    Ok(match program {
        Program::RtlTcp => ConnectorSource::stick(at, device.stick, first.center_hz, first.rate)?,
        _ => ConnectorSource::new(at, control, first.center_hz, first.rate)?,
    })
}

pub fn address(host: &str, port: u16) -> anyhow::Result<SocketAddr> {
    let mut found = (host, port).to_socket_addrs().with_context(|| format!("cannot find {host}"))?;
    found.next().with_context(|| format!("cannot find {host}"))
}

/// Two for one radio. No other server on this computer gets them, nor another radio of
/// this one, until this is dropped: a radio may be opened anew any number of times.
///
/// Between choosing a port and the program listening on it nothing else shows that it is
/// taken. So each is also held by a name that only one can have; the system lets go of it
/// however we end. Holding the port itself could keep the program from it.
struct Ports {
    both: (u16, u16),
    _held: [UnixListener; 2],
}

impl Ports {
    fn free() -> anyhow::Result<Self> {
        Self::among(PORTS)
    }

    fn among(range: std::ops::Range<u16>) -> anyhow::Result<Self> {
        let one = || {
            (0..200).find_map(|_| {
                let mut random = [0; 2];
                getrandom::fill(&mut random).ok()?;
                let port = range.start + u16::from_le_bytes(random) % (range.end - range.start);
                let held = hold(port).ok()?;
                TcpListener::bind((HERE, port)).is_ok().then_some((port, held))
            })
        };
        let both = one().and_then(|a| Some((a, one()?)));
        let ((a, first), (b, second)) = both.context("there are no free ports for the radio's program")?;
        Ok(Self { both: (a, b), _held: [first, second] })
    }
}

fn hold(port: u16) -> io::Result<UnixListener> {
    UnixListener::bind_addr(&unix::SocketAddr::from_abstract_name(format!("cqusdr-port-{port}"))?)
}

/// One way to start it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Launch {
    program: Program,
    ports: (u16, u16),
    /// Which radio. When this changes, the program has to be started again.
    which: Vec<String>,
    /// Where the radio begins. Later changes are sent to the running program.
    begins: Vec<String>,
}

impl Launch {
    /// `None` when the owner runs it elsewhere.
    fn new(device: &Device, band: &Profile, ports: (u16, u16)) -> Option<Self> {
        let Some(Runs::Here { program, driver, serial }) = &device.runs else { return None };
        let (port, control) = (ports.0.to_string(), ports.1.to_string());
        let setup = device.setup(Some(band));
        let gain = setup.steps.get(setup.steps.len() / 2).unwrap_or(&setup.gain).clone();
        // Its tuner can't go lower by itself. Direct sampling begins with the first command.
        let place = Stick::place(device.stick, band.center_hz);
        let center = if place.direct { Stick::TUNER_HZ.0 } else { place.hz };
        let (center, rate) = (format!("{center:.0}"), band.rate.to_string());
        let own = |all: &[(&str, &str)]| -> Vec<String> {
            all.iter().flat_map(|(name, value)| [(*name).to_owned(), (*value).to_owned()]).collect()
        };
        let (which, begins) = match program {
            Program::SoapyConnector => {
                let mut choice = format!("driver={}", device.kind.driver().or(driver.as_deref())?);
                if let Some(serial) = serial {
                    choice = format!("{choice},serial={serial}");
                }
                let mut begins = own(&[("--frequency", &center), ("--samplerate", &rate), ("--gain", &gain)]);
                begins.extend(setup.antenna.iter().map(|a| format!("--antenna={a}")));
                begins.extend(setup.settings.iter().map(|s| format!("--settings={s}")));
                (own(&[("--device", &choice), ("--port", &port), ("--control", &control)]), begins)
            }
            Program::RtlConnector => {
                let mut which = own(&[("--port", &port), ("--control", &control)]);
                which.extend(serial.iter().flat_map(|s| own(&[("--device", s)])));
                (which, own(&[("--frequency", &center), ("--samplerate", &rate), ("--gain", &gain)]))
            }
            Program::RtlTcp => {
                let mut which = own(&[("-a", "127.0.0.1"), ("-p", &port)]);
                which.extend(serial.iter().flat_map(|s| own(&[("-d", s)])));
                (which, own(&[("-f", &center), ("-s", &rate)]))
            }
        };
        Some(Self { program: *program, ports, which, begins })
    }

    fn args(&self) -> impl Iterator<Item = &String> {
        self.which.iter().chain(&self.begins)
    }

    fn run(&self) -> Result<(&'static str, Running), String> {
        let (name, path) = self.program.find()?;
        let running = start(&path, self.args()).map_err(|e| format!("{} can't be run: {e}", path.display()))?;
        Ok((name, running))
    }
}

/// Start a program that nothing of ours is given to but the way to find its
/// parts. It ends with this thread, even when the server is killed, if this
/// computer has `setpriv`; a program in a box ends when its input does.
pub(crate) fn start<S: AsRef<std::ffi::OsStr>>(path: &Path, args: impl IntoIterator<Item = S>) -> io::Result<Running> {
    let mut command = limited(ROOM);
    if let Ok(setpriv) = find_program(Path::new("setpriv")) {
        command.arg(setpriv).args(["--pdeathsig", "KILL", "--"]);
    }
    command.arg(path);
    command.args(args).current_dir("/").env_clear();
    let kept = ["PATH", "HOME", "LD_LIBRARY_PATH", "SOAPY_SDR_PLUGIN_PATH", "SOAPY_SDR_ROOT", "DOCKER_HOST"];
    command.envs(kept.iter().filter_map(|name| Some((name, env::var_os(name)?))));
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = command.spawn()?;
    Ok(Running { input: child.stdin.take(), child, ended: false })
}

/// A running program. Dropping it ends it, along with any helpers it started.
pub(crate) struct Running {
    pub child: Child,
    /// Held open: a program in a box ends when this closes.
    input: Option<ChildStdin>,
    ended: bool,
}

impl Running {
    fn pid(&self) -> Option<Pid> {
        i32::try_from(self.child.id()).ok().and_then(Pid::from_raw)
    }

    /// Looks without collecting the result, so that its number still stands for its helpers.
    pub fn has_ended(&self) -> bool {
        let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        self.ended || self.pid().is_none_or(|pid| !matches!(waitid(WaitId::Pid(pid), look), Ok(None)))
    }

    pub fn end(&mut self, patience: Duration) -> io::Result<ExitStatus> {
        self.input = None;
        if !self.ended
            && let Some(group) = self.pid()
        {
            // These fail only when all of it has ended already.
            let _ = kill_process_group(group, Signal::TERM);
            let until = Instant::now() + patience;
            while !self.has_ended() && Instant::now() < until {
                thread::sleep(Duration::from_millis(20));
            }
            let _ = kill_process_group(group, Signal::KILL);
        }
        self.ended = true;
        self.child.wait()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.end(Duration::ZERO);
    }
}

/// Keeps the program of one radio running, on a thread of its own.
pub struct Keeper {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Kept until the program has ended.
    _ports: Ports,
}

struct Shared {
    now: Mutex<Now>,
    changed: Condvar,
}

struct Now {
    wanted: Launch,
    /// The name of the one that was started last.
    called: &'static str,
    /// Goes up when it has to be started again.
    round: u64,
    stop: bool,
    since: Option<(Instant, u64)>,
    starts: u32,
    trouble: Option<String>,
    silent: Option<Instant>,
    log: VecDeque<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ProgramLine"))]
pub struct Line {
    pub at_ms: u64,
    pub text: String,
}

/// What the owner sees of it.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ProgramSeen"))]
pub struct Seen {
    pub program: Program,
    /// Since when it runs, if it does.
    pub since_ms: Option<u64>,
    pub starts: u32,
    pub trouble: Option<String>,
    pub log: Vec<Line>,
}

impl Now {
    fn note(&mut self, text: String) {
        if self.log.len() == MOST_LINES {
            self.log.pop_front();
        }
        self.log.push_back(Line { at_ms: now_ms(), text });
    }

    fn again(&mut self) {
        self.round += 1;
        self.silent = None;
    }
}

impl Keeper {
    fn start(launch: Launch, ports: Ports) -> io::Result<Self> {
        let now = Now {
            called: launch.program.name(),
            wanted: launch,
            round: 0,
            stop: false,
            since: None,
            starts: 0,
            trouble: None,
            silent: None,
            log: VecDeque::new(),
        };
        let shared = Arc::new(Shared { now: Mutex::new(now), changed: Condvar::new() });
        let ours = shared.clone();
        let thread = thread::Builder::new().name("radio-program".into()).spawn(move || ours.keep())?;
        Ok(Self { shared, thread: Mutex::new(Some(thread)), _ports: ports })
    }

    /// The owner changed the radio, or it went to another band. Starts the
    /// program again only if it has to drive another radio. For another program
    /// or stick the server opens the radio anew.
    pub fn follow(&self, device: &Device, band: Option<&Profile>) {
        let Some(band) = band.or(device.bands.first()) else { return };
        let mut now = lock(&self.shared.now);
        let Some(launch) = Launch::new(device, band, now.wanted.ports) else { return };
        let another = now.wanted.which != launch.which;
        if now.wanted.program != launch.program || another && launch.program == Program::RtlTcp {
            return;
        }
        if another {
            now.again();
        }
        now.wanted = launch;
        self.shared.changed.notify_all();
    }

    pub fn restart(&self) {
        let mut now = lock(&self.shared.now);
        now.note("Started again by the owner.".into());
        now.again();
        self.shared.changed.notify_all();
    }

    /// Told now and then whether samples arrive.
    pub fn hears(&self, samples: bool) {
        let mut now = lock(&self.shared.now);
        let running = now.since.is_some_and(|(since, _)| since.elapsed() > SILENT);
        if samples || !running {
            now.silent = None;
        } else if now.silent.get_or_insert_with(Instant::now).elapsed() > SILENT {
            now.note("It sent nothing for a while, so it is started again.".into());
            now.again();
            self.shared.changed.notify_all();
        }
    }

    pub fn seen(&self) -> Seen {
        let now = lock(&self.shared.now);
        Seen {
            program: now.wanted.program,
            since_ms: now.since.map(|(_, ms)| ms),
            starts: now.starts,
            trouble: now.trouble.clone(),
            log: now.log.iter().cloned().collect(),
        }
    }

    /// The end of its log, for the server's own.
    pub fn last_words(&self) -> String {
        let (seen, called) = (self.seen(), lock(&self.shared.now).called);
        let mut words: Vec<_> = seen.log.iter().rev().take(5).map(|l| l.text.as_str()).collect();
        words.reverse();
        format!("{called} said: {}", words.join(" | "))
    }

    /// End the program and don't start it again. Returns when it has let go of the radio.
    pub fn stop(&self) {
        lock(&self.shared.now).stop = true;
        self.shared.changed.notify_all();
        if let Some(thread) = lock(&self.thread).take()
            && thread.join().is_err()
        {
            tracing::error!("the thread that keeps the radio's program had crashed");
        }
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Shared {
    fn keep(self: Arc<Self>) {
        let mut pause = FIRST_PAUSE;
        loop {
            let (launch, round) = {
                let now = lock(&self.now);
                if now.stop {
                    return;
                }
                (now.wanted.clone(), now.round)
            };
            let trouble = match launch.run() {
                Ok((name, mut running)) => {
                    tracing::info!("started {name} for the radio");
                    self.listen(running.child.stdout.take());
                    self.listen(running.child.stderr.take());
                    let began = Instant::now();
                    {
                        let mut now = lock(&self.now);
                        let args: Vec<&str> = launch.args().map(String::as_str).collect();
                        now.note(format!("Started {name} {}", args.join(" ")));
                        now.starts += 1;
                        now.called = name;
                        now.since = Some((began, now_ms()));
                        now.trouble = None;
                    }
                    let ended = self.wait(round, None, || running.has_ended());
                    let status = running.end(FAREWELL);
                    lock(&self.now).since = None;
                    if began.elapsed() > STEADY || !ended {
                        pause = FIRST_PAUSE;
                    }
                    if !ended {
                        continue;
                    }
                    status.map_or_else(|e| format!("{name} ended: {e}"), |s| format!("{name} ended with {s}"))
                }
                Err(why) => why,
            };
            tracing::warn!("{trouble}; trying again in {} s", pause.as_secs());
            {
                let mut now = lock(&self.now);
                now.note(format!("{trouble}. Trying again in {} s.", pause.as_secs()));
                now.trouble = Some(trouble);
            }
            pause = if self.wait(round, Some(pause), || false) { (pause * 2).min(LAST_PAUSE) } else { FIRST_PAUSE };
        }
    }

    /// Wait until `done`, or for this long. False if meanwhile it has to stop or start again.
    fn wait(&self, round: u64, most: Option<Duration>, done: impl Fn() -> bool) -> bool {
        let until = most.map(|m| Instant::now() + m);
        let mut now = lock(&self.now);
        loop {
            if now.stop || now.round != round {
                return false;
            }
            if done() || until.is_some_and(|u| Instant::now() >= u) {
                return true;
            }
            let (held, _) = self.changed.wait_timeout(now, LOOK).unwrap_or_else(std::sync::PoisonError::into_inner);
            now = held;
        }
    }

    /// Keep the last of what it says. Everything has to be read, or the program would wait for us.
    fn listen(self: &Arc<Self>, output: Option<impl Read + Send + 'static>) {
        let Some(output) = output else { return };
        let ours = self.clone();
        let thread = thread::Builder::new().name("radio-log".into());
        let started = thread.spawn(move || lines(output, |line| lock(&ours.now).note(line)));
        if let Err(e) = started {
            tracing::warn!("cannot read what the radio's program says: {e}");
        }
    }
}

/// Every line of it as plain text, cut where it gets too long.
fn lines(mut from: impl Read, mut each: impl FnMut(String)) {
    let (mut buffer, mut line) = ([0; 4096], Vec::new());
    let mut finish = |line: &mut Vec<u8>| {
        let text: String = String::from_utf8_lossy(line).chars().filter(|c| !c.is_control()).collect();
        line.clear();
        if !text.trim().is_empty() {
            each(text.trim_end().into());
        }
    };
    loop {
        let count = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        for byte in &buffer[..count] {
            match byte {
                b'\n' | b'\r' => finish(&mut line),
                _ if line.len() < LONGEST_LINE => line.push(*byte),
                _ => {}
            }
        }
    }
    finish(&mut line);
}

// What the settings page asks for

/// The radios that are on and have a program here, by their id.
fn kept(hub: &Hub) -> BTreeMap<String, Arc<dyn Radio>> {
    let on = hub.tuners().into_iter().filter(|t| t.bench.radio.program().is_some());
    on.map(|t| (t.device().id, t.bench.radio.clone())).collect()
}

pub fn describe(hub: &Hub) -> BTreeMap<String, Seen> {
    kept(hub).into_iter().filter_map(|(id, radio)| Some((id, radio.program()?.seen()))).collect()
}

/// Which programs could be started here.
pub fn installed() -> BTreeMap<Program, bool> {
    Program::ALL.into_iter().map(|p| (p, p.is_installed())).collect()
}

pub async fn state(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match settings::owner(&hub, &headers) {
        Ok(()) => Json(describe(&hub)).into_response(),
        Err(no) => no.into_response(),
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ProgramRestart"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Again {
    restart: String,
}

pub async fn restart(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body(&hub, request, 1024).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(Again { restart }) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "That makes no sense.").into_response();
    };
    match kept(&hub).get(&restart).and_then(|r| r.program()) {
        Some(keeper) => keeper.restart(),
        None => return (StatusCode::NOT_FOUND, "The server runs no program for that radio.").into_response(),
    }
    Json(describe(&hub)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radios::Radios;

    fn device(kind: Kind, runs: Runs) -> Device {
        Device { kind, runs: Some(runs), ..Radios::default().radios.remove(0) }
    }

    fn here(program: Program, driver: Option<&str>, serial: Option<&str>) -> Runs {
        Runs::Here { program, driver: driver.map(Into::into), serial: serial.map(Into::into) }
    }

    fn said(kind: Kind, runs: Runs) -> String {
        let d = device(kind, runs);
        let launch = Launch::new(&d, &d.bands[0], (4600, 4601)).expect("started here");
        launch.args().cloned().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn arguments_are_what_the_programs_expect() {
        let soapy = Program::SoapyConnector;
        assert_eq!(
            said(Kind::Sdrplay, here(soapy, None, Some("2003ABC"))),
            "--device driver=sdrplay,serial=2003ABC --port 4600 --control 4601 --frequency 3750000 --samplerate 500000 \
             --gain RFGR=3,IFGR=40 --antenna=Antenna A --settings=rfnotch_ctrl=true,dabnotch_ctrl=true"
        );
        assert!(said(Kind::Other, here(soapy, Some("bladerf"), None)).starts_with("--device driver=bladerf --port"));
        assert!(
            said(Kind::RtlSdr, here(Program::RtlConnector, None, Some("77")))
                .starts_with("--port 4600 --control 4601 --device 77 --frequency")
        );
        assert_eq!(said(Kind::RtlSdr, here(Program::RtlTcp, None, None)), "-a 127.0.0.1 -p 4600 -f 3750000 -s 500000");
    }

    #[test]
    fn another_stick_is_opened_anew_so_that_the_old_one_loses_its_voltage() {
        let way = |program, serial: &str| here(program, None, Some(serial)).way();
        assert_ne!(way(Program::RtlTcp, "1"), way(Program::RtlTcp, "2"));
        assert_eq!(way(Program::SoapyConnector, "1"), way(Program::SoapyConnector, "2"), "its program is told");
    }

    #[test]
    fn a_stick_is_started_where_it_has_to_be() {
        let begins = |stick, hz| {
            let d = Device { stick, ..device(Kind::RtlSdr, here(Program::RtlTcp, None, None)) };
            let band = Profile { center_hz: hz, ..d.bands[0].clone() };
            Launch::new(&d, &band, (4600, 4601)).expect("started here").begins[1].clone()
        };
        assert_eq!(begins(Some(Stick::V4), 7e6), "7000000");
        assert_eq!(begins(Some(Stick::Direct), 7e6), "24000000");
        assert_eq!(begins(Some(Stick::Upconverter(125e6)), 7e6), "132000000");
        assert_eq!(begins(Some(Stick::Upconverter(125e6)), 146e6), "146000000");
    }

    #[test]
    fn only_plain_words_become_arguments() {
        let ok = |kind, runs: Runs| runs.check(kind).is_ok();
        let soapy = Program::SoapyConnector;
        assert!(ok(Kind::Sdrplay, here(soapy, None, Some("00-1.B"))));
        assert!(ok(Kind::Other, here(soapy, Some("bladerf"), None)));
        for serial in ["", "a,driver=remote", "a b", "-x", "$(id)", "a=b", "é", &"1".repeat(65)] {
            assert!(!ok(Kind::Sdrplay, here(soapy, None, Some(serial))), "{serial}");
        }
        for driver in ["", "a,b", "UPPER", "a b", "../x"] {
            assert!(!ok(Kind::Other, here(soapy, Some(driver), None)), "{driver}");
        }
        assert!(!ok(Kind::Other, here(soapy, None, None)) && !ok(Kind::HackRf, here(soapy, Some("hackrf"), None)));
        assert!(!ok(Kind::HackRf, here(Program::RtlTcp, None, None)));
        let there = |host: &str, port| Runs::There { program: soapy, host: host.into(), port, control: None };
        assert!(ok(Kind::Sdrplay, there("::1", 4590)) && ok(Kind::Sdrplay, there("shack.local", 1)));
        assert!(!ok(Kind::Sdrplay, there("a b", 1)) && !ok(Kind::Sdrplay, there("host", 0)));
    }

    #[test]
    fn settings_survive_saving() {
        let there = Runs::There { program: Program::SoapyConnector, host: "h".into(), port: 1, control: Some(2) };
        for runs in [here(Program::SoapyConnector, None, Some("77")), there] {
            let radios = Radios { radios: vec![device(Kind::Sdrplay, runs)] };
            let text = toml::to_string(&radios).expect("writes");
            assert_eq!(Radios::parse(&text).unwrap_or_else(|e| panic!("{e:#}\n{text}")), radios);
        }
        let wrong = Radios { radios: vec![device(Kind::Sdrplay, here(Program::RtlTcp, None, None))] };
        assert!(format!("{:#}", wrong.check().expect_err("no stick")).contains("only for RTL-SDR"));
    }

    #[test]
    fn what_it_says_is_plain_and_short() {
        let mut heard = Vec::new();
        let text = format!("one\r\n\x1b[31mtwo\n\n{}\nlast", "x".repeat(5000));
        lines(text.as_bytes(), |line| heard.push(line));
        assert_eq!(heard, ["one", "[31mtwo", &"x".repeat(LONGEST_LINE), "last"]);
    }

    #[test]
    fn helpers_end_with_their_program() {
        let args = ["-c", "sleep 600 & echo $!; wait"];
        let mut running = start(Path::new("/bin/sh"), args).expect("a shell");
        let mut helper = String::new();
        let mut out = io::BufReader::new(running.child.stdout.take().expect("output"));
        io::BufRead::read_line(&mut out, &mut helper).expect("its number");
        assert!(!running.has_ended());
        running.end(FAREWELL).expect("ended");
        // Its place in /proc may stay a moment, as one that has ended.
        let state = || std::fs::read_to_string(format!("/proc/{}/stat", helper.trim())).unwrap_or_default();
        let until = Instant::now() + Duration::from_secs(3);
        while !(state().is_empty() || state().contains(") Z")) && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(state().is_empty() || state().contains(") Z"), "{}", state());
    }

    #[test]
    fn a_missing_program_is_trouble_not_a_crash() {
        // Never start the real one.
        if Program::RtlConnector.is_installed() {
            println!("skipped: rtl_connector is installed here");
            return;
        }
        let launch = Launch { program: Program::RtlConnector, ports: (1, 2), which: vec![], begins: vec![] };
        let keeper = Keeper::start(launch, Ports::free().expect("ports")).expect("a thread");
        let until = Instant::now() + Duration::from_secs(5);
        while keeper.seen().trouble.is_none() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        let seen = keeper.seen();
        assert_eq!((seen.starts, seen.since_ms), (0, None));
        assert!(seen.trouble.expect("trouble").contains("not installed"));
        let began = Instant::now();
        drop(keeper);
        assert!(began.elapsed() < Duration::from_millis(900), "it doesn't wait for the next try");
    }

    #[test]
    fn one_that_runs_but_sends_nothing_is_started_again() {
        // Never start the real one.
        if Program::RtlConnector.is_installed() {
            println!("skipped: rtl_connector is installed here");
            return;
        }
        let launch = Launch { program: Program::RtlConnector, ports: (1, 2), which: vec![], begins: vec![] };
        let keeper = Keeper::start(launch, Ports::free().expect("ports")).expect("a thread");
        let round = || lock(&keeper.shared.now).round;
        let Some(long_ago) = Instant::now().checked_sub(SILENT + Duration::from_secs(5)) else { return };
        lock(&keeper.shared.now).since = Some((long_ago, 0));
        keeper.hears(false);
        assert_eq!(round(), 0, "it has a while to begin again by itself");
        keeper.hears(true);
        assert!(lock(&keeper.shared.now).silent.is_none());
        lock(&keeper.shared.now).silent = Some(long_ago);
        keeper.hears(false);
        assert_eq!(round(), 1);
        assert!(keeper.seen().log.iter().any(|l| l.text.contains("sent nothing")));
    }

    #[test]
    fn a_radio_that_is_opened_anew_all_day_never_runs_out_of_ports() {
        for _ in 0..PORTS.len() {
            let ports = Ports::free().expect("there are always some");
            assert!(ports.both.0 != ports.both.1);
        }
    }

    #[test]
    fn two_servers_never_choose_the_same_ports() {
        // Neither program listens yet, so the ports themselves look free to both.
        let few = 19_000..19_004;
        let one = Ports::among(few.clone()).expect("two of four");
        let other = Ports::among(few.clone()).expect("the other two");
        let mut all = [one.both.0, one.both.1, other.both.0, other.both.1];
        all.sort_unstable();
        assert_eq!(all, [19_000, 19_001, 19_002, 19_003]);
        assert!(Ports::among(few.clone()).is_err());
        drop(one);
        assert!(Ports::among(few).is_ok(), "given back");
    }
}
