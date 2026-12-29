//! One OpenWebRX+ site as a listener, written from what its protocol looks like on the
//! line and from no source code: it is under the AGPL.
//!
//! It must never send `selectprofile`, `setfrequency` or `setsdr`, which move the receiver
//! for everyone there, and never connects by itself a second time. All that it can say is
//! in [`says`].

#[cfg(test)]
pub mod made_up;
mod says;
mod status;
#[cfg(test)]
mod tests;
mod unpack;

pub use unpack::Unpacker;

use super::{
    Claim, End, Event, Events, Heard, LONGEST, Limit, Range, Refusal, Remote, Remotes, Sound, Tuning,
    bands::Span,
    dial::{Address, Reach},
    line::{
        self, LineLimits, NAME,
        meter::{self, Allowance, Metered},
    },
    list::Place,
};
use cq_dsp::lineup::RATE;
use futures_util::{FutureExt, SinkExt, StreamExt, future::BoxFuture};
use says::{Config, Named, Said};
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{runtime::Handle, sync::watch, time::timeout};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Error, Message, error::ProtocolError},
};
use unpack::Plain;

/// Its lists of bands and bookmarks can be long, and a row of its waterfall can have
/// 65,536 points of 4 bytes.
const LARGEST_MESSAGE: usize = 1 << 20;
/// Reckoned and not measured: a waterfall of 4096 points and 9 rows a second is 20 to
/// 150 kB, one of 16,384 points at most 600 kB, and sound at most 24 kB.
const BYTES_A_SECOND: usize = 1 << 20;
/// Where its websocket is.
const PATH: &str = "/ws/";
const LINE: LineLimits =
    LineLimits { message: LARGEST_MESSAGE, each_second: BYTES_A_SECOND, at_once: 4 * BYTES_A_SECOND };
/// Each message counts as this many bytes more, so that many small ones are too much, too.
const EACH_MESSAGE: usize = 1 << 10;
/// Sound can't come faster than it is made, but a stalled line brings many seconds at once.
const FASTEST: f64 = 1.1;
const CAUGHT_UP: Duration = Duration::from_secs(30);
/// But at first only this much, or sound of two channels, which comes twice as fast, would
/// be played for half a minute.
const AT_FIRST: Duration = Duration::from_secs(3);
/// So many breaks in so short a time are no bad line: we don't understand what it sends.
const MOST_BREAKS: usize = 6;
const BREAKS_WITHIN: Duration = Duration::from_secs(10);
/// Nor is it sound if more than a quarter of the samples of this time are as loud as can be.
const LOUD_FOR: usize = 2 * RATE as usize;
const FULL_SCALE: f32 = 0.999;
/// Messages in a row that we can't make sense of.
const MOST_ODD: u32 = 50;
/// For saying goodbye.
const PARTING: Duration = Duration::from_secs(1);

/// How long anything may take.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// Without any message, or later without sound.
    silence: Duration,
    /// Until the first sound: its radio may have to be switched on for us.
    first: Duration,
    /// It may tell of a new band in several messages.
    settle: Duration,
    /// After it was tuned anew on another band. What is on its way is still of the old one.
    muted: Duration,
    /// Altogether, however often the listener says that they are still there.
    stay: Duration,
    /// For asking what it can be set to, from looking up its name to the end of the answer.
    status: Duration,
}

const LIMITS: Limits = Limits {
    silence: Duration::from_secs(10),
    first: Duration::from_secs(20),
    settle: Duration::from_millis(300),
    muted: Duration::from_secs(1),
    stay: Duration::from_secs(4 * LONGEST.as_secs()),
    status: Duration::from_secs(8),
};

/// Connects to such sites.
pub struct OpenWebRx {
    reach: Reach,
    limits: Limits,
}

impl OpenWebRx {
    /// For a station that hears a real antenna.
    pub fn remotes() -> Arc<dyn Remotes> {
        Arc::new(Self { reach: Reach::Public, limits: LIMITS })
    }

    /// Connects to [`made_up::Site`]s: whatever host a place has, to its port on this
    /// computer.
    #[cfg(test)]
    pub fn here() -> Arc<dyn Remotes> {
        Arc::new(Self { reach: Reach::Here, limits: LIMITS })
    }
}

impl Remotes for OpenWebRx {
    fn connect(&self, runtime: &Handle, place: &Place, tuning: Tuning, events: Events) -> Box<dyn Remote> {
        self.connect_claiming(runtime, place, tuning, Box::new(|_| Ok(())), events)
    }

    fn connect_claiming(
        &self,
        runtime: &Handle,
        place: &Place,
        tuning: Tuning,
        claim: Claim,
        events: Events,
    ) -> Box<dyn Remote> {
        let (line, tunes) = watch::channel((0, tuning));
        runtime.spawn(attend(self.reach.address(place), self.reach, self.limits, claim, tunes, events));
        Box::new(Line(line))
    }

    fn bands(&self, place: &Place, claim: Claim) -> BoxFuture<'static, Result<Vec<Span>, Refusal>> {
        let (address, reach, patience) = (self.reach.address(place), self.reach, self.limits.status);
        Box::pin(async move {
            let address = address.map_err(Refusal::Address)?;
            status::ask(&address, reach, claim, patience).await
        })
    }
}

/// What a radio receives with this center and width. None if that makes no sense.
fn edges(center_hz: f64, rate_hz: f64) -> Option<Span> {
    let good = center_hz > 0.0 && center_hz < 1e12 && rate_hz > 0.0 && rate_hz < 1e10;
    good.then_some((center_hz - rate_hz / 2.0, center_hz + rate_hz / 2.0))
}

/// Dropping it closes the channel, by which [`attend`] knows.
struct Line(watch::Sender<(u32, Tuning)>);

impl Remote for Line {
    fn tune(&self, number: u32, tuning: Tuning) {
        self.0.send_replace((number, tuning));
    }
}

type Tunes = watch::Receiver<(u32, Tuning)>;
type Socket = WebSocketStream<Metered<line::Stream>>;

/// All of one connection, from looking up its address to the last event.
async fn attend(
    address: Result<Address, String>,
    reach: Reach,
    limits: Limits,
    claim: Claim,
    tunes: Tunes,
    mut events: Events,
) {
    let mut line = tunes.clone();
    let mut session = None;
    let listener = &mut events;
    let visit = async {
        let address = address.map_err(|why| Event::Refused(Refusal::Address(why)))?;
        let socket = line::open(&address, reach, claim, PATH, LINE).await.map_err(Event::Refused)?;
        session.insert(Session::new(socket, limits, tunes, listener)).run().await
    };
    let last = tokio::select! {
        biased;
        () = dropped(&mut line) => None,
        // The library reads what a stranger sends, and `events` is not ours either.
        end = AssertUnwindSafe(visit).catch_unwind() => match end {
            Ok(Err(last)) => Some(last),
            Err(_) => Some(Event::Ended(End::Nonsense)),
        },
    };
    if let Some(session) = session.take() {
        session.part().await;
    }
    drop(session);
    if let Some(last) = last.filter(|_| line.has_changed().is_ok()) {
        let _ = catch_unwind(AssertUnwindSafe(|| events(last)));
    }
}

async fn dropped(line: &mut Tunes) {
    while line.changed().await.is_ok() {}
}

fn samples_in(time: Duration) -> f64 {
    time.as_secs_f64() * f64::from(RATE)
}

/// Never ends well: the error is the last event.
type Going<T = ()> = Result<T, Event>;
/// What a session never returns.
enum Never {}

struct Session<'a> {
    socket: Socket,
    limits: Limits,
    tunes: Tunes,
    events: &'a mut Events,
    /// It said who it is.
    greeted: bool,
    /// The first sound was told.
    heard: bool,
    /// Some was told since the band was decided last.
    heard_here: bool,
    /// What it said of itself so far.
    site: Config,
    names: Vec<Named>,
    has_sam: bool,
    range: Option<Range>,
    /// When to act on another band. No sound is let through until then.
    decide_at: Option<Instant>,
    muted_until: Option<Instant>,
    tuned: u32,
    tuning: Tuning,
    unpacker: Unpacker,
    plain: Plain,
    /// What comes next doesn't follow what was told last.
    broken: bool,
    allowance: Allowance,
    /// When it lost its place lately.
    breaks: VecDeque<Instant>,
    /// Samples since this was looked at, and how many of them were at full scale.
    loud: (usize, usize),
    odd: u32,
    word_by: Instant,
    sound_by: Instant,
    began: Instant,
    leave_at: Instant,
    /// Whose rule that is.
    limit: Limit,
    /// How long there will have been no sound at `sound_by`.
    silent_for: Duration,
}

impl<'a> Session<'a> {
    fn new(socket: Socket, limits: Limits, tunes: Tunes, events: &'a mut Events) -> Self {
        let now = Instant::now();
        let (tuned, tuning) = *tunes.borrow();
        let mut allowance = Allowance::new(FASTEST * f64::from(RATE), samples_in(CAUGHT_UP));
        allowance.leave(samples_in(AT_FIRST));
        Self {
            socket,
            limits,
            tunes,
            events,
            greeted: false,
            heard: false,
            heard_here: false,
            site: Config::default(),
            names: Vec::new(),
            has_sam: false,
            range: None,
            decide_at: None,
            muted_until: None,
            tuned,
            tuning,
            unpacker: Unpacker::new(),
            plain: Plain::default(),
            broken: false,
            allowance,
            breaks: VecDeque::new(),
            loud: (0, 0),
            odd: 0,
            word_by: now + limits.silence,
            sound_by: now + limits.first,
            began: now,
            leave_at: now + limits.stay,
            limit: Limit::Ours(limits.stay),
            silent_for: limits.first,
        }
    }

    async fn run(&mut self) -> Going<Never> {
        self.say(says::hello()).await?;
        loop {
            let next = [Some(self.word_by), Some(self.sound_by), Some(self.leave_at), self.decide_at];
            let next = next.into_iter().flatten().min().unwrap_or(self.word_by);
            tokio::select! {
                biased;
                Ok(()) = self.tunes.changed() => self.tune().await?,
                came = self.socket.next() => self.hear(came).await?,
                () = tokio::time::sleep_until(next.into()) => {}
            }
            self.look_at_the_clock().await?;
        }
    }

    /// Hang up, politely if that is quick.
    async fn part(mut self) {
        let _ = timeout(PARTING, self.socket.close(None)).await;
    }

    async fn look_at_the_clock(&mut self) -> Going {
        let now = Instant::now();
        if now >= self.leave_at {
            return Err(Event::Ended(End::TimeUp(self.limit.clone())));
        }
        if now >= self.word_by {
            return Err(if self.greeted { self.broke() } else { Event::Refused(Refusal::Stranger) });
        }
        if now >= self.sound_by {
            return Err(self.instead(End::Silent(self.silent_for)));
        }
        if self.decide_at.is_some_and(|at| now >= at) {
            self.decide_at = None;
            self.decide().await?;
        }
        Ok(())
    }

    /// The last event when the line broke or it said nothing any more.
    fn broke(&self) -> Event {
        if self.heard { Event::Ended(End::Lost) } else { Event::Refused(Refusal::HungUp) }
    }

    /// This end, unless it never even said that it is an OpenWebRX.
    fn instead(&self, end: End) -> Event {
        if self.greeted { Event::Ended(end) } else { Event::Refused(Refusal::Stranger) }
    }

    async fn say(&mut self, text: String) -> Going {
        match timeout(self.limits.silence, self.socket.send(Message::text(text))).await {
            Ok(Ok(())) => Ok(()),
            _ => Err(self.broke()),
        }
    }

    async fn hear(&mut self, came: Option<Result<Message, Error>>) -> Going {
        let message = match came {
            // On purpose, so coming back by ourselves would be rude.
            Some(Ok(Message::Close(_))) if self.heard => return Err(Event::Ended(End::HungUp)),
            Some(Ok(Message::Close(_))) | None => return Err(self.broke()),
            Some(Ok(message)) => message,
            Some(Err(Error::Io(e))) if e.kind() != meter::TOO_MUCH => return Err(self.broke()),
            Some(Err(Error::ConnectionClosed | Error::AlreadyClosed)) => return Err(self.broke()),
            Some(Err(Error::Protocol(ProtocolError::ResetWithoutClosingHandshake))) => return Err(self.broke()),
            Some(Err(_)) => return Err(self.instead(End::Nonsense)),
        };
        if !self.socket.get_mut().charge(EACH_MESSAGE) {
            return Err(self.instead(End::Nonsense));
        }
        self.word_by = Instant::now() + self.limits.silence;
        let known = match &message {
            Message::Text(text) => match says::read(text) {
                Some(said) => {
                    self.take_in(said).await?;
                    true
                }
                None if !self.greeted => return Err(Event::Refused(Refusal::Stranger)),
                None => false,
            },
            Message::Binary(bytes) => match bytes.split_first() {
                Some((2, sound)) => {
                    self.sound(sound)?;
                    true
                }
                // Its waterfall, and sound of twice the width.
                Some((1 | 4 | 6, _)) => true,
                _ => false,
            },
            _ => true,
        };
        self.odd = if known { 0 } else { self.odd + 1 };
        if self.odd > MOST_ODD { Err(self.instead(End::Nonsense)) } else { Ok(()) }
    }

    async fn take_in(&mut self, said: Said) -> Going {
        match said {
            Said::Hello if !self.greeted => {
                self.greeted = true;
                self.say(says::rates()).await?;
            }
            Said::Config(config) => {
                if let Some(seconds) = config.stay() {
                    self.stay(seconds);
                }
                self.configure(config)?;
            }
            Said::Stay(seconds) => self.stay(seconds),
            Said::Names(names) => self.names = names,
            Said::HasSam(has_sam) => {
                let other = self.has_sam != has_sam;
                self.has_sam = has_sam;
                if other && self.tuning.mode == cq_proto::Mode::Sam && self.range.is_some() {
                    self.send_tuning().await?;
                }
            }
            // It let us stay for a while, and coming back at once would be rude.
            Said::Backoff(why) if self.heard => return Err(Event::Ended(End::TimeUp(Limit::Sent(why)))),
            Said::Backoff(why) => return Err(Event::Refused(Refusal::Backoff(why))),
            Said::Hello | Said::Other => {}
        }
        Ok(())
    }

    /// Leave a little before it shows us the door, which would look like a lost line.
    fn stay(&mut self, seconds: f64) {
        if seconds > 0.0 && seconds < self.limits.stay.as_secs_f64() {
            let time = Duration::from_secs_f64(seconds - (seconds / 10.0).min(5.0));
            if self.began + time < self.leave_at {
                self.leave_at = self.began + time;
                self.limit = Limit::Site(Duration::from_secs_f64(seconds));
            }
        }
    }

    fn configure(&mut self, new: Config) -> Going {
        let before = self.site.clone();
        let site = &mut self.site;
        site.center_freq = new.center_freq.or(site.center_freq);
        site.samp_rate = new.samp_rate.or(site.samp_rate);
        site.sdr_id = new.sdr_id.or(site.sdr_id.take());
        site.profile_id = new.profile_id.or(site.profile_id.take());
        site.audio_compression = new.audio_compression.or(site.audio_compression.take());
        // Compressed is what it is if it doesn't say.
        let packing = |c: &Config| c.audio_compression.clone().unwrap_or_else(|| "adpcm".into());
        if packing(&before) != packing(site) {
            self.unpacker = Unpacker::new();
            self.plain = Plain::default();
            self.broken = true;
            self.loud = (0, 0);
            self.allowance.leave(samples_in(AT_FIRST));
            if !matches!(&*packing(site), "adpcm" | "none") {
                // Sound of a kind we don't know.
                return Err(if self.heard { Event::Ended(End::Nonsense) } else { Event::Refused(Refusal::Unplayable) });
            }
        }
        let site = &self.site;
        let radio = |c: &Config| (c.center_freq, c.samp_rate, c.sdr_id.clone(), c.profile_id.clone());
        if radio(&before) != radio(site) {
            // Not put off by more of them, or a site could do that for ever.
            self.decide_at.get_or_insert(Instant::now() + self.limits.settle);
        }
        Ok(())
    }

    /// Its radio is on a band, for the first time or on another one now.
    async fn decide(&mut self) -> Going {
        let (Some(center), Some(rate)) = (self.site.center_freq, self.site.samp_rate) else { return Ok(()) };
        let (low_hz, high_hz) = edges(center, rate).ok_or(Event::Ended(End::Nonsense))?;
        let first = self.range.is_none();
        let range = Range { low_hz, high_hz, name: self.name() };
        self.newest_tuning();
        if !range.has(&self.tuning) {
            return Err(Event::Ended(End::OtherBand(range)));
        }
        self.range = Some(range.clone());
        self.tell(Event::Range(range));
        self.send_tuning().await?;
        self.say(says::start()).await?;
        let now = Instant::now();
        // One that goes from band to band without any sound is not waited for each time anew.
        if first || std::mem::take(&mut self.heard_here) {
            (self.sound_by, self.silent_for) = (now + self.limits.first, self.limits.first);
        }
        if !first {
            self.muted_until = Some(now + self.limits.muted);
        }
        Ok(())
    }

    fn name(&self) -> String {
        let (sdr, profile) = (self.site.sdr_id.as_deref(), self.site.profile_id.as_deref());
        let Some(profile) = profile else { return String::new() };
        let both = format!("{}|{profile}", sdr.unwrap_or_default());
        let named = self.names.iter().find(|n| n.id == both || n.id == profile);
        named.map(|n| n.name.clone()).unwrap_or_default()
    }

    fn newest_tuning(&mut self) {
        (self.tuned, self.tuning) = *self.tunes.borrow_and_update();
    }

    async fn tune(&mut self) -> Going {
        let Some(range) = self.range.clone().filter(|_| self.decide_at.is_none()) else {
            // Goes with what is decided then.
            return Ok(());
        };
        let before = self.tuned;
        self.newest_tuning();
        if !range.has(&self.tuning) {
            return Err(Event::Ended(End::OtherBand(range)));
        }
        let number = std::mem::replace(&mut self.tuned, before);
        self.send_tuning().await?;
        self.tuned = number;
        Ok(())
    }

    async fn send_tuning(&mut self) -> Going {
        let center = self.site.center_freq.unwrap_or_default();
        self.say(says::tune(center, &self.tuning, self.has_sam)).await
    }

    fn sound(&mut self, bytes: &[u8]) -> Going {
        let now = Instant::now();
        let mut samples = Vec::new();
        if self.site.audio_compression.as_deref() == Some("none") {
            self.plain.push(bytes, &mut samples);
        } else {
            let before = self.unpacker.breaks;
            self.broken |= !self.unpacker.push(bytes, &mut samples);
            // A new band begins with one.
            if !self.is_settling(now) {
                self.lost_its_place(self.unpacker.breaks - before, now)?;
            }
        }
        if samples.is_empty() {
            return Ok(());
        }
        if !self.allowance.take(samples.len(), now) {
            return Err(self.instead(End::Nonsense));
        }
        if self.is_settling(now) {
            self.broken = true;
            return Ok(());
        }
        (self.sound_by, self.silent_for) = (now + self.limits.silence, self.limits.silence);
        self.listen_for_noise(&samples)?;
        if std::mem::take(&mut self.broken) && self.heard {
            self.tell(Event::Gap(None));
        }
        (self.heard, self.heard_here) = (true, true);
        self.tell(Event::Sound(Sound { samples, arrived: now, heard: Heard::Unknown, tuned: self.tuned }));
        Ok(())
    }

    /// Whether its sound may still be of another band than the one we know of.
    fn is_settling(&self, now: Instant) -> bool {
        self.range.is_none() || self.decide_at.is_some() || self.muted_until.is_some_and(|until| now < until)
    }

    fn lost_its_place(&mut self, times: u32, now: Instant) -> Going {
        self.breaks.retain(|at| now.saturating_duration_since(*at) < BREAKS_WITHIN);
        self.breaks.extend((0..times).take(MOST_BREAKS).map(|_| now));
        if self.breaks.len() >= MOST_BREAKS { Err(self.instead(End::Nonsense)) } else { Ok(()) }
    }

    fn listen_for_noise(&mut self, samples: &[f32]) -> Going {
        for sample in samples {
            let (all, loud) = &mut self.loud;
            (*all, *loud) = (*all + 1, *loud + usize::from(sample.abs() >= FULL_SCALE));
            if *all == LOUD_FOR && 4 * std::mem::take(&mut self.loud).1 > LOUD_FOR {
                return Err(self.instead(End::Nonsense));
            }
        }
        Ok(())
    }

    fn tell(&mut self, event: Event) {
        // An error says that whoever listened is gone.
        if self.tunes.has_changed().is_ok() {
            (self.events)(event);
        }
    }
}
