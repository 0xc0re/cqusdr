//! A few workers that decode slot recordings, shared by all decoders.

use super::{LARGEST_OUTPUT, health::Monitor, program::Program, program::private_folder};
use std::{
    collections::VecDeque,
    fs,
    io::{self, Read},
    process::Stdio,
    sync::{
        Arc, Condvar, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// Recordings that may wait. About 360 kB each for a 15 second slot.
const QUEUE: usize = 64;
/// For programs without a limit of their own; none of them may run for good.
const TIME_LIMIT: Duration = Duration::from_secs(60);
/// For the last of the output, once the program has ended.
const LAST_WORDS: Duration = Duration::from_secs(1);

pub struct Job {
    pub program: Program,
    pub file_name: String,
    pub wav: Vec<u8>,
    /// Set when nobody wants the result any more.
    pub cancelled: Arc<AtomicBool>,
    pub monitor: Arc<Monitor>,
    /// Number of the slot, returned with the output.
    pub slot: u64,
    pub results: Sender<(u64, String)>,
}

pub struct Pool {
    capacity: usize,
    queue: Mutex<VecDeque<Job>>,
    more: Condvar,
}

/// The pool everything uses: a quarter of the processor at most.
pub fn shared() -> &'static Arc<Pool> {
    static POOL: OnceLock<Arc<Pool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let cores = thread::available_parallelism().map_or(1, usize::from);
        Pool::start((cores / 4).max(1), QUEUE)
    })
}

impl Pool {
    pub fn start(workers: usize, capacity: usize) -> Arc<Self> {
        let pool = Arc::new(Pool { capacity, queue: Mutex::default(), more: Condvar::new() });
        for n in 0..workers {
            let pool = pool.clone();
            let started = thread::Builder::new().name(format!("decode-{n}")).spawn(move || {
                loop {
                    pool.next().run();
                }
            });
            if let Err(e) = started {
                tracing::error!("cannot start a decoding worker: {e}");
            }
        }
        pool
    }

    /// Returns false, without taking the job, when too much is waiting already.
    pub fn submit(&self, job: Job) -> bool {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.retain(|job| !job.dropped());
        if queue.len() >= self.capacity {
            return false;
        }
        job.monitor.update(|h| h.waiting += 1);
        queue.push_back(job);
        self.more.notify_one();
        true
    }

    fn next(&self) -> Job {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(job) = queue.pop_front() {
                return job;
            }
            queue = self.more.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Job {
    /// Whether it was cancelled; if so it is taken off the books.
    fn dropped(&self) -> bool {
        let cancelled = self.cancelled.load(Ordering::Relaxed);
        if cancelled {
            self.monitor.update(|h| h.waiting -= 1);
        }
        cancelled
    }

    fn run(self) {
        if self.dropped() {
            return;
        }
        let output = self.decode();
        let is_unwanted = self.cancelled.load(Ordering::Relaxed);
        self.monitor.update(|h| {
            h.waiting -= 1;
            match &output {
                Ok(_) => (h.done, h.in_a_row) = (h.done + 1, 0),
                Err(_) if is_unwanted => h.failed += 1,
                Err(_) => (h.failed, h.in_a_row) = (h.failed + 1, h.in_a_row + 1),
            }
        });
        let text = output.unwrap_or_else(|e| {
            if !is_unwanted {
                self.monitor.problem(format!("{} failed: {e}", self.program.path.display()));
            }
            String::new()
        });
        // Fails when the decoder is gone, and then nobody misses it.
        let _ = self.results.send((self.slot, text));
    }

    fn decode(&self) -> io::Result<String> {
        let folder = private_folder()?;
        fs::write(folder.path().join(&self.file_name), &self.wav)?;
        let limit = self.program.time_limit.unwrap_or(TIME_LIMIT);
        let started = Instant::now();
        let mut running = self.program.start(folder.path(), &[&self.file_name], Stdio::null())?;
        let stdout = running.child.stdout.take();
        let (output, whole) = channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(stdout) = stdout {
                // A read error ends the output early, like the end of it.
                let _ = stdout.take(LARGEST_OUTPUT).read_to_end(&mut bytes);
            }
            // Fails when nobody waited for it.
            let _ = output.send(String::from_utf8_lossy(&bytes).into_owned());
        });
        while !running.has_ended() {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(io::Error::other("no longer wanted"));
            }
            if started.elapsed() > limit {
                return Err(io::Error::other(format!("stopped after {} seconds", limit.as_secs())));
            }
            thread::sleep(Duration::from_millis(20));
        }
        let status = running.stop()?;
        if !status.success() {
            return Err(running.why(io::Error::other(status.to_string())));
        }
        // A helper that got away may hold the output open for good.
        whole.recv_timeout(LAST_WORDS).map_err(|_| io::Error::other("its output never ended"))
    }
}
