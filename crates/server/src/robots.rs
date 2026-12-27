//! Telling the page from programs that only want what is behind it. Everyone who
//! loads the front page gets the same pass for that day, so it says nothing about
//! who they are. Browsers that keep no cookies are known by their network for a
//! day. Whoever has neither is told to load the page, which a browser does by itself.

use crate::{address::home, auth, files, limits::Tries, lock};
use anyhow::{Context, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::ErrorKind,
    net::IpAddr,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

pub const COOKIE: &str = "cqusdr_page";
pub const FILE: &str = "page-key";
const DAY_MS: u64 = 24 * 3600 * 1000;
/// Someone may leave the page open for a long time before the connection breaks.
const DAYS: u64 = 31;
pub const LIFE: Duration = Duration::from_secs(DAYS * 24 * 3600);
const REMEMBERED: Duration = Duration::from_secs(24 * 3600);
const MOST_HOMES: usize = 20_000;
/// A page never talks nonsense and loads again at most once a minute. Whoever is
/// turned away this often in this time isn't heard for the rest of it.
const STRIKES: u32 = 20;
const STRIKES_WITHIN: Duration = Duration::from_secs(600);
/// A page asks for its waterfall at once.
pub const SAYS_NOTHING: Duration = Duration::from_secs(180);

/// Only the front page is for search engines.
pub const RULES: &str = "User-agent: *\nAllow: /$\nDisallow: /\n";

pub struct Robots {
    secret: String,
    loaded: Mutex<HashMap<IpAddr, Instant>>,
    strikes: Tries,
}

impl Robots {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(FILE);
        let secret = match fs::read_to_string(&path) {
            Ok(text) => text.trim().to_owned(),
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let secret = auth::secret()?;
                files::replace(dir, FILE, secret.as_bytes())?;
                secret
            }
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        ensure!(secret.len() >= 32, "{} is damaged; delete it to get a new one", path.display());
        Ok(Self { secret, loaded: Mutex::default(), strikes: Tries::new(STRIKES, STRIKES_WITHIN) })
    }

    /// Someone loads the front page. Gives back the pass of the day.
    pub fn loads_page(&self, ip: IpAddr, now: Instant, now_ms: u64) -> String {
        let mut loaded = lock(&self.loaded);
        if loaded.len() >= MOST_HOMES {
            loaded.retain(|_, at| now.saturating_duration_since(*at) < REMEMBERED);
        }
        // So many at once is an attack. Those without a pass then load the page once more.
        if loaded.len() >= MOST_HOMES {
            loaded.clear();
        }
        loaded.insert(home(ip), now);
        self.pass(now_ms / DAY_MS)
    }

    /// Called now and then: forget the networks that don't count any more.
    pub fn tidy(&self, now: Instant) {
        lock(&self.loaded).retain(|_, at| now.saturating_duration_since(*at) < REMEMBERED);
        self.strikes.tidy(now);
    }

    fn pass(&self, day: u64) -> String {
        let mark = Sha256::digest(format!("{} {day}", self.secret).as_bytes());
        let mark: String = mark.iter().take(16).map(|b| format!("{b:02x}")).collect();
        format!("{day}-{mark}")
    }

    pub fn has_loaded_page(&self, ip: IpAddr, pass: Option<&str>, now: Instant, now_ms: u64) -> bool {
        pass.is_some_and(|pass| self.is_pass(pass, now_ms))
            || lock(&self.loaded).get(&home(ip)).is_some_and(|at| now.saturating_duration_since(*at) < REMEMBERED)
    }

    pub fn is_pass(&self, pass: &str, now_ms: u64) -> bool {
        let today = now_ms / DAY_MS;
        let Some(day) = pass.split_once('-').and_then(|(day, _)| day.parse::<u64>().ok()) else { return false };
        let known = (today.saturating_sub(DAYS)..=today).contains(&day);
        known && self.pass(day).as_bytes().ct_eq(pass.as_bytes()).into()
    }

    /// They did what a page never does.
    pub fn strike(&self, ip: IpAddr, now: Instant) {
        self.strikes.allow(ip, now);
    }

    pub fn is_out(&self, ip: IpAddr, now: Instant) -> bool {
        self.strikes.spent(ip, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_is_the_same_for_all_and_can_not_be_made_up() {
        let dir = tempfile::tempdir().expect("a folder");
        let robots = Robots::open(dir.path()).expect("opens");
        let ip = |n: u8| IpAddr::from([203, 0, 113, n]);
        let (now, today) = (Instant::now(), 20_000 * DAY_MS + 5);
        let pass = robots.loads_page(ip(1), now, today);
        assert_eq!(pass, robots.loads_page(ip(2), now, today + 1000), "nobody can be told apart by it");
        let is_in = |n: u8, pass: Option<&str>, at: u64| robots.has_loaded_page(ip(n), pass, now, at);
        assert!(is_in(9, Some(&pass), today) && is_in(9, Some(&pass), today + 31 * DAY_MS));
        assert!(!is_in(9, Some(&pass), today + 32 * DAY_MS) && !is_in(9, Some(&pass), today - DAY_MS));
        let other_day = pass.replacen("20000", "19999", 1);
        for bad in ["", "-", "20000-", "x-y", "20000", &other_day, &pass[..pass.len() - 1], "99999999999999999999999-a"]
        {
            assert!(!is_in(9, Some(bad), today), "{bad}");
        }
        // Without cookies, the network counts for a day.
        assert!(is_in(1, None, today) && !is_in(9, None, today));
        assert!(!robots.has_loaded_page(ip(1), None, now + REMEMBERED, today));
        let again = Robots::open(dir.path()).expect("opens");
        assert!(again.has_loaded_page(ip(9), Some(&pass), now, today), "a restart sends nobody away");
        fs::write(dir.path().join(FILE), "").expect("written");
        assert!(Robots::open(dir.path()).is_err());
    }

    #[test]
    fn whoever_keeps_talking_nonsense_is_not_heard_for_a_while() {
        let dir = tempfile::tempdir().expect("a folder");
        let robots = Robots::open(dir.path()).expect("opens");
        let (ip, now) = (IpAddr::from([203, 0, 113, 1]), Instant::now());
        for _ in 0..STRIKES {
            assert!(!robots.is_out(ip, now));
            robots.strike(ip, now);
        }
        assert!(robots.is_out(ip, now) && !robots.is_out(IpAddr::from([203, 0, 113, 2]), now));
        assert!(!robots.is_out(ip, now + STRIKES_WITHIN));
    }

    #[test]
    fn a_flood_of_visitors_takes_no_more_memory() {
        let dir = tempfile::tempdir().expect("a folder");
        let (robots, now) = (Robots::open(dir.path()).expect("opens"), Instant::now());
        for n in 0..MOST_HOMES as u32 + 5 {
            robots.loads_page(std::net::Ipv4Addr::from(n).into(), now, 0);
        }
        assert!(lock(&robots.loaded).len() <= MOST_HOMES);
        robots.tidy(now + REMEMBERED);
        assert!(lock(&robots.loaded).is_empty());
    }
}
