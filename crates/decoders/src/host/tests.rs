use super::*;
use cq_proto::{Mode, privacy::Topic};
use pool::Pool;
use std::{fs, io::Read as _, os::unix::fs::PermissionsExt, path::Path, time::Instant};

const RATE: u32 = 12_000;
const EPOCH: Epoch = Epoch { id: 1, center_hz: 7_150_000.0, rate: 480_000, started_ms: 1_000_000_007_000 };

const fn info(id: &'static str) -> DecoderInfo {
    let input = Input::Audio { mode: Mode::Usb, rate: RATE, low_hz: 100.0, high_hz: 3000.0 };
    DecoderInfo { id, name: "Test", about: "", topic: Topic::HamContact, input }
}

/// A program made of a few lines of shell.
fn script(folder: &Path, body: &str) -> Program {
    let path = folder.join("program");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("written");
    fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).expect("executable");
    Program { path, args: vec!["first".into()], files: &[], time_limit: Some(Duration::from_secs(5)) }
}

fn read(line: &str) -> Option<Reply> {
    let text = line.strip_prefix("got ")?.to_owned();
    Some(Reply { seconds: Some(0.5), offset_hz: 100.0, snr_db: None, drift: None, payload: Payload::Stream { text } })
}

fn name(ms: u64) -> String {
    format!("{ms}.wav")
}

fn texts(out: &[Decoded]) -> Vec<&str> {
    out.iter().map(|d| if let Payload::Stream { text } = &d.payload { text.as_str() } else { "" }).collect()
}

fn slots(info: &'static DecoderInfo, program: Program, workers: usize, capacity: usize) -> ProcessDecoder {
    let feed = Feed::Slots { every: Duration::from_secs(1), name };
    let mut decoder = ProcessDecoder::new(info, 7_074_000.0, Some(EPOCH), program, feed, Read::Lines(read));
    if let Feeder::Slots(slots) = &mut decoder.feeder {
        slots.use_pool(Pool::start(workers, capacity));
    }
    decoder
}

fn feed(decoder: &mut ProcessDecoder, seconds: f32, out: &mut Vec<Decoded>) {
    let first = decoder.clock.count();
    for n in 0..(seconds * 20.0) as u64 {
        let sample = (first + n * 600) * 40 + 9600;
        decoder.push(Samples::Audio(&[0.1; 600]), At { epoch: 1, sample }, out);
    }
}

#[test]
fn slots_follow_utc_and_leave_nothing_behind() {
    static INFO: DecoderInfo = info("test-slots");
    let folder = private_folder();
    let body = r#"echo "got $1 $2 $(stat -c %s $2) $(stat -c %a .) $(nice) $PWD ${CARGO:-clean}"; echo noise"#;
    let mut decoder = slots(&INFO, script(folder.path(), body), 2, 8);
    let mut out = Vec::new();
    // The epoch began on a full second and the first sample came 20 ms later.
    feed(&mut decoder, 3.5, &mut out);
    assert!(decoder.finish(Duration::from_secs(5), &mut out));
    out.sort_by_key(|d| d.at);
    assert_eq!(out.len(), 3);
    for (n, item) in out.iter().enumerate() {
        let words = texts(std::slice::from_ref(item))[0].split(' ').collect::<Vec<_>>();
        assert_eq!(words[0], "first");
        assert_eq!(words[1], format!("{}.wav", EPOCH.started_ms + 1000 * n as u64));
        assert_eq!(words[2], "24044", "a full second, padded at the start");
        assert_eq!((words[3], words[4], words[6]), ("700", "10", "clean"));
        assert!(!Path::new(words[5]).exists());
        // Half a second into the slot, in raw samples.
        assert!(item.at.sample.abs_diff(480_000 * n as u64 + 240_000) <= 1, "{:?}", item.at);
        assert_eq!(item.freq_hz, 7_074_100.0);
    }
    assert_eq!(health()["test-slots"], Health { done: 3, ..Health::default() });
}

#[test]
fn a_full_queue_is_reported() {
    static INFO: DecoderInfo = info("test-overload");
    let folder = private_folder();
    let mut decoder = slots(&INFO, script(folder.path(), "sleep 0.4; echo got it"), 1, 2);
    let mut out = Vec::new();
    feed(&mut decoder, 10.1, &mut out);
    assert!(decoder.finish(Duration::from_secs(8), &mut out));
    let health = &health()["test-overload"];
    assert!(health.overloaded >= 6, "{health:?}");
    assert_eq!(health.overloaded + health.done, 10, "every slot is accounted for");
    assert_eq!(out.len() as u64, health.done);
    assert!(health.last_problem.as_ref().is_some_and(|p| p.contains("skipped")));
}

#[test]
fn slow_and_broken_programs_are_stopped_and_reported() {
    static SLOW: DecoderInfo = info("test-slow");
    static BROKEN: DecoderInfo = info("test-broken");
    let (slow, broken) = (private_folder(), private_folder());
    let program = Program { time_limit: Some(Duration::from_millis(300)), ..script(slow.path(), "sleep 60") };
    let begun = Instant::now();
    for (info, program) in [(&SLOW, program), (&BROKEN, script(broken.path(), "echo got it; exit 3"))] {
        let mut out = Vec::new();
        let mut decoder = slots(info, program, 1, 4);
        feed(&mut decoder, 1.1, &mut out);
        assert!(decoder.finish(Duration::from_secs(5), &mut out));
        assert_eq!(out, []);
        assert_eq!((health()[info.id].failed, health()[info.id].waiting), (1, 0));
    }
    assert!(begun.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_helper_left_behind_does_not_block_the_worker() {
    static INFO: DecoderInfo = info("test-helper");
    let folder = private_folder();
    let mut decoder = slots(&INFO, script(folder.path(), "sleep 60 & echo got $!"), 1, 4);
    let (mut out, begun) = (Vec::new(), Instant::now());
    feed(&mut decoder, 1.1, &mut out);
    assert!(decoder.finish(Duration::from_secs(5), &mut out));
    assert!(begun.elapsed() < Duration::from_secs(3));
    assert_eq!(out.len(), 1);
    let helper = Path::new("/proc").join(texts(&out)[0]).join("cmdline");
    std::thread::sleep(Duration::from_millis(100));
    assert!(fs::read(helper).map_or(true, |line| line.is_empty()), "it still runs");
}

#[test]
fn folders_left_by_a_crash_are_removed_and_nothing_else() {
    let place = private_folder();
    let (left, other) = (place.path().join("cqusdr-old"), place.path().join("notes"));
    fs::create_dir(&left).expect("made");
    fs::write(left.join("sound.wav"), "x").expect("written");
    fs::write(&other, "x").expect("written");
    program::clear(place.path()).expect("cleared");
    assert!(!left.exists() && other.exists());
}

#[test]
fn a_reset_forgets_old_slots() {
    static INFO: DecoderInfo = info("test-reset");
    let folder = private_folder();
    let mut decoder = slots(&INFO, script(folder.path(), "sleep 0.2; echo got it"), 1, 8);
    let mut out = Vec::new();
    feed(&mut decoder, 3.1, &mut out);
    decoder.reset();
    std::thread::sleep(Duration::from_millis(600));
    feed(&mut decoder, 0.1, &mut out);
    assert_eq!(out, []);
}

/// Push small blocks until something came back `n` times.
fn stream_until(decoder: &mut ProcessDecoder, n: usize, patience: Duration) -> Vec<Decoded> {
    let (mut out, begun) = (Vec::new(), Instant::now());
    while out.len() < n && begun.elapsed() < patience {
        feed(decoder, 0.05, &mut out);
        std::thread::sleep(Duration::from_millis(10));
    }
    out
}

fn stream(info: &'static DecoderInfo, program: Program, read: Read) -> ProcessDecoder {
    let program = Program { time_limit: None, ..program };
    ProcessDecoder::new(info, 7_074_000.0, Some(EPOCH), program, Feed::Stream(Format::I16), read)
}

#[test]
fn the_lines_that_were_understood_are_passed_on_as_they_were() {
    static INFO: DecoderInfo = info("test-raw");
    let folder = private_folder();
    let body = r#"while head -c 1200 | grep -q .; do echo; printf 'got \351 \n'; done"#;
    let (told, lines) = std::sync::mpsc::channel();
    let raw: RawLines = Arc::new(move |line| drop(told.send(line.to_vec())));
    let mut decoder = stream(&INFO, script(folder.path(), body), Read::Lines(read)).telling(raw);
    stream_until(&mut decoder, 1, Duration::from_secs(5));
    assert_eq!(lines.recv_timeout(Duration::from_secs(5)).expect("a line"), b"got \xe9 ");
}

#[test]
fn a_stream_is_read_and_its_program_ends_with_it() {
    static INFO: DecoderInfo = info("test-stream");
    fn json(value: &serde_json::Value) -> Option<Reply> {
        read(value.get("text")?.as_str()?)
    }
    let folder = private_folder();
    let body = r#"while head -c 1200 | grep -q .; do echo "{\"text\": \"got $$\"}"; echo "not json"; done"#;
    let mut decoder = stream(&INFO, script(folder.path(), body), Read::Json(json));
    let out = stream_until(&mut decoder, 3, Duration::from_secs(5));
    assert!(out.len() >= 3);
    assert_eq!(out[0].at.sample, 9600 + 240_000);
    let process = Path::new("/proc").join(texts(&out)[0]);
    assert!(process.exists());
    drop(decoder);
    assert!(!process.exists());
}

#[test]
fn a_stream_program_is_started_again() {
    static INFO: DecoderInfo = info("test-restart");
    let folder = private_folder();
    let mut decoder = stream(&INFO, script(folder.path(), "head -c 100 >/dev/null; echo got it"), Read::Lines(read));
    let out = stream_until(&mut decoder, 2, Duration::from_secs(8));
    assert_eq!(texts(&out), ["it", "it"]);
    let health = &health()["test-restart"];
    assert!(health.restarts >= 1 && health.last_problem.is_some(), "{health:?}");
}

#[test]
fn a_stream_that_is_not_read_reports_overload() {
    static INFO: DecoderInfo = info("test-stuck");
    let folder = private_folder();
    let mut decoder = stream(&INFO, script(folder.path(), "sleep 60"), Read::Lines(read));
    let mut out = Vec::new();
    feed(&mut decoder, 30.0, &mut out);
    assert!(health()["test-stuck"].overloaded > 100);
    let begun = Instant::now();
    drop(decoder);
    assert!(begun.elapsed() < Duration::from_secs(1));
}

#[test]
fn a_program_finds_only_the_system_and_its_own_folder() {
    let (home, own) = (private_folder(), private_folder());
    let secret = home.path().join("owner-key");
    let made = home.path().join("made");
    fs::write(&secret, "secret").expect("written");
    let body = "cat $2 2>&1; echo x > $2; echo y > $3; echo kept > here; cat here; ulimit -n; ulimit -c";
    let mut running = script(own.path(), body)
        .start(own.path(), &[&secret, &made].map(|p| p.to_str().expect("a path")), std::process::Stdio::null())
        .expect("starts");
    let mut said = String::new();
    running.child.stdout.take().expect("its words").read_to_string(&mut said).expect("text");
    running.stop().expect("ends");
    assert!(!said.contains("secret") && said.contains("ermission denied"), "{said}");
    assert_eq!(fs::read_to_string(&secret).expect("still there"), "secret");
    assert!(!made.exists());
    assert!(said.ends_with("kept\n256\n0\n"), "{said}");
}

#[test]
fn a_program_never_runs_without_its_limits() {
    for _ in 0..50 {
        let mut command = program::limited();
        let said = command.args(["sh", "-c", "ulimit -n; ulimit -c; ulimit -d; ulimit -Hn"]).output().expect("runs");
        assert_eq!(String::from_utf8_lossy(&said.stdout), "256\n0\n2097152\n256\n");
    }
}

#[test]
fn finds_programs() {
    assert!(find_program(Path::new("sh")).is_ok_and(|p| p.is_absolute()));
    assert!(find_program(Path::new("no-such-program")).is_err_and(|e| e.contains("not installed")));
    assert!(find_program(Path::new("/etc/passwd")).is_err_and(|e| e.contains("cannot be run")));
}

fn private_folder() -> tempfile::TempDir {
    program::private_folder().expect("a temporary folder")
}
