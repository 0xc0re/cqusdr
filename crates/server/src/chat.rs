//! Listeners talking to each other. Kept in memory only, and only the latest lines.

use crate::address::networks;
use cq_proto::message::ChatLine;
use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    time::{Duration, Instant},
};

const KEPT: usize = 50;
const KEPT_MS: u64 = 24 * 60 * 60 * 1000;
const LONGEST: usize = 200;
const LONGEST_NAME: usize = 20;
/// This many lines in this time from one address.
const BURST: usize = 5;
/// And from all visitors together, so that many addresses don't help.
const BURST_OF_ALL: usize = 40;
const WHILE: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct Chat {
    lines: VecDeque<ChatLine>,
    last: u32,
    /// When visitors wrote lately: by network, and all of them.
    recent: HashMap<(IpAddr, u8), VecDeque<Instant>>,
    visitors: VecDeque<Instant>,
}

impl Chat {
    pub fn lines(&self) -> Vec<ChatLine> {
        self.lines.iter().cloned().collect()
    }

    /// The error is shown to whoever wrote it.
    pub fn say(
        &mut self,
        from: IpAddr,
        owner: bool,
        name: &str,
        text: &str,
        now: Instant,
        at_ms: u64,
    ) -> Result<ChatLine, &'static str> {
        let text = tidy(text, LONGEST);
        if text.is_empty() {
            return Err("There is nothing in that message.");
        }
        if !owner {
            let fresh = |times: &mut VecDeque<Instant>| {
                times.retain(|t| now.duration_since(*t) < WHILE);
                times.len()
            };
            self.recent.retain(|_, times| fresh(times) > 0);
            let said = |network| self.recent.get(&network).map_or(0, VecDeque::len);
            // A home with a whole IPv6 network has thousands of addresses to write from.
            let full = networks(from).into_iter().any(|(network, times)| said(network) >= BURST * times as usize);
            if full || fresh(&mut self.visitors) >= BURST_OF_ALL {
                return Err("That is a lot at once. Wait a moment.");
            }
            for (network, _) in networks(from) {
                self.recent.entry(network).or_default().push_back(now);
            }
            self.visitors.push_back(now);
        }
        let name = tidy(name, LONGEST_NAME);
        self.last += 1;
        let line =
            ChatLine { id: self.last, name: if name.is_empty() { "Visitor".into() } else { name }, text, at_ms, owner };
        if self.lines.len() == KEPT {
            self.lines.pop_front();
        }
        self.lines.push_back(line.clone());
        Ok(line)
    }

    /// Forget what was written, but not who wrote a lot just now.
    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// Called now and then: what was said long ago goes, and who said it before that.
    /// Gives the lines that are gone.
    pub fn tidy(&mut self, now: Instant, now_ms: u64) -> Vec<u32> {
        let is_old = |l: &ChatLine| now_ms.saturating_sub(l.at_ms) >= KEPT_MS;
        let gone = self.lines.iter().filter(|l| is_old(l)).map(|l| l.id).collect();
        self.lines.retain(|l| !is_old(l));
        let fresh = |times: &mut VecDeque<Instant>| {
            times.retain(|t| now.saturating_duration_since(*t) < WHILE);
            !times.is_empty()
        };
        self.recent.retain(|_, times| fresh(times));
        fresh(&mut self.visitors);
        gone
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.lines.len();
        self.lines.retain(|l| l.id != id);
        self.lines.len() < before
    }
}

/// One line without anything that could disturb the lines around it.
pub(crate) fn tidy(text: &str, most: usize) -> String {
    // Characters that are not seen or turn the direction of what follows.
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    let clean: String = text.chars().map(|c| if hidden(c) { ' ' } else { c }).collect();
    let clean: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect();
    // Marks piled on one letter would run into the lines above.
    let (mut out, mut marks) = (String::new(), 0);
    for c in clean.chars() {
        marks = if matches!(c, '\u{0300}'..='\u{036F}' | '\u{0483}'..='\u{0489}' | '\u{1AB0}'..='\u{1AFF}' | '\u{20D0}'..='\u{20FF}')
        {
            marks + 1
        } else {
            0
        };
        if marks <= 2 {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    #[test]
    fn lines_are_tidied_and_only_the_latest_kept() {
        let (mut chat, now) = (Chat::default(), Instant::now());
        let line = chat.say(HERE, false, "  Ann\u{202E} ", "hello\n\nthere\u{0}", now, 5).expect("said");
        assert_eq!((line.name.as_str(), line.text.as_str(), line.at_ms), ("Ann", "hello there", 5));
        assert!(chat.say(HERE, false, "", " \u{200B}\n", now, 5).is_err());
        assert_eq!(tidy(&format!("a{}", "\u{0301}".repeat(30)), 200).chars().count(), 3);
        for _ in 0..KEPT + 5 {
            chat.say(HERE, true, "", &"x".repeat(500), now, 6).expect("the owner may");
        }
        assert_eq!(chat.lines().len(), KEPT);
        assert_eq!(chat.lines()[0].text.len(), LONGEST);
        assert!(chat.remove(chat.last) && !chat.remove(1));
    }

    #[test]
    fn nothing_stays_for_more_than_a_day_and_no_address_for_a_minute() {
        let (mut chat, now) = (Chat::default(), Instant::now());
        chat.say(HERE, false, "", "yesterday", now, 1000).expect("said");
        chat.say(HERE, false, "", "today", now, 5000).expect("said");
        assert_eq!(chat.tidy(now + Duration::from_secs(60), KEPT_MS + 4000), [1]);
        let left: Vec<_> = chat.lines().into_iter().map(|l| l.text).collect();
        assert_eq!((left, chat.recent.len(), chat.visitors.len()), (vec!["today".to_owned()], 0, 0));
    }

    #[test]
    fn a_flood_is_held_back() {
        let (mut chat, now) = (Chat::default(), Instant::now());
        let mut say = |after: u64| chat.say(HERE, false, "x", "y", now + Duration::from_secs(after), 0).is_ok();
        assert!((0..BURST).all(|_| say(0)));
        assert!(!say(1) && say(30));
    }

    #[test]
    fn many_addresses_of_one_home_or_of_a_crowd_do_not_help() {
        let (mut chat, now) = (Chat::default(), Instant::now());
        let mut say = |from: String| chat.say(from.parse().expect("address"), false, "x", "y", now, 0).is_ok();
        assert_eq!((0..50).filter(|n| say(format!("2001:db8::{n:x}"))).count(), BURST, "one /64");
        assert_eq!((1..50).filter(|n| say(format!("2001:db8:0:{n:x}::1"))).count(), BURST, "its /56");
        let crowd = (0..200).filter(|n| say(format!("10.0.0.{n}"))).count();
        assert_eq!(crowd, BURST_OF_ALL - 2 * BURST);
        assert!(chat.say(HERE, true, "", "calm down", now, 0).is_ok());
    }
}
