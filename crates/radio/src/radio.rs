//! Runs a source on its own thread and keeps an eye on it.

use crate::history::{History, HistoryWriter};
use cq_proto::{Epoch, IqSource, SourceError, source::Setup};
use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

/// Silence that counts as a stall. With [`CHECK_EVERY`] it is noticed and
/// logged within two seconds.
const STALLED_AFTER: Duration = Duration::from_millis(1500);
const CHECK_EVERY: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    /// No samples yet, but it is too early to worry.
    Starting,
    Running,
    /// Samples stopped coming and the source hasn't said why.
    Lost,
    /// The source failed for this reason and is trying again.
    Reconnecting(String),
    /// Finished for good, for this reason.
    Stopped(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub health: Health,
    /// The band the last samples came from.
    pub epoch: Option<Epoch>,
    pub last_sample: Option<SystemTime>,
}

struct Status {
    state: State,
    /// When samples last came, or when the radio was started.
    fresh: Instant,
}

enum Request {
    Tune { center_hz: f64, rate: u32, answer: Sender<Result<(), SourceError>> },
    SetUp(Setup),
}

/// Dropping it stops the radio, waiting for the read in progress: at most
/// about three seconds.
pub struct Radio {
    status: Arc<Mutex<Status>>,
    history: History,
    /// Taken on drop, which tells the pump to stop.
    requests: Option<Sender<Request>>,
    pump: Option<JoinHandle<()>>,
    watchdog: Option<(Sender<()>, JoinHandle<()>)>,
}

impl Radio {
    pub fn spawn(source: impl IqSource + 'static, history: HistoryWriter) -> std::io::Result<Self> {
        let status = Arc::new(Mutex::new(Status {
            state: State { health: Health::Starting, epoch: None, last_sample: None },
            fresh: Instant::now(),
        }));
        let handle = history.history();
        let (requests, inbox) = mpsc::channel();
        let (stop_watchdog, stopped) = mpsc::channel();
        let (watched, kept) = (status.clone(), handle.clone());
        let watchdog = std::thread::Builder::new()
            .name("radio-watchdog".into())
            .spawn(move || watch(&watched, &kept, &stopped))?;
        let pumped = status.clone();
        let pump =
            std::thread::Builder::new().name("radio".into()).spawn(move || pump(source, history, &inbox, &pumped))?;
        Ok(Self {
            status,
            history: handle,
            requests: Some(requests),
            pump: Some(pump),
            watchdog: Some((stop_watchdog, watchdog)),
        })
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    /// Always current, even if the source hangs.
    pub fn state(&self) -> State {
        judge(&lock(&self.status))
    }

    /// Move to another band. Blocks until the source has answered, normally a
    /// few milliseconds but up to three seconds while the radio is silent, so
    /// don't call it from async code directly. The new band's samples follow
    /// under a new epoch.
    pub fn tune(&self, center_hz: f64, rate: u32) -> Result<(), SourceError> {
        let gone = || SourceError::Lost("the radio has stopped".into());
        let (answer, result) = mpsc::channel();
        self.requests.as_ref().ok_or_else(gone)?.send(Request::Tune { center_hz, rate, answer }).map_err(|_| gone())?;
        result.recv().map_err(|_| gone())?
    }

    /// Set gain, antenna and filters, now and after every reconnection.
    pub fn set_up(&self, setup: Setup) {
        if let Some(requests) = &self.requests {
            let _ = requests.send(Request::SetUp(setup));
        }
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        self.requests = None;
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
        if let Some((stop, watchdog)) = self.watchdog.take() {
            drop(stop);
            let _ = watchdog.join();
        }
    }
}

fn lock(status: &Mutex<Status>) -> MutexGuard<'_, Status> {
    status.lock().unwrap_or_else(PoisonError::into_inner)
}

fn judge(status: &Status) -> State {
    let mut state = status.state.clone();
    if matches!(state.health, Health::Starting | Health::Running) && status.fresh.elapsed() >= STALLED_AFTER {
        state.health = Health::Lost;
    }
    state
}

fn pump(mut source: impl IqSource, mut history: HistoryWriter, inbox: &Receiver<Request>, status: &Mutex<Status>) {
    loop {
        match inbox.try_recv() {
            Ok(Request::Tune { center_hz, rate, answer }) => {
                let _ = answer.send(source.tune(center_hz, rate));
                continue;
            }
            Ok(Request::SetUp(setup)) => {
                source.set_up(&setup);
                continue;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                lock(status).state.health = Health::Stopped("the radio was turned off".into());
                return;
            }
        }
        match source.read() {
            Ok(chunk) => {
                history.write(&chunk);
                let mut s = lock(status);
                s.fresh = Instant::now();
                s.state =
                    State { health: Health::Running, epoch: Some(chunk.epoch), last_sample: Some(SystemTime::now()) };
            }
            Err(SourceError::Lost(why)) => {
                lock(status).state.health = Health::Reconnecting(why);
                // A source that fails at once must not spin.
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                lock(status).state.health = Health::Stopped(e.to_string());
                return;
            }
        }
    }
}

/// Logs every change in health, and gives memory back that the history no longer needs.
fn watch(status: &Mutex<Status>, history: &History, stopped: &Receiver<()>) {
    let mut last = Health::Starting;
    while stopped.recv_timeout(CHECK_EVERY) == Err(RecvTimeoutError::Timeout) {
        history.give_back();
        let now = judge(&lock(status)).health;
        if now != last {
            match &now {
                Health::Starting | Health::Running => tracing::info!("radio is running"),
                Health::Lost => tracing::warn!("radio stopped sending samples"),
                Health::Reconnecting(why) => tracing::warn!(why, "radio lost, reconnecting"),
                Health::Stopped(why) => tracing::warn!(why, "radio stopped"),
            }
            last = now;
        }
    }
}
