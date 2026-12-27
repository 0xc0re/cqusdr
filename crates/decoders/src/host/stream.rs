//! Keeps one program running and feeds it everything as it comes.

use super::{
    Format, LONGEST_LINE, Placed, RawLines, Read, Reply, health::Monitor, program::Program, program::Running,
    program::private_folder, shape::Shape,
};
use cq_proto::Samples;
use std::{
    io::{self, BufRead, BufReader, Read as _, Write},
    process::{ChildStdout, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, channel, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

/// Pieces of signal that may wait for the program.
const QUEUE: usize = 64;
/// A program that has taken nothing for this long is stuck.
const STUCK: Duration = Duration::from_secs(10);
/// At least as long as a program may take to end.
const BETWEEN_STARTS: Duration = Duration::from_secs(3);
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// After running this long a program counts as healthy again.
const HEALTHY: Duration = Duration::from_secs(60);

struct Block {
    bytes: Vec<u8>,
    /// Which input samples these are.
    start: u64,
    end: u64,
}

/// The program now running, so that it can be stopped from outside its thread.
type Current = Arc<Mutex<Option<(Running, Instant)>>>;

pub struct StreamFeed {
    program: Program,
    format: Format,
    read: Read,
    monitor: Arc<Monitor>,
    link: Option<Link>,
    /// When a program was last started for this feed.
    started: Option<Instant>,
    raw: Option<RawLines>,
}

struct Link {
    blocks: SyncSender<Block>,
    replies: Receiver<(Reply, u64, u64)>,
    current: Current,
    closed: Arc<AtomicBool>,
    shape: Shape,
    full_since: Option<Instant>,
}

impl StreamFeed {
    pub fn new(program: Program, format: Format, read: Read, monitor: Arc<Monitor>) -> Self {
        Self { program, format, read, monitor, link: None, started: None, raw: None }
    }

    pub fn tell(&mut self, raw: RawLines) {
        self.raw = Some(raw);
    }

    pub fn reset(&mut self) {
        self.link = None;
    }

    pub fn push(&mut self, samples: Samples<'_>, end: u64, rate: u32, out: &mut Vec<Placed>) {
        // Someone who jumps about in time must not leave a trail of programs that are still ending.
        if self.link.is_none() && self.started.is_none_or(|t| t.elapsed() >= BETWEEN_STARTS) {
            self.started = Some(Instant::now());
            self.link = self.connect();
        }
        let Some(link) = &mut self.link else { return };
        let len = match samples {
            Samples::Audio(audio) => audio.len(),
            Samples::Iq(iq) => iq.len(),
        };
        let block = Block { bytes: link.shape.bytes(samples), start: end - len as u64, end };
        match link.blocks.try_send(block) {
            Ok(()) => link.full_since = None,
            Err(TrySendError::Full(_)) => {
                self.monitor.overloaded("the program cannot keep up; parts of the signal were skipped");
                if link.full_since.get_or_insert_with(Instant::now).elapsed() > STUCK {
                    link.full_since = None;
                    stop(&link.current);
                }
            }
            Err(TrySendError::Disconnected(_)) => {
                self.link = None;
                return;
            }
        }
        if let Some(limit) = self.program.time_limit {
            let mut current = link.current.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((running, _)) = current.as_mut().filter(|(_, since)| since.elapsed() > limit) {
                let _ = running.stop();
            }
        }
        while let Ok((reply, began, newest)) = link.replies.try_recv() {
            let index = reply.seconds.map_or(newest as f64, |s| began as f64 + f64::from(s) * f64::from(rate));
            out.push(Placed { reply, index });
        }
    }

    fn connect(&self) -> Option<Link> {
        let (blocks, incoming) = sync_channel(QUEUE);
        let (outgoing, replies) = channel();
        let (current, closed) = (Current::default(), Arc::<AtomicBool>::default());
        let keeper = Keeper {
            program: self.program.clone(),
            read: self.read,
            monitor: self.monitor.clone(),
            blocks: incoming,
            replies: outgoing,
            current: current.clone(),
            closed: closed.clone(),
            raw: self.raw.clone(),
        };
        match thread::Builder::new().name("decoder-feed".into()).spawn(move || keeper.run()) {
            Ok(_) => Some(Link { blocks, replies, current, closed, shape: Shape::new(self.format), full_since: None }),
            Err(e) => {
                self.monitor.problem(format!("cannot start a thread: {e}"));
                None
            }
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // Its thread may be waiting for the program to read; this frees it. It
        // then finds the queue closed and ends.
        self.closed.store(true, Ordering::SeqCst);
        stop(&self.current);
    }
}

fn stop(current: &Current) {
    if let Some((running, _)) = current.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        let _ = running.stop();
    }
}

/// Runs on its own thread for as long as the decoder is open.
struct Keeper {
    program: Program,
    read: Read,
    monitor: Arc<Monitor>,
    blocks: Receiver<Block>,
    replies: Sender<(Reply, u64, u64)>,
    current: Current,
    closed: Arc<AtomicBool>,
    raw: Option<RawLines>,
}

impl Keeper {
    fn run(self) {
        let mut wait = FIRST_WAIT;
        loop {
            // Start only when there is something to give it.
            let Ok(first) = self.blocks.recv() else { return };
            let began = Instant::now();
            match self.serve(first) {
                Ok(()) => return,
                Err(e) => self.monitor.problem(format!("{} stopped: {e}", self.program.path.display())),
            }
            self.monitor.update(|h| h.in_a_row += 1);
            if began.elapsed() > HEALTHY {
                wait = FIRST_WAIT;
            }
            if !self.pause(wait) {
                return;
            }
            wait = (wait * 2).min(LONGEST_WAIT);
            self.monitor.update(|h| h.restarts += 1);
        }
    }

    /// Let the signal pass while waiting to try again. False when the decoder closed.
    fn pause(&self, wait: Duration) -> bool {
        let end = Instant::now() + wait;
        loop {
            match self.blocks.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(_) => self.monitor.update(|h| h.overloaded += 1),
                Err(RecvTimeoutError::Timeout) => return true,
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    /// Run the program once. Ok when the decoder was closed.
    fn serve(&self, first: Block) -> io::Result<()> {
        let folder = private_folder()?;
        for (name, content) in self.program.files {
            std::fs::write(folder.path().join(name), content)?;
        }
        let mut running = self.program.start(folder.path(), &[], Stdio::piped())?;
        let (stdin, stdout) = (running.child.stdin.take(), running.child.stdout.take());
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = Some((running, Instant::now()));
        // Closing while the program was being started would have missed it.
        if self.closed.load(Ordering::SeqCst) {
            stop(&self.current);
            return Ok(());
        }
        let newest = Arc::new(AtomicU64::new(first.start));
        let began = first.start;
        if let Some(stdout) = stdout {
            let (replies, newest, read, raw) = (self.replies.clone(), newest.clone(), self.read, self.raw.clone());
            thread::spawn(move || listen(stdout, read, began, &newest, &replies, raw));
        }
        let result = match stdin {
            Some(mut stdin) => self.feed(first, &mut stdin, &newest),
            None => Err(io::Error::other("it has no input")),
        };
        let ended = self.current.lock().unwrap_or_else(PoisonError::into_inner).take();
        result.map_err(|e| ended.map_or_else(|| io::Error::other("it is gone"), |(running, _)| running.why(e)))
    }

    fn feed(&self, first: Block, stdin: &mut impl Write, newest: &AtomicU64) -> io::Result<()> {
        let (mut block, mut healthy_at) = (first, Some(Instant::now() + HEALTHY));
        loop {
            stdin.write_all(&block.bytes)?;
            newest.store(block.end, Ordering::Relaxed);
            if healthy_at.is_some_and(|at| Instant::now() >= at) {
                healthy_at = None;
                self.monitor.update(|h| h.in_a_row = 0);
            }
            let Ok(next) = self.blocks.recv() else { return Ok(()) };
            block = next;
        }
    }
}

fn listen(
    stdout: ChildStdout,
    read: Read,
    began: u64,
    newest: &AtomicU64,
    replies: &Sender<(Reply, u64, u64)>,
    raw: Option<RawLines>,
) {
    let mut stdout = BufReader::new(stdout);
    let mut read = read.open();
    let mut line = Vec::new();
    loop {
        line.clear();
        match stdout.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let Some(reply) = read(String::from_utf8_lossy(&line).trim_end()) else { continue };
        if replies.send((reply, began, newest.load(Ordering::Relaxed))).is_err() {
            return;
        }
        if let Some(raw) = &raw {
            raw(line.strip_suffix(b"\n").unwrap_or(&line));
        }
    }
}
