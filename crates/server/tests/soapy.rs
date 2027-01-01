//! `programs/radio/cqusdr-soapy.c` with a radio that isn't there (`soapy-tone.cpp`): what the
//! server asks for arrives, and what happens when something goes wrong. Skipped, saying so,
//! without a compiler or SoapySDR's headers (`libsoapysdr-dev`).
//!
//! Only ever asks for the driver `cqtone`, and SoapySDR is shown no other, so no real radio
//! can be touched.

use cq_proto::{Iq, IqSource, source::Setup};
use cq_radio::ConnectorSource;
use std::{
    fs,
    hash::{BuildHasher, Hasher, RandomState},
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

const TONE: f64 = 7.2e6;
const PATIENCE: Duration = Duration::from_secs(20);

/// The folder with the program and the made-up radio, built once.
fn built() -> Option<&'static Path> {
    static BUILT: OnceLock<Option<PathBuf>> = OnceLock::new();
    let built = BUILT.get_or_init(|| {
        let asked = Command::new("pkg-config").args(["--cflags", "--libs", "SoapySDR"]).output().ok();
        let flags = asked.filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())?;
        let flags: Vec<&str> = flags.split_whitespace().collect();
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("soapy-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let run = |compiler: &str, args: &[&str], from: &str, to: &str| -> Option<()> {
            let mut command = Command::new(compiler);
            command.args(args).arg("-o").arg(folder.join(to)).arg(root.join(from)).args(&flags);
            let made = command.args(["-lm", "-lpthread"]).output().ok()?;
            assert!(made.status.success(), "{from}: {}", String::from_utf8_lossy(&made.stderr));
            Some(())
        };
        let strict = ["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror"];
        run("gcc", &strict, "../../programs/radio/cqusdr-soapy.c", "cqusdr-soapy")?;
        run("g++", &["-std=c++14", "-O2", "-shared", "-fPIC"], "tests/soapy-tone.cpp", "tone.so")?;
        Some(folder)
    });
    if built.is_none() {
        println!("skipped: gcc, g++, pkg-config and SoapySDR's headers (libsoapysdr-dev) are not all installed");
    }
    built.as_deref()
}

/// The made-up radio, with files of its own.
struct Tone {
    folder: tempfile::TempDir,
}

impl Tone {
    fn new() -> Option<Self> {
        let built = built()?;
        let folder = tempfile::tempdir().expect("a folder");
        fs::copy(built.join("tone.so"), folder.path().join("tone.so")).expect("copied");
        // No copy: Linux starts none that another test's new process still has open for writing.
        symlink(built.join("cqusdr-soapy"), folder.path().join("cqusdr-soapy")).expect("a link");
        Some(Self { folder })
    }

    fn seen_by(&self, command: &mut Command) {
        command.env("SOAPY_SDR_ROOT", "/nowhere").env("SOAPY_SDR_PLUGIN_PATH", self.folder.path());
    }

    fn command(&self) -> Command {
        let mut command = Command::new(self.folder.path().join("cqusdr-soapy"));
        self.seen_by(&mut command);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().expect("it runs")
    }

    fn start(&self, more: &[&str]) -> Running {
        let (data, control) = free_addresses();
        let mut command = self.command();
        command.args(["--device", "driver=cqtone,serial=T1", "--port", &data.port().to_string()]);
        command
            .args(["--control", &control.port().to_string(), "--listen", &data.ip().to_string()])
            .args(more)
            .stderr(Stdio::piped());
        let mut child = command.spawn().expect("it starts");
        let said = Arc::new(Mutex::new(String::new()));
        let (ours, from) = (said.clone(), child.stderr.take().expect("its words"));
        thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                ours.lock().expect("not poisoned").push_str(&format!("{line}\n"));
            }
        });
        let running = Running { child, data, control, said };
        running.until_said("Ready with");
        running
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.folder.path().join("calls")).unwrap_or_default()
    }

    fn order(&self, what: &str) {
        fs::write(self.folder.path().join("new"), what).expect("written");
        fs::rename(self.folder.path().join("new"), self.folder.path().join("orders")).expect("in place");
    }
}

struct Running {
    child: Child,
    data: SocketAddr,
    control: SocketAddr,
    said: Arc<Mutex<String>>,
}

impl Running {
    fn said(&self) -> String {
        self.said.lock().expect("not poisoned").clone()
    }

    fn until_said(&self, words: &str) {
        until(words, || self.said().contains(words), || self.said());
    }

    fn source(&self, center_hz: f64, rate: u32) -> ConnectorSource {
        ConnectorSource::new(self.data, self.control, center_hz, rate).expect("a band")
    }

    fn commands(&self) -> TcpStream {
        TcpStream::connect(self.control).expect("connects")
    }

    fn ends(&mut self) -> Option<i32> {
        let from = Instant::now();
        while from.elapsed() < PATIENCE {
            if let Some(status) = self.child.try_wait().expect("ours") {
                // Its last words may still be on their way.
                thread::sleep(Duration::from_millis(100));
                return status.code();
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("it goes on: {}", self.said());
    }

    fn told_to_end(&mut self) -> Option<i32> {
        terminate(self.child.id());
        self.ends()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Two that nobody else has: at an address of this computer picked at random, and below the
/// ports that Linux hands out, which another test could be given in the meantime.
fn free_addresses() -> (SocketAddr, SocketAddr) {
    let [a, b, c, d, e, ..] = RandomState::new().build_hasher().finish().to_le_bytes();
    let port = 10_000 + u16::from_le_bytes([d, e]) % 5000 * 2;
    let ip = Ipv4Addr::new(127, a, b, c.clamp(3, 250));
    ((ip, port).into(), (ip, port + 1).into())
}

fn terminate(pid: u32) {
    assert!(Command::new("sh").args(["-c", &format!("kill -TERM {pid}")]).status().expect("a shell").success());
}

fn until(what: &str, done: impl Fn() -> bool, now: impl Fn() -> String) {
    let from = Instant::now();
    while !done() {
        assert!(from.elapsed() < PATIENCE, "waited for {what}: {}", now());
        thread::sleep(Duration::from_millis(20));
    }
}

/// How far the tone is from the center, and how loud, over so many samples that come next.
fn tone(source: &mut ConnectorSource, many: usize) -> (f64, f64) {
    let (mut all, mut epoch) = (Vec::<Iq>::new(), None);
    let from = Instant::now();
    while all.len() < many {
        assert!(from.elapsed() < PATIENCE, "only {} samples", all.len());
        let Ok(chunk) = source.read() else { continue };
        if epoch.replace(chunk.epoch) != Some(chunk.epoch) {
            all.clear();
        }
        // Silence stands for what was lost.
        all.extend(chunk.samples.iter().filter(|z| z.norm() > 0.0));
    }
    let rate = f64::from(epoch.expect("one").rate);
    let loud = all.iter().map(|z| f64::from(z.norm())).sum::<f64>() / all.len() as f64;
    (turning(&all) * rate, loud)
}

/// Turns for each sample. In 64 bits, or small differences get lost in a long sum.
fn turning(samples: &[Iq]) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for z in samples.windows(2).map(|z| z[1] * z[0].conj()) {
        re += f64::from(z.re);
        im += f64::from(z.im);
    }
    im.atan2(re) / std::f64::consts::TAU
}

fn is_near(seen: f64, wanted: f64, within: f64) {
    assert!((seen - wanted).abs() <= within, "{seen} and not {wanted}");
}

#[test]
fn frequency_rate_and_gain_arrive() {
    let Some(radio) = Tone::new() else { return };
    let mut program = radio.start(&[]);
    let mut source = program.source(7.15e6, 500_000);
    let mut setup = Setup {
        antenna: Some("Loop".into()),
        gain: "RFGR=3,IFGR=31".into(),
        settings: Some("rfnotch_ctrl=true,dabnotch_ctrl=true".into()),
        ..Setup::default()
    };
    source.set_up(&setup);
    let (offset, loud) = tone(&mut source, 100_000);
    is_near(offset, TONE - 7.15e6, 50.0);
    is_near(loud, 0.05, 0.001);

    // More samples, and another center.
    source.tune(7.3e6, 1_000_000).expect("a band");
    is_near(tone(&mut source, 200_000).0, TONE - 7.3e6, 50.0);
    // By the automatic, which the made-up radio leaves at 6 dB less, and by one number.
    setup.gain = "auto".into();
    source.set_up(&setup);
    thread::sleep(Duration::from_millis(300));
    while !source.read().expect("samples").samples.iter().all(|z| (z.norm() - 0.2506).abs() < 0.001) {}
    // Its clock is 10 ppm off, which the made-up radio doesn't correct by itself.
    setup.ppm = 10.0;
    source.set_up(&setup);
    until("the correction", || radio.calls().contains("center 7299927"), || radio.calls());

    let calls = radio.calls();
    for call in
        ["antenna Loop", "gain by hand", "gain RFGR 3", "gain IFGR 31", "setting rfnotch_ctrl=true", "gain auto"]
    {
        assert!(calls.contains(call), "{call}: {calls}");
    }
    assert!(calls.contains("rate 500000") && calls.contains("center 7150000") && calls.contains("rate 1000000"));
    assert!(!calls.contains("dabnotch") && !calls.contains("while it was sending"), "{calls}");
    assert!(program.said().contains("no setting called dabnotch_ctrl"), "{}", program.said());
    assert_eq!(calls.matches("setting rfnotch").count(), 1, "what is so already is left alone");

    assert_eq!(program.told_to_end(), Some(0), "{}", program.said());
    assert!(radio.calls().ends_with("stream closed\nclose\n"), "{}", radio.calls());
    assert!(program.said().contains("The radio is free again."));
}

/// Samples of a band nobody asked for would be taken for those of the one that was.
#[test]
fn nothing_is_sent_while_the_radio_is_elsewhere() {
    let Some(radio) = Tone::new() else { return };
    let program = radio.start(&["--frequency", "7150000", "--samplerate=500000"]);
    let mut samples = TcpStream::connect(program.data).expect("connects");
    samples.set_read_timeout(Some(Duration::from_secs(5))).expect("set");
    let mut control = program.commands();
    let mut some = [0; 4096];
    samples.read_exact(&mut some).expect("samples");
    for (wrong, words, right) in [
        ("samp_rate:333000", "does not take 333000 samples per second: no such rate", "samp_rate:500000"),
        ("center_freq:1950000000", "at 7150000 Hz and not at 1950000000", "center_freq:7150000"),
        ("center_freq:3000000000", "does not tune to 3000000000 Hz", "center_freq:7150000"),
    ] {
        writeln!(control, "{wrong}").expect("sent");
        program.until_said(words);
        samples.set_read_timeout(Some(Duration::from_millis(300))).expect("set");
        // What was on its way comes, and then nothing.
        let from = Instant::now();
        while samples.read(&mut some).is_ok_and(|n| n > 0) {
            assert!(from.elapsed() < Duration::from_secs(5), "{wrong}: it goes on");
        }
        samples.set_read_timeout(Some(Duration::from_secs(5))).expect("set");
        writeln!(control, "{right}").expect("sent");
        samples.read_exact(&mut some).expect("samples again");
    }
}

#[test]
fn strange_commands_do_no_harm() {
    let Some(radio) = Tone::new() else { return };
    let mut program = radio.start(&["--frequency", "7150000", "--samplerate", "500000", "--gain", "-12"]);
    let mut control = program.commands();
    let before = radio.calls();
    for line in [
        "center_freq:nan",
        "center_freq:-5",
        "center_freq:1e400",
        "samp_rate:0",
        "samp_rate:",
        "rf_gain:RFGR=3,IFGR",
        "rf_gain:RFGR=x",
        "rf_gain:",
        "ppm:1e9",
        "settings:=,=",
        "settings:a b=c",
        "no colon",
        ":",
        "make:driver=sdrplay",
        "\x1b[31mred",
    ] {
        writeln!(control, "{line}").expect("sent");
    }
    control.write_all(&[b'x'; 100_000]).expect("sent");
    control.write_all(b"\nsettings:").expect("sent");
    control.write_all("a=b,".repeat(40).as_bytes()).expect("sent");
    control.write_all(b"\n\0\xff\n\nantenna:None such\ncenter_freq:7100000\r\n").expect("sent");
    until("the last one", || radio.calls().contains("center 7100000"), || program.said());
    assert_eq!(radio.calls().replace("center 7100000\n", ""), before, "nothing else was changed");
    let said = program.said();
    assert!(said.contains("makes no sense") && said.contains("too long or no plain text"), "{said}");
    assert!(said.contains("no antenna called None such. It has: RX, Loop. It stays at RX"), "{said}");
    assert!(!said.contains('\x1b'));

    // More than it has places for, and some that are gone at once.
    let crowd: Vec<_> =
        (0..20).flat_map(|_| [TcpStream::connect(program.data), TcpStream::connect(program.control)]).collect();
    until("the crowd", || program.said().contains("turned away"), || program.said());
    drop(crowd);
    // Nobody can fill its log.
    for _ in 0..5000 {
        if writeln!(control, "nonsense").is_err() {
            control = program.commands();
        }
    }
    let mut source = program.source(7.15e6, 500_000);
    is_near(tone(&mut source, 50_000).0, TONE - 7.15e6, 50.0);
    assert!(program.said().lines().count() < 100, "{}", program.said());
    assert!(program.child.try_wait().expect("ours").is_none());
}

/// A page in the browser of whoever sits at this computer can send to any port of it, without
/// seeing the answer. What it wants to say comes after the lines of its browser.
#[test]
fn no_page_in_a_browser_can_command_it() {
    let Some(radio) = Tone::new() else { return };
    let program = radio.start(&["--frequency", "7150000", "--samplerate", "500000"]);
    for path in ["/".to_owned(), format!("/{}", "x".repeat(2000))] {
        let body = "center_freq:14100000\nsettings:rfnotch_ctrl=true\n";
        let mut page = program.commands();
        let head = "Host: 127.0.0.1\r\nOrigin: http://receiver.example\r\nContent-Type: text/plain\r\n";
        write!(page, "POST {path} HTTP/1.1\r\n{head}Content-Length: {}\r\n\r\n{body}", body.len()).expect("sent");
        page.set_read_timeout(Some(PATIENCE)).expect("set");
        // Either way of hanging up will do.
        assert!(!page.read(&mut [0; 1]).is_ok_and(|n| n > 0), "an answer");
    }
    let mut control = program.commands();
    writeln!(control, "center_freq:7100000").expect("sent");
    until("the last one", || radio.calls().contains("center 7100000"), || program.said());
    assert!(!radio.calls().contains("14100000") && !radio.calls().contains("rfnotch"), "{}", radio.calls());
    assert!(program.said().contains("is a browser"), "{}", program.said());
}

/// The made-up radio stays where it is above 1.9 GHz, so here only the correction gets it there.
#[test]
fn a_correction_can_bring_the_radio_back() {
    let Some(radio) = Tone::new() else { return };
    let mut program = radio.start(&["--frequency", "7150000", "--samplerate", "500000"]);
    let mut control = program.commands();
    writeln!(control, "center_freq:1900010000").expect("sent");
    program.until_said("and not at 1900010000");
    // Longer than a radio may be silent, as it isn't asked for samples now.
    thread::sleep(Duration::from_millis(6500));
    let mut samples = TcpStream::connect(program.data).expect("connects");
    samples.set_read_timeout(Some(Duration::from_secs(5))).expect("set");
    writeln!(control, "ppm:10").expect("sent");
    samples.read_exact(&mut [0; 400_000]).expect("samples");
    assert!(program.child.try_wait().expect("ours").is_none(), "{}", program.said());
}

#[test]
fn a_slow_reader_loses_samples_and_holds_nobody_up() {
    let Some(radio) = Tone::new() else { return };
    let program = radio.start(&["--frequency", "7150000", "--samplerate", "4000000", "--gain", "RFGR=0,IFGR=20"]);
    let mut slow = TcpStream::connect(program.data).expect("connects");
    let mut gone = TcpStream::connect(program.data).expect("connects");
    gone.read_exact(&mut [0; 100]).expect("samples");
    drop(gone);
    let mut source = program.source(7.15e6, 4_000_000);
    is_near(tone(&mut source, 8_000_000).1, 0.5, 0.001);
    program.until_said("is too slow");
    // It still gets I and Q in their places: turned around, the tone would be on the other side.
    let mut bytes = vec![0; 80_000_000];
    slow.read_exact(&mut bytes).expect("samples");
    let part = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let all: Vec<Iq> = bytes.as_chunks::<8>().0.iter().map(|b| Iq::new(part(&b[..4]), part(&b[4..]))).collect();
    is_near(turning(&all[all.len() - 100_000..]) * 4e6, TONE - 7.15e6, 50.0);

    // One that takes nothing at all is let go.
    until("its end", || program.said().contains("took nothing for 10 seconds"), || program.said());
}

#[test]
fn what_goes_wrong_with_the_radio_is_said() {
    let Some(radio) = Tone::new() else { return };
    let band = ["--frequency", "7150000", "--samplerate", "500000"];
    let mut program = radio.start(&band);
    let mut source = program.source(7.15e6, 500_000);
    tone(&mut source, 10_000);
    radio.order("overflow");
    program.until_said("lost samples 1 times");
    tone(&mut source, 10_000);
    radio.order("gone");
    assert_eq!(program.ends(), Some(4));
    assert!(program.said().contains("The radio is gone"), "{}", program.said());
    assert!(radio.calls().ends_with("close\n"));

    radio.order("none");
    let mut program = radio.start(&band);
    radio.order("silent");
    assert_eq!(program.ends(), Some(4));
    let said = program.said();
    assert!(said.contains("Beginning again") && said.contains("nothing for 6 seconds"), "{said}");
}

#[test]
fn mistakes_end_it_before_a_radio_is_touched() {
    let Some(radio) = Tone::new() else { return };
    let taken = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = taken.local_addr().expect("bound").port().to_string();
    let tone = "driver=cqtone";
    for (args, status, words) in [
        (vec![], 1, "Say which radio"),
        (vec!["--device", "serial=T1"], 1, "Say which radio"),
        (vec!["--find="], 1, "Say which radio"),
        (vec!["--device", tone], 1, "a port of their own"),
        (vec!["--device", tone, "--port", "70000", "--control", "1"], 1, "a port of their own"),
        (vec!["--device", tone, "--port", &port, "--control", "1"], 2, "can't be used"),
        (vec!["--device", tone, "--port", "1", "--control", "2", "--listen", "here"], 2, "not an address"),
        (vec!["--unknown"], 1, "--unknown"),
    ] {
        let seen = radio.run(&args);
        let said = String::from_utf8_lossy(&seen.stderr).into_owned();
        assert!(seen.status.code() == Some(status) && said.contains(words), "{args:?}: {:?} {said}", seen.status);
    }
    assert_eq!(radio.calls(), "");
    let (data, control) = free_addresses();
    let (data, control) = (data.port().to_string(), control.port().to_string());
    let seen = radio.run(&["--device", "driver=cqtone,serial=T2", "--port", &data, "--control", &control]);
    assert_eq!(seen.status.code(), Some(3), "{}", String::from_utf8_lossy(&seen.stderr));
}

#[test]
fn it_answers_at_one_address_only() {
    let Some(radio) = Tone::new() else { return };
    let program = radio.start(&[]);
    for (port, what) in [(program.data.port(), "samples"), (program.control.port(), "commands")] {
        TcpStream::connect((program.data.ip(), port)).expect(what);
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "{what}");
    }
}

/// The server starts it, hears it, and starts it again when it ends.
#[test]
fn the_server_uses_it_before_the_other_one() {
    let Some(radio) = Tone::new() else { return };
    let (bin, data) = (radio.folder.path().join("bin"), radio.folder.path().join("data"));
    for folder in [&bin, &data] {
        fs::create_dir(folder).expect("a folder");
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    for name in ["sh", "setpriv"] {
        let Some(real) = std::env::split_paths(&path).map(|f| f.join(name)).find(|p| p.is_file()) else {
            println!("skipped: {name} is not installed");
            return;
        };
        symlink(real, bin.join(name)).expect("a link");
    }
    symlink(radio.folder.path().join("cqusdr-soapy"), bin.join("cqusdr-soapy")).expect("a link");
    symlink("/bin/false", bin.join("soapy_connector")).expect("a link");
    let radios = "[[radios]]\nid = \"tone\"\nname = \"Tone\"\nkind = \"other\"\non = true\n[radios.runs]\n\
        where = \"here\"\nprogram = \"soapy_connector\"\ndriver = \"cqtone\"\n[[radios.bands]]\nid = \"40m\"\n\
        name = \"40 m\"\nlow_hz = 7000000.0\nhigh_hz = 7300000.0\ncenter_hz = 7150000.0\nrate = 500000\n";
    fs::write(data.join("radios.toml"), radios).expect("written");

    let server = |more: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cqusdr"));
        radio.seen_by(&mut command);
        command
            .args(["--listen", "127.0.0.1:0", "--history-gb", "0.05", "--data"])
            .arg(&data)
            .args(more)
            .env("PATH", &bin);
        command
    };
    let checked = server(&["--check"]).output().expect("it runs");
    let text = String::from_utf8_lossy(&checked.stdout).into_owned();
    let line = text.lines().find(|l| l.contains("Radio Tone: ")).unwrap_or_else(|| panic!("{text}"));
    assert!(line.starts_with("ok ") && line.contains("where 500,000 are set"), "{line}");
    assert!(radio.calls().ends_with("close\n"), "{}", radio.calls());

    let mut child = server(&[]).stderr(Stdio::piped()).spawn().expect("the server starts");
    let mut lines = BufReader::new(child.stderr.take().expect("its log")).lines().map_while(Result::ok);
    let said = Arc::new(Mutex::new(String::new()));
    let at = lines.find_map(|l| Some(l.split_once("listening on http://")?.1.trim().to_owned())).expect("it listens");
    let ours = said.clone();
    thread::spawn(move || lines.for_each(|l| ours.lock().expect("not poisoned").push_str(&format!("{l}\n"))));
    let hears = || {
        let mut socket = TcpStream::connect(&at).expect("connects");
        write!(socket, "GET /healthz HTTP/1.0\r\nHost: {at}\r\n\r\n").expect("sent");
        let mut answer = String::new();
        socket.read_to_string(&mut answer).expect("an answer");
        answer.split(' ').nth(1) == Some("200")
    };
    let log = || said.lock().expect("not poisoned").clone();
    until("samples", hears, log);
    let opened = radio.calls().matches("open").count();
    radio.order("gone");
    until("its end", || log().contains("cqusdr-soapy ended with exit status: 4"), log);
    radio.order("none");
    until("another start", || radio.calls().matches("open").count() > opened, log);
    until("samples again", hears, log);
    terminate(child.id());
    assert!(child.wait().expect("ends").success());
    assert!(radio.calls().ends_with("stream closed\nclose\n"), "the radio was let go: {}", radio.calls());
}

#[test]
fn it_lists_radios_as_the_server_reads_them() {
    let Some(radio) = Tone::new() else { return };
    let text = |args: &[&str]| String::from_utf8(radio.run(args).stdout).expect("text");
    let list = text(&["--find=driver=cqtone"]);
    assert_eq!(list, "Found device 0\n  driver = cqtone\n  label = Made-up tone [1m\n  serial = T1\n");
    assert_eq!(text(&["--find=driver=another"]), "No radio was found.\n");
    assert_eq!(radio.calls(), "", "looking opens nothing");
}
