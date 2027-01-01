//! Addresses that this station never connects to, because their owners asked, in
//! `DIR/elsewhere-never.toml`. The owner's page has them at `/api/elsewhere/never`: `GET` and
//! `PUT` both give `{"revision", "hosts"}`, and `PUT` takes the same. What it means is as at
//! [`super::web`]. Adding a host also ends the visits there that go on, and
//! [`super::registry`] refuses new ones.

use super::{Claim, Found, Refusal, clean, dial::Address, list::pasted};
use crate::{
    files,
    hub::{Hub, NotSaved, now_ms},
    lock, settings,
};
use anyhow::{Context, ensure};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    net::IpAddr,
    path::Path,
    sync::{Arc, Mutex},
};

pub const FILE: &str = "elsewhere-never.toml";
pub const MOST: usize = 200;
const NOTE: &str = "# Written by the settings page. Stop the server before changing it by hand.\n\n";
/// More than a full list of the longest names needs.
const LARGEST: usize = 64 * 1024;

pub struct Never {
    kept: Mutex<Kept>,
    /// Held while a new list is written to the disk, and `kept` never is.
    changing: Mutex<()>,
}

/// As the page has it.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ElsewhereNever"))]
#[serde(deny_unknown_fields)]
pub(crate) struct Kept {
    revision: u64,
    hosts: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Written {
    hosts: Vec<String>,
}

impl Never {
    /// Empty without a file. Fails if there is a mistake in it: to forget whom not to use
    /// would be worse.
    pub fn open(data: &Path) -> anyhow::Result<Self> {
        let hosts = read(data)?;
        // Never a revision that a page still has from before a restart.
        Ok(Self { kept: Mutex::new(Kept { revision: now_ms(), hosts }), changing: Mutex::default() })
    }

    /// Whether this host is on it, or one that this is below.
    pub fn has(&self, host: &str) -> bool {
        let is_in =
            |never: &String| host.strip_suffix(never.as_str()).is_some_and(|h| h.is_empty() || h.ends_with('.'));
        lock(&self.kept).hosts.iter().any(is_in)
    }

    /// Whether this name is on it, or one of the addresses that it leads to.
    pub fn has_any(&self, name: &str, addresses: &[IpAddr]) -> bool {
        self.has(name) || addresses.iter().any(|ip| self.has(&ip.to_string()))
    }

    /// For a connection to this name that takes no place anywhere.
    pub fn claim(self: &Arc<Self>, name: &str) -> Claim {
        let (never, name) = (self.clone(), name.to_string());
        Box::new(move |found: Vec<Found>| {
            let addresses: Vec<IpAddr> = found.iter().map(|found| found.ip).collect();
            if never.has_any(&name, &addresses) { Err(Refusal::Never) } else { Ok(()) }
        })
    }

    /// Goes up with every change.
    pub fn revision(&self) -> u64 {
        lock(&self.kept).revision
    }

    /// As if the owner had just written down these.
    #[cfg(test)]
    pub fn set(&self, data: &Path, hosts: &[&str]) {
        let new = Kept { revision: self.revision(), hosts: hosts.iter().map(|h| h.to_string()).collect() };
        self.change(data, &new).map(drop).expect("kept");
    }

    fn change(&self, data: &Path, new: &Kept) -> Result<Kept, NotSaved> {
        let hosts = checked(&new.hosts).map_err(|e| NotSaved::Mistake(format!("{e:#}")))?;
        let _changing = lock(&self.changing);
        if self.revision() != new.revision {
            return Err(NotSaved::Outdated);
        }
        let written = Written { hosts };
        write(data, &written).map_err(|e| {
            tracing::error!("cannot keep which receivers elsewhere are never used: {e:#}");
            NotSaved::Failed
        })?;
        let kept = Kept { revision: new.revision + 1, hosts: written.hosts };
        *lock(&self.kept) = kept.clone();
        Ok(kept)
    }
}

fn read(data: &Path) -> anyhow::Result<Vec<String>> {
    let path = data.join(FILE);
    let mistake = || format!("mistake in {}", path.display());
    let written: Written = match fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(mistake)?,
        Err(e) if e.kind() == ErrorKind::NotFound => Written::default(),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    checked(&written.hosts).with_context(mistake)
}

fn write(data: &Path, written: &Written) -> anyhow::Result<()> {
    files::replace(data, FILE, format!("{NOTE}{}", toml::to_string(written)?).as_bytes())
}

/// The hosts on a list that may be from a newer version, which wrote more than this one knows.
fn read_newer(data: &Path) -> anyhow::Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Known {
        hosts: Vec<String>,
    }
    read(data).or_else(|why| {
        let known = fs::read_to_string(data.join(FILE)).ok().and_then(|text| toml::from_str::<Known>(&text).ok());
        checked(&known.ok_or(why)?.hosts).with_context(|| format!("mistake in {}", data.join(FILE).display()))
    })
}

/// Add the hosts in `from` to those in `to`, two data folders that no server uses now.
pub fn join(from: &Path, to: &Path) -> anyhow::Result<()> {
    let (more, there) = (read_newer(from)?, read(to)?);
    let hosts = checked(&[&there[..], &more].concat()).with_context(|| format!("joining two lists in {FILE}"))?;
    if hosts != there { write(to, &Written { hosts }) } else { Ok(()) }
}

/// Each once, as [`Address::host`] writes it. A whole address is cut to its host.
fn checked(hosts: &[String]) -> anyhow::Result<Vec<String>> {
    ensure!(hosts.len() <= MOST, "The list can hold {MOST} addresses at most.");
    let mut all = Vec::new();
    for host in hosts {
        let address = pasted(host).and_then(|p| Address::new(p.host, 1024, false));
        let address = address.map_err(|why| anyhow::anyhow!("{}: {why}", clean(host)))?;
        if !all.iter().any(|there| there == address.host()) {
            all.push(address.host().to_string());
        }
    }
    Ok(all)
}

pub async fn show(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match settings::owner(&hub, &headers) {
        Ok(()) => Json(lock(&hub.elsewhere.never.kept).clone()).into_response(),
        Err(no) => no.into_response(),
    }
}

pub async fn change(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let body = match settings::body(&hub, request, LARGEST).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    let Ok(new) = serde_json::from_slice::<Kept>(&body) else {
        return (StatusCode::BAD_REQUEST, "Those settings make no sense.").into_response();
    };
    let done = settings::aside(&hub, move |hub| {
        let kept = hub.elsewhere.never.change(&hub.data, &new)?;
        if let Some(registry) = hub.elsewhere.registry() {
            registry.leave_those_never_used();
        }
        Ok(kept)
    });
    let done = done.await;
    settings::answer(done).unwrap_or_else(|kept| Json(kept).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn hosts(never: &Never, revision: u64, hosts: &[&str]) -> Kept {
        assert_eq!(never.revision(), revision);
        Kept { revision, hosts: hosts.iter().map(|h| h.to_string()).collect() }
    }

    #[test]
    fn a_host_counts_with_all_names_below_it() {
        let dir = tempfile::tempdir().expect("a folder");
        let never = Never::open(dir.path()).expect("no file");
        assert!(!never.has("receiver.example"));
        let pasted = ["https://Receiver.Example.:8073/?x#y", "receiver.example", "223.255.255.255:80"];
        let new = hosts(&never, never.revision(), &pasted);
        let kept = never.change(dir.path(), &new).expect("kept");
        assert_eq!(kept.hosts, ["receiver.example", "223.255.255.255"]);
        assert!(kept.revision > new.revision && never.revision() == kept.revision);
        for (host, is_in) in [
            ("receiver.example", true),
            ("a.b.receiver.example", true),
            ("notreceiver.example", false),
            ("example", false),
            ("223.255.255.255", true),
            ("223.255.255.25", false),
        ] {
            assert_eq!(never.has(host), is_in, "{host}");
        }
        let again = Never::open(dir.path()).expect("reads");
        assert!(again.has("a.receiver.example") && again.has("223.255.255.255"), "also after a restart");
        let about = fs::metadata(dir.path().join(FILE)).expect("there");
        assert_eq!(about.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn what_cannot_be_kept_changes_nothing() {
        let dir = tempfile::tempdir().expect("a folder");
        let never = Never::open(dir.path()).expect("no file");
        let now = never.revision();
        never.change(dir.path(), &hosts(&never, now, &["receiver.example"])).map(drop).expect("kept");
        let old = Kept { revision: now, hosts: Vec::new() };
        assert!(matches!(never.change(dir.path(), &old), Err(NotSaved::Outdated)));
        for bad in ["", "localhost", "192.168.1.5", "file://x", "a b", &"x".repeat(5000)] {
            let new = hosts(&never, now + 1, &[bad]);
            assert!(matches!(never.change(dir.path(), &new), Err(NotSaved::Mistake(_))), "{bad}");
        }
        let many: Vec<String> = (0..=MOST).map(|n| format!("r{n}.example")).collect();
        assert!(checked(&many[1..]).is_ok() && checked(&many).is_err());
        assert!(never.has("receiver.example") && never.revision() == now + 1);
    }

    #[test]
    fn two_lists_become_one() {
        let [one, two] = [(); 2].map(|()| tempfile::tempdir().expect("a folder"));
        join(one.path(), two.path()).expect("nothing to do");
        assert!(!two.path().join(FILE).exists());
        fs::write(one.path().join(FILE), "hosts = [\"a.example\", \"b.example\"]").expect("written");
        for _ in 0..2 {
            join(one.path(), two.path()).expect("joined");
            assert_eq!(read(two.path()).expect("reads"), ["a.example", "b.example"]);
        }
        fs::write(two.path().join(FILE), "hosts = [\"c.example\", \"b.example\"]").expect("written");
        join(one.path(), two.path()).expect("joined");
        assert_eq!(read(two.path()).expect("reads"), ["c.example", "b.example", "a.example"]);
        fs::write(one.path().join(FILE), "hosts = [").expect("written");
        assert!(join(one.path(), two.path()).is_err(), "nobody on it is forgotten without a word");
    }

    #[test]
    fn a_damaged_file_stops_the_start_with_its_name() {
        let dir = tempfile::tempdir().expect("a folder");
        for text in ["hosts = [", "hosts = 5", "surprise = 1", "hosts = [\"10.0.0.1\"]"] {
            fs::write(dir.path().join(FILE), text).expect("written");
            let said = format!("{:#}", Never::open(dir.path()).err().expect("a mistake"));
            assert!(said.contains("mistake in ") && said.contains(FILE), "{said}");
        }
    }
}
