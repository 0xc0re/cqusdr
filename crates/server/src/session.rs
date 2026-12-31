//! One browser: its receivers, its playhead and its websocket.

mod elsewhere;

use crate::{
    backfill::{self, Backfill},
    bands::{Now, check, fits},
    budget::Work,
    connect::same_program,
    desk::Opening,
    door::{minutes, time_is_up},
    elsewhere::run::Use,
    engine::{Command, Engine, Kind},
    hub::{Hub, OUT_OF_DATE},
    limits::{Countdown, Full, Look, Pace, ProgramSlot, Slot, Stay, Who},
    options::Options,
    outbox::{Item, Outbox, Tap},
    people::{Rank, Right, Standing, needs},
    plan,
    replay::{Order, Replay},
    robots,
    room::Place as Seat,
    serving::patience,
    traces::Spots,
    tuner::Tuner,
    view::View,
    voices::CAPTIONS,
    votes::ListenerId,
};
use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use cq_proto::{
    At, Band, ClientMsg, DecoderInfo, Mode, PROTOCOL_VERSION, Role, RxSpec, ServerMsg,
    message::{DecoderOffer, RxId, TraceSpot, TunedSpot},
};
use elsewhere::Asked;
use futures_util::{
    SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use std::{
    collections::BTreeMap,
    net::IpAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::{interval, sleep, timeout};

const HELLO_TIME: Duration = Duration::from_secs(10);
/// How long before the end of a limit a visitor is told of it.
const BEFORE_THE_END: Duration = Duration::from_secs(5 * 60);
const BEFORE_CLOSING: Duration = Duration::from_secs(2 * 60);
const NOBODY_THERE: &str = "Nobody has touched this page for a long time, so it was let go to make room for others.";
/// Nobody here asked for it: their time ran out, or they may not sign in any more.
const SESSION_ENDED: &str = "You are no longer signed in.";
/// For a browser to read the last message and hang up.
const LAST_WORDS: Duration = Duration::from_secs(3);
/// No message and no answer to our questions for this long means they are gone.
pub(crate) const SILENCE: Duration = Duration::from_secs(60);
/// A connection that can't take a single message for this long is ended.
pub(crate) const SEND_TIME: Duration = Duration::from_secs(20);
const MAX_MISTAKES: u32 = 10;
const ACTIVITY_EVERY: u32 = 10;
const LONGEST_QUERY: usize = 80;
const LONGEST_REPLAY: f32 = 60.0;
/// Closer to now than this is live.
const NEARLY_LIVE: f32 = 0.5;
/// The oldest part of a full history is overwritten as it plays, so keep this far from it.
const FROM_THE_EDGE: f32 = 1.0;
/// Drawing the waterfall again waits until the view has been still this long, and
/// happens at most this often.
const VIEW_STILL: Duration = Duration::from_millis(200);
const BETWEEN_REDRAWS: Duration = Duration::from_secs(1);
/// Someone back in time who does nothing at all goes back to live after this
/// long, sooner when no receiver plays, so that others get their turn.
pub(crate) const IDLE_IN_THE_PAST: Duration = Duration::from_secs(15 * 60);
pub(crate) const SILENT_IN_THE_PAST: Duration = Duration::from_secs(2 * 60);
/// No new receivers while the live engine is busier than this.
const BUSY: f32 = 0.7;

pub struct Visit {
    pub address: IpAddr,
    /// Of the owner or someone they added, checked already.
    pub session: Option<String>,
    /// Whether this browser has loaded the page.
    pub loaded: bool,
    pub slot: Slot,
}

struct Session {
    hub: Arc<Hub>,
    /// As this listener's page knows them.
    options: Arc<Options>,
    /// The radio this listener is on.
    tuner: Arc<Tuner>,
    id: ListenerId,
    address: IpAddr,
    /// What this listener's page knows they may do. What counts is asked anew each time.
    standing: Standing,
    /// What they may read.
    role: Role,
    out: Arc<Outbox>,
    tap: Tap,
    receivers: BTreeMap<RxId, Receiver>,
    place: Place,
    view: Option<View>,
    /// Of this band only.
    traces: Option<Spots>,
    backfill: Option<Backfill>,
    /// When to draw the waterfall again, and what led up to where.
    redraw: Option<(Instant, Option<At>)>,
    last_redraw: Option<Instant>,
    /// When the browser last asked for anything.
    last_wish: Instant,
    session: Option<String>,
    /// Only visitors have limits on their time.
    stay: Option<Stay>,
    /// Whether they asked for anything yet, as a page does at once.
    asked: bool,
    last_stream: u32,
    now: Now,
    /// Which start of the live engine knows of this listener.
    round: u64,
    /// The bands this browser knows of, and its name for the one that is on.
    shown: Vec<Band>,
    shown_id: String,
    /// Where the browser was told that others are.
    others: Vec<TunedSpot>,
    /// Which list of places elsewhere, and of those never to use, the ones that are heard were
    /// last compared with.
    places_seen: (u64, u64, u64),
    /// Whether the page was told that it can listen from elsewhere.
    offers_elsewhere: bool,
}

struct Receiver {
    spec: RxSpec,
    /// Asked for, though this frequency may not allow them.
    wants_captions: bool,
    decoder: Option<String>,
    stream: u32,
    replay: Option<Replay>,
    /// While it is heard from other places as well.
    elsewhere: Option<Use>,
    work: Work,
    slot: Slot,
    /// Digital voice needs a program of its own, one of the text decoders' places.
    voice: Option<ProgramSlot>,
}

/// Where this listener's playhead is.
enum Place {
    Live,
    Past(PastEngine),
    Paused(At),
}

/// An engine of the listener's own, stopped when dropped.
struct PastEngine(Engine);

impl Drop for PastEngine {
    fn drop(&mut self) {
        self.0.send(Command::Stop);
    }
}

/// Say why there is no place, which a browser shows only of a connection that was open.
pub async fn refuse(socket: WebSocket, why: &'static str) {
    let out = Arc::new(Outbox::new(Role::Visitor));
    let (sink, incoming) = socket.split();
    let writer = tokio::spawn(write(sink, out.clone()));
    out.end(why);
    hang_up(writer, incoming).await;
}

pub async fn run(socket: WebSocket, hub: Arc<Hub>, visit: Visit) {
    let Visit { address, session, loaded, slot: _slot } = visit;
    let standing = session.as_ref().map_or(Standing::VISITOR, |s| hub.auth.standing(s));
    let role = standing.rank.role();
    let out = Arc::new(Outbox::new(role));
    let (sink, mut incoming) = socket.split();
    let mut writer = tokio::spawn(write(sink, out.clone()));

    let hello = async {
        loop {
            match incoming.next().await {
                Some(Ok(Message::Text(text))) => return serde_json::from_str(&text).ok(),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    };
    match timeout(HELLO_TIME, hello).await {
        Ok(Some(ClientMsg::Hello { protocol: PROTOCOL_VERSION })) => {
            let mut news = hub.news();
            let (id, Seat { tuner, why, .. }, stay) = match hub.enter(address, out.clone(), session.clone(), loaded) {
                Ok(entered) => entered,
                Err(why) => {
                    out.end(&why);
                    return hang_up(writer, incoming).await;
                }
            };
            let now = tuner.bands.now();
            let (shown, shown_id) = hub.shown_to(role, &tuner, &now.band);
            tuner.memory.enter(id, out.clone());
            let mut me = Session {
                round: tuner.live.round(),
                id,
                address,
                standing,
                role,
                out: out.clone(),
                tap: out.new_tap(),
                receivers: BTreeMap::new(),
                place: Place::Live,
                view: None,
                traces: None,
                backfill: None,
                redraw: None,
                last_redraw: None,
                last_wish: Instant::now(),
                session,
                stay,
                asked: false,
                last_stream: 0,
                now,
                shown,
                shown_id,
                tuner,
                others: Vec::new(),
                places_seen: (0, 0, 0),
                offers_elsewhere: false,
                options: hub.options(),
                hub,
            };
            me.offers_elsewhere = me.may_hear_elsewhere();
            me.welcome();
            if let Some(why) = why {
                me.complain(None, &why);
            }
            me.hub.end_waiting(id);
            me.listen(&mut incoming, &mut news, &mut writer).await;
        }
        Ok(Some(ClientMsg::Hello { .. })) => out.end(OUT_OF_DATE),
        // A slow line may say nothing in time, but only a program says something else.
        Ok(_) => {
            hub.door.robots.strike(address, Instant::now());
            out.end("The first message must be hello.");
        }
        Err(_) => out.end("The first message must be hello."),
    }

    out.end("Goodbye.");
    hang_up(writer, incoming).await;
}

/// Send what is left, and then wait for the browser to hang up as well. One that
/// is still saying something would otherwise find the line dead before it has read
/// why, and come back at once.
async fn hang_up(mut writer: tokio::task::JoinHandle<()>, mut incoming: SplitStream<WebSocket>) {
    if !writer.is_finished() && timeout(Duration::from_secs(5), &mut writer).await.is_err() {
        writer.abort();
    }
    let until_closed = async { while let Some(Ok(_)) = incoming.next().await {} };
    let _ = timeout(LAST_WORDS, until_closed).await;
}

/// Send whatever is in the outbox until it ends or the browser stops taking it.
async fn write(mut sink: SplitSink<WebSocket, Message>, out: Arc<Outbox>) {
    loop {
        let message = match out.next().await {
            Item::Text(text) => Message::Text(text),
            Item::Frame(frame) => Message::Binary(frame),
            Item::Ping(question) => Message::Ping(question),
            Item::End(why) => {
                let close = Message::Close(Some(CloseFrame { code: close_code::NORMAL, reason: why.into() }));
                let _ = timeout(Duration::from_secs(2), sink.send(close)).await;
                return;
            }
        };
        if !matches!(timeout(patience().send, sink.send(message)).await, Ok(Ok(()))) {
            return;
        }
    }
}

impl Session {
    async fn listen(
        &mut self,
        incoming: &mut SplitStream<WebSocket>,
        news: &mut tokio::sync::watch::Receiver<u64>,
        writer: &mut tokio::task::JoinHandle<()>,
    ) {
        let mut pace = Pace::new(self.hub.config.limits.messages_per_second, Instant::now());
        let mut last_heard = Instant::now();
        let mut mistakes = 0;
        let mut tick = interval(Duration::from_secs(1));
        let (mut time, mut touch) = (Countdown::default(), Countdown::default());
        let (mut ticks, mut listeners) = (0u32, self.hub.listeners());
        loop {
            tokio::select! {
                _ = &mut *writer => return,
                changed = news.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    self.catch_up();
                }
                _ = tick.tick() => {
                    if last_heard.elapsed() > patience().silence {
                        return;
                    }
                    let count = self.hub.listeners();
                    if count != listeners {
                        listeners = count;
                        self.out.send(ServerMsg::Listeners { count });
                    }
                    let standing = self.standing_now();
                    if standing.rank != self.standing.rank {
                        return self.out.end(SESSION_ENDED);
                    }
                    if standing != self.standing {
                        // The owner gave them a right or took one away.
                        self.standing = standing;
                        self.out.send(ServerMsg::Features { features: self.features() });
                    }
                    if let Some(why) = self.has_to_leave(&mut time, &mut touch) {
                        return self.out.end(&why);
                    }
                    self.follow_options();
                    self.hub.end_waiting(self.id);
                    self.leave_the_past_if_idle();
                    self.leave_what_crashed();
                    self.open_waiting_voices();
                    self.share_places();
                    self.mind_elsewhere();
                    ticks += 1;
                    if ticks.is_multiple_of(ACTIVITY_EVERY) {
                        self.send_activity();
                    }
                    // Something every second, whatever the radio does, so that the
                    // browser can tell a silent radio from a lost connection.
                    self.out.send(ServerMsg::History { seconds: self.history_s() });
                }
                () = sleep_until(self.redraw.map(|(due, _)| due)) => self.redraw_now(),
                message = incoming.next() => {
                    let Some(Ok(message)) = message else { return };
                    last_heard = Instant::now();
                    if let Message::Pong(answer) = &message
                        && self.out.answered(answer)
                    {
                        continue;
                    }
                    // Reading more slowly holds a flood back at its source.
                    let wait = pace.wait(last_heard);
                    if !wait.is_zero() {
                        sleep(wait).await;
                    }
                    let parsed = match &message {
                        Message::Text(text) => serde_json::from_str(text).ok(),
                        Message::Binary(_) => None,
                        Message::Ping(_) | Message::Pong(_) => continue,
                        Message::Close(_) => return,
                    };
                    match parsed {
                        Some(message) => self.handle(message),
                        None => {
                            mistakes += 1;
                            if mistakes >= MAX_MISTAKES {
                                self.hub.door.robots.strike(self.address, Instant::now());
                                return self.out.end("Too many messages that make no sense.");
                            }
                            self.complain(None, "That message makes no sense.");
                        }
                    }
                }
            }
        }
    }

    /// Whether the owner's limits for visitors end this visit now, and why. Tells
    /// them some minutes before.
    fn has_to_leave(&mut self, time: &mut Countdown, touch: &mut Countdown) -> Option<String> {
        let stay = self.stay.as_mut()?;
        let (rules, now) = (self.hub.door.rules(), Instant::now());
        let seconds = |s: u32| Duration::from_secs(s.into());
        match time.look(stay.began, now, seconds(rules.listen_s), BEFORE_THE_END) {
            Look::Tell(left) => {
                let left = minutes(left);
                let end = if left == 1 { "" } else { "s" };
                let pause = minutes(seconds(rules.pause_s));
                self.complain(None, &format!("Your time here ends in {left} minute{end}, so that others get a turn. You can come back {pause} minutes later."));
            }
            Look::Over => {
                stay.is_over();
                return Some(time_is_up(seconds(rules.pause_s)));
            }
            Look::Fine => {}
        }
        match touch.look(self.last_wish, now, seconds(rules.idle_s), BEFORE_CLOSING) {
            Look::Tell(_) => self.complain(None, "Are you still there? Nobody has touched this page for a long time."),
            Look::Over => return Some(NOBODY_THERE.into()),
            Look::Fine => {}
        }
        let silent = !self.asked && self.last_wish.elapsed() > robots::SAYS_NOTHING;
        // Should it be a page after all, it loads again and goes on.
        (silent && self.hub.door.minds_robots(self.address)).then(|| OUT_OF_DATE.into())
    }

    /// Tell the others where this listener is, and the browser where they are.
    fn share_places(&mut self) {
        // The same band on two radios is one place.
        let band = &self.shown_id;
        let here = self.receivers.values().filter(|r| fits(&r.spec, &self.now.epoch));
        let decoders = &self.hub.workshop.parts.decoders;
        let read = |id: &str| (id != CAPTIONS).then(|| decoders.info(id)).flatten().map(|info| (info.id, info.topic));
        self.hub.tuned.tell(self.id, band, here.map(|r| (&r.spec, r.decoder.as_deref().and_then(read))));
        let others = self.hub.tuned.others(self.id, band, self.role);
        if others != self.others {
            self.others.clone_from(&others);
            self.out.send(ServerMsg::Tuned { spots: others });
        }
    }

    fn welcome(&mut self) {
        self.out.send(ServerMsg::Welcome {
            protocol: PROTOCOL_VERSION,
            page: cq_web::version().into(),
            role: self.role,
            station: self.hub.called().0,
            bands: self.shown.clone(),
            band: self.shown_id.clone(),
            epoch: self.now.epoch,
            max_receivers: self.max_receivers(),
            history_s: self.history_s(),
            listeners: self.hub.listeners(),
            features: self.features(),
            decoders: self.offers(),
        });
        self.send_activity();
        self.send_earlier();
        if self.hub.options().chat {
            self.out.send(ServerMsg::Said { lines: self.hub.chat_lines() });
        }
        self.join_current();
    }

    /// Parts of the page that would stay empty are not offered.
    fn features(&self) -> Vec<String> {
        let world = self.hub.always_decodes();
        let captions = self.hub.workshop.parts.decoders.unavailable(CAPTIONS).is_none();
        let all = [
            ("search", true),
            ("world", world),
            ("captions", captions),
            ("digital", self.hub.workshop.parts.decoders.digital_voice()),
            ("chat", self.hub.options().chat),
            ("gallery", self.hub.workshop.gallery.keeps()),
            ("open_bands", self.hub.open_bands()),
            ("elsewhere", self.may_hear_elsewhere()),
        ];
        // A helper's role says visitor, because that is what they may read.
        let all = all.into_iter().filter(|(_, has)| *has).map(|(name, _)| name).chain(self.standing.features());
        let missing = self.hub.workshop.parts.decoders.digital_missing().iter().map(|kind| format!("without:{kind}"));
        all.map(String::from).chain(missing).collect()
    }

    /// Who this is and what they may do at this moment.
    fn standing_now(&self) -> Standing {
        self.session.as_ref().map_or(Standing::VISITOR, |s| self.hub.auth.standing(s))
    }

    /// The owner may have switched the chat or captions on or off.
    fn follow_options(&mut self) {
        let now = self.hub.options();
        if Arc::ptr_eq(&now, &self.options) {
            return;
        }
        let was = std::mem::replace(&mut self.options, now.clone());
        if now.speech != was.speech {
            self.renew_captions();
        }
        // The other settings are nothing a page shows to visitors.
        if (now.chat, now.speech) != (was.chat, was.speech) {
            self.out.send(ServerMsg::Features { features: self.features() });
        }
        if now.chat && !was.chat {
            self.out.send(ServerMsg::Said { lines: self.hub.chat_lines() });
        }
    }

    /// Those that are running go on sending what is said to where it went before.
    fn renew_captions(&mut self) {
        let want: Vec<_> =
            self.receivers.iter().filter(|(_, r)| r.wants_captions).map(|(id, r)| (*id, r.spec)).collect();
        for (id, spec) in want {
            let (may, had) = (self.may_caption(&spec), self.receivers.get(&id).is_some_and(|r| r.decoder.is_some()));
            if had || may.is_ok() {
                self.start_or_stop_captions(id, may);
            }
        }
    }

    fn send_earlier(&self) {
        let oldest = self.tuner.oldest_message();
        let items = self.tuner.memory.earlier(self.role, oldest);
        if !items.is_empty() {
            self.out.send(ServerMsg::Earlier { items });
        }
    }

    fn search(&self, query: String) {
        let oldest = self.tuner.bench.radio.span().0;
        let short: String = query.trim().chars().take(LONGEST_QUERY).collect();
        let hits = if short.is_empty() { vec![] } else { self.tuner.memory.search(&short, self.role, oldest) };
        self.out.send(ServerMsg::Results { query, hits });
    }

    fn history_s(&self) -> u32 {
        self.tuner.reaches_s() as u32
    }

    fn offers(&self) -> Vec<DecoderOffer> {
        let decoders = &self.hub.workshop.parts.decoders;
        // Captions belong to voices and are no mode of their own.
        let mine = |info: &DecoderInfo| info.id != CAPTIONS && info.topic.default_visibility().allows(self.role);
        let offer = |info: DecoderInfo| DecoderOffer {
            unavailable: decoders.unavailable(info.id),
            id: info.id.into(),
            name: info.name.into(),
            about: info.about.into(),
            usual: plan::usual(info.id),
        };
        decoders.all().into_iter().filter(mine).map(offer).collect()
    }

    fn handle(&mut self, message: ClientMsg) {
        (self.last_wish, self.asked) = (Instant::now(), true);
        // Not as the page knows it: the owner may have taken a right away in the same second.
        let standing = self.standing_now();
        let may = needs(&message).is_none_or(|right| standing.may(right));
        match message {
            ClientMsg::Hello { .. } => self.complain(None, "You already said hello."),
            ClientMsg::Open { id, spec, decoder } => self.open(id, spec, decoder),
            ClientMsg::Change { id, spec } => self.change(id, spec),
            ClientMsg::Close { id } => {
                if self.receivers.remove(&id).is_some() {
                    self.tell_engine(Command::Close { who: self.id, rx: id });
                    self.out.send(ServerMsg::Closed { id, why: "You closed it.".into() });
                }
            }
            ClientMsg::View { low_hz, high_hz, columns } => match View::new(low_hz, high_hz, columns) {
                Some(view) => {
                    self.view = Some(view);
                    self.tell_engine(Command::View { who: self.id, view });
                    let until = self.redraw.and_then(|(_, until)| until);
                    self.fill_in(until);
                }
                None => self.complain(None, "That part of the band can't be shown."),
            },
            ClientMsg::Traces { serial, spots } => self.draw_traces(serial, spots),
            ClientMsg::Seek { seconds_ago } => self.seek(seconds_ago),
            ClientMsg::Pause { on } => self.pause(on),
            ClientMsg::Again { id, seconds } => self.again(id, seconds),
            ClientMsg::AskBand { band } => {
                if let Err(e) = self.hub.ask_band(self.id, &standing, &band) {
                    self.complain(None, &e);
                }
            }
            ClientMsg::Vote { ask, yes } => self.hub.vote(self.id, ask, yes),
            ClientMsg::Search { query } => self.search(query),
            ClientMsg::Say { name, text } => {
                let said = if self.hub.options().chat {
                    self.hub.say(self.address, self.role, &name, &text)
                } else {
                    Err("There is no chat here.")
                };
                if let Err(why) = said {
                    self.complain(None, why);
                }
            }
            ClientMsg::Unsay { line } => {
                if may {
                    self.hub.unsay(line, standing.helper());
                } else if standing.rank == Rank::Helper {
                    self.complain(None, Right::TidyChat.not_given());
                } else {
                    self.complain(None, "Only the owner and helpers can take that away.");
                }
            }
            ClientMsg::Elsewhere { id, places, play, only, still_here } => {
                self.elsewhere(id, Asked { places, play, only, still_here });
            }
        }
    }

    // Receivers

    fn open(&mut self, id: RxId, mut spec: RxSpec, mut decoder: Option<String>) {
        spec.stereo &= spec.mode == Mode::Wfm;
        if self.receivers.contains_key(&id) {
            return self.complain(Some(id), "That receiver is already open.");
        }
        // Without captions there is still the voice.
        let wants_captions = decoder.as_deref() == Some(CAPTIONS);
        if wants_captions && let Err(why) = self.may_caption(&spec) {
            decoder = None;
            self.out.send(ServerMsg::NoCaptions { id, why });
        }
        let voice = match self.voice_slot(&spec) {
            Ok(slot) => slot,
            Err(why) => return self.out.send(ServerMsg::Closed { id, why }),
        };
        let (slot, work) = match self.may_open(&spec, decoder.as_deref()) {
            Ok(room) => room,
            Err(why) => return self.out.send(ServerMsg::Closed { id, why }),
        };
        let stream = self.new_stream();
        let (replay, elsewhere) = (None, None);
        let receiver = Receiver { spec, wants_captions, decoder, stream, replay, elsewhere, work, slot, voice };
        self.receivers.insert(id, receiver);
        self.out.send(ServerMsg::Opened { id, audio: stream, audio_rate: spec.mode.audio_rate() });
        if let Some(engine) = self.engine().cloned() {
            self.open_on(&engine, id);
        }
    }

    fn may_caption(&self, spec: &RxSpec) -> Result<(), String> {
        let now = self.now.epoch.time_ms(self.tuner.bench.radio.span().1.sample);
        if self.role != Role::Owner && !self.hub.workshop.voices.may_read(&spec.into(), now) {
            return Err("Captions here are for the owner only: this may be a private conversation.".into());
        }
        match self.hub.workshop.parts.decoders.unavailable(CAPTIONS) {
            Some(why) => Err(format!("No captions right now: {why}.")),
            None => Ok(()),
        }
    }

    fn may_open(&self, spec: &RxSpec, decoder: Option<&str>) -> Result<(Slot, Work), String> {
        check(spec, &self.now)?;
        if let Some(decoder) = decoder {
            let info = self.hub.workshop.parts.decoders.info(decoder).ok_or("There is no such decoder.")?;
            if decoder != CAPTIONS && !info.topic.default_visibility().allows(self.role) {
                return Err("Only the owner can read that.".into());
            }
            if let Some(why) = self.hub.workshop.parts.decoders.unavailable(info.id) {
                return Err(format!("{} can't be read here: {why}.", info.name));
            }
        }
        let max = self.max_receivers();
        if self.receivers.values().filter(|r| fits(&r.spec, &self.now.epoch)).count() >= usize::from(max) {
            return Err(so_many(max));
        }
        let radio = self.tuner.number;
        let overloaded = self.tuner.live.busy() > BUSY && !self.hub.budget.is_shared(radio, spec);
        if overloaded && self.role != Role::Owner {
            return Err(no_room(Full::Everyone));
        }
        let slot = self.hub.receivers.on(radio).take(self.who()).map_err(no_room)?;
        let work = self.hub.budget.take(self.who(), radio, spec, self.cost(spec)).map_err(no_room)?;
        Ok((slot, work))
    }

    /// A place for the program digital voice needs. None for all other modes.
    fn voice_slot(&self, spec: &RxSpec) -> Result<Option<ProgramSlot>, String> {
        if !spec.mode.is_digital() {
            return Ok(None);
        }
        if !self.hub.workshop.parts.decoders.digital_voice() {
            return Err("Digital voice can't be heard on this station.".into());
        }
        let slot = self.tuner.bench.decoder_slots.take(self.who());
        slot.map(|s| Some(ProgramSlot::new(s)))
            .map_err(|_| "Too many decoders are running. Try again when one is free.".into())
    }

    fn cost(&self, spec: &RxSpec) -> u32 {
        self.hub.workshop.parts.dsp.cost(spec)
    }

    fn change(&mut self, id: RxId, mut spec: RxSpec) {
        spec.stereo &= spec.mode == Mode::Wfm;
        if !self.receivers.contains_key(&id) {
            return self.complain(Some(id), "That receiver is not open.");
        }
        if let Err(why) = check(&spec, &self.now) {
            return self.complain(Some(id), &why);
        }
        // Tuning along a band keeps the program; anything else starts another.
        let waited = self.receivers.get(&id).is_some_and(|r| r.spec.mode.is_digital() && r.voice.is_none());
        let goes_on = |r: &Receiver| r.voice.is_some() && same_program(&r.spec, &spec);
        let goes_on = self.receivers.get(&id).is_some_and(goes_on);
        let voice = match if goes_on { Ok(None) } else { self.voice_slot(&spec) } {
            Ok(slot) => slot,
            Err(why) => return self.complain(Some(id), &why),
        };
        let (next, cost) = (self.new_stream(), self.cost(&spec));
        let Some(receiver) = self.receivers.get_mut(&id) else { return };
        if let Err(full) = receiver.work.change(&spec, cost) {
            return self.complain(Some(id), &no_room(full));
        }
        receiver.replay = None;
        if !goes_on {
            receiver.voice = voice;
        }
        let audio_rate = spec.mode.audio_rate();
        if audio_rate != receiver.spec.mode.audio_rate() {
            receiver.stream = next;
            self.out.send(ServerMsg::Opened { id, audio: next, audio_rate });
        }
        receiver.spec = spec;
        let (stream, wants, had) = (receiver.stream, receiver.wants_captions, receiver.decoder.is_some());
        self.change_elsewhere(id, spec);
        if wants {
            let may = self.may_caption(&spec);
            if had != may.is_ok() {
                return self.start_or_stop_captions(id, may);
            }
        }
        if waited {
            // The engine never heard of it.
            if let Some(engine) = self.engine().cloned() {
                self.open_on(&engine, id);
            }
            return;
        }
        self.tell_engine(Command::Change { who: self.id, rx: id, stream, spec });
    }

    /// The receiver moved between a public and a private frequency.
    fn start_or_stop_captions(&mut self, id: RxId, may: Result<(), String>) {
        if let Some(receiver) = self.receivers.get_mut(&id) {
            receiver.decoder = may.is_ok().then(|| CAPTIONS.into());
        }
        if let Err(why) = may {
            self.out.send(ServerMsg::NoCaptions { id, why });
        }
        self.tell_engine(Command::Close { who: self.id, rx: id });
        self.release_voices(|r| r == id);
        if let Some(engine) = self.engine().cloned() {
            self.open_on(&engine, id);
        }
        if let Some(on) = self.receivers.get(&id).and_then(|r| r.elsewhere.as_ref()) {
            on.hold_again();
        }
    }

    fn again(&mut self, id: RxId, seconds: f32) {
        if !seconds.is_finite() || seconds <= 0.0 {
            return self.complain(Some(id), "That is not a length of time.");
        }
        let Some(engine) = self.engine().cloned() else {
            return self.complain(Some(id), "Press play first.");
        };
        let Some(receiver) = self.receivers.get(&id).filter(|r| fits(&r.spec, &self.now.epoch)) else {
            return self.complain(Some(id), "That receiver is not running.");
        };
        let (spec, stream) = (receiver.spec, receiver.stream);
        if spec.mode.is_digital() {
            return self.complain(
                Some(id),
                "Digital voice can't be replayed here. Drag the waterfall up to go back in time instead.",
            );
        }
        let Ok(slot) = self.hub.playheads.take(self.who()) else {
            return self.complain(Some(id), "Too many people are listening back right now. Try again in a minute.");
        };
        self.end_elsewhere(id, Some(elsewhere::ONLY_OURS_AGAIN));
        let order = Order {
            number: self.hub.number(),
            who: self.id,
            rx: id,
            stream,
            spec,
            from: self.before(engine.position(), seconds.min(LONGEST_REPLAY)),
            tap: self.tap.clone(),
            engine,
            slot,
        };
        let replay = Replay::start(self.tuner.bench.radio.clone(), self.hub.workshop.parts.dsp.clone(), order);
        if let Err(e) = &replay {
            tracing::error!("cannot start a replay: {e}");
        }
        if let Some(receiver) = self.receivers.get_mut(&id) {
            receiver.replay = replay.ok();
        }
    }

    // Playhead

    fn seek(&mut self, seconds_ago: f32) {
        if !seconds_ago.is_finite() || seconds_ago < 0.0 {
            return self.complain(None, "That is not a time in the past.");
        }
        let newest = self.tuner.bench.radio.span().1;
        let to = self.before(newest.sample, seconds_ago);
        self.stop_replays();
        self.end_all_elsewhere(elsewhere::ONLY_LIVE);
        if let Place::Paused(at) = &mut self.place {
            *at = to;
            self.send_playhead();
        } else {
            self.go_to(to);
        }
        self.fill_in(Some(to));
    }

    /// Soon, send the waterfall that led up to `until`, or to the playhead.
    fn fill_in(&mut self, until: Option<At>) {
        self.backfill = None;
        let still = Instant::now() + VIEW_STILL;
        let due = self.last_redraw.map_or(still, |last| still.max(last + BETWEEN_REDRAWS));
        self.redraw = Some((due, until));
    }

    fn redraw_now(&mut self) {
        let Some((_, until)) = self.redraw.take() else { return };
        // Everywhere else the engine draws them.
        let traces = if matches!(self.place, Place::Paused(_)) { self.traces.clone() } else { None };
        let view = self.view;
        if view.is_none() && traces.is_none() {
            return;
        }
        self.last_redraw = Some(Instant::now());
        let until = until.unwrap_or_else(|| self.position());
        let order = backfill::Order { view, traces, until, tap: self.tap.clone(), who: self.who() };
        let (radio, dsp) = (self.tuner.bench.radio.clone(), self.hub.workshop.parts.dsp.clone());
        let started = Backfill::start(radio, dsp, self.hub.backfills.clone(), order);
        self.backfill = started.inspect_err(|e| tracing::error!("cannot redraw the waterfall: {e}")).ok();
    }

    fn draw_traces(&mut self, serial: u32, spots: Vec<TraceSpot>) {
        self.traces = match Spots::new(serial, spots) {
            Ok(wanted) => wanted,
            Err(why) => return self.complain(None, &why),
        };
        if let Place::Paused(at) = self.place {
            // Time stands still, so what led up to this moment is all there is.
            if self.traces.is_some() {
                self.fill_in(Some(at));
            }
        } else {
            self.tell_engine(Command::Traces { who: self.id, wanted: self.traces.clone() });
        }
    }

    fn pause(&mut self, on: bool) {
        match (&self.place, on) {
            (Place::Paused(at), false) => {
                let at = *at;
                let kept = self.kept(at);
                self.go_to(kept);
                if kept != at {
                    self.complain(None, "The moment you paused at is no longer kept. This is the oldest there is.");
                    self.fill_in(Some(kept));
                }
            }
            (Place::Live | Place::Past(_), true) => {
                let at = self.position();
                self.leave(Place::Paused(at));
                self.send_playhead();
            }
            _ => {}
        }
    }

    /// Play from `at`, on the shared engine if that is now.
    fn go_to(&mut self, at: At) {
        let newest = self.tuner.bench.radio.span().1;
        let behind = newest.sample.saturating_sub(at.sample) as f32 / self.now.epoch.rate as f32;
        if at.epoch != newest.epoch || behind < NEARLY_LIVE {
            self.go_live();
        } else if let Place::Past(engine) = &self.place {
            self.tap = self.out.new_tap();
            engine.0.send(Command::Seek { who: self.id, to: at, tap: self.tap.clone() });
        } else {
            match self.start_past(at) {
                Ok(engine) => {
                    self.leave(Place::Past(engine));
                    self.join_current();
                }
                Err(why) => {
                    self.complain(None, &why);
                    self.go_live();
                }
            }
        }
        self.send_playhead_at(at);
    }

    fn start_past(&self, from: At) -> Result<PastEngine, String> {
        let slot = self.hub.playheads.take(self.who()).map_err(|full| match full {
            Full::Everyone => "Too many people are listening back right now. Here is the live radio.",
            Full::Address => "Too many listeners at your address are listening back. Here is the live radio.",
        })?;
        let kind = Kind::Past { bands: self.tuner.bands.clone(), from, slot };
        let (engine, _) = Engine::start(self.tuner.bench.clone(), kind).map_err(|e| {
            tracing::error!("cannot start an engine: {e}");
            "Going back is not possible right now."
        })?;
        Ok(PastEngine(engine))
    }

    /// `at`, or the oldest moment that can still be played.
    fn kept(&self, at: At) -> At {
        let (oldest, newest) = self.tuner.bench.radio.span();
        if at.epoch != oldest.epoch || oldest.sample == 0 {
            return at;
        }
        let edge = (FROM_THE_EDGE * self.now.epoch.rate as f32) as u64;
        At { sample: at.sample.max((oldest.sample + edge).min(newest.sample)), ..at }
    }

    fn leave_the_past_if_idle(&mut self) {
        let playing = self.receivers.values().any(|r| fits(&r.spec, &self.now.epoch));
        if matches!(self.place, Place::Past(_)) && is_idle(self.last_wish.elapsed(), playing) {
            self.go_live();
            self.send_playhead();
            self.fill_in(None);
            self.complain(None, "You were back in time for a while without doing anything. Here is the live radio.");
        }
    }

    fn go_live(&mut self) {
        if !matches!(self.place, Place::Live) {
            self.leave(Place::Live);
            self.join_current();
        }
    }

    /// Something changed about the radios: ours may have moved or be another
    /// one now, or the bands to choose from may be others.
    fn catch_up(&mut self) {
        let Some(Seat { tuner, by, why }) = self.hub.place(self.id) else { return };
        if !Arc::ptr_eq(&tuner, &self.tuner) {
            return self.change_radio(tuner, by, why);
        }
        let now = self.tuner.bands.now();
        let moved = now.epoch.id != self.now.epoch.id;
        self.now = now;
        self.send_bands();
        self.join_again();
        if !moved {
            return; // only its name or edges may be new
        }
        self.stop_replays();
        self.end_all_elsewhere(elsewhere::OTHER_BAND);
        self.traces = None;
        (self.backfill, self.redraw) = (None, None);
        match &mut self.place {
            Place::Live => {}
            Place::Past(_) => self.go_live(),
            // The old band's past is out of reach, so play resumes live.
            Place::Paused(at) => *at = self.tuner.bench.radio.span().1,
        }
        self.send_band(self.now.by.clone());
        // Where bands overlap, more receivers can come back than are allowed.
        self.close_too_many();
    }

    /// The live engine crashed and has started again, without knowing anyone.
    fn join_again(&mut self) {
        let round = self.tuner.live.round();
        if self.round != round && matches!(self.place, Place::Live) {
            // Some wishes may have reached the new one already, so begin from nothing.
            self.leave(Place::Live);
            self.join_current();
        }
        self.round = round;
    }

    /// An engine of their own that crashed isn't started again: it may be that moment that made it.
    fn leave_what_crashed(&mut self) {
        if let Place::Past(engine) = &self.place
            && engine.0.down().is_some()
        {
            self.go_live();
            self.send_playhead();
            self.fill_in(None);
            self.complain(None, "Something went wrong with playing the past. Here is the live radio.");
        }
    }

    /// Leave our radio for another, with everything on it.
    fn change_radio(&mut self, tuner: Arc<Tuner>, by: String, why: Option<String>) {
        let paused = matches!(self.place, Place::Paused(_));
        self.end_all_elsewhere(elsewhere::OTHER_BAND);
        self.leave(Place::Live);
        self.traces = None;
        (self.backfill, self.redraw) = (None, None);
        self.tuner.memory.exit(self.id);
        self.tuner = tuner;
        self.round = self.tuner.live.round();
        self.now = self.tuner.bands.now();
        if paused {
            self.place = Place::Paused(self.tuner.bench.radio.span().1);
        }
        self.send_bands();
        self.send_band(by);
        if let Some(why) = why {
            self.complain(None, &why);
        }
        self.send_activity();
        self.send_earlier();
        self.out.send(ServerMsg::History { seconds: self.history_s() });
        self.tuner.memory.enter(self.id, self.out.clone());
        // Those that don't fit here wait, as after any change of band.
        let radio = self.tuner.number;
        let follows = |r: &mut Receiver| r.slot.follow(radio) && r.work.follow(radio).is_ok();
        let lost: Vec<RxId> = self.receivers.iter_mut().filter_map(|(id, r)| (!follows(r)).then_some(*id)).collect();
        for id in lost {
            self.receivers.remove(&id);
            self.out.send(ServerMsg::Closed { id, why: no_room(Full::Everyone) });
        }
        self.close_too_many();
        self.join_current();
    }

    /// Tell which bands there are, if that is new.
    fn send_bands(&mut self) {
        let (shown, id) = self.hub.shown_to(self.role, &self.tuner, &self.now.band);
        self.shown_id = id;
        if shown != self.shown {
            self.shown = shown;
            self.out.send(ServerMsg::Bands { bands: self.shown.clone() });
        }
    }

    fn send_band(&mut self, by: String) {
        // The browser forgets them now.
        self.others.clear();
        self.out.send(ServerMsg::BandChanged { band: self.shown_id.clone(), epoch: self.now.epoch, by });
        self.send_playhead();
    }

    fn close_too_many(&mut self) {
        let running = self.receivers.iter().filter(|(_, r)| fits(&r.spec, &self.now.epoch)).map(|(id, _)| *id);
        for id in running.skip(self.max_receivers().into()).collect::<Vec<_>>() {
            self.receivers.remove(&id);
            self.tell_engine(Command::Close { who: self.id, rx: id });
            let why = so_many(self.max_receivers());
            self.out.send(ServerMsg::Closed { id, why });
        }
    }

    // Engines

    fn engine(&self) -> Option<&Engine> {
        match &self.place {
            Place::Live => Some(&self.tuner.live),
            Place::Past(engine) => Some(&engine.0),
            Place::Paused(_) => None,
        }
    }

    fn tell_engine(&self, command: Command) {
        if let Some(engine) = self.engine() {
            engine.send(command);
        }
    }

    /// Stop playing where we are and note the new place.
    fn leave(&mut self, to: Place) {
        self.stop_replays();
        self.leave_elsewhere(&to);
        self.tell_engine(Command::Leave { who: self.id });
        self.release_voices(|_| true);
        self.place = to;
        self.tap = self.out.new_tap();
    }

    fn join_current(&mut self) {
        let Some(engine) = self.engine().cloned() else { return };
        engine.send(Command::Join { who: self.id, tap: self.tap.clone(), view: self.view });
        if self.traces.is_some() {
            engine.send(Command::Traces { who: self.id, wanted: self.traces.clone() });
        }
        for id in self.receivers.keys().copied().collect::<Vec<_>>() {
            self.open_on(&engine, id);
        }
    }

    /// The programs of these receivers are being stopped. Their places stay
    /// taken until they have ended.
    fn release_voices(&mut self, gone: impl Fn(RxId) -> bool) {
        for (_, receiver) in self.receivers.iter_mut().filter(|(id, _)| gone(**id)) {
            receiver.voice = None;
        }
    }

    /// Digital voice that found no place yet, because programs were still
    /// ending or others had them all.
    fn open_waiting_voices(&mut self) {
        let waits = |r: &&Receiver| r.spec.mode.is_digital() && r.voice.is_none();
        if !self.receivers.values().any(|r| waits(&r)) {
            return;
        }
        let Some(engine) = self.engine().cloned() else { return };
        let waiting: Vec<RxId> = self.receivers.iter().filter(|(_, r)| waits(r)).map(|(id, _)| *id).collect();
        for id in waiting {
            self.open_on(&engine, id);
        }
    }

    /// Every program needs a place of its own: digital voice without one waits.
    fn open_on(&mut self, engine: &Engine, id: RxId) {
        let Some(spec) = self.receivers.get(&id).map(|r| r.spec) else { return };
        if spec.mode.is_digital() && self.receivers.get(&id).is_some_and(|r| r.voice.is_none()) {
            let Ok(place) = self.voice_slot(&spec) else { return };
            if let Some(receiver) = self.receivers.get_mut(&id) {
                receiver.voice = place;
            }
        }
        if let Some(Receiver { spec, decoder, stream, .. }) = self.receivers.get(&id) {
            engine.send(Command::Open(Opening {
                who: self.id,
                rx: id,
                stream: *stream,
                spec: *spec,
                decoder: decoder.clone(),
                tap: self.tap.clone(),
                payer: self.who(),
            }));
        }
    }

    fn stop_replays(&mut self) {
        for receiver in self.receivers.values_mut() {
            receiver.replay = None;
        }
    }

    // Small things

    fn who(&self) -> Who {
        if self.role == Role::Owner { Who::Owner } else { Who::Visitor(self.address) }
    }

    fn max_receivers(&self) -> u8 {
        if self.role == Role::Owner {
            self.hub.config.limits.owner_receivers
        } else {
            self.hub.options().limits.receivers
        }
    }

    fn new_stream(&mut self) -> u32 {
        self.last_stream = self.last_stream.wrapping_add(1);
        self.last_stream
    }

    /// `seconds` before `sample`, but not before the history begins.
    fn before(&self, sample: u64, seconds: f32) -> At {
        let oldest = self.tuner.bench.radio.span().0;
        let samples = (f64::from(seconds) * f64::from(self.now.epoch.rate)) as u64;
        self.kept(At { sample: sample.saturating_sub(samples).max(oldest.sample), ..oldest })
    }

    fn position(&self) -> At {
        match &self.place {
            Place::Paused(at) => *at,
            Place::Live => At { epoch: self.now.epoch.id, sample: self.tuner.live.position() },
            Place::Past(engine) => At { epoch: self.now.epoch.id, sample: engine.0.position() },
        }
    }

    fn send_playhead(&self) {
        self.send_playhead_at(self.position());
    }

    /// `asked` is where a past engine is going, which it may not have reached.
    fn send_playhead_at(&self, asked: At) {
        let live = matches!(self.place, Place::Live);
        let paused = matches!(self.place, Place::Paused(_));
        let at = if live { self.position() } else { asked };
        self.out.send(ServerMsg::Playhead { at, live, paused });
    }

    fn send_activity(&self) {
        if let Some(message) = self.tuner.bands.activity(self.tuner.bench.radio.span().0) {
            self.out.send(message);
        }
    }

    fn complain(&self, about: Option<RxId>, message: &str) {
        self.out.send(ServerMsg::Error { about, message: message.into() });
    }
}

fn so_many(receivers: u8) -> String {
    if receivers == 1 {
        "You can have one receiver at a time.".into()
    } else {
        format!("You can have {receivers} receivers at once.")
    }
}

fn no_room(full: Full) -> String {
    match full {
        Full::Everyone => "All receivers are in use. Try again later.",
        Full::Address => "There are too many receivers open from your address.",
    }
    .into()
}

fn is_idle(quiet: Duration, playing: bool) -> bool {
    let patience = patience();
    quiet > if playing { patience.past_playing } else { patience.past_silent }
}

/// Never ends without a time.
async fn sleep_until(due: Option<Instant>) {
    match due {
        Some(due) => tokio::time::sleep_until(due.into()).await,
        None => std::future::pending().await,
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.leave(Place::Live);
        self.tuner.memory.exit(self.id);
        self.hub.exit(self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listening_to_the_past_is_not_idle_but_forgetting_it_is() {
        let minutes = |n: u64| Duration::from_secs(n * 60);
        assert!(!is_idle(minutes(10), true));
        assert!(is_idle(minutes(16), true));
        assert!(!is_idle(minutes(1), false));
        assert!(is_idle(minutes(3), false));
    }
}
