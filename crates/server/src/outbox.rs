//! Everything on its way to one browser.
//!
//! Adding never waits. What the line can't carry in time is thrown away: pictures
//! first, sound last. If even text piles up, the connection is ended.
//! [`Outbox::send`] is also the one place that enforces who may read what.

use crate::{line::Line, lock};
use axum::{body::Bytes, extract::ws::Utf8Bytes};
use cq_proto::{
    Decoded, Role, ServerMsg,
    frame::{Header, Kind},
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{sync::Notify, time::timeout};

/// Sound and pictures older than this are late, and what comes after them is
/// worth more.
const LONGEST_WAIT: Duration = Duration::from_millis(500);
/// However many come at once.
const MAX_FRAMES: usize = 224;
/// Half a second of traces.
const MAX_TRACES: usize = 4;
/// How often to look whether the line takes pictures again.
const LOOK_EVERY: Duration = Duration::from_millis(100);
const MAX_TEXTS: usize = 256;
/// Earlier waterfall rows wait their turn in small portions.
const MAX_OLD_ROWS: usize = 32;

pub struct Outbox {
    role: Role,
    waiting: Mutex<Waiting>,
    news: Notify,
}

struct Waiting {
    texts: VecDeque<Utf8Bytes>,
    sound: Late,
    rows: Late,
    close_ups: Late,
    traces: Late,
    old_rows: VecDeque<Bytes>,
    end: Option<String>,
    line: Line,
    /// Rows, close-ups and traces that were not even queued.
    thinned: u64,
    /// Goes up each time the listener's playhead jumps.
    turn: u32,
}

/// Frames in the order they came, each with the moment it did.
struct Late {
    most: usize,
    frames: VecDeque<(Instant, Bytes)>,
    dropped: u64,
}

impl Late {
    fn new(most: usize) -> Self {
        Self { most, frames: VecDeque::new(), dropped: 0 }
    }

    fn push(&mut self, frame: Bytes, now: Instant) {
        self.tidy(now);
        if self.frames.len() >= self.most {
            self.frames.pop_front();
            self.dropped += 1;
        }
        self.frames.push_back((now, frame));
    }

    fn since(&self) -> Option<Instant> {
        self.frames.front().map(|(since, _)| *since)
    }

    fn waited(&self, now: Instant) -> Duration {
        self.since().map_or(Duration::ZERO, |since| now - since)
    }

    fn tidy(&mut self, now: Instant) {
        while self.waited(now) > LONGEST_WAIT {
            self.frames.pop_front();
            self.dropped += 1;
        }
    }
}

/// Where an engine puts sound and waterfall rows. It goes dead when the
/// listener's playhead jumps, so nothing from the old place slips in after.
#[derive(Clone)]
pub struct Tap {
    pub out: Arc<Outbox>,
    turn: u32,
}

impl Tap {
    /// Queue sound or a waterfall row.
    pub fn frame(&self, frame: Bytes) {
        self.out.frame(self.turn, frame);
    }

    /// Whether the line has room for a second channel of sound now.
    pub fn takes_stereo(&self) -> bool {
        lock(&self.out.waiting).line.takes_stereo(Instant::now())
    }

    /// Queue a message about the place itself, such as what is on the band there.
    pub fn text(&self, message: ServerMsg) {
        self.out.send_from(Some(self.turn), message);
    }

    /// Queue an earlier waterfall row, to go out when nothing else is waiting.
    /// False means there is no room yet.
    pub fn old_row(&self, row: &Bytes) -> bool {
        let mut waiting = lock(&self.out.waiting);
        if waiting.end.is_some() || waiting.turn != self.turn {
            return true;
        }
        if waiting.old_rows.len() >= MAX_OLD_ROWS {
            return false;
        }
        waiting.old_rows.push_back(row.clone());
        drop(waiting);
        self.out.news.notify_one();
        true
    }
}

#[derive(Debug, PartialEq)]
pub enum Item {
    Text(Utf8Bytes),
    Frame(Bytes),
    /// To be answered at once, for [`Outbox::answered`].
    Ping(Bytes),
    /// Say this and hang up.
    End(String),
}

impl Outbox {
    pub fn new(role: Role) -> Self {
        let waiting = Waiting {
            texts: VecDeque::new(),
            sound: Late::new(MAX_FRAMES),
            rows: Late::new(MAX_FRAMES),
            close_ups: Late::new(MAX_FRAMES),
            traces: Late::new(MAX_TRACES),
            old_rows: VecDeque::new(),
            end: None,
            line: Line::new(Instant::now()),
            thinned: 0,
            turn: 0,
        };
        Self { role, waiting: Mutex::new(waiting), news: Notify::new() }
    }

    pub fn role(&self) -> Role {
        self.role
    }

    /// Queue a message. Decoded items this listener may not see are removed
    /// here, whoever sends them.
    pub fn send(&self, message: ServerMsg) {
        self.send_from(None, message);
    }

    fn send_from(&self, turn: Option<u32>, message: ServerMsg) {
        let may_see = |item: &Decoded| item.topic.default_visibility().allows(self.role);
        let message = match message {
            ServerMsg::Decoded { item, .. } if !may_see(&item) => return,
            ServerMsg::Results { query, mut hits } => {
                hits.retain(may_see);
                ServerMsg::Results { query, hits }
            }
            ServerMsg::Earlier { mut items } => {
                items.retain(may_see);
                ServerMsg::Earlier { items }
            }
            other => other,
        };
        let text = match serde_json::to_string(&message) {
            Ok(text) => text,
            Err(e) => return tracing::error!("cannot write a message: {e}"),
        };
        let mut waiting = lock(&self.waiting);
        if waiting.end.is_some() || turn.is_some_and(|t| t != waiting.turn) {
            return;
        }
        if waiting.texts.len() >= MAX_TEXTS {
            waiting.end = Some("Your connection is too slow to keep up.".into());
        } else {
            waiting.texts.push_back(text.into());
        }
        drop(waiting);
        self.news.notify_one();
    }

    /// Forget frames from the old place and accept only those from a new tap.
    pub fn new_tap(self: &Arc<Self>) -> Tap {
        let mut waiting = lock(&self.waiting);
        waiting.turn = waiting.turn.wrapping_add(1);
        waiting.sound.frames.clear();
        waiting.rows.frames.clear();
        waiting.close_ups.frames.clear();
        waiting.traces.frames.clear();
        waiting.old_rows.clear();
        Tap { out: self.clone(), turn: waiting.turn }
    }

    fn frame(&self, turn: u32, frame: Bytes) {
        self.frame_at(turn, frame, Instant::now());
    }

    fn frame_at(&self, turn: u32, frame: Bytes, now: Instant) {
        let mut waiting = lock(&self.waiting);
        if waiting.end.is_some() || waiting.turn != turn {
            return;
        }
        let Waiting { sound, rows, close_ups, traces, line, thinned, .. } = &mut *waiting;
        let waited = [&*sound, rows, close_ups, traces].map(|l| l.waited(now)).into_iter().max().unwrap_or_default();
        let header = Header::read(&frame);
        let (queue, wanted) = match header.map(|h| h.kind) {
            Some(Kind::Spectrum) => (rows, line.wants_row(waited, now)),
            Some(Kind::Trace) => (traces, line.wants_traces(waited, now)),
            Some(Kind::CloseUp) => (close_ups, line.wants_close_up(header.map_or(0, |h| h.stream), waited, now)),
            Some(Kind::Audio) | None => (sound, true),
        };
        if !wanted {
            *thinned += 1;
            return;
        }
        queue.push(frame, now);
        drop(waiting);
        self.news.notify_one();
    }

    /// Hang up after what is already queued as text.
    pub fn end(&self, why: &str) {
        lock(&self.waiting).end.get_or_insert_with(|| why.into());
        self.news.notify_one();
    }

    pub fn has_ended(&self) -> bool {
        lock(&self.waiting).end.is_some()
    }

    /// Sound and pictures this browser did not get.
    pub fn dropped(&self) -> u64 {
        let waiting = lock(&self.waiting);
        let Waiting { sound, rows, close_ups, traces, thinned, .. } = &*waiting;
        sound.dropped + rows.dropped + close_ups.dropped + traces.dropped + thinned
    }

    /// Take in what the browser answered. False if nobody asked.
    pub fn answered(&self, answer: &[u8]) -> bool {
        let good = lock(&self.waiting).line.answered(answer, Instant::now());
        self.news.notify_one();
        good
    }

    /// The next thing to send, waiting for it. For one reader only.
    pub async fn next(&self) -> Item {
        loop {
            if let Some(item) = self.take(Instant::now()) {
                return item;
            }
            let _ = timeout(LOOK_EVERY, self.news.notified()).await;
        }
    }

    fn take(&self, now: Instant) -> Option<Item> {
        let mut waiting = lock(&self.waiting);
        if let Some(text) = waiting.texts.pop_front() {
            return Some(Item::Text(text));
        }
        if let Some(why) = &waiting.end {
            return Some(Item::End(why.clone()));
        }
        let Waiting { sound, rows, close_ups, traces, old_rows, line, .. } = &mut *waiting;
        if let Some(question) = line.ask(now) {
            return Some(Item::Ping(Bytes::copy_from_slice(&question)));
        }
        sound.tidy(now);
        rows.tidy(now);
        close_ups.tidy(now);
        traces.tidy(now);
        // Before the sound, or a line that is full of it would never carry one.
        if line.needs_row(now)
            && let Some((_, frame)) = rows.frames.pop_front()
        {
            line.row_sent(now);
            return Some(Item::Frame(frame));
        }
        if line.takes_sound(now)
            && let Some((_, frame)) = sound.frames.pop_front()
        {
            return Some(Item::Frame(frame));
        }
        if line.takes_pictures(now) {
            // The oldest one first.
            let since = [rows.since(), close_ups.since(), traces.since()];
            let first = since.into_iter().flatten().min();
            if first.is_some() && first == since[0] {
                line.row_sent(now);
                return rows.frames.pop_front().map(|(_, frame)| Item::Frame(frame));
            }
            let next = if first == since[1] { close_ups } else { traces };
            if let Some((_, frame)) = next.frames.pop_front() {
                return Some(Item::Frame(frame));
            }
        }
        let room = rows.frames.is_empty() && old_rows.front().is_some_and(|r| line.takes_old_row(r.len(), now));
        if room { old_rows.pop_front().map(Item::Frame) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::{At, Payload, privacy::Topic};

    fn item(topic: Topic) -> Decoded {
        let payload = Payload::Stream { text: "x".into() };
        Decoded {
            decoder: "t".into(),
            at: At { epoch: 1, sample: 0 },
            freq_hz: 1.0,
            snr_db: None,
            drift: None,
            topic,
            payload,
        }
    }

    #[test]
    fn visitors_never_get_what_is_for_the_owner() {
        let private = [Topic::PrivateSpeech, Topic::Aircraft, Topic::PositionReport, Topic::Pager, Topic::Neighborhood];
        for topic in private {
            let visitor = Outbox::new(Role::Visitor);
            visitor.send(ServerMsg::Decoded { id: Some(1), item: item(topic) });
            assert_eq!(next(&visitor, Instant::now()), None, "{topic:?}");
            visitor.send(ServerMsg::Results { query: "q".into(), hits: vec![item(topic), item(Topic::HamContact)] });
            let Some(Item::Text(text)) = next(&visitor, Instant::now()) else { panic!("results expected") };
            let Ok(ServerMsg::Results { hits, .. }) = serde_json::from_str(&text) else { panic!("results expected") };
            assert_eq!(hits, [item(Topic::HamContact)]);

            let owner = Outbox::new(Role::Owner);
            owner.send(ServerMsg::Decoded { id: Some(1), item: item(topic) });
            assert!(next(&owner, Instant::now()).is_some());
        }
    }

    fn frame(kind: Kind, stream: u32, sample: u64) -> Bytes {
        let mut bytes = Vec::new();
        Header { kind, codec: 0, count: 0, stream, at: At { epoch: 1, sample } }.write(&mut bytes);
        bytes.into()
    }

    /// What is taken now, without the questions about the line.
    fn next(out: &Outbox, now: Instant) -> Option<Item> {
        std::iter::from_fn(|| out.take(now)).find(|i| !matches!(i, Item::Ping(_)))
    }

    fn header(item: Option<Item>) -> Option<Header> {
        let Item::Frame(bytes) = item? else { panic!("a frame expected") };
        Header::read(&bytes)
    }

    #[test]
    fn a_slow_reader_loses_rows_and_keeps_its_sound_in_order() {
        let out = Arc::new(Outbox::new(Role::Visitor));
        let (tap, start) = (out.new_tap(), Instant::now());
        let (mut heard, mut rows) = ([Vec::new(), Vec::new()], Vec::new());
        // Every 40 ms two frames of sound and a row come, and two of the three can go.
        for n in 0..500u64 {
            let now = start + Duration::from_millis(40 * n);
            for (kind, stream) in [(Kind::Spectrum, 0), (Kind::Audio, 0), (Kind::Audio, 1)] {
                out.frame_at(tap.turn, frame(kind, stream, n), now);
            }
            // Once in a while there is room for one more.
            for _ in 0..if n % 10 == 0 { 3 } else { 2 } {
                let Some(h) = header(next(&out, now)) else { continue };
                assert!(n - h.at.sample <= 13, "sent {} of {n}", h.at.sample);
                if h.kind == Kind::Audio { heard[h.stream as usize].push(h.at.sample) } else { rows.push(h.at.sample) }
            }
        }
        for stream in heard {
            assert!(stream.windows(2).all(|w| w[1] == w[0] + 1) && stream.len() >= 499, "{} frames", stream.len());
        }
        assert!((40..100).contains(&rows.len()) && rows.is_sorted(), "{} rows", rows.len());
        assert!(out.dropped() > 350, "{}", out.dropped());
    }

    #[test]
    fn a_line_full_of_sound_still_carries_a_row_now_and_then() {
        let out = Arc::new(Outbox::new(Role::Visitor));
        let (tap, start) = (out.new_tap(), Instant::now());
        let (mut last, mut heard) = (start, 0);
        // Four frames of sound and a row every 40 ms, and only three of the five can go.
        for n in 0..500u64 {
            let now = start + Duration::from_millis(40 * n);
            for stream in 0..4 {
                out.frame_at(tap.turn, frame(Kind::Audio, stream, n), now);
            }
            out.frame_at(tap.turn, frame(Kind::Spectrum, 0, n), now);
            for _ in 0..3 {
                match header(next(&out, now)).map(|h| h.kind) {
                    Some(Kind::Spectrum) => last = now,
                    Some(_) => heard += 1,
                    None => {}
                }
            }
            assert!(now - last < Duration::from_millis(1700), "no row since {:?}", now - last);
        }
        assert!(heard > 1400, "{heard} frames of sound");
    }

    #[test]
    fn traces_give_way_to_sound_and_never_pile_up() {
        let out = Arc::new(Outbox::new(Role::Visitor));
        let (tap, start) = (out.new_tap(), Instant::now());
        let (mut heard, mut traces) = (0, Vec::new());
        for n in 0..500u64 {
            let now = start + Duration::from_millis(40 * n);
            out.frame_at(tap.turn, frame(Kind::Audio, 0, n), now);
            if n % 3 == 0 {
                out.frame_at(tap.turn, frame(Kind::Trace, 7, n), now);
            }
            // Room for the sound and now and then for one more.
            for _ in 0..if n % 10 == 0 { 2 } else { 1 } {
                match header(next(&out, now)) {
                    Some(h) if h.kind == Kind::Audio => heard += 1,
                    Some(h) => traces.push((h.stream, h.at.sample, n)),
                    None => {}
                }
            }
        }
        assert!(heard >= 499, "{heard} frames of sound");
        assert!((25..=50).contains(&traces.len()), "{} of 167", traces.len());
        assert!(traces.iter().all(|(stream, at, n)| *stream == 7 && n - at <= 13));
        for n in 0..9 {
            out.frame_at(tap.turn, frame(Kind::Trace, 7, n), start + Duration::from_secs(60));
        }
        assert!(lock(&out.waiting).traces.frames.len() <= MAX_TRACES);
    }

    #[test]
    fn nobody_gets_what_has_waited_too_long() {
        let out = Arc::new(Outbox::new(Role::Visitor));
        let (tap, start) = (out.new_tap(), Instant::now());
        let at = |ms: u64| start + Duration::from_millis(ms);
        for n in 0..100 {
            out.frame_at(tap.turn, frame(Kind::Audio, 1, n), at(n * 40));
        }
        assert_eq!(header(next(&out, at(3960))).map(|h| h.at.sample), Some(87));
        assert_eq!(out.dropped(), 87);
        assert_eq!(next(&out, at(9000)), None);
    }

    #[test]
    fn earlier_rows_never_hold_up_the_sound() {
        let out = Arc::new(Outbox::new(Role::Visitor));
        let tap = out.new_tap();
        let row = Bytes::from_static(b"row");
        assert!((0..MAX_OLD_ROWS).all(|_| tap.old_row(&row)));
        assert!(!tap.old_row(&row));
        tap.frame(Bytes::from_static(b"sound"));
        assert_eq!(next(&out, Instant::now()), Some(Item::Frame(Bytes::from_static(b"sound"))));
        assert_eq!(next(&out, Instant::now()), Some(Item::Frame(row.clone())));
        assert!(tap.old_row(&row));
        out.new_tap();
        assert_eq!(next(&out, Instant::now()), None);
        assert!(tap.old_row(&row)); // gone, without waiting for room
        assert_eq!(next(&out, Instant::now()), None);
    }

    #[test]
    fn nothing_from_the_old_place_follows_a_jump() {
        let out = Arc::new(Outbox::new(Role::Visitor));
        let old = out.new_tap();
        old.frame(Bytes::from_static(b"queued"));
        let new = out.new_tap();
        old.frame(Bytes::from_static(b"late"));
        new.frame(Bytes::from_static(b"new"));
        old.text(ServerMsg::Listeners { count: 1 });
        assert_eq!(next(&out, Instant::now()), Some(Item::Frame(Bytes::from_static(b"new"))));
        assert_eq!(next(&out, Instant::now()), None);
    }

    #[test]
    fn piled_up_text_ends_the_connection() {
        let out = Outbox::new(Role::Visitor);
        for count in 0..=MAX_TEXTS as u32 {
            out.send(ServerMsg::Listeners { count });
        }
        assert!(out.has_ended());
        let left = std::iter::from_fn(|| next(&out, Instant::now()).filter(|i| matches!(i, Item::Text(_)))).count();
        assert_eq!(left, MAX_TEXTS);
        assert!(matches!(next(&out, Instant::now()), Some(Item::End(_))));
    }
}
