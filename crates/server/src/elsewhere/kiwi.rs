//! One KiwiSDR as a listener, written from what its protocol looks like on the line and from
//! no source code: that is under the GPL. Its own page speaks from another path, by which a
//! KiwiSDR tells it from other programs. We are one, and never pretend otherwise.
//!
//! It tunes for each listener alone, so nothing here can move it for others. All that is ever
//! said to it is in [`says`]: no password, and nothing only to look busy.

#[cfg(test)]
pub mod made_up;
mod rate;
mod says;
#[cfg(test)]
mod tests;

use super::{
    Claim, End, Event, Events, Heard, LONGEST, Limit, Range, Refusal, Remote, Remotes, Sound, Tuning,
    bands::Span,
    dial::{Address, Reach},
    line::{
        self, LineLimits,
        meter::{self, Allowance, Metered},
    },
    list::Place,
};
use crate::hub::now_ms;
use cq_dsp::lineup::RATE;
use futures_util::{
    FutureExt, SinkExt, StreamExt,
    future::{BoxFuture, ready},
};
use rate::Resampler;
use says::{Names, Piece, Said};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{runtime::Handle, sync::watch, time::timeout};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Error, Message, error::ProtocolError},
};

/// All that such a radio hears, whoever listens to what.
const HEARS: Span = (10e3, 30e6);
/// Sound comes in frames of 1 kB, but nobody knows how long its settings are if it sends them.
const LARGEST_MESSAGE: usize = 256 << 10;
/// Sound of 20,250 samples a second is 41 kB.
const LINE: LineLimits = LineLimits { message: LARGEST_MESSAGE, each_second: 128 << 10, at_once: 1536 << 10 };
/// Each message counts as this many bytes more, so that many small ones are too much, too.
const EACH_MESSAGE: usize = 256;
/// Sound can't come faster than it is made, but a stalled line brings many seconds at once.
const FASTEST: f64 = 1.1;
const CAUGHT_UP: Duration = Duration::from_secs(30);
/// More than this left out is no gap that could be bridged.
const LONGEST_GAP: f64 = 30.0;
/// Frames in a row that we can't read.
const MOST_ODD: u32 = 50;
/// Frames in a row of a form that we didn't ask for. Some may have been on their way.
const MOST_UNASKED: u32 = 50;
/// How often its sample rate may become another one within [`RATES_WITHIN`], since each costs us
/// a new filter. That it is measured again and corrected by a little doesn't count.
const MOST_RATES: u32 = 20;
const RATES_WITHIN: Duration = Duration::from_secs(60);
/// Usual are 12,000 and 20,250.
const RATES: std::ops::RangeInclusive<f64> = 11_000.0..=21_000.0;
/// It hangs up on whoever is quiet for a minute.
const KEEPALIVE: Duration = Duration::from_secs(1);
/// For saying goodbye.
const PARTING: Duration = Duration::from_millis(500);

/// How long anything may take.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// Without any message, or later without sound.
    silence: Duration,
    /// Until the first sound.
    first: Duration,
    /// Altogether, however often the listener says that they are still there.
    stay: Duration,
}

const LIMITS: Limits = Limits {
    silence: Duration::from_secs(10),
    first: Duration::from_secs(20),
    stay: Duration::from_secs(4 * LONGEST.as_secs()),
};

/// Connects to such sites.
pub struct KiwiSdr {
    reach: Reach,
    limits: Limits,
}

impl KiwiSdr {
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

impl Remotes for KiwiSdr {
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

    /// Asks nobody: it is the same for all of them.
    fn bands(&self, _place: &Place, _claim: Claim) -> BoxFuture<'static, Result<Vec<Span>, Refusal>> {
        Box::pin(ready(Ok(vec![HEARS])))
    }
}

fn hears() -> Range {
    Range { low_hz: HEARS.0, high_hz: HEARS.1, name: String::new() }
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
        // No reason to take a place there first.
        fits(&tunes.borrow().1)?;
        // The number makes us an outside program.
        let path = format!("/{}/SND", now_ms() / 1000);
        let socket = line::open(&address, reach, claim, &path, LINE).await.map_err(Event::Refused)?;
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

/// Never ends well: the error is the last event.
type Going<T = ()> = Result<T, Event>;
/// What a session never returns.
enum Never {}

fn fits(tuning: &Tuning) -> Going {
    let range = hears();
    if range.has(tuning) { Ok(()) } else { Err(Event::Ended(End::OtherBand(range))) }
}

struct Session<'a> {
    socket: Socket,
    limits: Limits,
    tunes: Tunes,
    events: &'a mut Events,
    /// It sent something that a KiwiSDR sends.
    greeted: bool,
    /// We asked for sound.
    asked: bool,
    /// The first sound was told.
    heard: bool,
    /// Nothing can be written any more, but what it said last may still come.
    deaf: bool,
    /// What it calls its rate, and what that really is.
    audio_rate: Option<f64>,
    sample_rate: Option<f64>,
    rates: Allowance,
    /// None until sound comes at a new rate.
    resampler: Option<Resampler>,
    /// The number of the next frame, if it follows.
    next: Option<u32>,
    tuned: u32,
    allowance: Allowance,
    odd: u32,
    /// Frames since the last that could be played, and the form of the newest.
    unasked: (u32, &'static str),
    names: Names,
    word_by: Instant,
    sound_by: Instant,
    keep_at: Instant,
    leave_at: Instant,
}

impl<'a> Session<'a> {
    fn new(socket: Socket, limits: Limits, tunes: Tunes, events: &'a mut Events) -> Self {
        let now = Instant::now();
        let rate = f64::from(RATE);
        Self {
            socket,
            limits,
            tunes,
            events,
            greeted: false,
            asked: false,
            heard: false,
            deaf: false,
            audio_rate: None,
            sample_rate: None,
            rates: Allowance::new(f64::from(MOST_RATES) / RATES_WITHIN.as_secs_f64(), f64::from(MOST_RATES)),
            resampler: None,
            next: None,
            tuned: 0,
            allowance: Allowance::new(FASTEST * rate, CAUGHT_UP.as_secs_f64() * rate),
            odd: 0,
            unasked: (0, ""),
            names: Names::default(),
            word_by: now + limits.silence,
            sound_by: now + limits.first,
            keep_at: now + KEEPALIVE,
            leave_at: now + limits.stay,
        }
    }

    async fn run(&mut self) -> Going<Never> {
        self.say(says::AUTH).await?;
        loop {
            let next = self.word_by.min(self.sound_by).min(self.keep_at).min(self.leave_at);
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
            return Err(Event::Ended(End::TimeUp(Limit::Ours(self.limits.stay))));
        }
        if now >= self.word_by {
            let time = self.limits.silence;
            return Err(match self.greeted {
                false => Event::Refused(Refusal::Stranger),
                // It is we who hang up.
                true if !self.asked => Event::Refused(Refusal::NoRate(time)),
                true if !self.heard => Event::Refused(Refusal::Quiet(time)),
                true => Event::Ended(End::Lost),
            });
        }
        if now >= self.sound_by {
            if self.unasked.0 > 0 {
                return Err(self.instead(End::Unasked(self.unasked.1)));
            }
            if self.greeted && !self.asked {
                return Err(Event::Refused(Refusal::NoRate(self.limits.first)));
            }
            let time = if self.heard { self.limits.silence } else { self.limits.first };
            return Err(self.instead(End::Silent(time)));
        }
        if now >= self.keep_at {
            self.keep_at = now + KEEPALIVE;
            self.say(says::KEEPALIVE).await?;
        }
        Ok(())
    }

    /// The last event when the line broke.
    fn broke(&self) -> Event {
        if self.heard { Event::Ended(End::Lost) } else { Event::Refused(Refusal::HungUp) }
    }

    /// This end, unless it never even sent what a KiwiSDR sends.
    fn instead(&self, end: End) -> Event {
        if self.greeted { Event::Ended(end) } else { Event::Refused(Refusal::Stranger) }
    }

    async fn say(&mut self, text: &str) -> Going {
        if self.deaf {
            return Ok(());
        }
        match timeout(self.limits.silence, self.socket.send(Message::text(text))).await {
            Ok(Ok(())) => Ok(()),
            // It may have said why and hung up at once, and that is still to be read.
            Ok(Err(_)) => {
                self.deaf = true;
                Ok(())
            }
            Err(_) => Err(self.broke()),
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
        let frame = match &message {
            Message::Text(text) => text.as_bytes(),
            Message::Binary(bytes) => bytes,
            _ => return Ok(()),
        };
        let said = says::read(frame);
        self.odd = if said == Said::Odd { self.odd + 1 } else { 0 };
        match said {
            Said::Words(words) => self.take_in(&words).await,
            Said::Sound(piece) => self.sound(&piece),
            // Until it knows what we want, it may send what it likes.
            Said::Unasked(form) if self.asked => self.unasked(form),
            Said::Odd if self.odd > MOST_ODD => Err(self.instead(End::Nonsense)),
            Said::Unasked(_) | Said::Odd | Said::Other => Ok(()),
        }
    }

    /// Pass over a frame that we can't play.
    fn unasked(&mut self, form: &'static str) -> Going {
        if self.unasked.0 == 0 && !self.heard {
            tracing::debug!("KiwiSDR, before the first sound: a frame of {form} sound, which we didn't ask for");
        }
        self.unasked = (self.unasked.0 + 1, form);
        if self.unasked.0 > MOST_UNASKED { Err(self.instead(End::Unasked(form))) } else { Ok(()) }
    }

    async fn take_in(&mut self, words: &str) -> Going {
        self.greeted = true;
        let reason = says::words(words).find(|(name, _)| *name == "reason_disabled").map_or("", |(_, reason)| reason);
        for (name, value) in says::words(words) {
            if !self.heard
                && let Some(name) = self.names.note(name)
            {
                tracing::debug!("KiwiSDR, before the first sound: {name}");
            }
            if let Some((refusal, end)) = says::over(name, value, reason) {
                return Err(if self.heard { Event::Ended(end) } else { Event::Refused(refusal) });
            }
            match name {
                "audio_rate" => self.audio_rate = Some(self.rate(value)?),
                "sample_rate" => self.sample_rate = Some(self.rate(value)?),
                _ => {}
            }
        }
        self.follow_rate()?;
        // The measured one may come only after that.
        match self.audio_rate.filter(|_| !self.asked) {
            Some(audio_rate) => self.ask(audio_rate).await,
            None => Ok(()),
        }
    }

    /// What it says that a rate is now.
    fn rate(&self, value: &str) -> Going<f64> {
        value.parse().ok().filter(|rate| RATES.contains(rate)).ok_or_else(|| self.nonsense())
    }

    fn nonsense(&self) -> Event {
        if self.heard { Event::Ended(End::Nonsense) } else { Event::Refused(Refusal::Stranger) }
    }

    /// How many samples a second it sends: as measured, or until that is known by name.
    fn real_rate(&self) -> Option<f64> {
        self.sample_rate.or(self.audio_rate)
    }

    fn follow_rate(&mut self) -> Going {
        let rate = self.real_rate();
        let Some((resampler, rate)) = self.resampler.as_mut().zip(rate) else { return Ok(()) };
        if resampler.correct(rate) {
            return Ok(());
        }
        self.resampler = None;
        if self.rates.take(1, Instant::now()) { Ok(()) } else { Err(self.nonsense()) }
    }

    /// It let us in: say what we want to hear.
    async fn ask(&mut self, audio_rate: f64) -> Going {
        let (tuned, tuning) = *self.tunes.borrow_and_update();
        fits(&tuning)?;
        self.asked = true;
        self.tell(Event::Range(hears()));
        for text in says::begin(audio_rate, &tuning) {
            self.say(&text).await?;
        }
        self.tuned = tuned;
        tracing::debug!("KiwiSDR, before the first sound: asked for it");
        Ok(())
    }

    async fn tune(&mut self) -> Going {
        let (tuned, tuning) = *self.tunes.borrow_and_update();
        fits(&tuning)?;
        // Otherwise it goes with all else that we ask for.
        if self.asked {
            self.say(&says::tune(&tuning)).await?;
            self.tuned = tuned;
        }
        Ok(())
    }

    fn sound(&mut self, piece: &Piece) -> Going {
        let Some(rate) = self.real_rate().filter(|_| self.asked) else { return Ok(()) };
        self.unasked.0 = 0;
        let now = Instant::now();
        let other_rate = self.resampler.is_none();
        let resampler = self.resampler.get_or_insert_with(|| Resampler::new(rate));
        let skipped = self.next.map_or(0, |next| piece.number.wrapping_sub(next));
        if other_rate || piece.afresh || skipped > 0 {
            let missing = f64::from(skipped) * piece.count() as f64 / rate;
            let known = !other_rate && !piece.afresh && missing <= LONGEST_GAP;
            // What the filter still holds is lost, too.
            let gap = known.then(|| Duration::from_secs_f64(missing + resampler.held()));
            resampler.begin_anew();
            if self.heard {
                self.tell(Event::Gap(gap));
            }
        }
        self.next = Some(piece.number.wrapping_add(1));
        let mut samples = Vec::with_capacity(piece.count() + piece.count() / 8);
        if let Some(resampler) = &mut self.resampler {
            resampler.push(piece.samples(), &mut samples);
        }
        if !self.allowance.take(samples.len(), now) {
            return Err(self.instead(End::Nonsense));
        }
        if samples.is_empty() {
            return Ok(());
        }
        self.sound_by = now + self.limits.silence;
        if !self.heard {
            tracing::debug!("KiwiSDR: the first sound");
        }
        // Only now, since a gap before the first sound is none.
        self.heard = true;
        self.tell(Event::Sound(Sound { samples, arrived: now, heard: Heard::Unknown, tuned: self.tuned }));
        Ok(())
    }

    fn tell(&mut self, event: Event) {
        // An error says that whoever listened is gone.
        if self.tunes.has_changed().is_ok() {
            (self.events)(event);
        }
    }
}
