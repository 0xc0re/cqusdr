//! Listening from elsewhere: a receiver can also be heard from receivers of other people,
//! on the owner's list or picked on the map, that let other programs in.
//!
//! [`owrx`] speaks to one OpenWebRX+ site and [`kiwi`] to one KiwiSDR, and [`kinds`] knows
//! which is asked for a place. Both go over a [`line`](mod@line), and [`dial`] decides which addresses may
//! be reached at all. [`registry`] sees to it that no site is asked twice or too soon, and
//! [`run`] plays one receiver from several places. The owner's [`list`] is changed
//! through [`web`], and [`bands`] knows which of the places can hear what. The [`directory`]
//! has the lists of receivers for the map, and what is in [`never`] is not used at all.
//! [`guests`] has what visitors may do with it, if the owner lets them.
//!
//! Only this folder makes such connections, only while somebody listens that way or is
//! about to choose, and never without a real antenna, so never from a test. Whatever a site sends is as
//! hostile as what a browser sends.

pub mod bands;
pub mod dial;
pub mod directory;
pub mod guests;
pub mod kinds;
pub mod kiwi;
pub mod line;
pub mod list;
pub mod never;
pub mod owrx;
pub mod registry;
pub mod run;
pub mod stand_in;
pub mod web;
mod words;

use crate::{hub::now_ms, limits::Slots, lock};
use cq_proto::{Mode, RxSpec, message::PlaceState};
use directory::{Directory, Fetch};
use futures_util::future::{BoxFuture, ready};
use guests::Guests;
use list::{Kind, List, Place};
use never::Never;
use registry::Registry;
use std::{
    net::IpAddr,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::runtime::Handle;

/// Whether sessions can play it. If not, no page is told of it, not even the owner's.
pub const PLAYS: bool = true;
/// Other places for one receiver.
pub const MOST_AT_ONCE: usize = 3;
/// It ends after this long unless somebody says that they are still there.
pub const LONGEST: Duration = Duration::from_secs(3600);
/// How long before that the page is told.
pub const ASKS_BEFORE: Duration = Duration::from_secs(5 * 60);
/// Dragging a receiver along the band changes it many times. The other places are
/// tuned once it has been still for this long.
pub const STILL: Duration = Duration::from_millis(300);
/// From the end of one connection to a site to the next at least, whoever asks and whatever
/// for. Nobody has told us yet how soon is too soon.
pub const BETWEEN: Duration = Duration::from_secs(120);
/// How long after a connection was lost, and not refused, it is tried again, once. Less
/// than [`BETWEEN`] would only be told to wait.
pub const RETRY: Duration = Duration::from_secs(120);
/// Receivers that can be heard from elsewhere at the same time, by the owner's pages
/// together. Each has threads and some megabytes of its own.
pub const MOST_USES: usize = 4;
/// Connections to other receivers at the same time, of the whole station and all kinds.
pub const MOST_CONNECTIONS: usize = 4;
/// Longest text of another site that is shown, in letters.
const LONGEST_WORDS: usize = 80;
/// And as part of a message, where it is cut off: a reason, and the name of a band.
const LONGEST_QUOTE: usize = 40;
const LONGEST_BAND: usize = 20;

/// What another receiver is tuned to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuning {
    /// The carrier, as in [`RxSpec`].
    pub freq_hz: f64,
    /// USB, LSB, AM or SAM. A site without SAM uses AM.
    pub mode: Mode,
    /// Passband edges as offsets from the carrier; `low < high`.
    pub low_hz: f32,
    pub high_hz: f32,
}

impl Tuning {
    /// None for settings that can't be heard from elsewhere: only voices on USB, LSB, AM
    /// and SAM can.
    pub fn of(spec: &RxSpec) -> Option<Self> {
        let RxSpec { freq_hz, mode, low_hz, high_hz, .. } = *spec;
        let fits = spec.is_valid() && matches!(mode, Mode::Usb | Mode::Lsb | Mode::Am | Mode::Sam);
        fits.then_some(Self { freq_hz, mode, low_hz, high_hz })
    }
}

/// What a site receives now.
#[derive(Debug, Clone, PartialEq)]
pub struct Range {
    pub low_hz: f64,
    pub high_hz: f64,
    /// What the site calls it, made harmless by [`clean`]. May be empty.
    pub name: String,
}

impl Range {
    /// Whether all of the passband is in it.
    pub fn has(&self, tuning: &Tuning) -> bool {
        tuning.freq_hz + f64::from(tuning.low_hz) >= self.low_hz
            && tuning.freq_hz + f64::from(tuning.high_hz) <= self.high_hz
    }
}

/// What is known of when a piece of sound was received.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Heard {
    /// Nothing but when it arrived. All that OpenWebRX has.
    Unknown,
    /// By the site's own GPS: milliseconds since 1970, in UTC, of the first sample. A
    /// first guess, as arrival is: only the sound itself shows how it lines up.
    Gps(f64),
}

/// A piece of sound as it arrived.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    /// Mono at [`cq_dsp::lineup::RATE`] by the site's own clock, full scale 1.0, already
    /// demodulated. A source that gets anything else makes this of it. All finite.
    pub samples: Vec<f32>,
    /// When the last of it was here.
    pub arrived: Instant,
    pub heard: Heard,
    /// The newest [`Remote::tune`] that had been sent when it arrived, or 0 for the
    /// tuning at the start. What was on its way then is still of the one before.
    pub tuned: u32,
}

/// What comes from one connection. [`Event::Refused`] or [`Event::Ended`] is always the
/// last, and one of them comes unless the [`Remote`] was dropped first.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// It let us in and receives this. Comes before any sound, and again when it changes;
    /// sound after that is of the new one. Our frequency is in it, or it is
    /// [`End::OtherBand`] instead.
    Range(Range),
    Sound(Sound),
    /// What comes next doesn't follow what came last. How much is missing, if that is known.
    Gap(Option<Duration>),
    /// No sound ever came, and none will. May follow [`Event::Range`]: some sites let us in,
    /// say what they receive and only then turn us away.
    Refused(Refusal),
    /// It let us in, and that is over. [`End::Lost`] only after the first
    /// [`Event::Sound`]: what breaks before that may be a refusal, so it is
    /// [`Refusal::HungUp`] and not tried again.
    Ended(End),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// It said that it has no place for us, and why, made harmless by [`clean`].
    Backoff(String),
    /// HTTP 429 instead of a websocket.
    TooMany,
    /// HTTP 403 or 404 instead of a websocket. With OpenWebRX+ that may mean a ban of 12 hours.
    Shut(u16),
    /// It hung up before the first sound without a word, which may be a refusal, too.
    HungUp,
    /// It sent us to another address, with this HTTP status, or 0 if it said so in its own
    /// protocol. We never follow.
    Redirect(u16),
    /// We may not connect to that address, for this reason. Nothing was sent.
    Address(String),
    /// Nobody answers there.
    Unreachable(Fail),
    /// Whatever answers, it is not a receiver of this kind.
    Stranger,
    /// It is, but packs its sound in a way that we don't know.
    Unplayable,
    /// We were there a moment ago, or were refused, and leave it alone for this much longer.
    /// Nothing was sent.
    TooSoon(Duration),
    /// Another receiver of this station is using it already. Nothing was sent.
    InUse,
    /// It went on with the connection, but said nothing for this long before any sound.
    Quiet(Duration),
    /// A KiwiSDR that never said its sample rate for this long, so we couldn't ask for sound.
    NoRate(Duration),
    /// It lets in only those with a password, or has room only for those.
    Password,
    /// It turned us away with this word of its protocol, which we don't know the meaning of.
    /// Made harmless by [`clean`].
    Code(String),
    /// It lets no other programs in.
    NoApps,
    /// It lets each address listen only so long a day, and ours has.
    DayUsed,
    /// It lets each address in once, and somebody at ours is there.
    SameAddress,
    /// Its owner switched it off, and why, made harmless by [`clean`].
    Off(String),
    /// What it shows for its name over https doesn't count.
    Certificate(Flaw),
    /// The owner wrote down never to use that address. Nothing was sent.
    Never,
    /// This station has [`MOST_CONNECTIONS`] already. Nothing was sent.
    StationFull,
    /// Visitors have used what there is for them, in these words. Nothing was sent.
    Guests(String),
}

/// What is wrong with a certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flaw {
    Expired,
    NotYetValid,
    OtherName,
    /// Nobody whom this computer trusts signed it.
    UnknownIssuer,
    Other,
}

/// Why nobody could be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    /// The name leads nowhere, or nobody could be asked.
    NoName,
    NameTimedOut,
    NoRoute,
    /// The computer is there, but nothing listens on that port.
    Refused,
    TimedOut,
    /// It took the connection and didn't answer.
    Mute,
    /// What stands before the site says that it is off.
    Http(u16),
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// Our frequency is not, or no longer, in what it receives.
    OtherBand(Range),
    /// Nobody may stay longer.
    TimeUp(Limit),
    /// There was sound, and then it ended the connection as one does on purpose.
    HungUp,
    /// There was sound, and then the connection broke or nothing at all came for a while.
    Lost,
    /// It goes on talking, but sent no sound for this long.
    Silent(Duration),
    /// It sent something that makes no sense, or far too much.
    Nonsense,
    /// It goes on sending sound of this form, which we didn't ask for.
    Unasked(&'static str),
    /// It lets each address listen only so long a day, and now ours has.
    DayUsed,
    /// It needs our place for somebody else.
    NoPlace,
    /// The owner wrote down just now never to use that address.
    Never,
}

/// Whose rule it is that ends a visit.
#[derive(Debug, Clone, PartialEq)]
pub enum Limit {
    /// The site told it before.
    Site(Duration),
    Ours(Duration),
    /// The site sent us away with these words, made harmless by [`clean`].
    Sent(String),
}

const A_DAY: Duration = Duration::from_secs(24 * 3600);
const DAY_USED: &str = "Daily listening limit of the site reached for this station's address.";

/// What another site says, marked as its words.
fn quoted(said: &str) -> String {
    if said.is_empty() { String::new() } else { format!(" Site says: “{}”.", words::cut(said, LONGEST_QUOTE)) }
}

impl Refusal {
    /// How long to leave the site alone after this, also across a restart of the server.
    pub fn rest(&self) -> Duration {
        match self {
            Self::DayUsed => A_DAY,
            Self::Shut(_) | Self::Password | Self::NoApps => Duration::from_secs(12 * 3600),
            Self::Backoff(_)
            | Self::TooMany
            | Self::HungUp
            | Self::Quiet(_)
            | Self::NoRate(_)
            | Self::Code(_)
            | Self::SameAddress
            | Self::Off(_) => Duration::from_secs(3 * 60),
            Self::Redirect(_) | Self::Unreachable(_) | Self::Stranger | Self::Unplayable | Self::Certificate(_) => {
                BETWEEN
            }
            // We never got as far as asking.
            Self::TooSoon(_) | Self::InUse | Self::Address(_) | Self::Never | Self::StationFull | Self::Guests(_) => {
                Duration::ZERO
            }
        }
    }

    pub fn state(&self) -> PlaceState {
        match self {
            Self::Backoff(_) | Self::TooMany | Self::SameAddress => PlaceState::Busy,
            Self::Shut(_)
            | Self::HungUp
            | Self::Quiet(_)
            | Self::NoRate(_)
            | Self::Code(_)
            | Self::Redirect(_)
            | Self::Address(_)
            | Self::Stranger
            | Self::Unplayable
            | Self::Password
            | Self::NoApps
            | Self::DayUsed
            | Self::Certificate(_)
            | Self::Never
            | Self::StationFull
            | Self::Guests(_) => PlaceState::Refused,
            Self::Unreachable(_) | Self::Off(_) => PlaceState::Gone,
            Self::TooSoon(_) | Self::InUse => PlaceState::Waiting,
        }
    }

    /// In words for the listener, who asked for a receiver of this kind.
    pub fn why(&self, kind: Kind) -> String {
        match self {
            Self::Backoff(said) => format!("All listener slots taken.{}", quoted(said)),
            Self::TooMany => "Too many requests (HTTP 429).".into(),
            Self::Shut(status) => format!("Refused (HTTP {status})."),
            Self::HungUp => "Closed by the site before any sound.".into(),
            Self::Redirect(0) => "Redirect not followed.".into(),
            Self::Redirect(status) => format!("Redirect (HTTP {status}) not followed."),
            Self::Address(why) => why.clone(),
            Self::Unreachable(fail) => fail.why(),
            Self::Stranger => match kind {
                Kind::OpenWebRx => "Not an OpenWebRX server.".into(),
                Kind::KiwiSdr => "Not a KiwiSDR server.".into(),
            },
            Self::Unplayable => "Unknown audio compression, can't be played.".into(),
            Self::TooSoon(left) => format!("Reconnect hold-off: {}.", words::time(*left)),
            Self::InUse => {
                "This station is connected there already, for another receiver. One connection per site.".into()
            }
            Self::Quiet(time) => format!("No message for {} before any sound, disconnected.", words::time(*time)),
            Self::NoRate(time) => {
                format!("No sound: the site did not send audio_rate within {}, disconnected.", words::time(*time))
            }
            Self::Password => "Password required, or only channels with a password are free. We never send one.".into(),
            Self::Code(said) => format!("Refused by the site ({}).", words::cut(said, LONGEST_QUOTE)),
            Self::NoApps => "Refused: the site lets no other programs in.".into(),
            Self::DayUsed => DAY_USED.into(),
            Self::SameAddress => {
                "One listener per address, and somebody at this station's is connected already.".into()
            }
            Self::Off(said) => format!("Receiver is switched off.{}", quoted(said)),
            Self::Certificate(flaw) => format!("TLS certificate {}, not connected.", flaw.why()),
            Self::Never => "Address is on this station's list “Never use”, not connected.".into(),
            Self::StationFull => {
                format!("All {MOST_CONNECTIONS} connections of this station to other receivers are in use.")
            }
            Self::Guests(why) => why.clone(),
        }
    }
}

impl Flaw {
    fn why(self) -> &'static str {
        match self {
            Self::Expired => "has expired",
            Self::NotYetValid => "is not valid yet",
            Self::OtherName => "is for another name",
            Self::UnknownIssuer => "is from an unknown issuer",
            Self::Other => "is invalid",
        }
    }
}

impl Fail {
    fn why(self) -> String {
        let patience = words::time(dial::PATIENCE);
        match self {
            Self::NoName => "DNS lookup failed, no address for this name.".into(),
            Self::NameTimedOut => format!("No DNS answer within {patience}."),
            Self::NoRoute => "No network route to the site.".into(),
            Self::Refused => "TCP connection refused on that port.".into(),
            Self::TimedOut => format!("No TCP answer within {patience}."),
            Self::Mute => format!("Connected, but no HTTP answer within {patience}."),
            Self::Http(status) => format!("Site is down behind its proxy (HTTP {status})."),
            Self::Other => "TCP connection failed.".into(),
        }
    }
}

impl End {
    /// How long to leave the site alone after this, as with [`Refusal::rest`]. Whoever was
    /// shown the door doesn't knock again at once.
    pub fn rest(&self) -> Duration {
        match self {
            Self::Lost => RETRY,
            Self::OtherBand(_) | Self::Never => BETWEEN,
            Self::TimeUp(_) | Self::HungUp | Self::Silent(_) | Self::Nonsense | Self::Unasked(_) | Self::NoPlace => {
                Duration::from_secs(3 * 60)
            }
            Self::DayUsed => A_DAY,
        }
    }

    /// Whether to try once more, after [`RETRY`].
    pub fn may_retry(&self) -> bool {
        matches!(self, Self::Lost)
    }

    pub fn state(&self) -> PlaceState {
        match self {
            Self::OtherBand(_) => PlaceState::OtherBand,
            Self::NoPlace => PlaceState::Busy,
            Self::Never => PlaceState::Refused,
            Self::TimeUp(_)
            | Self::HungUp
            | Self::Lost
            | Self::Silent(_)
            | Self::Nonsense
            | Self::Unasked(_)
            | Self::DayUsed => PlaceState::Gone,
        }
    }

    /// In words for the listener, whose receiver is at `freq_hz`.
    pub fn why(&self, freq_hz: f64) -> String {
        match self {
            Self::OtherBand(Range { low_hz, high_hz, name }) => {
                let name =
                    if name.is_empty() { name.clone() } else { format!(" ({})", words::cut(name, LONGEST_BAND)) };
                // Only a part of the filter may lie outside.
                let how = if (*low_hz..=*high_hz).contains(&freq_hz) { "isn't fully covered" } else { "isn't covered" };
                let [low, high, ours] = [*low_hz, *high_hz, freq_hz].map(words::mhz);
                format!("Now on {low} to {high} MHz{name}, so {ours} MHz {how}. Disconnected.")
            }
            Self::TimeUp(Limit::Site(time)) => format!("Session limit of the site reached ({}).", words::time(*time)),
            Self::TimeUp(Limit::Ours(time)) => format!("Our limit for one session reached ({}).", words::time(*time)),
            Self::TimeUp(Limit::Sent(said)) => format!("Session ended by the site.{}", quoted(said)),
            Self::HungUp => "Connection closed by the site.".into(),
            // The first time it is tried once more, which has words of its own.
            Self::Lost => "Connection lost again after one reconnect.".into(),
            Self::Silent(time) => format!("No sound for {}, disconnected.", words::time(*time)),
            Self::Nonsense => "Unreadable or too much data, disconnected.".into(),
            Self::Unasked(form) => {
                format!("Site sends {form} sound although we asked for uncompressed mono, disconnected.")
            }
            Self::DayUsed => DAY_USED.into(),
            Self::NoPlace => "Listener slot withdrawn by the site: none left for other programs.".into(),
            Self::Never => "Address is on this station's list “Never use” now, disconnected.".into(),
        }
    }
}

/// Words of another site on one short line, without marks that could disguise what
/// stands around them. They are still only text, and never part of a page's code.
pub fn clean(words: &str) -> String {
    let odd = |c: &char| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
            || matches!(c, '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
    };
    // However much there is, only the beginning is looked at.
    let some = words.chars().take(8 * LONGEST_WORDS).map(|c| if c.is_whitespace() { ' ' } else { c });
    let some: String = some.filter(|c| !odd(c)).collect();
    let line = some.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(LONGEST_WORDS).collect::<String>().trim_end().into()
}

/// Takes what comes from one connection. Called on the runtime, so it must neither wait
/// nor block: when whoever listens is behind, it drops sound and says so with an
/// [`Event::Gap`], but never drops anything else.
///
/// The first may come before [`Remotes::connect`] or [`registry::Registry::connect`]
/// has returned, on the thread that called it. So nobody may hold a lock while connecting
/// that this takes as well, nor count on having the connection when it is called.
pub type Events = Box<dyn FnMut(Event) + Send>;

/// An address that a name leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub ip: IpAddr,
    /// Whose computer that is, as [`dial::Reach::site`] writes it.
    pub site: String,
}

/// Asked with every address that a name leads to, before anything is sent there. An error is
/// the last event of the connection. May write to the disk; not for the runtime.
pub type Claim = Box<dyn FnOnce(Vec<Found>) -> Result<(), Refusal> + Send>;

/// Receivers elsewhere, of one kind or of all: see [`kinds::Kinds`].
pub trait Remotes: Send + Sync {
    /// Connect once, without waiting for it, and tell `events` how it goes. Uses `runtime`
    /// for the work, since the caller may be on a thread of its own. Only [`registry`]
    /// calls this: it knows whether the site may be asked now. `events` may be called
    /// before this returns, see [`Events`].
    fn connect(&self, runtime: &Handle, place: &Place, tuning: Tuning, events: Events) -> Box<dyn Remote>;

    /// The same for a kind that looks up where the place is, which every real one has to:
    /// `claim` has a say then. This is what [`registry`] calls.
    fn connect_claiming(
        &self,
        runtime: &Handle,
        place: &Place,
        tuning: Tuning,
        _claim: Claim,
        events: Events,
    ) -> Box<dyn Remote> {
        self.connect(runtime, place, tuning, events)
    }

    /// Ask a place once what it can be set to, without listening there. `claim` has a say
    /// here, too, but nothing is taken. Only [`bands`] uses this. A kind that can't tell is
    /// not asked.
    fn bands(&self, _place: &Place, _claim: Claim) -> BoxFuture<'static, Result<Vec<bands::Span>, Refusal>> {
        Box::pin(ready(Err(Refusal::Stranger)))
    }
}

/// One connection. Dropping it hangs up at once, and nothing is told of it after that
/// but what is just being told. Nothing here waits.
pub trait Remote: Send {
    /// Tune elsewhere within what the site receives, or end with [`End::OtherBand`].
    /// `number` goes up each time, for [`Sound::tuned`]. Never moves the site's radio.
    fn tune(&self, number: u32, tuning: Tuning);
}

/// The owner's list and the connections, for the whole station.
pub struct Elsewhere {
    kept: Mutex<Kept>,
    /// Held while a new list is written to the disk. `kept` never is: sessions ask for it.
    changing: Mutex<()>,
    /// None without a real antenna.
    registry: Option<Arc<Registry>>,
    /// The lists of receivers for the map.
    pub directory: Directory,
    /// Whom not to use. The registry has the same one.
    pub never: Arc<Never>,
    /// What visitors may use.
    pub guests: Guests,
    /// One for each receiver of the owner that is heard from elsewhere.
    pub uses: Arc<Slots>,
}

/// The list as it is now.
#[derive(Debug, Clone)]
pub struct Kept {
    pub list: List,
    /// Goes up with every change, as with the radios.
    pub revision: u64,
}

impl Elsewhere {
    pub fn open(data: &Path, remotes: Option<Arc<dyn Remotes>>, fetch: Option<Arc<dyn Fetch>>) -> anyhow::Result<Self> {
        let registry = remotes.map(|r| Registry::open(data, r)).transpose()?.map(Arc::new);
        let never = match &registry {
            Some(registry) => registry.never.clone(),
            None => Arc::new(Never::open(data)?),
        };
        // Never a revision that a page still has from before a restart.
        let kept = Mutex::new(Kept { list: List::open(data)?, revision: now_ms() });
        Ok(Self {
            kept,
            changing: Mutex::default(),
            registry,
            directory: Directory::open(data, fetch, never.clone()),
            never,
            guests: Guests::open(data)?,
            uses: Slots::new(MOST_USES, MOST_USES),
        })
    }

    pub fn kept(&self) -> Kept {
        lock(&self.kept).clone()
    }

    /// Whether to offer it to the owner.
    pub fn is_there(&self) -> bool {
        PLAYS && self.registry.is_some()
    }

    pub fn registry(&self) -> Option<&Arc<Registry>> {
        self.registry.as_ref()
    }

    /// Called now and then: no visitor's address is remembered for longer than it matters.
    pub fn tidy(&self, now: Instant) {
        self.guests.tidy(now);
        if let Some(registry) = &self.registry {
            registry.paces.tidy(now);
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod together;
