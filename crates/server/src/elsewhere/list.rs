//! The places the owner may listen from, in `DIR/elsewhere.toml`. The owner writes them
//! down, on the settings page or by hand while the server is stopped. Only the owner sees
//! them all. If visitors may listen from elsewhere, they can read those that are shared with
//! them, addresses included (see [`super::web`]).
//!
//! Versions before there were KiwiSDRs and https stop at the start if they find such a place in
//! that file. So those are in `DIR/elsewhere-more.toml`, of which such a version knows nothing:
//! it starts, and has all others.

use super::{clean, dial::Address};
use crate::files;
use anyhow::{Context, ensure};
use cq_proto::message::OURS;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::ErrorKind,
    path::Path,
};

pub const FILE: &str = "elsewhere.toml";
/// What older versions can't read.
const MORE: &str = "elsewhere-more.toml";
pub const MOST: usize = 20;
const NOTE: &str = "# Written by the settings page. Stop the server before changing it by hand.\n\n";
const LONGEST_NAME: usize = 40;
const LONGEST_ID: usize = 40;
/// Where an OpenWebRX listens unless its owner chose something else.
const USUAL_PORT: u16 = 8073;
/// And anything at an https address.
const USUAL_SECURE: u16 = 443;
/// What the id of a place begins with that is not from the list. No id there has a colon.
pub const PICKED: &str = "at:";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct List {
    pub places: Vec<Place>,
}

/// What is in [`MORE`].
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct More {
    /// The ids of all places in both files, as the owner has them.
    order: Vec<String>,
    places: Vec<Place>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ElsewherePlace"))]
#[serde(from = "Written")]
pub struct Place {
    /// Small letters, digits and hyphens, given once and kept when the name changes. Never
    /// [`OURS`]. Empty from the page for a new one.
    pub id: String,
    /// What the owner calls it.
    pub name: String,
    pub kind: Kind,
    /// See [`Address`]. Until [`List::check`] it may also be a whole address as a browser
    /// shows it, and a port in there counts more than the one below.
    pub host: String,
    pub port: u16,
    /// Over https.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(test, ts(optional = nullable))]
    pub secure: bool,
}

/// A [`Place`] as the page or a person writes it. What is usual may be left out.
#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ElsewherePlaceWritten"))]
#[serde(deny_unknown_fields)]
pub(super) struct Written {
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    id: String,
    name: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    kind: Kind,
    host: String,
    #[cfg_attr(test, ts(optional = nullable))]
    port: Option<i64>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional = nullable))]
    secure: bool,
}

/// An empty port is the usual one, which goes by the scheme, and that may be part of `host`.
/// What can't be a port becomes 0, which [`Address`] refuses in words for the owner.
impl From<Written> for Place {
    fn from(written: Written) -> Self {
        let Written { id, name, kind, host, port, secure } = written;
        let scheme = pasted(&host).ok().and_then(|p| p.secure).unwrap_or(secure);
        let port = port.map_or(if scheme { USUAL_SECURE } else { USUAL_PORT }, |p| u16::try_from(p).unwrap_or(0));
        Self { id, name, kind, host, port, secure }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ReceiverKind"))]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    OpenWebRx,
    KiwiSdr,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::OpenWebRx => "OpenWebRX",
            Self::KiwiSdr => "KiwiSDR",
        }
    }
}

impl Place {
    /// Where it is, if that may be reached at all. The error is for the owner.
    pub fn address(&self) -> Result<Address, String> {
        Address::new(&self.host, self.port, self.secure)
    }

    /// An id made of what it is and where, so the same one every time and for everybody. The
    /// host has to be as [`Address::host`] writes it.
    pub fn site_id(&self) -> String {
        let kind = match self.kind {
            Kind::OpenWebRx => "openwebrx",
            Kind::KiwiSdr => "kiwisdr",
        };
        let scheme = if self.secure { "https" } else { "http" };
        let hash = Sha256::digest(format!("{kind} {scheme} {} {}", self.host, self.port));
        hash[..8].iter().fold(PICKED.into(), |id, byte| format!("{id}{byte:02x}"))
    }

    /// Whether the first versions that had a list can read it.
    fn is_plain(&self) -> bool {
        self.kind == Kind::OpenWebRx && !self.secure
    }

    /// Whether `id` means this place, by its own id or its site id.
    pub fn is_called(&self, id: &str) -> bool {
        self.id == id || id.starts_with(PICKED) && self.site_id() == id
    }

    /// Picked on the map, and not on the owner's list.
    pub fn is_picked(&self) -> bool {
        self.id.starts_with(PICKED)
    }

    /// Whether it is the same receiver. Its id and its name may be others.
    pub fn is_same_site(&self, other: &Self) -> bool {
        (self.kind, self.secure, &self.host, self.port) == (other.kind, other.secure, &other.host, other.port)
    }
}

impl List {
    /// Empty without a file. Fails if there is a mistake in one.
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let mistake = |file: &str| format!("mistake in {}", dir.join(file).display());
        let mut list: Self = read(dir, FILE)?;
        list.check().with_context(|| mistake(FILE))?;
        let More { order, places } = read(dir, MORE)?;
        let mut more = Self { places };
        more.check().with_context(|| mistake(MORE))?;
        list.join(more);
        list.places.sort_by_key(|place| order.iter().position(|id| *id == place.id).unwrap_or(usize::MAX));
        Ok(list)
    }

    /// Add those of the second file. An older version may have changed the first meanwhile, and
    /// that is no mistake: what it wrote counts, and the list may be longer than [`MOST`] until
    /// the owner changes it.
    fn join(&mut self, more: Self) {
        for mut place in more.places {
            let is_there = |p: &Place| (&p.host, p.port, p.secure) == (&place.host, place.port, place.secure);
            if self.places.iter().any(is_there) {
                tracing::warn!("{} is in {FILE} and in {MORE}, so the second is left out", place.name);
                continue;
            }
            let ids: HashSet<String> = self.places.iter().map(|p| p.id.clone()).collect();
            if ids.contains(&place.id) {
                place.id = new_id(&place.name, &ids);
            }
            self.places.push(place);
        }
    }

    /// Tidy names, give ids to those without, and check everything: no two with the same
    /// id or address, no address that may not be reached. The error is for the owner.
    pub fn check(&mut self) -> anyhow::Result<()> {
        self.check_after(0)
    }

    /// The same for one that comes after a list of so many. That may have been too long, see
    /// [`Self::join`], and then it can be made shorter one by one.
    pub fn check_after(&mut self, before: usize) -> anyhow::Result<()> {
        let too_many = || format!("The list can hold {MOST} receivers at most.");
        ensure!(self.places.len() <= MOST.max(before), too_many());
        let (mut ids, mut sites) = (HashSet::new(), HashMap::new());
        for (n, place) in self.places.iter_mut().enumerate() {
            place.name = clean(&place.name);
            let name = &place.name;
            ensure!(!name.is_empty(), "Receiver {} on the list has no name.", n + 1);
            ensure!(name.chars().count() <= LONGEST_NAME, "{name}: A name has at most {LONGEST_NAME} letters.");
            let address =
                address(&place.host, place.port, place.secure).map_err(|why| anyhow::anyhow!("{name}: {why}"))?;
            (place.host, place.port, place.secure) = (address.host().into(), address.port(), address.is_secure());
            if let Some(other) = sites.insert(address, name.clone()) {
                anyhow::bail!("{other} and {name} have the same address.");
            }
            if !place.id.is_empty() {
                ensure!(is_id(&place.id), "{name}: Its id must be small letters, digits and hyphens, and not {OURS}.");
                ensure!(ids.insert(place.id.clone()), "{name}: Another receiver has the same id, {}.", place.id);
            }
        }
        // Each of the two files has to be good by itself.
        let plain = self.places.iter().filter(|place| place.is_plain()).count();
        ensure!(plain <= MOST && self.places.len() - plain <= MOST, too_many());
        for place in self.places.iter_mut().filter(|p| p.id.is_empty()) {
            place.id = new_id(&place.name, &ids);
            ids.insert(place.id.clone());
        }
        Ok(())
    }

    /// If it fails, what was there before counts.
    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        let (plain, places): (Vec<_>, Vec<_>) = self.places.iter().cloned().partition(Place::is_plain);
        let order = if places.is_empty() { Vec::new() } else { self.places.iter().map(|p| p.id.clone()).collect() };
        let is_empty = places.is_empty();
        let more = format!("{NOTE}{}", toml::to_string(&More { order, places })?);
        let plain = format!("{NOTE}{}", toml::to_string(&Self { places: plain })?);
        let before = fs::read_to_string(dir.join(MORE)).unwrap_or_default();
        let is_other = before != more && !(is_empty && before.is_empty());
        if is_other {
            files::replace(dir, MORE, more.as_bytes())?;
        }
        let done = files::replace(dir, FILE, plain.as_bytes());
        if done.is_err() && is_other {
            let _ = files::replace(dir, MORE, before.as_bytes());
        }
        done
    }

    pub fn by_id(&self, id: &str) -> Option<&Place> {
        self.places.iter().find(|p| p.id == id)
    }
}

/// One of the files. As if it were empty if there is none.
fn read<T: Default + DeserializeOwned>(dir: &Path, file: &str) -> anyhow::Result<T> {
    let path = dir.join(file);
    match fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(|| format!("mistake in {}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn is_id(id: &str) -> bool {
    let plain = id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    plain && (1..=LONGEST_ID).contains(&id.len()) && id != OURS
}

/// An id that is still free, made from a name.
fn new_id(name: &str, taken: &HashSet<String>) -> String {
    let name = name.to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let mut base: String = words.join("-").chars().take(24).collect();
    base.truncate(base.trim_end_matches('-').len());
    if base.is_empty() || base == OURS {
        base = "place".into();
    }
    let mut id = base.clone();
    let mut number = 2;
    while taken.contains(&id) {
        id = format!("{base}-{number}");
        number += 1;
    }
    id
}

/// What the owner typed or pasted. `port` and `secure` count if the text says nothing of them.
fn address(text: &str, port: u16, secure: bool) -> Result<Address, String> {
    let Pasted { host, port: given, secure: scheme } = pasted(text)?;
    Address::new(host, given.unwrap_or(port), scheme.unwrap_or(secure))
}

/// An address as people copy it from their browser, cut into its parts. Nothing is checked yet
/// of the host, and what can't be a port is 0.
pub(super) struct Pasted<'a> {
    pub host: &'a str,
    pub port: Option<u16>,
    pub secure: Option<bool>,
}

pub(super) fn pasted(text: &str) -> Result<Pasted<'_>, String> {
    let text = text.trim();
    let (secure, rest) = match text.split_once("://") {
        None => (None, text),
        Some((scheme, rest)) if ["http", "ws"].iter().any(|s| scheme.eq_ignore_ascii_case(s)) => (Some(false), rest),
        Some((scheme, rest)) if ["https", "wss"].iter().any(|s| scheme.eq_ignore_ascii_case(s)) => (Some(true), rest),
        Some(_) => return Err("The address must begin with http:// or https://, or with the name itself.".into()),
    };
    let site = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if site.contains('@') {
        return Err("Leave out what stands before the @. Receivers that need a sign-in can't be used.".into());
    }
    // An IPv6 address is full of colons, so its port only comes after brackets.
    let (host, given) = match site.rsplit_once(':') {
        Some((host, given)) if !host.contains(':') || host.ends_with(']') => (host, given),
        _ => (site, ""),
    };
    let port = match given {
        "" => None,
        digits if digits.bytes().all(|b| b.is_ascii_digit()) => Some(digits.parse().unwrap_or(0)),
        _ => return Err("After the colon comes the port, which is a number.".into()),
    };
    Ok(Pasted { host, port, secure })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn place(id: &str, name: &str, host: &str) -> Place {
        Place {
            id: id.into(),
            name: name.into(),
            kind: Kind::OpenWebRx,
            host: host.into(),
            port: USUAL_PORT,
            secure: false,
        }
    }

    fn checked(places: Vec<Place>) -> Result<List, String> {
        let mut list = List { places };
        list.check().map_err(|e| format!("{e:#}"))?;
        Ok(list)
    }

    #[test]
    fn a_whole_address_can_be_pasted() {
        for (text, port, host, want) in [
            ("receiver.example", 8073, "receiver.example", 8073),
            ("receiver.example", 8074, "receiver.example", 8074),
            (" http://Receiver.Example:8075/ ", 8073, "receiver.example", 8075),
            ("HTTP://receiver.example./?key=1#freq=7200000,mod=lsb", 8073, "receiver.example", 8073),
            ("ws://receiver.example:80/ws/", 8073, "receiver.example", 80),
            ("receiver.example:8076", 8073, "receiver.example", 8076),
            ("receiver.example:/", 8073, "receiver.example", 8073),
        ] {
            let address = address(text, port, false).expect(text);
            assert_eq!((address.host(), address.port()), (host, want), "{text}");
        }
    }

    #[test]
    fn what_may_not_be_reached_is_refused_in_plain_words() {
        for (text, why) in [
            ("", "Write only the name"),
            ("http://", "Write only the name"),
            ("https://receiver.example:80/", "must be 443"),
            ("http://receiver.example:443/", "must be 80"),
            ("https://192.168.1.5/", "not on the public internet"),
            ("file:///etc/passwd", "must begin with"),
            ("http://http://receiver.example", "Write only the name"),
            ("http://me:secret@receiver.example/", "before the @"),
            ("me@receiver.example", "before the @"),
            ("http:\\\\receiver.example", "a number"),
            ("receiver.example:80x", "a number"),
            ("receiver.example:22", "The port"),
            ("receiver.example:99999", "The port"),
            ("receiver.example:99999999999999999999", "The port"),
            ("localhost:8073", "Write only the name"),
            ("radio.local", "home network"),
            ("http://127.0.0.1:8095/", "not on the public internet"),
            ("192.168.1.5", "not on the public internet"),
            ("[::1]:8073", "not on the public internet"),
            ("::1", "not on the public internet"),
            ("http://[::ffff:10.0.0.1]/", "not on the public internet"),
            ("proxy.kiwisdr.com", "relay"),
            ("http://Some.Proxy.KiwiSDR.com.:8073", "relay"),
            ("some.proxy2.kiwisdr.com", "relay"),
        ] {
            let said = address(text, USUAL_PORT, false).expect_err(text);
            assert!(said.contains(why), "{text:?}: {said}");
        }
        assert!(address("notproxy.kiwisdr.com", USUAL_PORT, false).is_ok(), "only the relays themselves");
    }

    #[test]
    fn ids_are_given_once_and_stay() {
        let list = checked(vec![
            place("", "  Salt\tLake ", "a.example"),
            place("", "Salt Lake!", "b.example"),
            place("", "Ours", "c.example"),
            place("", "\u{5c71}", "d.example"),
            place("salt-lake", "Another", "e.example"),
        ]);
        let mut list = list.expect("good");
        let ids = |l: &List| l.places.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&list), ["salt-lake-2", "salt-lake-3", "place", "place-2", "salt-lake"]);
        assert_eq!(list.places[0].name, "Salt Lake");
        let before = ids(&list);
        list.places[0].name = "Provo".into();
        list.places.swap(1, 3);
        list.places.swap(1, 3);
        list.check().expect("still good");
        assert_eq!(ids(&list), before);
        assert_eq!(list.by_id("salt-lake-2").map(|p| &*p.name), Some("Provo"));
        assert!(list.places.iter().all(|p| is_id(&p.id)));
    }

    #[test]
    fn mistakes_name_the_receiver() {
        let good = || place("hill", "Hill", "a.example");
        for (places, why) in [
            (vec![good(), place("", " \u{202e} ", "b.example")], "Receiver 2 on the list has no name."),
            (vec![place("", &"x".repeat(41), "b.example")], "at most 40 letters"),
            (vec![place("", "Lake", "10.0.0.1")], "Lake: That address is not on the public internet."),
            (vec![good(), place("", "Lake", "http://A.example.:8073/")], "Hill and Lake have the same address."),
            (vec![good(), place("hill", "Lake", "b.example")], "Lake: Another receiver has the same id"),
            (vec![place("ours", "Lake", "b.example")], "Lake: Its id"),
            (vec![place("../x", "Lake", "b.example")], "Lake: Its id"),
            (vec![place(&"x".repeat(41), "Lake", "b.example")], "Lake: Its id"),
        ] {
            let said = checked(places).expect_err(why);
            assert!(said.contains(why), "{said}");
        }
        let many = |n: usize| (0..n).map(|n| place("", "Hill", &format!("r{n}.example"))).collect::<Vec<_>>();
        assert!(checked(many(MOST)).is_ok());
        assert!(checked(many(MOST + 1)).expect_err("too many").contains("20 receivers at most"));
    }

    #[test]
    fn it_is_the_same_after_a_restart_and_only_ours_to_read() {
        let dir = tempfile::tempdir().expect("a folder");
        assert_eq!(List::open(dir.path()).expect("no file"), List::default());
        for places in [vec![place("", "Hill \"7\"", "a.example"), place("", "Lake", "b.example:80")], vec![]] {
            let list = checked(places).expect("good");
            list.save(dir.path()).expect("written");
            assert_eq!(List::open(dir.path()).expect("reads"), list);
        }
        let about = fs::metadata(dir.path().join(FILE)).expect("there");
        assert_eq!(about.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn an_empty_port_goes_by_the_scheme() {
        for (written, port, secure) in [
            (r#"{"name":"Hill","host":"receiver.example"}"#, 8073, false),
            (r#"{"name":"Hill","host":"http://receiver.example/","port":null}"#, 8073, false),
            (r#"{"name":"Hill","host":" HTTPS://Receiver.Example/?x#y ","port":null}"#, 443, true),
            (r#"{"name":"Hill","host":"wss://receiver.example/ws/"}"#, 443, true),
            (r#"{"name":"Hill","host":"receiver.example","secure":true}"#, 443, true),
            // What is pasted counts more than the field beside it, also for the port.
            (r#"{"name":"Hill","host":"http://receiver.example","secure":true}"#, 8073, false),
            (r#"{"name":"Hill","host":"https://receiver.example:8073/","port":443}"#, 8073, true),
            (r#"{"name":"Hill","host":"https://receiver.example/","port":8443}"#, 8443, true),
        ] {
            let list = checked(vec![serde_json::from_str(written).expect(written)]).expect(written);
            let place = &list.places[0];
            assert_eq!((&*place.host, place.port, place.secure), ("receiver.example", port, secure), "{written}");
        }
    }

    #[test]
    fn it_can_be_written_by_hand() {
        let dir = tempfile::tempdir().expect("a folder");
        let text = "[[places]]\nname = \"Hill\"\nhost = \"http://receiver.example/\"\n";
        fs::write(dir.path().join(FILE), text).expect("written");
        let list = List::open(dir.path()).expect("reads");
        assert_eq!(list.places, [place("hill", "Hill", "receiver.example")]);
    }

    #[test]
    fn a_broken_file_is_named_with_what_is_wrong() {
        let dir = tempfile::tempdir().expect("a folder");
        for (text, why) in [
            ("[[places", "line 1"),
            ("surprise = 1", "surprise"),
            ("[[places]]\nname = \"Hill\"", "host"),
            ("[[places]]\nname = \"Hill\"\nhost = \"a.example\"\nkind = \"other\"", "other"),
            ("[[places]]\nname = \"Hill\"\nhost = \"a.example\"\nport = 99999", "Hill: The port must be"),
            ("[[places]]\nname = \"Hill\"\nhost = \"127.0.0.1\"", "Hill: That address is not on the public"),
        ] {
            fs::write(dir.path().join(FILE), text).expect("written");
            let said = format!("{:#}", List::open(dir.path()).expect_err(text));
            assert!(said.contains("mistake in ") && said.contains(FILE) && said.contains(why), "{said}");
        }
        fs::write(dir.path().join(FILE), b"\xff\xfe").expect("written");
        let said = format!("{:#}", List::open(dir.path()).expect_err("no text"));
        assert!(said.contains("cannot read ") && said.contains(FILE), "{said}");
    }

    #[test]
    fn a_site_is_what_and_where_it_is_whatever_it_is_called() {
        let one = place("hill", "Hill", "receiver.example");
        // By the first 16 digits of `printf 'openwebrx http receiver.example 8073' | sha256sum`.
        assert_eq!(one.site_id(), "at:4a1d3fcbf9ec60d5");
        let renamed = Place { id: one.site_id(), name: "Lake".into(), ..one.clone() };
        assert!(one.is_same_site(&renamed) && renamed.site_id() == one.site_id());
        for other in [
            Place { kind: Kind::KiwiSdr, ..one.clone() },
            Place { secure: true, ..one.clone() },
            Place { host: "a.receiver.example".into(), ..one.clone() },
            Place { port: 8074, ..one.clone() },
        ] {
            assert!(!one.is_same_site(&other) && one.site_id() != other.site_id(), "{other:?}");
        }
        assert!(renamed.is_picked() && !one.is_picked());
        assert!(one.is_called("hill") && one.is_called(&one.site_id()) && renamed.is_called(&one.site_id()));
        assert!(!renamed.is_called("hill") && !one.is_called("") && !one.is_called("at:") && !one.is_called("Hill"));
        assert!(!is_id(&one.site_id()), "nobody can write one on the list");
    }

    #[test]
    fn both_kinds_and_https_are_kept_and_what_is_usual_is_left_out() {
        let dir = tempfile::tempdir().expect("a folder");
        let kiwi = Place { kind: Kind::KiwiSdr, ..place("", "Pond", "pond.receiver.example") };
        let secure = Place { secure: true, port: 443, ..place("", "Hill", "hill.receiver.example") };
        let list = checked(vec![kiwi, secure]).expect("good");
        list.save(dir.path()).expect("written");
        assert_eq!(List::open(dir.path()).expect("reads"), list);
        let text = fs::read_to_string(dir.path().join(MORE)).expect("there");
        assert!(text.contains("kind = \"kiwisdr\"") && text.matches("secure").count() == 1, "{text}");
        // What is pasted counts more than the field beside it.
        let http = Place { secure: true, ..place("", "Hill", "http://hill.receiver.example:80/") };
        assert!(!checked(vec![http]).expect("good").places[0].secure);
    }

    /// As it was in the first version that had a list.
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct OldList {
        places: Vec<OldPlace>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct OldPlace {
        id: String,
        name: String,
        kind: OldKind,
        host: String,
        port: u16,
    }

    #[derive(Debug, Deserialize)]
    enum OldKind {
        #[serde(rename = "openwebrx")]
        OpenWebRx,
    }

    #[test]
    fn an_older_version_can_read_the_rest_and_change_it() {
        let dir = tempfile::tempdir().expect("a folder");
        let kiwi = |name: &str, host: &str| Place { kind: Kind::KiwiSdr, ..place("", name, host) };
        let secure = Place { secure: true, port: 443, ..place("", "Lake", "lake.example") };
        let list = vec![kiwi("Pond", "pond.example"), place("", "Hill", "hill.example"), secure];
        let list = checked([list, vec![kiwi("Moor", "moor.example")]].concat()).expect("good");
        list.save(dir.path()).expect("written");
        assert_eq!(List::open(dir.path()).expect("reads"), list, "in the order of the owner");
        let old = || fs::read_to_string(dir.path().join(FILE)).expect("there");
        let read: OldList = toml::from_str(&old()).expect("an older version starts");
        assert_eq!(read.places.iter().map(|p| &*p.name).collect::<Vec<_>>(), ["Hill"]);

        // It took one of the ids and one of the addresses, and filled the list.
        let theirs = (0..MOST - 2).map(|n| place("", "Far", &format!("r{n}.example")));
        let theirs = theirs.chain([place("pond", "Other", "other.example"), place("", "Moor", "moor.example")]);
        let theirs = toml::to_string(&checked(theirs.collect()).expect("good")).expect("text");
        fs::write(dir.path().join(FILE), theirs).expect("written");
        let mut both = List::open(dir.path()).expect("starts");
        let id = |host: &str| both.places.iter().find(|p| p.host == host).map(|p| (&*p.id, p.kind));
        assert_eq!(id("other.example"), Some(("pond", Kind::OpenWebRx)));
        assert_eq!(id("pond.example"), Some(("pond-2", Kind::KiwiSdr)));
        assert_eq!(id("moor.example"), Some(("moor", Kind::OpenWebRx)));
        assert_eq!(both.places.len(), MOST + 2);

        // It can be made shorter one by one, and not longer.
        let more = List { places: [both.places.clone(), vec![kiwi("Fen", "fen.example")]].concat() };
        assert!(more.clone().check_after(both.places.len()).is_err());
        let mut less = both.clone();
        less.places.pop();
        less.check_after(both.places.len()).expect("shorter");
        less.save(dir.path()).expect("written");
        assert_eq!(List::open(dir.path()).expect("reads"), less);

        // Without such places there is no other file, or nothing in it.
        both.places.retain(Place::is_plain);
        both.save(dir.path()).expect("written");
        assert_eq!(List::open(dir.path()).expect("reads"), both);
        fs::write(dir.path().join(MORE), "places = 5").expect("written");
        assert!(format!("{:#}", List::open(dir.path()).expect_err("a mistake")).contains(MORE));
        let dir = tempfile::tempdir().expect("a folder");
        both.save(dir.path()).expect("written");
        assert!(!dir.path().join(MORE).exists());
    }

    #[test]
    fn what_could_not_be_kept_is_as_before() {
        let dir = tempfile::tempdir().expect("a folder");
        let kiwi = Place { kind: Kind::KiwiSdr, ..place("", "Pond", "pond.example") };
        let before = checked(vec![kiwi, place("", "Hill", "hill.example")]).expect("good");
        before.save(dir.path()).expect("written");
        // Not even root can write a file where a folder stands.
        fs::create_dir(dir.path().join(format!("{FILE}.new"))).expect("a folder");
        assert!(List::default().save(dir.path()).is_err());
        assert_eq!(List::open(dir.path()).expect("reads"), before);
    }
}
