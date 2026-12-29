//! What was decoded lately, whoever asked for it: for searching, and for
//! showing newcomers what they just missed. The owner chooses for how long: see
//! [`crate::keeping`]. Also passes on what is decoded in
//! the background. Who may read what is still decided by the [`Outbox`].

use crate::{bands::Bands, heard::Heard, hub::now_ms, lock, outbox::Outbox, votes::ListenerId};
use cq_proto::{At, Decoded, Epoch, Payload, Role, ServerMsg};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex},
};

const MOST: usize = 10_000;
const MOST_HITS: usize = 50;
/// For newcomers.
const MOST_EARLIER: usize = 300;
/// Bands a radio was on lately. A decoder may finish after it has left.
const LATELY: usize = 4;
/// Letters of a stream belong together when they are this close, in seconds and hertz.
const SAME_LINE_S: u64 = 5;
const SAME_LINE_HZ: f64 = 20.0;
const LONGEST_LINE: usize = 120;
/// Decoders on bands. The owner may give a band another name as often as they like.
const MOST_FOUND: usize = 2000;

#[derive(Default)]
pub struct Memory {
    items: Mutex<VecDeque<Kept>>,
    listeners: Mutex<HashMap<ListenerId, Arc<Outbox>>>,
    /// How much each decoder has found on each band since the server started, and when the last.
    found: Mutex<BTreeMap<(String, String), (u64, u64)>>,
    /// Who was heard goes there as well, and stays when the band changes.
    log: Option<Log>,
}

struct Log {
    heard: Arc<Heard>,
    bands: Arc<Bands>,
    lately: Mutex<VecDeque<(Epoch, String)>>,
}

impl Log {
    /// When an item was sent, and the band the radio was on.
    fn place(&self, at: At) -> Option<(u64, String)> {
        let now = self.bands.now();
        let (epoch, band) = if now.epoch.id == at.epoch {
            (now.epoch, now.band.id)
        } else {
            lock(&self.lately).iter().find(|(e, _)| e.id == at.epoch).cloned()?
        };
        Some((epoch.time_ms(at.sample), band))
    }
}

/// What one decoder found on one band.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub decoder: String,
    pub band: String,
    pub count: u64,
    pub last_ms: u64,
}

struct Kept {
    item: Decoded,
    /// In lower case, for searching.
    words: String,
    /// The end of a stream that may go on.
    last: At,
}

impl Memory {
    pub fn with_log(heard: Arc<Heard>, bands: Arc<Bands>) -> Self {
        let memory = Self { log: Some(Log { heard, bands, lately: Mutex::default() }), ..Self::default() };
        memory.follow();
        memory
    }

    /// Called now and then, to know which band the radio was on after it has moved.
    pub fn follow(&self) {
        let Some(log) = &self.log else { return };
        let now = log.bands.now();
        let mut lately = lock(&log.lately);
        lately.retain(|(e, _)| e.id != now.epoch.id);
        lately.push_back((now.epoch, now.band.id));
        if lately.len() > LATELY {
            lately.pop_front();
        }
    }

    /// Called now and then: nothing stays for longer than the owner wants, and nothing of
    /// another band. Some come late, so they are not quite in order.
    pub fn forget_before(&self, oldest: At) {
        let mut items = lock(&self.items);
        items.retain(|k| k.item.at >= oldest);
        if items.is_empty() {
            items.shrink_to(0);
        }
    }

    pub fn clear(&self) {
        *lock(&self.items) = VecDeque::new();
    }

    pub fn len(&self) -> usize {
        lock(&self.items).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn enter(&self, who: ListenerId, out: Arc<Outbox>) {
        lock(&self.listeners).insert(who, out);
    }

    pub fn exit(&self, who: ListenerId) {
        lock(&self.listeners).remove(&who);
    }

    /// Something decoded in the background, which belongs to nobody's receiver.
    pub fn tell_everyone(&self, item: &Decoded) {
        for out in lock(&self.listeners).values() {
            out.send(ServerMsg::Decoded { id: None, item: item.clone() });
        }
    }

    pub fn found(&self) -> Vec<Found> {
        let one = |((decoder, band), (count, last_ms)): (&(String, String), &(u64, u64))| Found {
            decoder: decoder.clone(),
            band: band.clone(),
            count: *count,
            last_ms: *last_ms,
        };
        lock(&self.found).iter().map(one).collect()
    }

    fn count(&self, decoder: &str, place: Option<&(u64, String)>) {
        let (at_ms, band) = place.map_or((now_ms(), ""), |(at_ms, band)| (*at_ms, band));
        let mut found = lock(&self.found);
        let key = (decoder.to_owned(), band.to_owned());
        if found.len() >= MOST_FOUND
            && !found.contains_key(&key)
            && let Some(oldest) = found.iter().min_by_key(|(_, (_, last_ms))| *last_ms).map(|(key, _)| key.clone())
        {
            found.remove(&oldest);
        }
        let (count, last_ms) = found.entry(key).or_default();
        *count += 1;
        *last_ms = at_ms.max(*last_ms);
    }

    pub fn keep(&self, item: &Decoded, rate: u32) {
        let place = self.log.as_ref().and_then(|log| log.place(item.at));
        self.count(&item.decoder, place.as_ref());
        let words = words(&item.payload);
        if words.is_empty() {
            return;
        }
        let mut items = lock(&self.items);
        // Only the band that is on now can be played again.
        if let Some(last) = items.back().map(|k| k.item.at.epoch).filter(|last| *last != item.at.epoch) {
            if last > item.at.epoch {
                drop(items);
                return self.enter_in_log(item, place);
            }
            items.clear();
        }
        // Never across topics: a private word must not end up in a public line.
        let same = |k: &Kept| {
            k.item.decoder == item.decoder
                && k.item.topic == item.topic
                && (k.item.freq_hz - item.freq_hz).abs() < SAME_LINE_HZ
        };
        if let Payload::Stream { text } = &item.payload {
            let near = |k: &Kept| item.at.sample.saturating_sub(k.last.sample) < SAME_LINE_S * u64::from(rate);
            let line = items.iter_mut().rev().take(200).find(|k| same(k) && near(k) && k.words.len() < LONGEST_LINE);
            if let Some(line) = line
                && let Payload::Stream { text: so_far } = &mut line.item.payload
            {
                so_far.push_str(text);
                line.words.push_str(&words);
                line.last = item.at;
                return;
            }
        } else if items.iter().rev().take(200).any(|k| same(k) && k.item.at == item.at && k.words == words) {
            return; // two people had the same decoder open
        }
        if items.len() >= MOST {
            items.pop_front();
        }
        items.push_back(Kept { item: item.clone(), words, last: item.at });
        drop(items);
        self.enter_in_log(item, place);
    }

    fn enter_in_log(&self, item: &Decoded, place: Option<(u64, String)>) {
        if let Some(log) = &self.log
            && let Some((at_ms, band)) = place
        {
            log.heard.note(item, at_ms, &band);
        }
    }

    /// The newest first, and only what can still be played.
    pub fn search(&self, query: &str, role: Role, oldest: At) -> Vec<Decoded> {
        let query = query.to_lowercase();
        self.newest(role, oldest).pick(|k| k.words.contains(&query), MOST_HITS)
    }

    /// Whole messages from before this listener came, oldest first.
    pub fn earlier(&self, role: Role, oldest: At) -> Vec<Decoded> {
        let whole = |k: &Kept| matches!(k.item.payload, Payload::Message { .. });
        let mut items = self.newest(role, oldest).pick(whole, MOST_EARLIER);
        items.reverse();
        items
    }

    fn newest(&self, role: Role, oldest: At) -> Newest<'_> {
        Newest { memory: self, role, oldest }
    }
}

/// What one listener may see of the memory.
struct Newest<'a> {
    memory: &'a Memory,
    role: Role,
    oldest: At,
}

impl Newest<'_> {
    fn pick(&self, wanted: impl Fn(&Kept) -> bool, most: usize) -> Vec<Decoded> {
        // What may not be seen is left out before counting, or the number of
        // results would tell that it exists.
        let visible = |k: &&Kept| {
            let at = k.item.at;
            at.epoch == self.oldest.epoch && at.sample >= self.oldest.sample && k.item.topic.can_be_searched(self.role)
        };
        let items = lock(&self.memory.items);
        items.iter().rev().filter(visible).filter(|k| wanted(k)).take(most).map(|k| k.item.clone()).collect()
    }
}

fn words(payload: &Payload) -> String {
    match payload {
        Payload::Stream { text } | Payload::Message { text, .. } => text.to_lowercase(),
        // The whole sentence follows.
        Payload::Words { draft: true, .. } => String::new(),
        Payload::Words { words, .. } => {
            words.iter().map(|w| w.text.trim()).collect::<Vec<_>>().join(" ").to_lowercase()
        }
        Payload::Picture { .. } => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cq_proto::{decoder::Word, privacy::Topic};

    const RATE: u32 = 1000;

    fn at(epoch: u32, second: u64) -> At {
        At { epoch, sample: second * u64::from(RATE) }
    }
    fn item(at: At, topic: Topic, payload: Payload) -> Decoded {
        Decoded { decoder: "t".into(), at, freq_hz: 7e6, snr_db: None, drift: None, topic, payload }
    }
    fn stream(second: u64, text: &str) -> Decoded {
        item(at(1, second), Topic::HamContact, Payload::Stream { text: text.into() })
    }
    fn message(second: u64, text: &str) -> Decoded {
        let payload = Payload::Message { text: text.into(), from: None, to: None, position: None };
        item(at(1, second), Topic::HamContact, payload)
    }
    fn said(second: u64, topic: Topic, text: &str) -> Decoded {
        let word = |w: &str| Word { at: at(1, second), text: format!(" {w}"), sure: 1.0, pause: 0.0 };
        item(at(1, second), topic, Payload::Words { words: text.split(' ').map(word).collect(), draft: false })
    }

    #[test]
    fn letters_become_lines_and_words_are_found() {
        let memory = Memory::default();
        for (n, c) in ["CQ ", "CQ ", "DE ", "TE", "ST"].iter().enumerate() {
            memory.keep(&stream(n as u64, c), RATE);
        }
        memory.keep(&stream(60, "TEST"), RATE);
        memory.keep(&said(61, Topic::PublicSpeech, "Good morning everyone"), RATE);
        let found = memory.search("de test", Role::Visitor, at(1, 0));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].at, &found[0].payload), (at(1, 0), &Payload::Stream { text: "CQ CQ DE TEST".into() }));
        assert_eq!(memory.search("test", Role::Visitor, at(1, 0)).len(), 2);
        assert_eq!(memory.search("test", Role::Visitor, at(1, 30)).len(), 1, "the rest can't be played any more");
        assert_eq!(memory.search("morning every", Role::Visitor, at(1, 0)).len(), 1);
    }

    #[test]
    fn visitors_find_no_trace_of_private_talk() {
        let memory = Memory::default();
        memory.keep(&said(1, Topic::PrivateSpeech, "the secret word"), RATE);
        memory.keep(&said(2, Topic::AmateurSpeech, "good evening Ann"), RATE);
        assert!(memory.search("secret", Role::Visitor, at(1, 0)).is_empty());
        assert_eq!(memory.search("secret", Role::Owner, at(1, 0)).len(), 1);
        assert!(memory.search("evening", Role::Visitor, at(1, 0)).is_empty());
        assert_eq!(memory.search("evening", Role::Owner, at(1, 0)).len(), 1);
    }

    #[test]
    fn private_letters_never_join_a_public_line() {
        let memory = Memory::default();
        memory.keep(&stream(1, "public "), RATE);
        memory.keep(&Decoded { topic: Topic::PrivateSpeech, ..stream(1, "private ") }, RATE);
        memory.keep(&stream(2, "again"), RATE);
        assert!(memory.search("private", Role::Visitor, at(1, 0)).is_empty());
        assert_eq!(memory.search("public again", Role::Visitor, at(1, 0)).len(), 1);
    }

    #[test]
    fn repeats_and_old_bands_are_dropped() {
        let memory = Memory::default();
        memory.keep(&message(1, "CQ A"), RATE);
        memory.keep(&message(1, "CQ A"), RATE);
        memory.keep(&message(2, "CQ A"), RATE);
        assert_eq!(memory.earlier(Role::Visitor, at(1, 0)), [message(1, "CQ A"), message(2, "CQ A")]);
        memory.keep(&Decoded { at: at(2, 0), ..message(0, "CQ B") }, RATE);
        assert!(memory.earlier(Role::Visitor, at(1, 0)).is_empty());
        assert_eq!(memory.earlier(Role::Visitor, at(2, 0)).len(), 1);
    }

    #[test]
    fn what_comes_late_from_the_old_band_takes_nothing_away() {
        let heard = Arc::new(Heard::default());
        let epoch = |id| Epoch { id, center_hz: 7e6, rate: RATE, started_ms: now_ms() };
        let bands = Arc::new(Bands::new(vec![], epoch(1), crate::bands::News::default()));
        let memory = Memory::with_log(heard.clone(), bands.clone());
        bands.moved(epoch(2));
        memory.keep(&Decoded { at: at(2, 0), ..message(0, "CQ A") }, RATE);
        let mut late = Decoded { decoder: "ft8".into(), ..message(1, "CQ K1ABC FN42") };
        if let Payload::Message { from, .. } = &mut late.payload {
            *from = Some("K1ABC".into());
        }
        memory.keep(&late, RATE);
        assert_eq!(memory.earlier(Role::Visitor, at(2, 0)).len(), 1);
        assert!(memory.search("k1abc", Role::Owner, at(1, 0)).is_empty(), "it can't be played any more");
        assert_eq!(heard.size().0, 1, "who was heard stays known");
    }

    #[test]
    fn it_counts_what_each_decoder_found() {
        let memory = Memory::default();
        memory.keep(&message(1, "CQ A"), RATE);
        memory.keep(&Decoded { decoder: "other".into(), ..message(1, "CQ A") }, RATE);
        memory.count("t", Some(&(5, "20m".into())));
        memory.count("t", Some(&(3, "20m".into())));
        let found: Vec<_> = memory.found().into_iter().map(|f| (f.decoder, f.band, f.count)).collect();
        let want = [("other", "", 1), ("t", "", 1), ("t", "20m", 2)];
        assert_eq!(found, want.map(|(decoder, band, count)| (decoder.into(), band.into(), count)));
        assert_eq!(memory.found()[2].last_ms, 5, "the latest, in whatever order they come");
    }

    #[test]
    fn it_never_grows_without_end() {
        let memory = Memory::default();
        for n in 0..MOST as u64 + 5 {
            memory.keep(&message(n, "CQ"), RATE);
        }
        assert_eq!(lock(&memory.items).len(), MOST);
        for n in 0..MOST_FOUND as u64 + 5 {
            memory.count("t", Some(&(n, format!("band {n}"))));
        }
        memory.count("t", Some(&(9000, "band 9".into())));
        let found = memory.found(); // one that is known pushes nobody out
        assert!(found.len() == MOST_FOUND && found.iter().any(|f| f.last_ms == MOST_FOUND as u64 + 4));
    }

    #[test]
    fn it_forgets_what_is_too_old() {
        let memory = Memory::default();
        for second in 0..10 {
            memory.keep(&message(second, "CQ"), RATE);
        }
        memory.keep(&message(2, "a late one"), RATE);
        memory.forget_before(at(1, 7));
        assert_eq!(memory.earlier(Role::Owner, at(1, 0)).len(), 3);
        memory.forget_before(at(2, 0));
        assert!(lock(&memory.items).is_empty(), "the radio is on another band");
    }
}
