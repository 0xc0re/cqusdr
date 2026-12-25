//! Networks the owner doesn't want here any more.

use crate::{address::home, auth::secret, files, lock};
use anyhow::Context;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, io::ErrorKind, net::IpAddr, path::Path, path::PathBuf, sync::Mutex};

const FILE: &str = "blocked.json";
const MOST: usize = 5000;

/// When a block ends, in milliseconds since 1970. For good without one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub until_ms: Option<u64>,
    /// The helper who did it. Helpers can only take back what helpers did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

pub struct Blocked {
    networks: Mutex<HashMap<IpAddr, Block>>,
    dir: PathBuf,
    /// Makes names for networks that don't tell their address. New with every start.
    salt: String,
}

impl Blocked {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        let networks = match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).with_context(|| format!("mistake in {}", path.display()))?,
            Err(e) if e.kind() == ErrorKind::NotFound => HashMap::new(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        Ok(Self { networks: Mutex::new(networks), dir: dir.into(), salt: secret()? })
    }

    pub fn has(&self, ip: IpAddr, now_ms: u64) -> bool {
        lock(&self.networks).get(&home(ip)).is_some_and(|b| b.until_ms.is_none_or(|until| now_ms < until))
    }

    /// Everything one home may use. Takes effect even when it can't be written
    /// down, and then says so.
    pub fn block(&self, ip: IpAddr, block: Block, now_ms: u64) -> anyhow::Result<()> {
        self.change(now_ms, |all| {
            if all.len() < MOST {
                all.insert(home(ip), block);
            }
        })
    }

    pub fn allow(&self, ip: IpAddr, now_ms: u64) -> anyhow::Result<()> {
        self.change(now_ms, |all| {
            all.remove(&ip);
        })
    }

    /// A name for a blocked network, for those who may not know its address.
    pub fn id(&self, network: IpAddr) -> String {
        let hash = Sha256::digest(format!("{} {network}", self.salt).as_bytes());
        hash.iter().take(12).map(|b| format!("{b:02x}")).collect()
    }

    /// Take back what a helper did. False when there is no such block, or the owner made it.
    pub fn allow_by_id(&self, id: &str, now_ms: u64) -> anyhow::Result<bool> {
        let network = self.list(now_ms).into_iter().find(|(n, b)| b.by.is_some() && self.id(*n) == id);
        network.map_or(Ok(false), |(n, _)| self.allow(n, now_ms).map(|()| true))
    }

    pub fn list(&self, now_ms: u64) -> Vec<(IpAddr, Block)> {
        let current = |b: &Block| b.until_ms.is_none_or(|until| now_ms < until);
        let mut all: Vec<_> =
            lock(&self.networks).iter().filter(|(_, b)| current(b)).map(|(n, b)| (*n, b.clone())).collect();
        all.sort_by_key(|(network, _)| *network);
        all
    }

    fn change(&self, now_ms: u64, change: impl FnOnce(&mut HashMap<IpAddr, Block>)) -> anyhow::Result<()> {
        let mut all = lock(&self.networks);
        all.retain(|_, b| b.until_ms.is_none_or(|until| now_ms < until));
        change(&mut all);
        files::replace(&self.dir, FILE, &serde_json::to_vec_pretty(&*all)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_home_for_a_time_or_for_good() {
        let dir = tempfile::tempdir().expect("a folder");
        let blocked = Blocked::open(dir.path()).expect("opens");
        let ip = |s: &str| s.parse::<IpAddr>().expect("address");
        blocked.block(ip("10.0.0.1"), Block { until_ms: Some(1000), by: None }, 0).expect("kept");
        blocked.block(ip("2001:db8:1:2::3"), Block { until_ms: None, by: None }, 0).expect("kept");
        assert!(blocked.has(ip("10.0.0.1"), 999) && !blocked.has(ip("10.0.0.1"), 1000));
        assert!(!blocked.has(ip("10.0.0.2"), 0));
        assert!(blocked.has(ip("2001:db8:1:ffff::1"), 5000), "another address of the same home");
        let again = Blocked::open(dir.path()).expect("opens");
        let list = again.list(5000);
        assert_eq!(list.len(), 1);
        again.allow(list[0].0, 5000).expect("kept");
        assert!(!again.has(ip("2001:db8:1:2::3"), 5000));
    }

    #[test]
    fn helpers_take_back_only_what_helpers_did() {
        let dir = tempfile::tempdir().expect("a folder");
        // As versions from before there were helpers wrote it.
        fs::write(dir.path().join(FILE), r#"{"10.0.0.1": {"until_ms": null}}"#).expect("written");
        let blocked = Blocked::open(dir.path()).expect("opens");
        let ip = |s: &str| s.parse::<IpAddr>().expect("address");
        blocked.block(ip("10.0.0.2"), Block { until_ms: None, by: Some("Ann".into()) }, 0).expect("kept");
        assert!(!blocked.allow_by_id(&blocked.id(ip("10.0.0.1")), 0).expect("kept"), "the owner did that");
        assert!(!blocked.allow_by_id("made up", 0).expect("kept"));
        assert!(blocked.allow_by_id(&blocked.id(ip("10.0.0.2")), 0).expect("kept"));
        assert_eq!(blocked.list(0).len(), 1);
        assert!(!blocked.id(ip("10.0.0.1")).contains("10.0"));
    }
}
