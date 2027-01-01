//! Who may do what. The owner's key opens everything; besides it the owner can let
//! people in by name, each with a pass-phrase of their own, as another owner or as
//! a helper, whose rights the owner chooses one by one. [`Standing::may`] is the one place
//! that decides what each of them may do.

use crate::{
    files,
    hub::{Hub, NotSaved, now_ms},
    settings,
};
use anyhow::{Context, ensure};
use argon2::{
    Algorithm, Argon2, Block, Params, Version,
    password_hash::{Output, ParamsString, PasswordHash, SaltString},
};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use cq_proto::{ClientMsg, Role};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::ErrorKind,
    path::Path,
    sync::{Arc, Mutex, OnceLock},
};
use subtle::ConstantTimeEq;

pub const FILE: &str = "people.json";
const MOST: usize = 50;
const LONGEST_NAME: usize = 30;
const SHORTEST_KEY: usize = 12;
const LONGEST_KEY: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Rank {
    /// Nobody can be made one: it is what everyone is who has not signed in.
    #[serde(skip_deserializing)]
    Visitor,
    Helper,
    Owner,
}

/// What takes more than being a visitor. The names are those in the file and on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum Right {
    /// Move a radio without asking its listeners.
    #[serde(rename = "band")]
    ChangeBand,
    #[serde(rename = "chat")]
    TidyChat,
    /// Those everyone sees.
    #[serde(rename = "bookmarks")]
    EditBookmarks,
    /// See who listens, without their whole address, end a connection and block it.
    #[serde(rename = "listeners")]
    MindListeners,
    /// Radio settings, secrets, accounts, recordings and all that is private.
    /// Never a helper's, so it has no name.
    #[serde(skip)]
    Everything,
}

/// Those a helper has unless the owner took them away.
pub const HELPERS: [Right; 4] = [Right::ChangeBand, Right::TidyChat, Right::EditBookmarks, Right::MindListeners];

impl Right {
    /// How the page hears of it among its features.
    fn feature(self) -> Option<&'static str> {
        match self {
            Right::ChangeBand => Some("may:band"),
            Right::TidyChat => Some("may:chat"),
            Right::EditBookmarks => Some("may:bookmarks"),
            Right::MindListeners => Some("may:listeners"),
            Right::Everything => None,
        }
    }

    /// For a helper who doesn't have it. Whom to ask is the owner, not the sign-in.
    pub fn not_given(self) -> &'static str {
        match self {
            Right::ChangeBand => {
                "Your owner hasn't given you this right: to change the band without a vote. Ask them if you need it."
            }
            Right::TidyChat => {
                "Your owner hasn't given you this right: to remove chat messages. Ask them if you need it."
            }
            Right::EditBookmarks => {
                "Your owner hasn't given you this right: to edit the bookmarks for everyone. Ask them if you need it."
            }
            Right::MindListeners => {
                "Your owner hasn't given you this right: to see who listens, and to end and block connections. Ask them if you need it."
            }
            Right::Everything => "Only the owner can do that.",
        }
    }
}

impl Rank {
    /// What they may read. A helper reads what everyone does.
    pub fn role(self) -> Role {
        if self == Rank::Owner { Role::Owner } else { Role::Visitor }
    }
}

/// Who somebody is and what they may do, at the moment of asking. The owner can change it at
/// any time, so nobody keeps one to decide by later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub rank: Rank,
    without: Vec<Right>,
    name: Option<String>,
}

impl Standing {
    pub const VISITOR: Self = Self { rank: Rank::Visitor, without: Vec::new(), name: None };
    /// Whoever has the owner's key.
    pub const OWNER: Self = Self { rank: Rank::Owner, without: Vec::new(), name: None };

    pub fn may(&self, right: Right) -> bool {
        match (self.rank, right) {
            (Rank::Owner, _) => true,
            (Rank::Helper, Right::Everything) | (Rank::Visitor, _) => false,
            (Rank::Helper, right) => !self.without.contains(&right),
        }
    }

    /// The name of a helper, whose deeds the owner can read.
    pub fn helper(&self) -> Option<&str> {
        self.name.as_deref().filter(|_| self.rank == Rank::Helper)
    }

    /// What the page is told: that this is a helper, and what they may do.
    pub fn features(&self) -> impl Iterator<Item = &'static str> {
        let helper = self.rank == Rank::Helper;
        let rights = HELPERS.into_iter().filter(move |r| helper && self.may(*r)).filter_map(Right::feature);
        helper.then_some("helper").into_iter().chain(rights)
    }
}

impl From<&Person> for Standing {
    fn from(p: &Person) -> Self {
        Self { rank: p.rank, without: p.without.clone(), name: Some(p.name.clone()) }
    }
}

/// What a message from a browser needs. Without this right it is refused or, where
/// visitors have a way of their own, does less: they ask the others for a band, and
/// a receiver opens without what is private.
pub fn needs(message: &ClientMsg) -> Option<Right> {
    match message {
        ClientMsg::AskBand { .. } => Some(Right::ChangeBand),
        ClientMsg::Unsay { .. } => Some(Right::TidyChat),
        ClientMsg::Open { .. } | ClientMsg::Change { .. } | ClientMsg::Search { .. } | ClientMsg::Elsewhere { .. } => {
            Some(Right::Everything)
        }
        ClientMsg::Hello { .. }
        | ClientMsg::Close { .. }
        | ClientMsg::View { .. }
        | ClientMsg::Traces { .. }
        | ClientMsg::Seek { .. }
        | ClientMsg::Pause { .. }
        | ClientMsg::Again { .. }
        | ClientMsg::Vote { .. }
        | ClientMsg::Say { .. } => None,
    }
}

/// Someone the owner lets in by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: u32,
    pub name: String,
    pub rank: Rank,
    /// Their pass-phrase, hashed with Argon2id and a salt.
    pub key: String,
    pub since_ms: u64,
    /// What a helper may not do. Kept as what is missing, so that those from before there was
    /// a choice have all. An owner has all whatever is here, and it counts again for one who
    /// becomes a helper again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<Right>,
}

impl Person {
    /// Different after every change that has to end their sessions. A right that is given or
    /// taken counts at once in those they have, so it is no part of this.
    pub fn stamp(&self) -> String {
        let whole = format!("{} {:?} {}", self.id, self.rank, self.key);
        Sha256::digest(whole.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct People {
    pub people: Vec<Person>,
}

impl People {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        let people: Self = match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).with_context(|| format!("mistake in {}", path.display()))?,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        ensure!(people.people.len() <= MOST, "{} names more than {MOST} people", path.display());
        Ok(people)
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        files::replace(dir, FILE, &serde_json::to_vec_pretty(self)?)
    }

    pub fn by_name(&self, name: &str) -> Option<&Person> {
        let name = name.trim().to_lowercase();
        self.people.iter().find(|p| p.name.to_lowercase() == name)
    }

    pub fn by_id(&self, id: u32) -> Option<&Person> {
        self.people.iter().find(|p| p.id == id)
    }

    /// The error is in words for the owner. `hash` is that of their pass-phrase.
    pub fn change(&mut self, change: Change, hash: Option<String>) -> Result<(), String> {
        let gone = "That person was removed meanwhile.";
        match change {
            Change::Add { name, rank, .. } => {
                let name = tidy_name(&name)?;
                if self.by_name(&name).is_some() {
                    return Err(format!("There is someone called {name} already."));
                }
                if self.people.len() >= MOST {
                    return Err(format!("There can be {MOST} people at most."));
                }
                let id = self.people.iter().map(|p| p.id).max().unwrap_or(0).saturating_add(1);
                let key = hash.ok_or("They need a pass-phrase.")?;
                self.people.push(Person { id, name, rank, key, since_ms: now_ms(), without: Vec::new() });
            }
            Change::NewKey { id, .. } => {
                let person = self.people.iter_mut().find(|p| p.id == id).ok_or(gone)?;
                person.key = hash.ok_or("They need a pass-phrase.")?;
            }
            Change::SetRank { id, rank } => {
                self.people.iter_mut().find(|p| p.id == id).ok_or(gone)?.rank = rank;
            }
            Change::SetRight { id, right, may } => {
                let person = self.people.iter_mut().find(|p| p.id == id).ok_or(gone)?;
                if person.rank != Rank::Helper {
                    return Err(format!("{} is an owner, who may do everything.", person.name));
                }
                person.without.retain(|r| *r != right);
                if !may {
                    person.without.push(right);
                }
            }
            Change::Remove { id } => self.people.retain(|p| p.id != id),
        }
        Ok(())
    }
}

/// What the owner's page can ask for. Without a `key` the server makes one up.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "PeopleChange"))]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Add {
        name: String,
        rank: Rank,
        #[cfg_attr(test, ts(optional = nullable))]
        key: Option<String>,
    },
    NewKey {
        id: u32,
        #[cfg_attr(test, ts(optional = nullable))]
        key: Option<String>,
    },
    SetRank {
        id: u32,
        rank: Rank,
    },
    /// Give a helper one of [`HELPERS`], or take it away.
    SetRight {
        id: u32,
        right: Right,
        may: bool,
    },
    Remove {
        id: u32,
    },
}

fn tidy_name(name: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    // Marks that turn the direction of writing around could make one name look like another.
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    if name.is_empty() || name.chars().count() > LONGEST_NAME || name.chars().any(odd) {
        return Err(format!("A name has 1 to {LONGEST_NAME} letters."));
    }
    Ok(name)
}

/// Hash a pass-phrase, which takes a while and some memory on purpose.
pub fn hash(key: &str) -> Result<String, String> {
    let key = key.trim();
    let length = key.chars().count();
    if length < SHORTEST_KEY {
        return Err(format!("A pass-phrase needs at least {SHORTEST_KEY} letters. A few words are easy to remember."));
    }
    if length > LONGEST_KEY {
        return Err(format!("A pass-phrase can have {LONGEST_KEY} letters at most."));
    }
    let failed = |e: anyhow::Error| {
        tracing::error!("cannot hash a pass-phrase: {e:#}");
        "The server could not keep that pass-phrase.".to_owned()
    };
    write_hash(key).map_err(failed)
}

fn write_hash(key: &str) -> anyhow::Result<String> {
    // These crates' errors only become real ones with their "std" feature.
    let e = |e: argon2::password_hash::Error| anyhow::anyhow!("{e}");
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
    let (params, text) = (Params::default(), SaltString::encode_b64(&salt).map_err(e)?);
    let mut out = [0u8; Params::DEFAULT_OUTPUT_LEN];
    work(key, &salt, &params, &mut out)?;
    let whole = PasswordHash {
        algorithm: Algorithm::Argon2id.ident(),
        version: Some(Version::V0x13.into()),
        params: ParamsString::try_from(&params).map_err(e)?,
        salt: Some(text.as_salt()),
        hash: Some(Output::new(&out).map_err(e)?),
    };
    Ok(whole.to_string())
}

/// One at a time and always in the same 19 MB, because memory that is taken and
/// given back by many threads doesn't all come back.
fn work(key: &str, salt: &[u8], params: &Params, out: &mut [u8]) -> anyhow::Result<()> {
    static MEMORY: Mutex<Vec<Block>> = Mutex::new(Vec::new());
    let mut memory = crate::lock(&MEMORY);
    memory.resize(params.block_count(), Block::default());
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params.clone());
    argon.hash_password_into_with_memory(key.as_bytes(), salt, out, &mut *memory).map_err(|e| anyhow::anyhow!("{e}"))
}

fn fits(key: &str, hash: &str) -> Option<bool> {
    let hash = PasswordHash::new(hash).ok()?;
    let (params, wanted) = (Params::try_from(&hash).ok()?, hash.hash?);
    let (mut salt, mut out) = ([0u8; 64], vec![0u8; wanted.len()]);
    let salt = hash.salt?.decode_b64(&mut salt).ok()?;
    let ours = hash.algorithm == Algorithm::Argon2id.ident() && hash.version == Some(Version::V0x13.into());
    work(key, salt, &params, &mut out).ok()?;
    Some(ours && bool::from(out.ct_eq(wanted.as_bytes())))
}

/// Takes as long for a name that nobody has, so that trying doesn't tell which there are.
pub fn is_right(key: &str, hash: Option<&str>) -> bool {
    static NOBODY: OnceLock<String> = OnceLock::new();
    let nobody = || NOBODY.get_or_init(|| self::hash("nobody has this one").unwrap_or_default()).as_str();
    let right = fits(key.trim(), hash.unwrap_or_else(nobody)) == Some(true);
    right && hash.is_some()
}

/// Easy to read out and to type, and far too long to guess: 125 random bits.
pub fn make_up_key() -> anyhow::Result<String> {
    const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut bytes = [0u8; 25];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
    let letter = |b: &u8| char::from(LETTERS[usize::from(b % 32)]);
    Ok(bytes.chunks(5).map(|part| part.iter().map(letter).collect::<String>()).collect::<Vec<_>>().join("-"))
}

// The page in the settings

pub async fn list(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match settings::owner(&hub, &headers) {
        Ok(()) => Json(describe(&hub, None)).into_response(),
        Err(no) => no.into_response(),
    }
}

pub async fn change(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let by = crate::http::session_cookie(request.headers()).unwrap_or_default().to_owned();
    let body = match settings::body(&hub, request, 2048).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(change) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "That makes no sense.").into_response();
    };
    let busy = hub.clone();
    let done =
        tokio::task::spawn_blocking(move || busy.change_people(&by, change)).await.unwrap_or(Err(NotSaved::Failed));
    settings::answer(done).unwrap_or_else(|made| Json(describe(&hub, made)).into_response())
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "PeopleAnswer"))]
pub struct Answer {
    people: Vec<Known>,
    /// A new pass-phrase the server made up, which is shown this once.
    made: Option<Made>,
}

/// A [`Person`] without what is secret.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "Person"))]
struct Known {
    id: u32,
    name: String,
    rank: Rank,
    since_ms: u64,
    /// Signed in and connected now.
    here: bool,
    /// What a helper may not do.
    without: Vec<Right>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MadeKey"))]
struct Made {
    name: String,
    key: String,
}

fn describe(hub: &Hub, made: Option<(String, String)>) -> Answer {
    let here = hub.people_here();
    let one = |p: Person| Known {
        here: here.contains(&p.id),
        id: p.id,
        name: p.name,
        rank: p.rank,
        since_ms: p.since_ms,
        without: p.without,
    };
    let people = hub.auth.people().into_iter().map(one).collect();
    Answer { people, made: made.map(|(name, key)| Made { name, key }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_may_do_four_things_and_reads_what_visitors_do() {
        use Right::*;
        let all = [ChangeBand, TidyChat, EditBookmarks, MindListeners, Everything];
        let helper = |without: &[Right]| Standing::from(&Person { without: without.into(), ..ann() });
        assert_eq!(all.map(|r| Standing::VISITOR.may(r)), [false; 5]);
        assert_eq!(all.map(|r| helper(&[]).may(r)), [true, true, true, true, false]);
        assert_eq!(all.map(|r| Standing::OWNER.may(r)), [true; 5]);
        for (n, right) in HELPERS.into_iter().enumerate() {
            let one = helper(&[right]);
            assert_eq!(all.map(|r| one.may(r)), [0, 1, 2, 3, 4].map(|m| m != n && m != 4), "without {right:?}");
            assert_eq!(one.features().count(), 4, "that they are a helper, and three rights");
        }
        assert_eq!(helper(&HELPERS).features().collect::<Vec<_>>(), ["helper"]);
        assert_eq!(Standing::VISITOR.features().chain(Standing::OWNER.features()).count(), 0);
        let owner = Standing::from(&Person { rank: Rank::Owner, without: HELPERS.into(), ..ann() });
        assert!(all.iter().all(|r| owner.may(*r)) && owner.helper().is_none());
        assert_eq!(
            [Rank::Visitor, Rank::Helper, Rank::Owner].map(Rank::role),
            [Role::Visitor, Role::Visitor, Role::Owner]
        );
    }

    fn ann() -> Person {
        let (name, key) = ("Ann".into(), "one".into());
        Person { id: 1, name, rank: Rank::Helper, key, since_ms: 0, without: Vec::new() }
    }

    #[test]
    fn rights_are_kept_as_what_is_missing() {
        // As versions from before there was a choice wrote it.
        let old = r#"{"people":[{"id":1,"name":"Ann","rank":"helper","key":"one","since_ms":0}]}"#;
        let mut all: People = serde_json::from_str(old).expect("read");
        assert_eq!(all.people, [ann()]);
        assert_eq!(serde_json::to_string(&all).expect("written"), old, "an older version reads it as before");
        let set = |right: &str, may: bool| {
            let change = serde_json::json!({ "do": "set_right", "id": 1, "right": right, "may": may });
            serde_json::from_value::<Change>(change).map_err(|e| e.to_string())
        };
        for (right, may) in [("chat", false), ("band", false), ("chat", false), ("band", true)] {
            all.change(set(right, may).expect("a right"), None).expect("changed");
        }
        assert_eq!(all.people[0].without, [Right::TidyChat]);
        assert!(serde_json::to_string(&all).expect("written").contains(r#""without":["chat"]"#));
        for bad in ["everything", "Everything", ""] {
            assert!(set(bad, true).is_err(), "{bad:?} is not the owner's to give");
        }
        // As an owner they may do all, and as a helper again they have not got more than before.
        all.change(Change::SetRank { id: 1, rank: Rank::Owner }, None).expect("changed");
        assert!(all.change(set("band", false).expect("a right"), None).is_err());
        all.change(Change::SetRank { id: 1, rank: Rank::Helper }, None).expect("changed");
        assert!(!Standing::from(&all.people[0]).may(Right::TidyChat));
        assert!(all.change(Change::SetRight { id: 2, right: Right::TidyChat, may: true }, None).is_err());
        // Better not to start than to give what a mistyped word was meant to take.
        assert!(
            serde_json::from_str::<People>(&old.replace("\"since_ms\":0", "\"since_ms\":0,\"without\":[\"chta\"]"))
                .is_err()
        );
    }

    #[test]
    fn pass_phrases_are_hashed_with_much_memory_and_their_own_salt() {
        let (one, two) = (hash("a few easy words").expect("long enough"), hash("a few easy words").expect("again"));
        assert_ne!(one, two);
        assert!(one.starts_with("$argon2id$v=19$m=19456,t=2,p=1$") && !one.contains("easy"));
        assert!(is_right("a few easy words", Some(&one)) && is_right(" a few easy words\n", Some(&two)));
        assert!(!is_right("a few easy word", Some(&one)) && !is_right("", Some(&one)));
        assert!(!is_right("nobody has this one", None), "nobody has no pass-phrase");
        assert!(!is_right("a few easy words", Some("damaged")));
        // Made by OpenSSL through Python's cryptography, so that it is the real Argon2id and not something of our own.
        let known = "$argon2id$v=19$m=19456,t=2,p=1$MDEyMzQ1Njc4OWFiY2RlZg$sWoxtp3fp7D33OtmLJQw2XPtUYqDQgzbE7gvAAOymBc";
        assert!(is_right("password for a test", Some(known)) && !is_right("password for a tesT", Some(known)));
        assert!(hash("short").is_err() && hash(&"x".repeat(129)).is_err());
        let made = make_up_key().expect("made");
        assert!(made.len() == 29 && made != make_up_key().expect("made") && hash(&made).is_ok(), "{made}");
    }

    #[test]
    fn names_are_tidy_and_nobody_has_the_same_one() {
        let mut all = People::default();
        let add = |name: &str| Change::Add { name: name.into(), rank: Rank::Helper, key: None };
        all.change(add("  Ann   Example "), Some("h".into())).expect("added");
        assert_eq!(all.people[0].name, "Ann Example");
        for bad in ["ann example", "", "   ", "a\u{202e}b", &"x".repeat(31)] {
            assert!(all.change(add(bad), Some("h".into())).is_err(), "{bad:?}");
        }
        assert!(all.change(add("Bob"), None).is_err(), "nobody is without a pass-phrase");
        assert!(serde_json::from_str::<Change>(r#"{"do":"add","name":"x","rank":"visitor","key":null}"#).is_err());
    }

    #[test]
    fn whatever_has_to_end_a_session_changes_the_stamp() {
        let ann = Person { rank: Rank::Owner, ..ann() };
        assert_ne!(ann.stamp(), Person { rank: Rank::Helper, ..ann.clone() }.stamp());
        assert_ne!(ann.stamp(), Person { key: "two".into(), ..ann.clone() }.stamp());
        assert_ne!(ann.stamp(), Person { id: 2, ..ann.clone() }.stamp());
        assert_eq!(ann.stamp(), Person { name: "Anne".into(), ..ann.clone() }.stamp());
        assert_eq!(ann.stamp(), Person { without: HELPERS.into(), ..ann.clone() }.stamp());
    }
}
