//! The thread that turns raw radio into sound, waterfall and text for one
//! playhead. Everyone listening live to a radio shares one engine; going back in
//! time starts another that ends with its listener.

use crate::{
    bands::Bands,
    desk::{Desk, Opening, Standing},
    gallery::Gallery,
    heard::Heard,
    keeping::Keeping,
    limits::{RadioSlots, Slot, Slots},
    lock,
    memory::Memory,
    names::Names,
    outbox::Tap,
    parts::{Parts, Radio, Read, Reader, SignalPath},
    programs::{FIRST_PAUSE, LAST_PAUSE, STEADY},
    reports::Reports,
    traces::Spots,
    view::View,
    voices::Voices,
    votes::ListenerId,
};
use cq_proto::{At, Epoch, Iq, RxSpec, message::RxId};
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{self, RecvTimeoutError, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Work is done in blocks of this many per second.
pub const BLOCKS_PER_SECOND: u32 = 50;
const LEVELS_PER_SECOND: u32 = 5;
/// How long to wait for the radio before looking at commands again.
pub const WAIT: Duration = Duration::from_millis(50);
/// Longest time spent on commands before the next block of radio, a fifth of
/// the time a block lasts. What is left waits, so nobody can hold up the sound.
const COMMAND_TIME: Duration = Duration::from_millis(4);

pub enum Command {
    Join {
        who: ListenerId,
        tap: Tap,
        view: Option<View>,
    },
    Leave {
        who: ListenerId,
    },
    View {
        who: ListenerId,
        view: View,
    },
    /// Fine traces in place of the last ones, or none. Joining and a change of band end them.
    Traces {
        who: ListenerId,
        wanted: Option<Spots>,
    },
    Open(Opening),
    Change {
        who: ListenerId,
        rx: RxId,
        stream: u32,
        spec: RxSpec,
    },
    Close {
        who: ListenerId,
        rx: RxId,
    },
    Hold {
        who: ListenerId,
        rx: RxId,
        replay: u64,
    },
    Release {
        who: ListenerId,
        rx: RxId,
        replay: u64,
        /// Where the replay got to, if it caught up. The sound goes on from there.
        end: Option<u64>,
    },
    /// The decoders the live engine always runs from now on.
    Background(Vec<Standing>),
    /// Only for an engine of the listener's own.
    Seek {
        who: ListenerId,
        to: At,
        tap: Tap,
    },
    Stop,
}

/// Retuning and moving the view design new filters each time, and dragging asks
/// for them faster than anyone can hear or see. Only the last wish for each
/// receiver, view and set of traces counts, and they take turns.
#[derive(Default)]
struct Wishes(VecDeque<Command>);

impl Wishes {
    fn add(&mut self, wish: Command) {
        match self.0.iter_mut().find(|w| subject(w) == subject(&wish)) {
            Some(earlier) => *earlier = wish,
            None => self.0.push_back(wish),
        }
    }

    /// Drop what `command` makes pointless.
    fn heed(&mut self, command: &Command) {
        match command {
            Command::Leave { who } => self.0.retain(|w| subject(w).is_none_or(|(w, _)| w != *who)),
            Command::Close { who, rx } => self.0.retain(|w| subject(w) != Some((*who, Subject::Receiver(*rx)))),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Subject {
    Receiver(RxId),
    View,
    Traces,
}

/// Whose wish it is, and what about.
fn subject(wish: &Command) -> Option<(ListenerId, Subject)> {
    match wish {
        Command::Change { who, rx, .. } => Some((*who, Subject::Receiver(*rx))),
        Command::View { who, .. } => Some((*who, Subject::View)),
        Command::Traces { who, .. } => Some((*who, Subject::Traces)),
        _ => None,
    }
}

/// What the engines of all radios share.
pub struct Workshop {
    pub reports: Arc<Reports>,
    pub parts: Arc<Parts>,
    pub decoder_slots: Arc<Slots>,
    pub gallery: Arc<Gallery>,
    pub voices: Arc<Voices>,
    pub names: Arc<Names>,
    pub heard: Arc<Heard>,
    pub keeping: Keeping,
}

/// What the engines of one radio work with.
#[derive(Clone)]
pub struct Bench {
    pub shop: Arc<Workshop>,
    pub radio: Arc<dyn Radio>,
    pub decoder_slots: RadioSlots,
}

pub enum Kind {
    /// Follows the radio from band to band, reports what it finds, and always
    /// runs these decoders.
    Live { bands: Arc<Bands>, memory: Arc<Memory>, background: Vec<Standing> },
    /// Starts in the past and runs at normal speed until told to stop or the
    /// band changes. Holds its slot until then.
    Past { bands: Arc<Bands>, from: At, slot: Slot },
}

/// Talks to a running engine.
#[derive(Clone)]
pub struct Engine {
    commands: mpsc::Sender<Command>,
    stats: Arc<Stats>,
}

struct Stats {
    started: Instant,
    /// Milliseconds after `started` at which the last samples arrived.
    heard: AtomicU64,
    position: AtomicU64,
    running: AtomicUsize,
    skipped: AtomicU64,
    /// Share of the time spent working lately, in thousandths.
    busy: AtomicU32,
    crashes: AtomicU64,
    /// How often it began. Whoever listens has to come back after each time.
    round: AtomicU64,
    /// Why nothing is played right now, for the owner.
    down: Mutex<Option<String>>,
}

impl Engine {
    pub fn start(bench: Bench, kind: Kind) -> std::io::Result<(Self, JoinHandle<()>)> {
        let (commands, orders) = mpsc::channel();
        let stats = Arc::new(Stats {
            started: Instant::now(),
            heard: AtomicU64::new(0),
            position: AtomicU64::new(0),
            running: AtomicUsize::new(0),
            skipped: AtomicU64::new(0),
            busy: AtomicU32::new(0),
            crashes: AtomicU64::new(0),
            round: AtomicU64::new(0),
            down: Mutex::default(),
        });
        let engine = Self { commands, stats: stats.clone() };
        let name = if matches!(kind, Kind::Live { .. }) { "live" } else { "past" };
        let work = move || match kind {
            Kind::Live { bands, memory, background } => {
                Minder { bench, bands, memory, background, stats, orders }.keep();
            }
            Kind::Past { bands, from, slot } => {
                let _slot = slot;
                let went =
                    catch_unwind(AssertUnwindSafe(|| Work::new(bench, from, bands, None, stats.clone()).run(&orders)));
                if went.is_err() {
                    tracing::error!("an engine playing the past crashed");
                    stats.crashed("it crashed".into());
                }
            }
        };
        let thread = thread::Builder::new().name(name.into()).spawn(work)?;
        Ok((engine, thread))
    }

    /// An engine that has ended ignores orders; its listeners are about to be
    /// moved to the live one.
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// First sample not yet played, in the epoch the engine is in.
    pub fn position(&self) -> u64 {
        self.stats.position.load(Relaxed)
    }

    /// Time since the last samples arrived.
    pub fn silent_for(&self) -> Duration {
        self.stats.started.elapsed().saturating_sub(Duration::from_millis(self.stats.heard.load(Relaxed)))
    }

    /// Receivers and decoders being worked out, counting shared ones once.
    pub fn running(&self) -> usize {
        self.stats.running.load(Relaxed)
    }

    /// Radio samples left out because the processor could not keep up.
    pub fn skipped(&self) -> u64 {
        self.stats.skipped.load(Relaxed)
    }

    /// How often it crashed. A live one starts again by itself.
    pub fn crashes(&self) -> u64 {
        self.stats.crashes.load(Relaxed)
    }

    /// Goes up when a live engine has started again. It knows none of its listeners then.
    pub fn round(&self) -> u64 {
        self.stats.round.load(Relaxed)
    }

    /// Why it plays nothing right now, if it crashed.
    pub fn down(&self) -> Option<String> {
        lock(&self.stats.down).clone()
    }

    /// Part of its processor core the engine kept busy in the last second or
    /// so. Above 1 it falls behind the radio.
    pub fn busy(&self) -> f32 {
        self.stats.busy.load(Relaxed) as f32 / 1000.0
    }
}

impl Stats {
    fn crashed(&self, down: String) {
        self.crashes.fetch_add(1, Relaxed);
        self.running.store(0, Relaxed);
        self.busy.store(0, Relaxed);
        *lock(&self.down) = Some(down);
    }
}

/// Starts a live engine again when it crashes: at once is too soon if it only
/// crashes again, so it waits longer each time. It lives on a thread of one
/// radio, so the others play on.
struct Minder {
    bench: Bench,
    bands: Arc<Bands>,
    memory: Arc<Memory>,
    background: Vec<Standing>,
    stats: Arc<Stats>,
    orders: mpsc::Receiver<Command>,
}

/// What a live engine has that one in the past does not.
struct Live<'a> {
    memory: Arc<Memory>,
    /// Kept up to date, for the next one after a crash.
    background: &'a mut Vec<Standing>,
}

impl Minder {
    fn keep(mut self) {
        let mut pause = FIRST_PAUSE;
        loop {
            let began = Instant::now();
            let (bench, stats) = (self.bench.clone(), self.stats.clone());
            let from = bench.radio.span().1;
            let live = Live { memory: self.memory.clone(), background: &mut self.background };
            let (bands, orders) = (self.bands.clone(), &self.orders);
            let went = catch_unwind(AssertUnwindSafe(|| Work::new(bench, from, bands, Some(live), stats).run(orders)));
            if went.is_ok() {
                return;
            }
            if began.elapsed() > STEADY {
                pause = FIRST_PAUSE;
            }
            let id = self.bands.now().band.id;
            tracing::error!("the engine for {id} crashed; starting it again in {} s", pause.as_secs());
            self.stats.crashed(format!("the engine crashed and starts again within {} s", pause.as_secs()));
            if !self.wait(pause) {
                return;
            }
            pause = (pause * 2).min(LAST_PAUSE);
            // Everyone finds out that they have to come back, and it is ready for them.
            self.stats.round.fetch_add(1, Relaxed);
            *lock(&self.stats.down) = None;
            self.bands.tell();
            tracing::info!("the engine for {id} starts again");
        }
    }

    /// What listeners ask of an engine that is gone, they ask again of the next.
    /// False if it has to stop.
    fn wait(&mut self, pause: Duration) -> bool {
        let until = Instant::now() + pause;
        loop {
            match self.orders.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return false,
                Ok(Command::Background(decoders)) => self.background = decoders,
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return true,
            }
        }
    }
}

struct Work<'a> {
    bench: Bench,
    path: Box<dyn SignalPath>,
    desk: Desk,
    reader: Box<dyn Reader>,
    bands: Arc<Bands>,
    live: Option<Live<'a>>,
    stats: Arc<Stats>,
    /// The sample that should come next.
    next: u64,
    next_signals: u64,
    next_levels: u64,
    /// When the next block is due, for engines running in the past.
    due: Instant,
    wishes: Wishes,
    /// Time spent on commands since the last block.
    commands: Duration,
    busy: f32,
}

impl<'a> Work<'a> {
    fn new(bench: Bench, from: At, bands: Arc<Bands>, live: Option<Live<'a>>, stats: Arc<Stats>) -> Self {
        let Workshop { parts, gallery, voices, reports, .. } = &*bench.shop;
        // If the band changed since `from`, the reader is on the new one already.
        let epoch = bench.radio.epoch();
        stats.position.store(from.sample, Relaxed);
        let (slots, voices) = (bench.decoder_slots.clone(), voices.clone());
        let mut desk = Desk::new(parts.dsp.clone(), parts.decoders.clone(), slots, voices, epoch);
        if let Some(Live { memory, background }) = &live {
            desk.remember(memory.clone(), reports.clone(), gallery.clone(), bands.clone(), background);
            // The radio may have moved between two engines.
            if bands.now().epoch.id != epoch.id {
                bands.moved(epoch);
            }
        }
        Self {
            path: parts.dsp.path(&epoch),
            desk,
            reader: bench.radio.reader(from),
            bench,
            bands,
            live,
            stats,
            next: from.sample,
            next_signals: 0,
            next_levels: 0,
            due: Instant::now(),
            wishes: Wishes::default(),
            commands: Duration::ZERO,
            busy: 0.0,
        }
    }

    fn run(mut self, orders: &mpsc::Receiver<Command>) {
        let mut iq = Vec::new();
        loop {
            let began = Instant::now();
            while began.elapsed() < COMMAND_TIME {
                match orders.try_recv() {
                    Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return,
                    Ok(wish @ (Command::Change { .. } | Command::View { .. } | Command::Traces { .. })) => {
                        self.wishes.add(wish)
                    }
                    Ok(command) => {
                        self.wishes.heed(&command);
                        self.obey(command);
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            while began.elapsed() < COMMAND_TIME
                && let Some(wish) = self.wishes.0.pop_front()
            {
                self.obey(wish);
            }
            self.commands += began.elapsed();
            self.stats.running.store(self.desk.running(), Relaxed);
            let max = (self.desk.epoch().rate / BLOCKS_PER_SECOND) as usize;
            match self.reader.read(&mut iq, max, WAIT) {
                Read::Samples(at) if at.epoch == self.desk.epoch().id => self.play(at, &iq),
                // The band changed just as this reader was made.
                Read::Samples(at) => {
                    let epoch = self.bench.radio.epoch();
                    if self.live.is_none() {
                        return;
                    } else if at.epoch == epoch.id {
                        self.follow(epoch);
                    }
                }
                Read::Nothing => {}
                Read::Moved(epoch) if self.live.is_some() => self.follow(epoch),
                Read::Moved(_) => return,
            }
        }
    }

    fn obey(&mut self, command: Command) {
        let path = &mut *self.path;
        match command {
            Command::Join { who, tap, view } => self.desk.join(path, who, tap, view),
            Command::Leave { who } => self.desk.leave(path, who),
            Command::View { who, view } => self.desk.view(path, who, view),
            Command::Traces { who, wanted } => self.desk.traces(path, who, wanted.as_ref()),
            Command::Open(opening) => self.desk.open(path, opening),
            Command::Change { who, rx, stream, spec } => self.desk.change(path, who, rx, stream, spec),
            Command::Close { who, rx } => self.desk.close(path, who, rx),
            Command::Hold { who, rx, replay } => self.desk.hold(who, rx, replay),
            Command::Release { who, rx, replay, end } => self.desk.release(who, rx, replay, end),
            Command::Background(decoders) => {
                self.desk.always_decode(path, &decoders);
                if let Some(live) = &mut self.live {
                    *live.background = decoders;
                }
            }
            Command::Seek { who, to, tap } => {
                self.desk.renew(who, &tap);
                self.reader = self.bench.radio.reader(to);
                self.jump(to.sample);
            }
            Command::Stop => {}
        }
    }

    fn play(&mut self, at: At, iq: &[Iq]) {
        let began = Instant::now();
        if at.sample != self.next {
            self.jump(at.sample);
        }
        self.path.push(at.sample, iq, &mut self.desk);
        self.next = at.sample + iq.len() as u64;
        self.stats.heard.store(self.stats.started.elapsed().as_millis() as u64, Relaxed);
        self.stats.position.store(self.next, Relaxed);

        let rate = self.desk.epoch().rate;
        if self.next >= self.next_levels {
            self.next_levels = self.next + u64::from(rate / LEVELS_PER_SECOND);
            self.desk.levels(&*self.path);
        }
        if self.next >= self.next_signals {
            self.next_signals = self.next + u64::from(rate);
            let at = At { sample: self.next, ..at };
            let mut signals = self.path.signals();
            self.bands.keep_ours(&mut signals);
            self.bench.shop.names.label(&mut signals, self.desk.epoch().time_ms(self.next));
            self.desk.signals(at, &signals);
            self.desk.start_waiting_texts(&mut *self.path);
            if self.live.is_some() {
                self.bands.heard(at, &signals);
            }
        }
        let worked = (std::mem::take(&mut self.commands) + began.elapsed()).as_secs_f32();
        let block = iq.len() as f32 / rate as f32;
        self.busy += (worked / block - self.busy) * block.min(1.0);
        self.stats.busy.store((self.busy * 1000.0) as u32, Relaxed);
        if self.live.is_some() {
            self.keep_up(at.epoch, rate);
        } else {
            self.due = wait_until_due(self.due, iq.len(), rate, 1.0);
        }
    }

    /// If this machine fell more than a second behind the radio, skip to now
    /// instead of drifting further back.
    fn keep_up(&mut self, epoch: u32, rate: u32) {
        let newest = self.bench.radio.span().1;
        if newest.epoch != epoch || newest.sample.saturating_sub(self.next) <= u64::from(rate) {
            return;
        }
        // While the radio was gone nothing came, and there is nothing to catch up on.
        let behind = self.bench.radio.waiting(At { epoch, sample: self.next });
        if behind > u64::from(rate) {
            tracing::warn!("too slow: skipped {:.1} s of radio", behind as f64 / f64::from(rate));
            self.stats.skipped.fetch_add(behind, Relaxed);
            self.reader = self.bench.radio.reader(newest);
            self.jump(newest.sample);
        }
    }

    fn jump(&mut self, to: u64) {
        self.path.reset();
        self.desk.jumped();
        self.next = to;
        self.next_signals = 0;
        self.next_levels = 0;
        self.due = Instant::now();
        self.stats.position.store(to, Relaxed);
    }

    fn follow(&mut self, epoch: Epoch) {
        self.path = self.bench.shop.parts.dsp.path(&epoch);
        self.desk.moved(&mut *self.path, epoch);
        self.jump(0);
        if self.live.is_some() {
            self.bands.moved(epoch);
        }
    }
}

/// Wait so that blocks leave at `speed` times normal, and return when the next
/// one is due.
pub fn wait_until_due(due: Instant, samples: usize, rate: u32, speed: f64) -> Instant {
    let now = Instant::now();
    // After a stall, carry on from here instead of rushing.
    let due = if now > due + Duration::from_millis(500) { now } else { due };
    let next = due + Duration::from_secs_f64(samples as f64 / f64::from(rate) / speed);
    thread::sleep(next.saturating_duration_since(now));
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::Mode;

    fn change(who: ListenerId, rx: RxId, hz: f64) -> Command {
        Command::Change { who, rx, stream: 1, spec: RxSpec::new(hz, Mode::Usb) }
    }
    fn view(who: ListenerId, high_hz: f64) -> Command {
        Command::View { who, view: View::new(0.0, high_hz, 100).expect("valid") }
    }

    #[test]
    fn only_the_last_wish_counts_and_everyone_gets_a_turn() {
        let mut wishes = Wishes::default();
        for n in 1..=100 {
            wishes.add(change(1, 1, f64::from(n)));
            wishes.add(change(2, 1, f64::from(n)));
            wishes.add(view(1, 1000.0 + f64::from(n)));
        }
        wishes.add(change(1, 2, 5.0));
        let order: Vec<_> = wishes.0.iter().map(subject).collect();
        let (one, two) = (Subject::Receiver(1), Subject::Receiver(2));
        assert_eq!(order, [Some((1, one)), Some((2, one)), Some((1, Subject::View)), Some((1, two))]);
        assert!(matches!(wishes.0[0], Command::Change { spec, .. } if spec.freq_hz == 100.0));

        wishes.heed(&Command::Close { who: 1, rx: 1 });
        assert_eq!(wishes.0.len(), 3);
        wishes.add(Command::Traces { who: 1, wanted: None });
        wishes.add(Command::Traces { who: 1, wanted: None });
        assert_eq!(wishes.0.len(), 4);
        wishes.heed(&Command::Leave { who: 1 });
        assert_eq!(wishes.0.iter().map(subject).collect::<Vec<_>>(), [Some((2, one))]);
    }
}
