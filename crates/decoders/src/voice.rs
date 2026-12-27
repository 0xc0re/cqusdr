//! Digital voice and broadcasts through an outside program: radio signal in,
//! sound and the names of those who talk out. The program is `digital-voice`, and what it
//! writes is described in `programs/digital-voice.py`.

use crate::{
    dab,
    host::{PrivateFolder, Program, ROOM, Running, find_program, private_folder},
};
use cq_proto::{Iq, Mode};
use serde_json::Value;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::Stdio,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        mpsc::{SyncSender, TrySendError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

/// What the program is given for a mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Diet {
    id: &'static str,
    /// Samples per second, and how each is written.
    pub rate: u32,
    format: Format,
    /// Which of many programs, for modes that mix them.
    program: Option<u32>,
    /// The middle of the signal. Only for DAB is it not the tuned frequency.
    pub center_hz: f64,
    /// What is let through, as offsets from `center_hz`.
    pub low_hz: f64,
    pub high_hz: f64,
    /// Samples in one of its frames. When some must be left out, whole frames are, because
    /// the program looks for the next one where the last ended.
    frame: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Format {
    Floats,
    /// 8 bits, filled well whatever the signal's strength.
    Bytes,
}

/// Amateurs talk on the lower side below 10 MHz, but not around 5.3 MHz.
fn is_lower_side(freq_hz: f64) -> bool {
    freq_hz < 10e6 && !(5.3e6..5.41e6).contains(&freq_hz)
}

/// None when `mode` isn't digital, or isn't sent at this frequency.
pub fn diet(mode: Mode, freq_hz: f64) -> Option<Diet> {
    let channel = |id| Diet {
        id,
        rate: 48_000,
        format: Format::Floats,
        program: None,
        center_hz: freq_hz,
        low_hz: -6250.0,
        high_hz: 6250.0,
        frame: 1,
    };
    let upper = |id| Diet { rate: 8000, low_hz: 200.0, high_hz: 2800.0, ..channel(id) };
    // nrsc5 expects 1,488,375 and follows a difference this small.
    let hd =
        |id| Diet { rate: 1_488_400, format: Format::Bytes, low_hz: -200_000.0, high_hz: 200_000.0, ..channel(id) };
    Some(match mode {
        Mode::Dmr => channel("dmr"),
        Mode::Dstar => channel("dstar"),
        Mode::Ysf => channel("ysf"),
        Mode::Nxdn => channel("nxdn"),
        Mode::P25 => channel("p25"),
        Mode::M17 => channel("m17"),
        Mode::FreeDv if is_lower_side(freq_hz) => Diet { low_hz: -2800.0, high_hz: -200.0, ..upper("freedv") },
        Mode::FreeDv => upper("freedv"),
        // On the upper side everywhere since FreeDV 3. Older ones on the lower side, 3 kHz
        // higher, fill the same place, and the program reads them mirrored.
        Mode::Rade => upper("rade"),
        // Its program finds nothing below 72 kHz.
        Mode::Tetra => Diet { rate: 96_000, low_hz: -12_500.0, high_hz: 12_500.0, ..channel("tetra") },
        // Frames of 400 ms.
        Mode::Drm => Diet { low_hz: -5000.0, high_hz: 5000.0, frame: 19_200, ..channel("drm") },
        Mode::Dab => {
            let place = dab::place(freq_hz)?;
            Diet {
                rate: 2_048_000,
                program: Some(place.program),
                center_hz: place.block_hz,
                low_hz: -dab::REACH_HZ,
                high_hz: dab::REACH_HZ,
                // 96 ms
                frame: 196_608,
                ..channel("dab")
            }
        }
        Mode::Hd1 => hd("hd1"),
        Mode::Hd2 => hd("hd2"),
        Mode::Hd3 => hd("hd3"),
        Mode::Hd4 => hd("hd4"),
        _ => return None,
    })
}

impl Diet {
    fn frame_bytes(&self) -> usize {
        self.frame
            * match self.format {
                Format::Floats => 8,
                Format::Bytes => 2,
            }
    }
}

/// Blocks of 20 ms that may wait for it, two seconds while it starts.
const WAITING: usize = 100;
/// Seconds of sound kept at most. More means someone stopped listening.
const LONGEST_S: usize = 3;
/// Sound comes in lumps, so gather this part of a second before letting it out.
const HEAD_START: usize = 8;
/// After it died, wait before starting it again.
const PATIENCE: Duration = Duration::from_secs(10);
/// Choosing a mode or passing by lasts only a moment, so don't start it at once.
const SETTLE: Duration = Duration::from_millis(250);
/// The same talker is news again after this long.
const NEWS_AGAIN: Duration = Duration::from_secs(20);

fn program() -> Result<PathBuf, String> {
    find_program("digital-voice".as_ref())
}

/// Why digital voice can't be heard here, if it can't.
pub fn unavailable() -> Option<String> {
    program().err()
}

/// Every kind the program may know, by the name it and the page have for it.
const KINDS: [&str; 15] =
    ["dmr", "dstar", "ysf", "nxdn", "p25", "m17", "freedv", "rade", "tetra", "drm", "dab", "hd1", "hd2", "hd3", "hd4"];
/// Trying them takes a second or two.
const LOOK_AT_MOST: Duration = Duration::from_secs(20);
static MISSING: OnceLock<Vec<&str>> = OnceLock::new();

/// Ask the program once which kinds it can turn into speech, since each needs more
/// programs that may not be there. Waits for the answer.
pub fn look() {
    let _ = MISSING.get_or_init(|| match works() {
        Ok(works) => {
            let has = |kind: &str| works.split_whitespace().any(|w| w == kind);
            KINDS.into_iter().filter(|kind| !has(kind)).collect()
        }
        // An older program, or none. The second is told in another way.
        Err(e) => {
            tracing::warn!("can't tell which digital voice works: {e}");
            Vec::new()
        }
    });
}

/// The kinds that can't be heard here although others can.
pub fn missing() -> &'static [&'static str] {
    MISSING.get().map_or(&[], Vec::as_slice)
}

fn works() -> Result<String, String> {
    let program = Program { path: program()?, args: vec!["modes".into()], files: &[], time_limit: None, room: ROOM };
    let folder = private_folder().map_err(|e| e.to_string())?;
    let mut running = program.start(folder.path(), &[], Stdio::null()).map_err(|e| e.to_string())?;
    let stdout = running.child.stdout.take().ok_or("it has no output")?;
    let (tell, told) = sync_channel(1);
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout.take(1000)).read_line(&mut line);
        let _ = tell.send(line);
    });
    let line = told.recv_timeout(LOOK_AT_MOST).map_err(|_| "no answer")?;
    if line.trim().is_empty() { Err("it says nothing".into()) } else { Ok(line) }
}

/// Who is talking to whom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Talker {
    pub from: Option<String>,
    pub to: Option<String>,
    pub text: String,
}

#[derive(Default)]
struct Heard {
    speech: VecDeque<f32>,
    flowing: bool,
    talkers: VecDeque<Talker>,
    ended: bool,
}

/// One channel being turned into speech.
pub struct Voice {
    mode: Mode,
    diet: Diet,
    /// Average strength of the signal, for [`Format::Bytes`].
    power: f32,
    link: Option<Link>,
    /// Bytes still to be left out, up to where a frame would end.
    skip: usize,
    retry_at: Instant,
    last: Option<(Talker, Instant)>,
}

struct Link {
    blocks: SyncSender<Vec<u8>>,
    heard: Arc<Mutex<Heard>>,
    /// Dropping it ends the program and with it both threads.
    running: Running,
    _folder: PrivateFolder,
}

fn lock(heard: &Mutex<Heard>) -> MutexGuard<'_, Heard> {
    heard.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Voice {
    /// None when there is no digital voice of this kind here. Starts with the first signal.
    pub fn new(mode: Mode, freq_hz: f64) -> Option<Self> {
        diet(mode, freq_hz).map(|diet| Self {
            mode,
            diet,
            power: 0.0,
            link: None,
            skip: 0,
            retry_at: Instant::now() + SETTLE,
            last: None,
        })
    }

    /// Leave out what was heard but not yet passed on.
    pub fn forget(&mut self) {
        if let Some(link) = &self.link {
            let mut heard = lock(&link.heard);
            heard.speech.clear();
            heard.talkers.clear();
        }
        self.last = None;
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Never waits: what the program is too slow for is left out.
    pub fn push(&mut self, iq: &[Iq]) {
        if self.link.as_ref().is_some_and(|l| lock(&l.heard).ended) {
            let why = self.link.as_ref().map(|l| l.running.why(std::io::Error::other("it ended")));
            tracing::warn!(
                "digital voice stopped: {}; starting it again",
                why.map_or_else(String::new, |w| w.to_string())
            );
            self.link = None;
            self.skip = 0;
            self.retry_at = Instant::now() + PATIENCE;
        }
        if self.link.is_none() && Instant::now() >= self.retry_at {
            self.link = self.start().inspect_err(|e| tracing::warn!("no digital voice: {e}")).ok();
            self.retry_at = Instant::now() + PATIENCE;
        }
        let bytes = self.write(iq);
        if let Some(link) = &self.link {
            hand_on(&link.blocks, bytes, &mut self.skip, self.diet.frame_bytes());
        }
    }

    fn write(&mut self, iq: &[Iq]) -> Vec<u8> {
        let parts = iq.iter().flat_map(|z| [z.re, z.im]);
        match self.diet.format {
            Format::Floats => parts.flat_map(f32::to_le_bytes).collect(),
            Format::Bytes => {
                let now = iq.iter().map(Iq::norm_sqr).sum::<f32>() / iq.len().max(1) as f32;
                self.power = if self.power == 0.0 { now } else { self.power + (now - self.power) * 0.05 };
                let gain = 40.0 / self.power.sqrt().max(1e-9);
                parts.map(|x| (x * gain + 127.5).clamp(0.0, 255.0) as u8).collect()
            }
        }
    }

    /// Fill `out` with sound at the mode's own rate, or with silence. True when there is any.
    pub fn speak(&mut self, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let Some(link) = &self.link else { return false };
        let mut heard = lock(&link.heard);
        heard.flowing =
            heard.speech.len() >= if heard.flowing { 1 } else { self.mode.audio_rate() as usize / HEAD_START };
        if !heard.flowing {
            return false;
        }
        let n = out.len().min(heard.speech.len());
        out.iter_mut().zip(heard.speech.drain(..n)).for_each(|(o, s)| *o = s);
        true
    }

    /// Someone else has started to talk, or the same after a while.
    pub fn talker(&mut self) -> Option<Talker> {
        let talker = lock(&self.link.as_ref()?.heard).talkers.pop_front()?;
        let known = self.last.as_ref().is_some_and(|(t, when)| *t == talker && when.elapsed() < NEWS_AGAIN);
        self.last = Some((talker.clone(), Instant::now()));
        (!known).then_some(talker)
    }

    fn start(&self) -> Result<Link, String> {
        let args = [self.diet.id.to_owned()].into_iter().chain(self.diet.program.map(|n| n.to_string())).collect();
        let program = Program { path: program()?, args, files: &[], time_limit: None, room: ROOM };
        let folder = private_folder().map_err(|e| e.to_string())?;
        let mut running = program.start(folder.path(), &[], Stdio::piped()).map_err(|e| e.to_string())?;
        let (Some(mut stdin), Some(stdout)) = (running.child.stdin.take(), running.child.stdout.take()) else {
            return Err("it has no input or output".into());
        };
        let (blocks, waiting) = sync_channel::<Vec<u8>>(WAITING);
        let heard = Arc::<Mutex<Heard>>::default();
        let spawn = |name: &str, job: Box<dyn FnOnce() + Send>| {
            thread::Builder::new().name(name.into()).spawn(job).map(drop).map_err(|e| e.to_string())
        };
        spawn("voice-in", Box::new(move || while waiting.recv().is_ok_and(|b| stdin.write_all(&b).is_ok()) {}))?;
        let (mode, hears) = (self.mode, heard.clone());
        spawn(
            "voice-out",
            Box::new(move || {
                let mut stdout = BufReader::new(stdout);
                while let Some((kind, data)) = block(&mut stdout) {
                    let mut heard = lock(&hears);
                    match kind {
                        b'a' => {
                            let samples =
                                data.as_chunks().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0);
                            heard.speech.extend(samples);
                            let over = heard.speech.len().saturating_sub(LONGEST_S * mode.audio_rate() as usize);
                            heard.speech.drain(..over);
                        }
                        b't' if heard.talkers.len() < 20 => {
                            heard.talkers.extend(serde_json::from_slice(&data).ok().and_then(|v| talker(mode, &v)));
                        }
                        _ => {}
                    }
                }
                lock(&hears).ended = true;
            }),
        )?;
        Ok(Link { blocks, heard, running, _folder: folder })
    }
}

/// Pass `bytes` on, or leave them out if there is no room, and then as many more as make whole frames.
fn hand_on(to: &SyncSender<Vec<u8>>, mut bytes: Vec<u8>, skip: &mut usize, frame: usize) {
    let left_out = bytes.len().min(*skip);
    *skip -= left_out;
    bytes.drain(..left_out);
    if bytes.is_empty() {
        return;
    }
    if let Err(TrySendError::Full(bytes)) = to.try_send(bytes) {
        *skip = bytes.len().next_multiple_of(frame) - bytes.len();
    }
}

fn block(from: &mut impl Read) -> Option<(u8, Vec<u8>)> {
    let mut head = [0; 3];
    from.read_exact(&mut head).ok()?;
    let mut data = vec![0; usize::from(u16::from_le_bytes([head[1], head[2]]))];
    from.read_exact(&mut data).ok()?;
    Some((head[0], data))
}

/// The systems name things differently. All of it came by radio.
fn talker(mode: Mode, v: &Value) -> Option<Talker> {
    let word = |keys: &[&str]| {
        keys.iter().find_map(|k| {
            let text = match &v[*k] {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            let text: String = text.chars().filter(|c| !c.is_control()).take(40).collect();
            let text = text.trim_matches(|c: char| c.is_whitespace() || c == '*').to_owned();
            (!text.is_empty() && text != "0").then_some(text)
        })
    };
    // A broadcast says what is playing.
    if let Some(title) = word(&["title"]) {
        let text = word(&["artist"]).map_or_else(|| title.clone(), |artist| format!("{title}, {artist}"));
        return Some(Talker { from: word(&["station"]), to: None, text });
    }
    if let Some(station) = word(&["station"]) {
        return Some(Talker { from: Some(station.clone()), to: None, text: station });
    }
    let from = word(&["callsign", "ourcall", "talkeralias", "source"]);
    let to = word(&["yourcall", "target", "destination", "talkgroup"]);
    let coded = word(&["encryption"]).is_some_and(|e| e == "encrypted");
    let mut text = from.clone().unwrap_or_default();
    if let Some(to) = to.as_ref().filter(|_| from.is_some()) {
        text += &format!(" to {to}");
    }
    if let Some(slot) = word(&["slot"]).filter(|_| mode == Mode::Dmr && from.is_some()) {
        text += &format!(", slot {slot}");
    }
    if coded {
        text = if text.is_empty() { "Encrypted".into() } else { format!("{text}, encrypted") };
    }
    (!text.is_empty()).then_some(Talker { from, to, text })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(mode: Mode, v: Value) -> Option<String> {
        talker(mode, &v).map(|t| t.text)
    }

    #[test]
    fn names_whoever_talks() {
        assert_eq!(text(Mode::Nxdn, json!({"protocol": "NXDN", "sync": "voice"})), None);
        assert_eq!(text(Mode::Nxdn, json!({"source": 12, "destination": "34"})).as_deref(), Some("12 to 34"));
        let dmr = json!({"slot": 1, "source": 310, "talkeralias": "K1ABC Ann", "target": 91});
        assert_eq!(text(Mode::Dmr, dmr).as_deref(), Some("K1ABC Ann to 91, slot 1"));
        assert_eq!(
            text(Mode::Dstar, json!({"ourcall": "K1ABC  ", "yourcall": "CQCQCQ"})).as_deref(),
            Some("K1ABC to CQCQCQ")
        );
        assert_eq!(text(Mode::P25, json!({"nac": 1, "encryption": "encrypted"})).as_deref(), Some("Encrypted"));
        assert_eq!(text(Mode::M17, json!({"source": "K1\u{0}ABC\n", "x": [1]})).as_deref(), Some("K1ABC"));
        assert_eq!(text(Mode::M17, json!([1, 2])), None);
        assert_eq!(text(Mode::Hd1, json!({"title": "A song", "artist": "Ann"})).as_deref(), Some("A song, Ann"));
        assert_eq!(text(Mode::Hd1, json!({"station": "KXYZ-FM"})).as_deref(), Some("KXYZ-FM"));
    }

    #[test]
    fn reads_blocks_until_they_break_off() {
        let mut from: &[u8] = b"a\x02\x00\x01\x02t\x02\x00{}a\xff\x00\x01";
        assert_eq!(block(&mut from), Some((b'a', vec![1, 2])));
        assert_eq!(block(&mut from), Some((b't', b"{}".to_vec())));
        assert_eq!(block(&mut from), None);
    }

    #[test]
    fn dab_finds_its_carriers() {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../programs/dab-tuning-test.py");
        let Ok(done) = std::process::Command::new("python3").arg(script).output() else {
            return eprintln!("skipped: there is no python3");
        };
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    }

    #[test]
    fn whole_frames_are_left_out() {
        for (frame, passes_from) in [(1, 7), (10, 10), (25, 25)] {
            let (to, waiting) = sync_channel(1);
            let mut skip = 0;
            hand_on(&to, vec![0, 1, 2], &mut skip, frame);
            hand_on(&to, vec![3, 4, 5, 6], &mut skip, frame);
            let mut heard = waiting.recv().expect("the first");
            for from in (7..60u8).step_by(4) {
                hand_on(&to, (from..from + 4).collect(), &mut skip, frame);
                heard.extend(waiting.try_iter().flatten());
            }
            assert_eq!(heard[..3], [0, 1, 2]);
            assert_eq!(heard[3], passes_from + if frame == 1 { 0 } else { 3 }, "frame {frame}");
            assert!(heard[3..].windows(2).all(|w| w[1] == w[0] + 1), "{heard:?}");
        }
    }

    #[test]
    fn bytes_are_filled_whatever_the_strength() {
        for strength in [0.001, 0.9] {
            let mut voice = Voice::new(Mode::Hd1, 98e6).expect("digital");
            let iq: Vec<Iq> = (0..1000).map(|n| Iq::from_polar(strength, n as f32)).collect();
            let bytes = voice.write(&iq);
            let (low, high) = (bytes.iter().min().expect("some"), bytes.iter().max().expect("some"));
            assert!((85..=90).contains(low) && (165..=170).contains(high), "{low} {high}");
        }
    }

    #[test]
    fn each_mode_gets_its_own_stretch() {
        let sent = |mode, freq_hz| diet(mode, freq_hz).map(|d| (d.center_hz + d.low_hz, d.center_hz + d.high_hz));
        assert_eq!(sent(Mode::Rade, 14.236e6), Some((14.2362e6, 14.2388e6)));
        assert_eq!(sent(Mode::Rade, 7.174e6), Some((7.1742e6, 7.1768e6)));
        assert_eq!(sent(Mode::FreeDv, 7.177e6), Some((7.1742e6, 7.1768e6)));
        assert_eq!(sent(Mode::FreeDv, 5.3665e6), Some((5.3667e6, 5.3693e6)));
        assert_eq!(sent(Mode::Dab, 202.5e6), Some((202.16e6, 203.696e6)));
        assert_eq!(sent(Mode::Dab, 146e6), None);
        assert_eq!(sent(Mode::Fm, 146e6), None);
    }

    #[test]
    fn silence_until_there_is_speech() {
        let mut voice = Voice::new(Mode::Dmr, 146e6).expect("digital");
        assert!(Voice::new(Mode::Fm, 146e6).is_none());
        let mut out = [1.0; 160];
        assert!(!voice.speak(&mut out) && out == [0.0; 160] && voice.talker().is_none());
    }
}
