//! Signing in: with the owner's key, kept in `DIR/owner-key`, or with a name and
//! the pass-phrase of someone the owner added.

use crate::{
    backup, files,
    hub::NotSaved,
    lock,
    people::{self, Change, People, Person, Rank, Standing},
};
use anyhow::{Context, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

pub const COOKIE: &str = "cqusdr_session";
pub const SESSION_LIFE: Duration = Duration::from_secs(7 * 24 * 3600);
pub const KEY_FILE: &str = "owner-key";
/// With the owner's key, and for each person.
const MAX_SESSIONS: usize = 32;
const MAX_SESSIONS_EACH: usize = 8;
/// Lines of the file that are looked at.
const MOST_LINES: usize = 1000;
/// Checking a pass-phrase takes a while, so they wait in line for it, but not for long.
const CHECK_WAITS: Duration = Duration::from_secs(5);

pub struct Auth {
    /// Changes only while `changing` is held, which comes first.
    known: Mutex<Known>,
    /// Held until a change is written down. Asking who someone is never waits for that.
    changing: Mutex<()>,
    dir: PathBuf,
    checks: Arc<Semaphore>,
}

struct Known {
    key: String,
    people: People,
    /// The two files as they were read, to notice when the command line changes them.
    seen: [Option<Seen>; 2],
    /// How they were when something was wrong with them. They are tried again, but not told of again.
    failed: [Option<Seen>; 2],
    /// By the hash of the token. Kept in a file, so that a restart doesn't sign
    /// anyone out; the hashes open nothing by themselves.
    sessions: HashMap<String, Session>,
}

/// Too many are signing in at once.
#[derive(Debug)]
pub struct Busy;

type Seen = [i64; 6];

struct Session {
    ends: SystemTime,
    /// The id and [`Person::stamp`] of whoever it is, and nothing for the owner's key.
    who: Option<(u32, String)>,
}

impl Known {
    /// Whoever was removed or has a new pass-phrase or rank is a visitor at once.
    fn standing(&self, session: &Session) -> Standing {
        if session.ends <= SystemTime::now() {
            return Standing::VISITOR;
        }
        match &session.who {
            None => Standing::OWNER,
            Some((id, stamp)) => {
                self.people.by_id(*id).filter(|p| p.stamp() == *stamp).map_or(Standing::VISITOR, Standing::from)
            }
        }
    }

    fn rank(&self, session: &Session) -> Rank {
        self.standing(session).rank
    }

    fn drop_ended(&mut self) {
        let mut sessions = std::mem::take(&mut self.sessions);
        sessions.retain(|_, s| self.rank(s) != Rank::Visitor);
        self.sessions = sessions;
    }

    /// The first line says which owner's key these were opened with: a new key ends
    /// them all. A person's session has their id and stamp behind it, which versions
    /// from before there were people leave out.
    fn written(&self) -> String {
        let line = |(token, s): (&String, &Session)| {
            let ends = s.ends.duration_since(UNIX_EPOCH).ok()?.as_secs();
            let who = s.who.as_ref().map_or(String::new(), |(id, stamp)| format!(" {id} {stamp}"));
            Some(format!("{token} {ends}{who}\n"))
        };
        let lines: String = self.sessions.iter().filter_map(line).collect();
        format!("{}\n{lines}", hash(&self.key))
    }
}

impl Auth {
    pub fn open(dir: &Path) -> anyhow::Result<Arc<Self>> {
        let path = dir.join(KEY_FILE);
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(mut file) => {
                writeln!(file, "{}", secret()?)?;
                file.sync_all()?;
                tracing::info!("the owner's key is in {}", path.display());
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            }
            Err(e) => return Err(e).with_context(|| format!("cannot create {}", path.display())),
        }
        let seen = [KEY_FILE, people::FILE].map(|name| seen(dir, name));
        let (key, people) = (read_key(dir)?, People::open(dir)?);
        let sessions = read(&dir.join("owner-sessions"), &hash(&key));
        let mut known = Known { key, people, seen, failed: [None; 2], sessions };
        known.drop_ended();
        let (known, changing) = (Mutex::new(known), Mutex::default());
        Ok(Arc::new(Self { known, changing, dir: dir.into(), checks: Arc::new(Semaphore::new(1)) }))
    }

    /// Take over what the command line changed meanwhile. A new owner's key ends
    /// every session, as it always did. A damaged file changes nothing.
    ///
    /// This and all that changes something may wait for the disk.
    pub fn refresh(&self) {
        let _one = lock(&self.changing);
        self.catch_up();
    }

    /// The same for whoever holds `changing`.
    fn catch_up(&self) {
        let new = self.read_again(&mut lock(&self.known));
        if let Some(Err(e)) = new.map(|text| self.keep(&text)) {
            tracing::warn!("cannot write who is signed in: {e}");
        }
    }

    /// Gives the sessions to write if anything changed.
    fn read_again(&self, known: &mut Known) -> Option<String> {
        let now = [KEY_FILE, people::FILE].map(|name| seen(&self.dir, name));
        if now == known.seen {
            return None;
        }
        // A key that was deleted counts until the next start, which makes a new one.
        if now[0] != known.seen[0] {
            match now[0].map_or_else(|| Ok(known.key.clone()), |_| read_key(&self.dir)) {
                Ok(key) => {
                    if key != known.key {
                        tracing::info!("there is a new owner's key, so everyone has to sign in again");
                        known.key = key;
                        known.sessions.clear();
                    }
                    known.seen[0] = now[0];
                }
                Err(e) if known.failed[0] != now[0] => {
                    known.failed[0] = now[0];
                    tracing::error!("going on with the old key: {e:#}");
                }
                Err(_) => {}
            }
        }
        if now[1] != known.seen[1] {
            match People::open(&self.dir) {
                Ok(people) => (known.people, known.seen[1]) = (people, now[1]),
                Err(e) if known.failed[1] != now[1] => {
                    known.failed[1] = now[1];
                    tracing::error!("going on with the people from before: {e:#}");
                }
                Err(_) => {}
            }
        }
        known.drop_ended();
        Some(known.written())
    }

    /// A new session for the right key.
    pub fn sign_in(&self, key: &str) -> Option<String> {
        let _one = lock(&self.changing);
        self.catch_up();
        if !bool::from(key.trim().as_bytes().ct_eq(lock(&self.known).key.as_bytes())) {
            return None;
        }
        self.begin(None)
    }

    /// A new session for someone the owner added.
    pub async fn sign_in_as(self: &Arc<Self>, name: &str, key: &str) -> Result<Option<String>, Busy> {
        let turn = tokio::time::timeout(CHECK_WAITS, self.checks.clone().acquire_owned()).await;
        let Ok(Ok(turn)) = turn else { return Err(Busy) };
        let (me, name, key) = (self.clone(), name.to_owned(), key.to_owned());
        let check = move || {
            // Until it is done, even when nobody waits for it any more.
            let _turn = turn;
            me.refresh();
            let person = lock(&me.known).people.by_name(&name).cloned();
            let right = people::is_right(&key, person.as_ref().map(|p| p.key.as_str()));
            let person = person.filter(|_| right)?;
            let _one = lock(&me.changing);
            // They may have been removed while this was checked. Then the session is worth nothing.
            me.begin(Some((person.id, person.stamp())))
        };
        Ok(tokio::task::spawn_blocking(check).await.unwrap_or(None))
    }

    /// For whoever holds `changing`.
    fn begin(&self, who: Option<(u32, String)>) -> Option<String> {
        let token = secret().ok()?;
        let mut known = lock(&self.known);
        known.drop_ended();
        // Nobody can push out the sessions of others by signing in over and over.
        let id = |who: &Option<(u32, String)>| who.as_ref().map(|(id, _)| *id);
        let most = if who.is_some() { MAX_SESSIONS_EACH } else { MAX_SESSIONS };
        let mine = known.sessions.iter().filter(|(_, s)| id(&s.who) == id(&who));
        let mut mine: Vec<(SystemTime, String)> = mine.map(|(token, s)| (s.ends, token.clone())).collect();
        mine.sort();
        for (_, oldest) in mine.iter().take((mine.len() + 1).saturating_sub(most)) {
            known.sessions.remove(oldest);
        }
        known.sessions.insert(hash(&token), Session { ends: SystemTime::now() + SESSION_LIFE, who });
        let text = known.written();
        drop(known);
        if let Err(e) = self.keep(&text) {
            tracing::warn!("whoever just signed in has to do it again after a restart: {e}");
        }
        Some(token)
    }

    /// Who this session belongs to and what they may do, now. The one question all others come from.
    pub fn standing(&self, token: &str) -> Standing {
        let known = lock(&self.known);
        known.sessions.get(&hash(token)).map_or(Standing::VISITOR, |s| known.standing(s))
    }

    pub fn rank(&self, token: &str) -> Rank {
        self.standing(token).rank
    }

    pub fn is_owner(&self, token: &str) -> bool {
        self.rank(token) == Rank::Owner
    }

    /// Whether this session was opened with the owner's key itself. Other owners don't know
    /// that key, and what holds it would let them in after they were removed.
    pub fn has_key(&self, token: &str) -> bool {
        let known = lock(&self.known);
        let session = known.sessions.get(&hash(token));
        session.is_some_and(|s| s.who.is_none() && known.rank(s) == Rank::Owner)
    }

    /// The person behind a session. None for the owner's key as well.
    pub fn person(&self, token: &str) -> Option<Person> {
        let known = lock(&self.known);
        let session = known.sessions.get(&hash(token)).filter(|s| known.rank(s) != Rank::Visitor)?;
        known.people.by_id(session.who.as_ref()?.0).cloned()
    }

    pub fn people(&self) -> Vec<Person> {
        lock(&self.known).people.people.clone()
    }

    /// Add, change or remove someone. All but a helper's rights ends their sessions. Gives back their
    /// name and new pass-phrase if it was made up here. Takes a moment.
    ///
    /// `by` is the session that asks. It has to be an owner's until the very moment.
    pub fn change_people(&self, by: &str, change: Change) -> Result<Option<(String, String)>, NotSaved> {
        let failed = |e: anyhow::Error| {
            tracing::error!("cannot keep who may sign in: {e:#}");
            NotSaved::Failed
        };
        let (made, hash) = match &change {
            Change::Add { key: Some(key), .. } | Change::NewKey { key: Some(key), .. } => {
                (None, Some(people::hash(key).map_err(NotSaved::Mistake)?))
            }
            Change::Add { .. } | Change::NewKey { .. } => {
                let key = people::make_up_key().map_err(failed)?;
                let hash = people::hash(&key).map_err(NotSaved::Mistake)?;
                (Some(key), Some(hash))
            }
            _ => (None, None),
        };
        let _one = lock(&self.changing);
        self.catch_up();
        if !self.is_owner(by) {
            return Err(NotSaved::Mistake("You are not signed in as an owner any more.".into()));
        }
        let mut new = lock(&self.known).people.clone();
        let id = match &change {
            Change::NewKey { id, .. } => Some(*id),
            _ => None,
        };
        new.change(change, hash).map_err(NotSaved::Mistake)?;
        new.save(&self.dir).map_err(failed)?;
        let mut known = lock(&self.known);
        known.people = new;
        known.seen[1] = seen(&self.dir, people::FILE);
        known.drop_ended();
        let person = id.map_or(known.people.people.last(), |id| known.people.by_id(id)).cloned();
        let text = known.written();
        drop(known);
        if let Err(e) = self.keep(&text) {
            // They are worth nothing without the person or the stamp they were made with.
            tracing::warn!("cannot write who is signed in: {e}");
        }
        Ok(made.zip(person).map(|(key, p)| (p.name, key)))
    }

    /// False when the session is over for now but could not be taken out of the
    /// file, so that a restart would bring it back.
    pub fn sign_out(&self, token: &str) -> bool {
        let _one = lock(&self.changing);
        let mut known = lock(&self.known);
        if known.sessions.remove(&hash(token)).is_none() {
            return true;
        }
        let text = known.written();
        drop(known);
        let Err(e) = self.keep(&text) else { return true };
        // Better to sign everyone out than to let this one back in.
        tracing::error!("cannot write who is signed in, so removing them all: {e}");
        let file = self.dir.join("owner-sessions");
        fs::remove_file(&file).or_else(|_| fs::write(&file, "")).is_ok()
    }

    fn keep(&self, text: &str) -> std::io::Result<()> {
        files::replace(&self.dir, "owner-sessions", text.as_bytes()).map_err(std::io::Error::other)?;
        // Without this a power cut could bring the old file back.
        fs::File::open(&self.dir)?.sync_all()
    }
}

// For the command line, whether or not the server runs. It notices within a moment.

/// Give the station in `dir` a new owner's key, which ends every session. Also
/// gives back the names of the other owners, who can still sign in.
pub fn new_owner_key(dir: &Path) -> anyhow::Result<(String, Vec<String>)> {
    is_station(dir)?;
    let people = People::open(dir)?.people;
    let key = secret()?;
    replace(dir, KEY_FILE, format!("{key}\n").as_bytes())?;
    Ok((key, people.into_iter().filter(|p| p.rank == Rank::Owner).map(|p| p.name).collect()))
}

/// Give someone the owner added a new pass-phrase, which ends their sessions.
pub fn new_person_key(dir: &Path, name: &str) -> anyhow::Result<String> {
    is_station(dir)?;
    let mut people = People::open(dir)?;
    let Some(id) = people.by_name(name).map(|p| p.id) else {
        let names: Vec<_> = people.people.iter().map(|p| p.name.as_str()).collect();
        let there = if names.is_empty() { "nobody was added yet".into() } else { names.join(", ") };
        anyhow::bail!("there is nobody called {name}; there is: {there}");
    };
    let key = people::make_up_key()?;
    let hash = people::hash(&key).map_err(anyhow::Error::msg)?;
    people.change(Change::NewKey { id, key: None }, Some(hash)).map_err(anyhow::Error::msg)?;
    replace(dir, people::FILE, &serde_json::to_vec_pretty(&people)?)?;
    Ok(key)
}

/// A mistyped folder must not look like a success.
fn is_station(dir: &Path) -> anyhow::Result<()> {
    backup::is_whole(dir)?;
    ensure!(dir.join(KEY_FILE).exists(), "there is no station in {}; give its folder with --data", dir.display());
    Ok(())
}

/// Like [`files::replace`]. Written by the administrator, it still belongs to
/// whoever runs the server, who could not read it otherwise.
fn replace(dir: &Path, name: &str, content: &[u8]) -> anyhow::Result<()> {
    let key = fs::symlink_metadata(dir.join(KEY_FILE))?;
    ensure!(key.is_file(), "{} is a link; put the file itself there", dir.join(KEY_FILE).display());
    files::replace_for(Some((key.uid(), key.gid())), dir, name, content)
}

fn seen(dir: &Path, name: &str) -> Option<Seen> {
    let of = fs::metadata(dir.join(name)).ok()?;
    Some([of.ino() as i64, of.mtime(), of.mtime_nsec(), of.ctime(), of.ctime_nsec(), of.len() as i64])
}

pub fn read_key(dir: &Path) -> anyhow::Result<String> {
    let path = dir.join(KEY_FILE);
    let key = fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?.trim().to_owned();
    ensure!(key.len() >= 32, "{} is too short to be safe; delete it to get a new one", path.display());
    Ok(key)
}

fn hash(secret: &str) -> String {
    Sha256::digest(secret.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Sessions from before a restart. Anything odd in the file is left out.
fn read(file: &Path, key: &str) -> HashMap<String, Session> {
    let latest = SystemTime::now() + SESSION_LIFE;
    let session = |line: &str| {
        let mut words = line.split(' ');
        let (token, ends) = (words.next()?, words.next()?);
        let who = match (words.next(), words.next(), words.next()) {
            (None, ..) => None,
            (Some(id), Some(stamp), None) => Some((id.parse().ok()?, stamp.to_owned())),
            _ => return None,
        };
        let ends = UNIX_EPOCH.checked_add(Duration::from_secs(ends.parse().ok()?))?;
        let good = token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit());
        (good && ends > SystemTime::now() && ends <= latest).then(|| (token.to_owned(), Session { ends, who }))
    };
    let text = fs::read_to_string(file).unwrap_or_default();
    let mut lines = text.lines();
    if lines.next() != Some(key) {
        return HashMap::new();
    }
    lines.take(MOST_LINES).filter_map(session).collect()
}

/// 256 random bits as text.
pub(crate) fn secret() -> anyhow::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::others_go_on;

    fn key(auth: &Auth) -> String {
        lock(&auth.known).key.clone()
    }

    fn add(auth: &Auth, name: &str, rank: Rank) -> String {
        let by = auth.sign_in(&key(auth)).expect("in");
        let made = auth.change_people(&by, Change::Add { name: name.into(), rank, key: None });
        assert!(auth.sign_out(&by));
        made.expect("added").expect("a made-up pass-phrase").1
    }

    #[tokio::test]
    async fn an_owner_who_was_removed_changes_nothing_any_more() {
        let dir = tempfile::tempdir().expect("a folder");
        let auth = Auth::open(dir.path()).expect("opens");
        let bob_key = add(&auth, "Bob", Rank::Owner);
        let bob = auth.sign_in_as("Bob", &bob_key).await.expect("not busy").expect("in");
        let owner = auth.sign_in(&key(&auth)).expect("in");
        let id = auth.people()[0].id;
        auth.change_people(&owner, Change::Remove { id }).expect("kept");
        // His request was on its way.
        let late = auth.change_people(&bob, Change::Add { name: "Eve".into(), rank: Rank::Owner, key: None });
        assert!(matches!(late, Err(NotSaved::Mistake(_))) && auth.people().is_empty());
    }

    #[test]
    fn asking_who_someone_is_does_not_wait_for_the_disk() {
        let dir = tempfile::tempdir().expect("a folder");
        let auth = Auth::open(dir.path()).expect("opens");
        let owner = auth.sign_in(&key(&auth)).expect("in");
        let ask = |token: &str, rank: Rank| {
            let (auth, token) = (auth.clone(), token.to_owned());
            move || assert_eq!(auth.rank(&token), rank)
        };
        let other = others_go_on(ask(&owner, Rank::Owner), || auth.sign_in(&key(&auth))).expect("in");
        // It is over before that is written.
        assert!(others_go_on(ask(&other, Rank::Visitor), || auth.sign_out(&other)));
        let add = Change::Add { name: "Ann".into(), rank: Rank::Helper, key: None };
        others_go_on(ask(&owner, Rank::Owner), || auth.change_people(&owner, add)).expect("kept");
        new_person_key(dir.path(), "Ann").expect("made");
        others_go_on(ask(&owner, Rank::Owner), || auth.refresh());
    }

    #[tokio::test(start_paused = true)]
    async fn one_pass_phrase_is_checked_at_a_time() {
        let dir = tempfile::tempdir().expect("a folder");
        let auth = Auth::open(dir.path()).expect("opens");
        let ann = add(&auth, "Ann", Rank::Helper);
        let turn = auth.checks.clone().acquire_owned().await.expect("free");
        assert!(matches!(auth.sign_in_as("Ann", &ann).await, Err(Busy)), "nobody waits for ever");
        drop(turn);
        // Someone who gives up leaves the work behind, and it still counts.
        assert!(futures_util::FutureExt::now_or_never(auth.sign_in_as("Ann", &ann)).is_none());
        assert_eq!(auth.checks.available_permits(), 0);
        assert!(auth.sign_in_as("Ann", &ann).await.expect("its turn comes").is_some());
    }

    #[test]
    fn a_new_key_that_can_not_be_read_yet_is_tried_again() {
        let dir = tempfile::tempdir().expect("a folder");
        let auth = Auth::open(dir.path()).expect("opens");
        let path = dir.path().join(KEY_FILE);
        let session = auth.sign_in(&key(&auth)).expect("in");
        fs::write(&path, "half").expect("written");
        auth.refresh();
        assert!(auth.is_owner(&session), "a damaged file changes nothing");
        // The rest arrives in the same instant as far as the clock of the disk can tell.
        let known = lock(&auth.known).seen;
        assert_ne!(known[0], seen(dir.path(), KEY_FILE), "it still counts as new");
        fs::write(&path, "k".repeat(64)).expect("written");
        auth.refresh();
        assert!(!auth.is_owner(&session) && auth.sign_in(&"k".repeat(64)).is_some());
        // And a link in place of the key is refused by the command line.
        fs::rename(&path, dir.path().join("elsewhere")).expect("moved");
        std::os::unix::fs::symlink("elsewhere", &path).expect("a link");
        assert!(new_owner_key(dir.path()).is_err_and(|e| e.to_string().contains("is a link")));
    }

    #[tokio::test]
    async fn people_sign_in_by_name_and_a_change_ends_their_sessions() {
        let dir = tempfile::tempdir().expect("a folder");
        let auth = Auth::open(dir.path()).expect("opens");
        let owner = auth.sign_in(&key(&auth)).expect("in");
        let (ann_key, bob_key) = (add(&auth, "Ann", Rank::Helper), add(&auth, "Bob", Rank::Owner));
        let enter = async |name: &str, key: &str| auth.sign_in_as(name, key).await.expect("not busy");
        let (ann, bob) = (enter("ann", &ann_key).await.expect("in"), enter("Bob ", &bob_key).await.expect("in"));
        assert_eq!([&ann, &bob, &owner].map(|t| auth.rank(t)), [Rank::Helper, Rank::Owner, Rank::Owner]);
        assert_eq!(auth.person(&ann).map(|p| p.name), Some("Ann".into()));
        assert!(auth.person(&owner).is_none());
        assert!(enter("Ann", &bob_key).await.is_none() && enter("Eve", &ann_key).await.is_none());
        assert!(enter("Ann", &key(&auth)).await.is_none(), "the owner's key has no name");
        assert!(auth.sign_in(&ann_key).is_none(), "and a pass-phrase needs one");
        let kept = fs::read_to_string(dir.path().join("people.json")).expect("kept");
        assert!(!kept.contains(&ann_key) && kept.contains("argon2id"));
        assert_eq!(fs::metadata(dir.path().join("people.json")).expect("kept").permissions().mode() & 0o777, 0o600);

        let again = Auth::open(dir.path()).expect("opens");
        assert_eq!([&ann, &bob, &owner].map(|t| again.rank(t)), [Rank::Helper, Rank::Owner, Rank::Owner]);
        // Each of these ends what they had open, and nobody else's.
        let id = |name: &str| auth.people().iter().find(|p| p.name == name).expect("there").id;
        auth.change_people(&owner, Change::SetRank { id: id("Ann"), rank: Rank::Owner }).expect("kept");
        assert_eq!(auth.rank(&ann), Rank::Visitor);
        let ann = enter("Ann", &ann_key).await.expect("in");
        assert!(auth.is_owner(&ann));
        let new =
            auth.change_people(&owner, Change::NewKey { id: id("Ann"), key: None }).expect("kept").expect("made up");
        assert!(new.0 == "Ann" && auth.rank(&ann) == Rank::Visitor && enter("Ann", &ann_key).await.is_none());
        let ann = enter("Ann", &new.1).await.expect("in");
        auth.change_people(&owner, Change::Remove { id: id("Ann") }).expect("kept");
        assert!(auth.rank(&ann) == Rank::Visitor && enter("Ann", &new.1).await.is_none());
        assert_eq!([&bob, &owner].map(|t| auth.rank(t)), [Rank::Owner; 2]);
        assert_eq!(Auth::open(dir.path()).expect("opens").rank(&ann), Rank::Visitor);
    }

    #[tokio::test]
    async fn nobody_pushes_out_the_sessions_of_others() {
        let dir = tempfile::tempdir().expect("a folder");
        let auth = Auth::open(dir.path()).expect("opens");
        let owner = auth.sign_in(&key(&auth)).expect("in");
        let ann = add(&auth, "Ann", Rank::Helper);
        let first = auth.sign_in_as("Ann", &ann).await.expect("not busy").expect("in");
        for _ in 0..MAX_SESSIONS_EACH {
            auth.sign_in_as("Ann", &ann).await.expect("not busy").expect("in");
        }
        assert!(auth.rank(&first) == Rank::Visitor && auth.is_owner(&owner));
        assert_eq!(lock(&auth.known).sessions.len(), MAX_SESSIONS_EACH + 1);
    }

    #[tokio::test]
    async fn the_command_line_resets_keys_while_the_server_runs() {
        let dir = tempfile::tempdir().expect("a folder");
        assert!(new_owner_key(dir.path()).is_err(), "no station there");
        assert!(fs::read_dir(dir.path()).expect("a folder").next().is_none(), "and none is made");
        let auth = Auth::open(dir.path()).expect("opens");
        let (old, owner) = (key(&auth), auth.sign_in(&key(&auth)).expect("in"));
        let (ann_key, _) = (add(&auth, "Ann", Rank::Helper), add(&auth, "Bob", Rank::Owner));
        let ann = auth.sign_in_as("Ann", &ann_key).await.expect("not busy").expect("in");

        assert!(new_person_key(dir.path(), "Eve").expect_err("nobody").to_string().contains("Ann, Bob"));
        let new = new_person_key(dir.path(), "ann").expect("made");
        auth.refresh();
        assert!(auth.rank(&ann) == Rank::Visitor && auth.is_owner(&owner));
        assert!(auth.sign_in_as("Ann", &ann_key).await.expect("not busy").is_none());
        let ann = auth.sign_in_as("Ann", &new).await.expect("not busy").expect("in");

        let (key, others) = new_owner_key(dir.path()).expect("made");
        assert_eq!(others, ["Bob"]);
        assert!(auth.sign_in(&old).is_none(), "without waiting for anything");
        assert!([&owner, &ann].iter().all(|t| auth.rank(t) == Rank::Visitor), "everyone has to sign in again");
        assert!(auth.sign_in(&key).is_some() && Auth::open(dir.path()).expect("opens").sign_in(&key).is_some());
        // A damaged file locks nobody out who is in.
        fs::write(dir.path().join("owner-key"), "short").expect("written");
        fs::write(dir.path().join("people.json"), "{").expect("written");
        assert!(auth.sign_in(&key).is_some());
        assert_eq!(auth.people().len(), 2);
    }

    #[test]
    fn a_file_from_before_there_were_people_signs_nobody_out() {
        let dir = tempfile::tempdir().expect("a folder");
        let (key, token) = ("k".repeat(64), "t".repeat(64));
        fs::write(dir.path().join("owner-key"), format!("{key}\n")).expect("written");
        let ends = SystemTime::now().duration_since(UNIX_EPOCH).expect("now").as_secs() + 1000;
        let file = dir.path().join("owner-sessions");
        fs::write(&file, format!("{}\n{} {ends}\n", hash(&key), hash(&token))).expect("written");
        let auth = Auth::open(dir.path()).expect("opens");
        assert!(auth.is_owner(&token));
        // And an owner's session is written the way older versions read it.
        auth.sign_in(&key).expect("in");
        assert!(fs::read_to_string(&file).expect("kept").lines().skip(1).all(|l| l.split(' ').count() == 2));
        // Someone who is not known can't be made up in the file.
        let made_up = format!("{}\n{} {ends} 7 0123456789abcdef\n", hash(&key), hash(&token));
        fs::write(&file, made_up).expect("written");
        assert_eq!(Auth::open(dir.path()).expect("opens").rank(&token), Rank::Visitor);
    }

    #[test]
    fn a_restart_signs_nobody_out() {
        let dir = tempfile::tempdir().expect("a folder");
        let auth = Auth::open(dir.path()).expect("opens");
        let (one, two) = (auth.sign_in(&key(&auth)).expect("in"), auth.sign_in(&key(&auth)).expect("in"));
        auth.sign_out(&two);
        let file = dir.path().join("owner-sessions");
        assert_eq!(fs::metadata(&file).expect("kept").permissions().mode() & 0o777, 0o600);
        let again = Auth::open(dir.path()).expect("opens");
        assert!(again.is_owner(&one) && !again.is_owner(&two) && !again.is_owner(""));
        // Neither an old one nor one that never ends comes back.
        let (old, endless, first) = ("a".repeat(64), "b".repeat(64), hash(&key(&auth)));
        let text = format!("{first}\n{} 5\n{} 99999999999\nx 1\n\n{one}", hash(&old), hash(&endless));
        fs::write(&file, text).expect("written");
        let again = Auth::open(dir.path()).expect("opens");
        assert!(![&old, &endless, &one].iter().any(|t| again.is_owner(t)));
    }

    #[test]
    fn a_new_key_ends_every_session() {
        let dir = tempfile::tempdir().expect("a folder");
        let auth = Auth::open(dir.path()).expect("opens");
        let one = auth.sign_in(&key(&auth)).expect("in");
        let kept = fs::read_to_string(dir.path().join("owner-sessions")).expect("kept");
        assert!(!kept.contains(&one) && !kept.contains(&key(&auth)), "the file opens nothing by itself");
        assert!(Auth::open(dir.path()).expect("opens").is_owner(&one));
        fs::write(dir.path().join("owner-key"), "z".repeat(40)).expect("written");
        assert!(!Auth::open(dir.path()).expect("opens").is_owner(&one));
    }

    #[test]
    fn signing_out_holds_even_when_the_file_cannot_be_written() {
        let dir = tempfile::tempdir().expect("a folder");
        let auth = Auth::open(dir.path()).expect("opens");
        let one = auth.sign_in(&key(&auth)).expect("in");
        fs::create_dir(dir.path().join("owner-sessions.new")).expect("something in the way");
        assert!(auth.sign_out(&one) && !auth.is_owner(&one));
        assert!(!Auth::open(dir.path()).expect("opens").is_owner(&one));
    }

    #[test]
    fn key_is_private_and_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("cqusdr-auth-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        let auth = Auth::open(&dir).expect("first run");
        let path = dir.join("owner-key");
        let mode = fs::metadata(&path).expect("key file").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let key = fs::read_to_string(&path).expect("key");
        let token = auth.sign_in(&key).expect("right key");
        assert!(auth.is_owner(&token));
        assert!(auth.sign_in("wrong").is_none());
        assert!(auth.sign_in("").is_none());
        auth.sign_out(&token);
        assert!(!auth.is_owner(&token));
        assert!(Auth::open(&dir).expect("second run").sign_in(&key).is_some());
        fs::write(&path, "").expect("truncate");
        assert!(Auth::open(&dir).is_err());
        fs::remove_dir_all(&dir).expect("clean up");
    }
}
