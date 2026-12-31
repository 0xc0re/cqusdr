//! Networks the owner doesn't want here any more.

use crate::{address::home, auth::secret, files, lock};
use anyhow::{Context, bail};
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
    /// Held until a change is written down, so that whoever comes in doesn't wait for the disk.
    changing: Mutex<()>,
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
        Ok(Self { networks: Mutex::new(networks), changing: Mutex::default(), dir: dir.into(), salt: secret()? })
    }

    pub fn has(&self, ip: IpAddr, now_ms: u64) -> bool {
        self.by_helper(ip, now_ms).is_some()
    }

    /// Why this address is kept out, if it is: whether a helper did it.
    pub fn by_helper(&self, ip: IpAddr, now_ms: u64) -> Option<bool> {
        let networks = lock(&self.networks);
        let block = networks.get(&home(ip)).filter(|b| b.until_ms.is_none_or(|until| now_ms < until))?;
        Some(block.by.is_some())
    }

    /// Everything one home may use. Takes effect even when it can't be written
    /// down, and then says so.
    pub fn block(&self, ip: IpAddr, block: Block, now_ms: u64) -> anyhow::Result<()> {
        let mut full = false;
        self.change(now_ms, |all| {
            full = all.len() >= MOST && !all.contains_key(&home(ip));
            if !full {
                all.insert(home(ip), block);
            }
        })?;
        if full {
            bail!("{MOST} networks are blocked already, and there is no room for more");
        }
        Ok(())
    }

    /// Called now and then: a block that is over doesn't stay on the disk either.
    pub fn tidy(&self, now_ms: u64) {
        let over = lock(&self.networks).values().any(|b| b.until_ms.is_some_and(|until| now_ms >= until));
        if over && let Err(e) = self.change(now_ms, |_| {}) {
            tracing::warn!("cannot write which networks are blocked: {e:#}");
        }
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

    /// Take back what a helper did, and say whom that let in. Nobody when there is no such
    /// block, or the owner made it.
    /// It counts even when it can't be written down, which the second part says.
    pub fn allow_by_id(&self, id: &str, now_ms: u64) -> Option<(IpAddr, anyhow::Result<()>)> {
        let (network, _) = self.list(now_ms).into_iter().find(|(n, b)| b.by.is_some() && self.id(*n) == id)?;
        Some((network, self.allow(network, now_ms)))
    }

    pub fn list(&self, now_ms: u64) -> Vec<(IpAddr, Block)> {
        let current = |b: &Block| b.until_ms.is_none_or(|until| now_ms < until);
        let mut all: Vec<_> =
            lock(&self.networks).iter().filter(|(_, b)| current(b)).map(|(n, b)| (*n, b.clone())).collect();
        all.sort_by_key(|(network, _)| *network);
        all
    }

    fn change(&self, now_ms: u64, change: impl FnOnce(&mut HashMap<IpAddr, Block>)) -> anyhow::Result<()> {
        let _one = lock(&self.changing);
        let text = {
            let mut all = lock(&self.networks);
            all.retain(|_, b| b.until_ms.is_none_or(|until| now_ms < until));
            change(&mut all);
            serde_json::to_vec_pretty(&*all)?
        };
        files::replace(&self.dir, FILE, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::others_go_on;
    use std::sync::Arc;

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
    fn one_more_than_fit_is_no_silent_success_and_what_is_over_goes() {
        let dir = tempfile::tempdir().expect("a folder");
        let ip = |n: u32| IpAddr::from(std::net::Ipv4Addr::from(0x0A00_0000 + n));
        let block = |until_ms| Block { until_ms, by: None };
        let all: HashMap<IpAddr, Block> = (0..MOST as u32).map(|n| (ip(n), block(Some(1000)))).collect();
        fs::write(dir.path().join(FILE), serde_json::to_vec(&all).expect("written")).expect("written");
        let blocked = Blocked::open(dir.path()).expect("opens");
        assert!(blocked.block(ip(9999), block(None), 0).is_err() && !blocked.has(ip(9999), 0));
        assert!(blocked.block(ip(1), block(None), 0).is_ok(), "one that is there can be changed");
        blocked.tidy(1000);
        assert_eq!(lock(&blocked.networks).len(), 1);
        assert_eq!(lock(&Blocked::open(dir.path()).expect("opens").networks).len(), 1);
    }

    #[test]
    fn a_block_counts_before_it_is_written_and_even_if_it_can_not_be() {
        let dir = tempfile::tempdir().expect("a folder");
        let blocked = Arc::new(Blocked::open(dir.path()).expect("opens"));
        let ip = |n: u8| IpAddr::from([10, 0, 0, n]);
        let block = || Block { until_ms: None, by: None };
        let all = blocked.clone();
        others_go_on(move || assert!(all.has(ip(1), 0)), || blocked.block(ip(1), block(), 0)).expect("kept");
        fs::create_dir(dir.path().join("blocked.json.new")).expect("something in the way");
        assert!(blocked.block(ip(2), block(), 0).is_err() && blocked.has(ip(2), 0));
    }

    #[test]
    fn helpers_take_back_only_what_helpers_did() {
        let dir = tempfile::tempdir().expect("a folder");
        // As versions from before there were helpers wrote it.
        fs::write(dir.path().join(FILE), r#"{"10.0.0.1": {"until_ms": null}}"#).expect("written");
        let blocked = Blocked::open(dir.path()).expect("opens");
        let ip = |s: &str| s.parse::<IpAddr>().expect("address");
        blocked.block(ip("10.0.0.2"), Block { until_ms: None, by: Some("Ann".into()) }, 0).expect("kept");
        assert!(blocked.allow_by_id(&blocked.id(ip("10.0.0.1")), 0).is_none(), "the owner did that");
        assert_eq!([1, 2, 3].map(|n| blocked.by_helper([10, 0, 0, n].into(), 0)), [Some(false), Some(true), None]);
        assert!(blocked.allow_by_id("made up", 0).is_none());
        let (whom, kept) = blocked.allow_by_id(&blocked.id(ip("10.0.0.2")), 0).expect("a helper did that");
        assert!(whom == ip("10.0.0.2") && kept.is_ok());
        assert_eq!(blocked.list(0).len(), 1);
        assert!(!blocked.id(ip("10.0.0.1")).contains("10.0"));
    }
}
