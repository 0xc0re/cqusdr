//! Asks the two sites, in as few words as there are. Only what comes whole and as it was
//! asked for counts, and nobody is followed anywhere else.

use super::{Fetch, Sheet, Source, Trouble, store::LONGEST};
use crate::{
    dates::{Date, MONTHS},
    elsewhere::{
        Claim, Refusal,
        dial::{Address, Reach},
        line::{self, NAME, Stream, handshake, meter::Allowance},
        list::Kind,
        words,
    },
    hub::now_ms,
};
use futures_util::future::BoxFuture;
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

/// For everything, from looking up the name to the last byte.
const PATIENCE: Duration = Duration::from_secs(25);
const LONGEST_HEAD: usize = 16 * 1024;
const DAY: Duration = Duration::from_secs(24 * 3600);

pub struct Net;

impl Net {
    /// For a station that hears a real antenna.
    pub fn fetch_lists() -> Arc<dyn Fetch> {
        Arc::new(Self)
    }
}

impl Fetch for Net {
    fn fetch(&self, sheet: Sheet, claim: Claim) -> BoxFuture<'static, Result<Vec<u8>, Trouble>> {
        Box::pin(async move {
            let Some(page) = Page::of(sheet) else {
                return Err(Trouble::NoAnswer("There is no list for this band".into()));
            };
            page.get(Reach::Public, claim, PATIENCE).await
        })
    }
}

/// One address of a site.
struct Page {
    site: Address,
    path: String,
    /// In bytes. More is no list.
    largest: usize,
}

impl Page {
    fn of(Sheet { source, band }: Sheet) -> Option<Self> {
        let (secure, path, largest) = match source {
            Source::Receiverbook => (true, format!("/map?type=openwebrx&band={}", band?), 2_000_000),
            Source::Linkfanel => (false, "/kiwisdr_com.js".into(), 4_000_000),
        };
        let site = Address::new(source.host(), if secure { 443 } else { 80 }, secure).ok()?;
        Some(Self { site, path, largest })
    }

    async fn get(&self, reach: Reach, claim: Claim, patience: Duration) -> Result<Vec<u8>, Trouble> {
        let site = &self.site;
        let whole = async {
            let most = Allowance::once(self.largest + LONGEST_HEAD);
            let stream = line::reach(site, reach, claim, most).await.map_err(|no| self.unreachable(&no))?;
            self.ask(stream).await
        };
        let answer = timeout(patience, whole).await.unwrap_or_else(|_| {
            tracing::info!("no list of receivers from {}: it took too long", site.host());
            Err(Trouble::NoAnswer(format!("No whole answer within {}", words::time(patience))))
        });
        if let Err(Trouble::NotNow(..)) = answer {
            tracing::warn!("{} gives us no list of receivers now", site.host());
        }
        answer
    }

    fn unreachable(&self, no: &Refusal) -> Trouble {
        let host = self.site.host();
        // Without certificates nobody can be reached this way, so that is said with it.
        match no {
            Refusal::Never => {
                tracing::info!("{host} leads to an address on the list “Never use”, so it is not asked for its list");
                return Trouble::Never;
            }
            Refusal::Address(why) if self.site.is_secure() => {
                tracing::warn!("no list of receivers from {host}: {why} Is the package ca-certificates installed?");
            }
            _ => tracing::info!("no list of receivers from {host}: {no:?}"),
        }
        Trouble::NoAnswer(no.why(Kind::default()).trim_end_matches('.').into())
    }

    async fn ask(&self, mut stream: Stream) -> Result<Vec<u8>, Trouble> {
        let request = format!(
            "GET {} HTTP/1.0\r\nHost: {}\r\nUser-Agent: {NAME}\r\nAccept: */*\r\nConnection: close\r\n\r\n",
            self.path,
            self.site.authority()
        );
        let broke = || Trouble::NoAnswer("Connection closed before the whole list was here".into());
        stream.write_all(request.as_bytes()).await.map_err(|_| broke())?;
        stream.flush().await.map_err(|_| broke())?;
        let (mut body, mut head) = (Vec::with_capacity(64 * 1024), None);
        loop {
            // The end of the head may lie across two pieces.
            let from = body.len().saturating_sub(3);
            let came = stream.read_buf(&mut body).await;
            if head.is_none()
                && let Some(at) = body[from..].windows(4).position(|w| w == b"\r\n\r\n")
            {
                let rest = body.split_off(from + at + 4);
                head = Some(Head::read(&std::mem::replace(&mut body, rest), self.largest)?);
            }
            match &head {
                None if body.len() > LONGEST_HEAD => return Err(Trouble::Unreadable),
                Some(Head { length: Some(length) }) if body.len() >= *length => {
                    body.truncate(*length);
                    return Ok(body);
                }
                Some(_) if body.len() > self.largest => return Err(Trouble::Unreadable),
                _ => {}
            }
            match came {
                Ok(0) if matches!(head, Some(Head { length: None })) => return Ok(body),
                Ok(0) | Err(_) => return Err(broke()),
                Ok(_) => {}
            }
        }
    }
}

/// What matters of an answer that is a page.
struct Head {
    /// Of the page, if it says so.
    length: Option<usize>,
}

impl Head {
    fn read(head: &[u8], largest: usize) -> Result<Self, Trouble> {
        let text = String::from_utf8_lossy(head);
        let named = |wanted: &'static str| {
            let lines = text.lines().skip(1).filter_map(|line| line.split_once(':'));
            lines.filter(move |(name, _)| name.trim().eq_ignore_ascii_case(wanted)).map(|(_, value)| value.trim())
        };
        match handshake::status(head) {
            Some(200) => {}
            Some(status @ (403 | 429)) => {
                return Err(Trouble::NotNow(status, named("Retry-After").find_map(|v| rest(v, now_ms()))));
            }
            Some(status) => {
                tracing::info!("no list of receivers, but HTTP {status}");
                return Err(Trouble::NoAnswer(format!("HTTP {status}")));
            }
            None => return Err(Trouble::Unreadable),
        }
        let is_plain = named("Transfer-Encoding").next().is_none()
            && named("Content-Encoding").all(|how| how.eq_ignore_ascii_case("identity"));
        let mut lengths = named("Content-Length").map(|n| n.parse::<usize>().ok().filter(|n| *n <= largest));
        let length = lengths.next();
        if !is_plain || length == Some(None) || lengths.any(|other| Some(other) != length) {
            return Err(Trouble::Unreadable);
        }
        Ok(Self { length: length.flatten() })
    }
}

/// How long to wait: in seconds, or until a day, and then to its end. A day too far away is
/// [`LONGEST`].
fn rest(value: &str, now_ms: u64) -> Option<Duration> {
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        return Some(Duration::from_secs(value.parse().unwrap_or(u64::MAX)));
    }
    let is_it = |days: &u32| {
        let day = Date::of(now_ms + (DAY * *days).as_millis() as u64).http();
        value.get(..16) == day.get(..16)
    };
    let soon = (0..=30).find(is_it).map(|days| DAY * (days + 1));
    soon.or_else(|| is_later(value, &Date::of(now_ms)).then_some(LONGEST))
}

/// Whether this is a day, `Thu, 24 Dec 2026` and whatever follows, after that of `now`.
fn is_later(value: &str, now: &Date) -> bool {
    let mut parts = value.split(' ').skip(1);
    let mut next = || parts.next().unwrap_or_default();
    let (day, month, year) = (next().parse::<i64>(), next(), next().parse::<i64>());
    let month = MONTHS.iter().position(|name| *name == month).map(|n| n as i64 + 1);
    let (Ok(day @ 1..=31), Some(month), Ok(year @ 1970..=9999)) = (day, month, year) else { return false };
    (year, month, day) > (now.year, now.month, now.day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elsewhere::line::made_up::{Front, Shows, padded};
    use tokio::{io::AsyncWriteExt, net::TcpListener, task::JoinHandle, time::sleep};

    const GOOD: &str = "HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nhello";

    fn no(why: &str) -> Trouble {
        Trouble::NoAnswer(why.into())
    }

    const CUT: &str = "Connection closed before the whole list was here";

    fn anybody() -> Claim {
        Box::new(|_| Ok(()))
    }

    /// What a site on this computer was asked, and what became of its answer. It says these
    /// one after the other, and then hangs up.
    async fn answered(pieces: Vec<Vec<u8>>, pause: Duration) -> (String, Result<Vec<u8>, Trouble>) {
        let site = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = site.local_addr().expect("an address").port();
        let there: JoinHandle<String> = tokio::spawn(async move {
            let (mut stream, _) = site.accept().await.expect("somebody");
            let mut asked = Vec::new();
            while !asked.ends_with(b"\r\n\r\n") {
                assert!(stream.read_buf(&mut asked).await.expect("a request") > 0);
            }
            for piece in pieces {
                // It may have hung up already.
                let _ = stream.write_all(&piece).await;
                sleep(pause).await;
            }
            String::from_utf8(asked).expect("text")
        });
        let page = Page { site: Address::here(port), path: "/list?band=40m".into(), largest: 1000 };
        let answer = page.get(Reach::Here, anybody(), Duration::from_millis(600)).await;
        (there.await.expect("no panic"), answer)
    }

    async fn answer(text: &str) -> Result<Vec<u8>, Trouble> {
        answered(vec![text.into()], Duration::ZERO).await.1
    }

    #[test]
    fn only_these_addresses_are_ever_asked() {
        let page = |source, band| {
            let page = Page::of(Sheet { source, band }).expect("an address");
            (format!("{}{}", page.site.link().trim_end_matches('/'), page.path), page.largest)
        };
        assert_eq!(
            page(Source::Receiverbook, Some("40m")),
            ("https://www.receiverbook.de/map?type=openwebrx&band=40m".into(), 2_000_000)
        );
        assert_eq!(page(Source::Linkfanel, None), ("http://rx.linkfanel.net/kiwisdr_com.js".into(), 4_000_000));
        assert!(Page::of(Sheet { source: Source::Receiverbook, band: None }).is_none(), "never the whole list");
    }

    #[tokio::test]
    async fn it_says_no_more_than_it_has_to() {
        let (asked, answer) = answered(vec![GOOD.into()], Duration::ZERO).await;
        assert_eq!(answer, Ok(b"hello".to_vec()));
        let lines: Vec<&str> = asked.lines().collect();
        assert!(lines[1].starts_with("Host: 127.0.0.1:"), "{asked}");
        let rest = [lines[0], lines[2], lines[3], lines[4], lines[5]];
        assert_eq!(rest, ["GET /list?band=40m HTTP/1.0", "User-Agent: cqusdr", "Accept: */*", "Connection: close", ""]);
        assert_eq!(lines.len(), 6);
    }

    #[tokio::test]
    async fn only_a_whole_page_counts() {
        let long = "x".repeat(1001);
        for (said, want) in [
            ("HTTP/1.0 200 OK\r\n\r\nhello", Ok(b"hello".to_vec())),
            ("HTTP/1.1 200 OK\r\ncontent-length: 5\r\ncontent-length: 5\r\n\r\nhello and more", Ok(b"hello".to_vec())),
            ("HTTP/1.0 200 OK\r\nContent-Length: 0\r\n\r\n", Ok(Vec::new())),
            // Cut.
            ("HTTP/1.0 200 OK\r\nContent-Length: 6\r\n\r\nhello", Err(no(CUT))),
            ("HTTP/1.0 200 OK\r\nContent-Le", Err(no(CUT))),
            ("", Err(no(CUT))),
            // Huge.
            (&format!("HTTP/1.0 200 OK\r\n\r\n{long}"), Err(Trouble::Unreadable)),
            ("HTTP/1.0 200 OK\r\nContent-Length: 1001\r\n\r\nhello", Err(Trouble::Unreadable)),
            (&format!("HTTP/1.0 200 OK\r\nX: {}", "x".repeat(20_000)), Err(Trouble::Unreadable)),
            // Not as asked for.
            ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n", Err(Trouble::Unreadable)),
            ("HTTP/1.0 200 OK\r\nContent-Encoding: gzip\r\n\r\nhello", Err(Trouble::Unreadable)),
            ("HTTP/1.0 200 OK\r\nContent-Length: -5\r\n\r\nhello", Err(Trouble::Unreadable)),
            ("HTTP/1.0 200 OK\r\nContent-Length: 5\r\nContent-Length: 4\r\n\r\nhello", Err(Trouble::Unreadable)),
            ("SSH-2.0-x\r\n\r\n", Err(Trouble::Unreadable)),
            ("HTTP/1.0 206 Partial\r\nContent-Length: 5\r\n\r\nhello", Err(no("HTTP 206"))),
            ("HTTP/1.0 404 Not Found\r\nContent-Length: 5\r\n\r\nhello", Err(no("HTTP 404"))),
            ("HTTP/1.0 503 Busy\r\n\r\n", Err(no("HTTP 503"))),
        ] {
            assert_eq!(answer(said).await, want, "{:.80}", said);
        }
    }

    #[tokio::test]
    async fn nobody_is_followed() {
        let other = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let at = other.local_addr().expect("an address");
        for status in [301, 302, 307, 308] {
            let said = format!("HTTP/1.0 {status} Moved\r\nLocation: http://{at}/\r\n\r\n");
            assert_eq!(answer(&said).await, Err(no(&format!("HTTP {status}"))));
        }
        assert!(timeout(Duration::from_millis(100), other.accept()).await.is_err(), "somebody came");
    }

    #[tokio::test]
    async fn an_answer_may_come_in_pieces_but_not_for_ever() {
        let bytes = |text: &str| text.bytes().map(|b| vec![b]).collect::<Vec<_>>();
        assert_eq!(answered(bytes(GOOD), Duration::from_millis(1)).await.1, Ok(b"hello".to_vec()));
        // Once all is there it doesn't matter whether they hang up.
        let left_open = answered(vec![GOOD.into(), Vec::new()], Duration::from_millis(400));
        assert_eq!(left_open.await.1, Ok(b"hello".to_vec()));
        let slow = bytes(&GOOD.replace(": 5", ": 500").replace("hello", &"x".repeat(100)));
        assert_eq!(answered(slow, Duration::from_millis(20)).await.1, Err(no("No whole answer within 1 s")));
    }

    #[tokio::test]
    async fn a_no_counts_with_its_time() {
        let hour = Duration::from_secs(3600);
        for (said, want) in [
            ("HTTP/1.0 403 Forbidden\r\n\r\n", None),
            ("HTTP/1.1 429 Too Many\r\nretry-after: 3600\r\nContent-Length: 0\r\n\r\n", Some(hour)),
            ("HTTP/1.0 429 Too Many\r\nRetry-After: 1e99\r\n\r\n", None),
            ("HTTP/1.0 429 Too Many\r\nRetry-After: -1\r\n\r\n", None),
            ("HTTP/1.0 429 x\r\nRetry-After: 99999999999999999999999\r\n\r\n", Some(Duration::from_secs(u64::MAX))),
        ] {
            let status = said[9..12].parse().expect("a status");
            assert_eq!(answer(said).await, Err(Trouble::NotNow(status, want)), "{said}");
        }
        // 24 December 2026, a Thursday, at 19:58.
        let now = 1_798_142_280_000;
        assert_eq!(rest("Thu, 24 Dec 2026 23:00:00 GMT", now), Some(DAY));
        assert_eq!(rest("Sun, 27 Dec 2026 01:00:00 GMT", now), Some(4 * DAY));
        for none in ["", "Wed, 23 Dec 2026 01:00:00 GMT", "soon", "Sun, 27 Dec 202\u{fc}"] {
            assert_eq!(rest(none, now), None, "{none}");
        }
    }

    #[tokio::test]
    async fn over_tls_a_page_without_its_end_counts_only_if_its_length_was_told() {
        for (said, no_goodbye, want) in [
            (GOOD, false, Ok(b"hello".to_vec())),
            (GOOD, true, Ok(b"hello".to_vec())),
            ("HTTP/1.0 200 OK\r\n\r\nhello", false, Ok(b"hello".to_vec())),
            ("HTTP/1.0 200 OK\r\n\r\nhello", true, Err(no(CUT))),
        ] {
            let site = TcpListener::bind("127.0.0.1:0").await.expect("a port");
            let port = site.local_addr().expect("an address").port();
            let front = Front::open(port, Shows { no_goodbye, ..Shows::good_for("127.0.0.1") }).await;
            tokio::spawn(async move {
                let (mut stream, _) = site.accept().await.expect("somebody");
                let _ = stream.read(&mut [0; 2048]).await;
                let _ = stream.write_all(said.as_bytes()).await;
            });
            let page = Page { site: Address::here_secure(front.port), path: "/list".into(), largest: 1000 };
            assert_eq!(page.get(Reach::Here, anybody(), Duration::from_secs(5)).await, want, "{said} {no_goodbye}");
        }
        // Nor is anybody believed whose certificate is for someone else.
        let front = Front::open(1, Shows::good_for("lake.receiver.example")).await;
        let page = Page { site: Address::here_secure(front.port), path: "/list".into(), largest: 1000 };
        assert_eq!(
            page.get(Reach::Here, anybody(), Duration::from_secs(5)).await,
            Err(no("TLS certificate is for another name, not connected"))
        );
    }

    #[test]
    fn a_day_far_away_counts_as_the_longest() {
        // 24 December 2026.
        let now = 1_798_142_280_000;
        assert_eq!(rest("Sat, 23 Jan 2027 01:00:00 GMT", now), Some(31 * DAY));
        for far in ["Mon, 01 Mar 2027 00:00:00 GMT", "Fri, 31 Dec 9999 23:59:59 GMT"] {
            assert_eq!(rest(far, now), Some(LONGEST), "{far}");
        }
        for none in ["Mon, 01 Mar 2021 00:00:00 GMT", "Mon, 99 Mar 2027", "Mon, 01 M\u{e4}r 2027", "a b c d", "Mon, 01"]
        {
            assert_eq!(rest(none, now), None, "{none}");
        }
    }

    #[tokio::test]
    async fn an_address_that_is_never_used_is_not_asked() {
        let there = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let site = Address::here(there.local_addr().expect("an address").port());
        let page = Page { site, path: "/list".into(), largest: 1000 };
        let never: Claim = Box::new(|found| if found.is_empty() { Ok(()) } else { Err(Refusal::Never) });
        assert_eq!(page.get(Reach::Here, never, Duration::from_secs(5)).await, Err(Trouble::Never));
        assert!(timeout(Duration::from_millis(100), there.accept()).await.is_err(), "somebody came");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn padding_in_tls_is_no_way_around_the_largest_size() {
        let (port, sent) = padded(|_| ("HTTP/1.0 200 OK\r\n\r\n".into(), b"hello".to_vec()));
        let page = Page { site: Address::here_secure(port), path: "/list".into(), largest: 100_000 };
        assert_eq!(page.get(Reach::Here, anybody(), Duration::from_secs(20)).await, Err(no(CUT)));
        // All of it would be 1.6 GB. The buffers of the line hold some.
        let sent = sent.load(std::sync::atomic::Ordering::Relaxed);
        assert!(sent < 12 << 20, "{} MB", sent >> 20);
    }
}
