//! Who may come in, and for how long: the owner's rules for visitors. Everything
//! but the refusal of programs is off until the owner switches it on, and none of
//! it is ever about those who signed in.

use crate::{
    address::{self, home, is_near},
    countries::{self, Code, Countries},
    files,
    hub::{Hub, NotSaved, now_ms},
    limits::{Stay, Stays},
    lock,
    robots::Robots,
    settings,
};
use anyhow::Context;
use axum::{
    Json,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    io::ErrorKind,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const FILE: &str = "door.json";
const MOST_ALWAYS: usize = 20;
/// Networks the owner came from lately, which stay open for whoever lives there.
const MOST_NEAR: usize = 100;
const NEAR_FOR: Duration = Duration::from_secs(30 * 24 * 3600);
const MINUTE: u32 = 60;
const DAY: u32 = 24 * 60 * MINUTE;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "DoorWhich"))]
#[serde(rename_all = "lowercase")]
pub enum Which {
    #[default]
    Everyone,
    /// All but the chosen countries.
    Except,
    Only,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "DoorRules"))]
#[serde(default)]
pub struct Rules {
    /// How long a visitor may listen in one go. 0 is as long as they like.
    pub listen_s: u32,
    /// Before they can come back after that.
    pub pause_s: u32,
    /// How long a page stays connected that nobody touches. 0 is for ever.
    pub idle_s: u32,
    /// Turn away what never loads the page or doesn't behave like it.
    pub robots: bool,
    pub which: Which,
    pub countries: BTreeSet<String>,
    /// Networks no country rule is about.
    pub always: Vec<IpAddr>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            listen_s: 0,
            pause_s: 15 * MINUTE,
            idle_s: 0,
            robots: true,
            which: Which::Everyone,
            countries: BTreeSet::new(),
            always: Vec::new(),
        }
    }
}

impl Rules {
    /// The error is in words for the owner.
    pub fn check(&mut self) -> Result<(), String> {
        let time = |s: u32| s == 0 || (10 * MINUTE..=DAY).contains(&s);
        if !time(self.listen_s) || !time(self.idle_s) {
            return Err("A limit is between ten minutes and a day.".into());
        }
        if !(MINUTE..=DAY).contains(&self.pause_s) {
            return Err("A pause is between a minute and a day.".into());
        }
        let good = |c: &String| <Code>::try_from(c.as_bytes()).is_ok_and(|c| c.iter().all(u8::is_ascii_uppercase));
        if !self.countries.iter().all(good) {
            return Err("That is not a country.".into());
        }
        if self.which == Which::Only && self.countries.is_empty() {
            return Err("Choose the countries to let in first.".into());
        }
        self.always = self.always.iter().map(|ip| home(*ip)).collect::<BTreeSet<_>>().into_iter().collect();
        if self.always.len() > MOST_ALWAYS {
            return Err(format!("Up to {MOST_ALWAYS} networks can always come in."));
        }
        Ok(())
    }
}

pub struct Door {
    rules: Mutex<Rules>,
    lands: Mutex<Option<Arc<Countries>>>,
    near: Mutex<HashMap<IpAddr, Instant>>,
    stays: Arc<Stays>,
    pub robots: Robots,
    dir: PathBuf,
    /// Held while others are written down, so that whoever comes in doesn't wait for the disk.
    changing: Mutex<()>,
}

/// Why someone doesn't get in, in words for them.
#[derive(Debug, PartialEq, Eq)]
pub enum No {
    Country,
    Pause(Duration),
    /// They never loaded the page.
    NoPage,
}

impl No {
    /// The page knows the first two by how they begin. The last is what any page,
    /// however old, answers by loading itself again.
    pub fn words(&self) -> String {
        match self {
            No::Country => "This station isn't open to your country.".into(),
            No::Pause(left) => time_is_up(*left),
            No::NoPage => "This page is out of date. Reload it.".into(),
        }
    }
}

pub fn time_is_up(pause: Duration) -> String {
    let minutes = minutes(pause);
    format!(
        "Your time here is up for now. You can come back in {minutes} minute{}.",
        if minutes == 1 { "" } else { "s" }
    )
}

pub fn minutes(time: Duration) -> u64 {
    time.as_secs().div_ceil(60).max(1)
}

impl Rules {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).with_context(|| format!("mistake in {}", path.display())),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }
}

impl Door {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let rules = Rules::open(dir)?;
        // A damaged list is no reason to close the station.
        let lands = Countries::open(dir).unwrap_or_else(|e| {
            tracing::error!("letting all countries in: {e:#}");
            None
        });
        if rules.which != Which::Everyone && lands.is_none() {
            tracing::warn!("there is no list of countries, so all of them are let in");
        }
        Ok(Self {
            rules: Mutex::new(rules),
            lands: Mutex::new(lands.map(Arc::new)),
            near: Mutex::default(),
            stays: Arc::default(),
            robots: Robots::open(dir)?,
            dir: dir.into(),
            changing: Mutex::default(),
        })
    }

    pub fn rules(&self) -> Rules {
        lock(&self.rules).clone()
    }

    pub fn lands(&self) -> Option<Arc<Countries>> {
        lock(&self.lands).clone()
    }

    /// Takes effect only when it could be written down.
    pub fn change(&self, new: Rules) -> anyhow::Result<()> {
        let _one = lock(&self.changing);
        self.write(&new)?;
        *lock(&self.rules) = new;
        Ok(())
    }

    /// The same with rules that are made from those that count until then.
    fn change_by(&self, make: impl FnOnce(&Rules) -> Result<Rules, NotSaved>) -> Result<(), NotSaved> {
        let _one = lock(&self.changing);
        let new = make(&self.rules())?;
        self.write(&new).map_err(|e| {
            tracing::error!("cannot keep who may come in: {e:#}");
            NotSaved::Failed
        })?;
        *lock(&self.rules) = new;
        Ok(())
    }

    fn write(&self, rules: &Rules) -> anyhow::Result<()> {
        files::replace(&self.dir, FILE, &serde_json::to_vec_pretty(rules)?)
    }

    fn change_lands(&self, bytes: &[u8]) -> anyhow::Result<Result<(), String>> {
        let lands = match Countries::read(bytes) {
            Ok(lands) => lands,
            Err(e) => return Ok(Err(format!("{e:#}"))),
        };
        let _one = lock(&self.changing);
        Countries::save(&self.dir, bytes)?;
        *lock(&self.lands) = Some(Arc::new(lands));
        Ok(Ok(()))
    }

    /// The owner is here, so whoever else is there is let in from now on.
    pub fn owner_came_from(&self, ip: IpAddr, now: Instant) {
        let mut near = lock(&self.near);
        near.retain(|_, at| now.saturating_duration_since(*at) < NEAR_FOR);
        if near.len() >= MOST_NEAR && !near.contains_key(&home(ip)) {
            let oldest = near.iter().min_by_key(|(_, at)| **at).map(|(ip, _)| *ip);
            oldest.and_then(|ip| near.remove(&ip));
        }
        near.insert(home(ip), now);
    }

    /// Whether the owner's rule about countries keeps this visitor out.
    pub fn shuts_out(&self, ip: IpAddr) -> bool {
        let rules = lock(&self.rules);
        rules.which != Which::Everyone && !self.is_known(&rules, ip) && self.is_abroad(&rules, ip)
    }

    /// The owner's own network, or one that always comes in.
    fn is_known(&self, rules: &Rules, ip: IpAddr) -> bool {
        is_near(ip)
            || rules.always.contains(&home(ip))
            || lock(&self.near).get(&home(ip)).is_some_and(|at| at.elapsed() < NEAR_FOR)
    }

    /// By the list alone. Without a list there is no abroad.
    fn is_abroad(&self, rules: &Rules, ip: IpAddr) -> bool {
        let Some(lands) = self.lands() else { return false };
        let chosen = lands.of(ip).is_some_and(|c| rules.countries.contains(&c));
        match rules.which {
            Which::Everyone => false,
            Which::Except => chosen,
            Which::Only => !chosen,
        }
    }

    /// Whether this one is to be treated as a program: only those from outside are.
    pub fn minds_robots(&self, ip: IpAddr) -> bool {
        lock(&self.rules).robots && !is_near(ip)
    }

    /// Called now and then: no address is remembered for longer than it matters.
    pub fn tidy(&self, now: Instant) {
        let pause = Duration::from_secs(lock(&self.rules).pause_s.into());
        self.stays.tidy(now, pause);
        self.robots.tidy(now);
        lock(&self.near).retain(|_, at| now.saturating_duration_since(*at) < NEAR_FOR);
    }

    /// A visitor said hello. `loaded` says whether they loaded the page.
    pub fn enter(&self, ip: IpAddr, loaded: bool, now: Instant) -> Result<Stay, No> {
        if self.shuts_out(ip) {
            return Err(No::Country);
        }
        if !loaded && self.minds_robots(ip) {
            self.robots.strike(ip, now);
            return Err(No::NoPage);
        }
        let (pause, limited) = {
            let rules = lock(&self.rules);
            (Duration::from_secs(rules.pause_s.into()), rules.listen_s > 0)
        };
        self.stays.come(ip, now, pause, limited).map_err(No::Pause)
    }
}

// The page in the settings

type Peer = ConnectInfo<SocketAddr>;

pub async fn show(State(hub): State<Arc<Hub>>, ConnectInfo(peer): Peer, headers: HeaderMap) -> Response {
    match settings::owner(&hub, &headers) {
        Ok(()) => {
            Json(describe(&hub, address::client(peer.ip(), &headers, &hub.options().trusted_proxies))).into_response()
        }
        Err(no) => no.into_response(),
    }
}

pub async fn change(State(hub): State<Arc<Hub>>, ConnectInfo(peer): Peer, request: Request) -> Response {
    let you = address::client(peer.ip(), request.headers(), &hub.options().trusted_proxies);
    let body = match settings::body(&hub, request, 32 << 10).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(rules) = serde_json::from_slice::<Rules>(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    keep(&hub, you, |_| Ok(rules)).await
}

/// The same for a few rules only. What somebody else changed meanwhile stays.
pub async fn change_part(State(hub): State<Arc<Hub>>, ConnectInfo(peer): Peer, request: Request) -> Response {
    let you = address::client(peer.ip(), request.headers(), &hub.options().trusted_proxies);
    let body = match settings::body(&hub, request, 64 << 10).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(settings::Part { was, now }) = serde_json::from_slice(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    let nonsense = |_| NotSaved::Mistake("Those settings make no sense.".into());
    keep(&hub, you, move |rules| serde_json::from_value(settings::with(rules, &was, now)?).map_err(nonsense)).await
}

async fn keep(
    hub: &Arc<Hub>,
    you: IpAddr,
    make: impl FnOnce(&Rules) -> Result<Rules, NotSaved> + Send + 'static,
) -> Response {
    let change = move |hub: &Arc<Hub>| {
        hub.door.change_by(|rules| {
            let mut new = make(rules)?;
            // Nobody shuts out their own family by mistake.
            if !is_near(you) && !new.always.contains(&home(you)) && hub.door.is_abroad(&new, you) {
                new.always.push(home(you));
            }
            new.check().map_err(NotSaved::Mistake)?;
            Ok(new)
        })?;
        hub.close_door();
        Ok(())
    };
    let done = settings::aside(hub, change).await;
    settings::answer(done).unwrap_or_else(|()| Json(describe(hub, you)).into_response())
}

/// The file `tools/countries.py` makes.
pub async fn take_countries(State(hub): State<Arc<Hub>>, ConnectInfo(peer): Peer, request: Request) -> Response {
    let you = address::client(peer.ip(), request.headers(), &hub.options().trusted_proxies);
    let body = match settings::body(&hub, request, countries::MOST_BYTES).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let busy = hub.clone();
    match tokio::task::spawn_blocking(move || busy.door.change_lands(&body)).await {
        Ok(Ok(Ok(()))) => {
            hub.close_door();
            Json(describe(&hub, you)).into_response()
        }
        Ok(Ok(Err(why))) => (StatusCode::UNPROCESSABLE_ENTITY, sentence(&why)).into_response(),
        failed => {
            tracing::error!("cannot keep the list of countries: {failed:?}");
            (StatusCode::INTERNAL_SERVER_ERROR, "The server could not write it to its disk.").into_response()
        }
    }
}

fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or(String::new(), |first| format!("{}{}.", first.to_uppercase(), letters.as_str()))
}

/// What the settings page is told.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "DoorAnswer"))]
pub struct Answer {
    rules: Rules,
    list: Option<Listed>,
    you: You,
    now_ms: u64,
}

/// The list of countries that is in use.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "DoorCountries"))]
struct Listed {
    /// Written like 20260131.
    day: u32,
    entries: usize,
    codes: BTreeSet<String>,
}

/// Where whoever asks comes from.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "DoorYou"))]
struct You {
    network: IpAddr,
    /// On this computer or in a network at home, so no country rule is about them.
    near: bool,
    country: Option<String>,
}

fn describe(hub: &Hub, you: IpAddr) -> Answer {
    let (door, lands) = (&hub.door, hub.door.lands());
    let list = lands.as_ref().map(|l| Listed { day: l.day, entries: l.entries(), codes: l.all() });
    let country = lands.and_then(|l| l.of(you));
    Answer { rules: door.rules(), list, you: You { network: home(you), near: is_near(you), country }, now_ms: now_ms() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::others_go_on;

    fn ip(s: &str) -> IpAddr {
        s.parse().expect("address")
    }

    fn door(dir: &Path) -> Door {
        let door = Door::open(dir).expect("opens");
        let list = countries::pack(
            20260131,
            &[(0xCB00_7100, "NZ"), (0xCB00_7200, "")],
            &[(0x2001_0DB8 << 32, "FR"), (0x2001_0DB9 << 32, "")],
        );
        door.change_lands(&list).expect("written").expect("reads");
        door
    }

    #[test]
    fn countries_are_kept_out_or_the_only_ones_let_in() {
        let dir = tempfile::tempdir().expect("a folder");
        let door = door(dir.path());
        let (nz, fr, unknown) = (ip("203.0.113.5"), ip("2001:db8:1::"), ip("198.51.100.1"));
        let out = || [nz, fr, unknown].map(|ip| door.shuts_out(ip));
        assert_eq!(out(), [false; 3], "off by default");
        let rules = |which, codes: &[&str]| Rules {
            which,
            countries: codes.iter().map(|c| (*c).to_owned()).collect(),
            ..Rules::default()
        };
        door.change(rules(Which::Except, &["NZ"])).expect("kept");
        assert_eq!(out(), [true, false, false]);
        door.change(rules(Which::Only, &["NZ"])).expect("kept");
        assert_eq!(out(), [false, true, true]);
        // Never whoever is at home, wherever the list says that is.
        for home in ["127.0.0.1", "192.168.1.7", "10.0.0.1", "fd00::", "::"] {
            assert!(!door.shuts_out(ip(home)), "{home}");
        }
        door.owner_came_from(ip("2001:db8:1:5::"), Instant::now());
        assert_eq!(out(), [false, false, true], "the owner's family is let in");
        door.change(Rules { always: vec![unknown], ..rules(Which::Only, &["NZ"]) }).expect("kept");
        assert_eq!(out(), [false; 3]);
        let again = Door::open(dir.path()).expect("opens");
        assert!(again.rules() == door.rules() && again.shuts_out(fr) && !again.shuts_out(nz));
        // Without a list nobody can be told apart, so everyone comes in.
        fs::write(dir.path().join("countries.bin"), "damaged").expect("written");
        assert!(!Door::open(dir.path()).expect("opens").shuts_out(fr));
    }

    #[test]
    fn whoever_comes_in_does_not_wait_for_the_disk() {
        let dir = tempfile::tempdir().expect("a folder");
        let door = Arc::new(Door::open(dir.path()).expect("opens"));
        let nz = ip("203.0.113.5");
        let comes = || {
            let door = door.clone();
            move || drop(door.enter(nz, true, Instant::now()))
        };
        let list = countries::pack(20260131, &[(0xCB00_7100, "NZ"), (0xCB00_7200, "")], &[]);
        others_go_on(comes(), || door.change_lands(&list)).expect("written").expect("reads");
        let rules = Rules { which: Which::Except, countries: ["NZ".to_owned()].into(), ..Rules::default() };
        others_go_on(comes(), || door.change(rules.clone())).expect("kept");
        assert!(door.shuts_out(nz));
        others_go_on(comes(), || door.change_by(|r| Ok(Rules { idle_s: 0, ..r.clone() }))).expect("kept");
        // What can't be written down doesn't count.
        fs::create_dir(dir.path().join("door.json.new")).expect("something in the way");
        assert!(door.change(Rules::default()).is_err() && door.change_by(|_| Ok(Rules::default())).is_err());
        assert!(door.shuts_out(nz) && door.rules() == rules);
    }

    #[test]
    fn rules_have_limits_and_old_files_keep_working() {
        let check = |rules: Rules| rules.clone().check();
        assert!(check(Rules::default()).is_ok());
        assert!(check(Rules { listen_s: 60, ..Rules::default() }).is_err());
        assert!(check(Rules { idle_s: DAY + 1, ..Rules::default() }).is_err());
        assert!(check(Rules { pause_s: 0, ..Rules::default() }).is_err());
        assert!(check(Rules { which: Which::Only, ..Rules::default() }).is_err(), "nobody could come in");
        assert!(check(Rules { countries: ["<b>".to_owned()].into(), ..Rules::default() }).is_err());
        assert!(
            check(Rules { always: (0..21).map(|n| IpAddr::from([1, 1, 1, n])).collect(), ..Rules::default() }).is_err()
        );
        assert_eq!(serde_json::from_str::<Rules>("{}").expect("reads"), Rules::default());
        assert!(Rules::default().robots && Rules::default().listen_s == 0 && Rules::default().idle_s == 0);
    }

    #[test]
    fn words_fit_into_a_goodbye() {
        for no in [No::Country, No::NoPage, No::Pause(Duration::from_secs(86_400))] {
            assert!(no.words().len() <= 123, "{}", no.words());
        }
        assert_eq!(
            time_is_up(Duration::from_secs(61)),
            "Your time here is up for now. You can come back in 2 minutes."
        );
        assert!(time_is_up(Duration::ZERO).ends_with("1 minute."));
    }
}
