//! Which addresses may be connected to, and the connecting. The owner types them in, but
//! whoever gets hold of the owner's session must not reach the owner's own network this
//! way. A name can mean another address a minute later, so it is looked up once, all it
//! means is checked, and the connection goes to the very address that was checked.

use super::{Claim, Fail, Found, Refusal, list::Place};
use std::{
    fmt,
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket},
    time::Duration,
};
use tokio::{
    net::{TcpStream, lookup_host},
    time::{Instant, timeout_at},
};

/// For looking up the name and connecting, together.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// Of the addresses of one name, how many are tried.
const TRIES: usize = 4;

/// Ends of names that never lead to the internet.
const OWN_NETWORK: [&str; 6] = [".local", ".localhost", ".internal", ".lan", ".home.arpa", ".onion"];

/// Relays that many receivers share. They are said to shut out programs like this one, and
/// then all receivers behind them are lost.
pub const RELAYS: [&str; 2] = ["proxy.kiwisdr.com", "proxy2.kiwisdr.com"];

/// A host and a port that look right, and whether the way there is encrypted. Says nothing yet of where that is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Address {
    host: String,
    port: u16,
    secure: bool,
}

impl Address {
    /// `host` is a name or an IP address and nothing more: no scheme, port, path or sign-in.
    /// Names of the owner's own network and addresses that aren't public are refused here
    /// already, and so are the [`RELAYS`]. The port is the usual one, 80 or with `secure` 443,
    /// or 1024 and up. The error is for the owner. Asks nobody.
    pub fn new(host: &str, port: u16, secure: bool) -> Result<Self, String> {
        let usual = usual_port(secure);
        if port != usual && port < 1024 {
            return Err(format!("The port must be {usual}, or 1024 and up."));
        }
        let host = host.trim().to_ascii_lowercase();
        let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(&host);
        if let Ok(ip) = bare.parse::<IpAddr>() {
            let public = is_public(ip).then(|| Self { host: ip.to_string(), port, secure });
            return public.ok_or_else(|| "That address is not on the public internet.".into());
        }
        let name = host.strip_suffix('.').unwrap_or(&host);
        if !is_name(name) {
            return Err("Write only the name of the receiver's address, such as receiver.example.".into());
        }
        if OWN_NETWORK.iter().any(|own| name.ends_with(own)) {
            return Err("That name is for a home network, not for the public internet.".into());
        }
        let is_in = |relay: &str| name.strip_suffix(relay).is_some_and(|h| h.is_empty() || h.ends_with('.'));
        if RELAYS.into_iter().any(is_in) {
            return Err("That address leads through a shared relay, which can't be used. \
                        Ask for the receiver's own address."
                .into());
        }
        Ok(Self { host: name.into(), port, secure })
    }

    /// This computer, which nobody can type in.
    #[cfg(test)]
    pub fn here(port: u16) -> Self {
        Self { host: Ipv4Addr::LOCALHOST.to_string(), port, secure: false }
    }

    #[cfg(test)]
    pub fn here_secure(port: u16) -> Self {
        Self { secure: true, ..Self::here(port) }
    }

    /// In small letters, without a dot at its end. Two entries for one site are equal.
    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn is_secure(&self) -> bool {
        self.secure
    }

    pub fn scheme(&self) -> &'static str {
        if self.secure { "https" } else { "http" }
    }

    /// As in the `Host` of a request: without the port if it is the usual one.
    pub fn authority(&self) -> String {
        let whole = self.to_string();
        let usual = format!(":{}", usual_port(self.secure));
        whole.strip_suffix(&usual).map(Into::into).unwrap_or(whole)
    }

    /// Of its page, for a browser.
    pub fn link(&self) -> String {
        format!("{}://{}/", self.scheme(), self.authority())
    }
}

fn usual_port(secure: bool) -> u16 {
    if secure { 443 } else { 80 }
}

/// Always with its port. An IPv6 address stands in brackets.
impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

/// At least two parts, the last of which begins with a letter. So no way of writing an IP
/// address as odd numbers passes for a name.
fn is_name(name: &str) -> bool {
    let is_part = |part: &str| {
        (1..=63).contains(&part.len())
            && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !part.starts_with('-')
            && !part.ends_with('-')
    };
    let last = name.rsplit_once('.').map(|(_, last)| last);
    name.len() <= 253
        && name.split('.').all(is_part)
        && last.is_some_and(|l| l.starts_with(|c: char| c.is_ascii_lowercase()))
}

/// Where a connection may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The public internet, and nothing else.
    Public,
    /// Only this computer, for tests of the protocol. No test may go further.
    #[cfg(test)]
    Here,
}

impl Reach {
    /// Where to look for a place. In tests every host is this computer.
    pub fn address(self, place: &Place) -> Result<Address, String> {
        match self {
            Self::Public => place.address(),
            #[cfg(test)]
            Self::Here => Ok(Address { secure: place.secure, ..Address::here(place.port) }),
        }
    }

    fn allows(self, ip: IpAddr) -> bool {
        match self {
            Self::Public => is_public(ip),
            #[cfg(test)]
            Self::Here => ip.is_loopback(),
        }
    }

    /// Whose computer this is, for telling sites apart. In IPv6 one line has 2^64 addresses.
    pub fn site(self, at: SocketAddr) -> String {
        match (self, at.ip()) {
            // All made-up sites are on this computer.
            #[cfg(test)]
            (Self::Here, _) => at.to_string(),
            (Self::Public, IpAddr::V4(ip)) => ip.to_string(),
            (Self::Public, IpAddr::V6(ip)) => format!("{}/64", Ipv6Addr::from_bits(ip.to_bits() >> 64 << 64)),
        }
    }
}

/// Whether this is an address anybody on the internet could have. Everything special is
/// not: this computer, private and shared networks, links, groups, documentation and
/// what is reserved, also where IPv6 wraps an IPv4 address.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    !matches!(
        ip.octets(),
        [0 | 10 | 127, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            // Protocols, documentation, and the old way into 6to4.
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [192, 168, ..]
            // Measuring, and more documentation.
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
            // Groups, and what is reserved.
            | [224..=255, ..]
    )
}

/// Only 2000::/3 is given out. Mapped and translated addresses lie outside of it.
fn is_public_v6(ip: Ipv6Addr) -> bool {
    let parts = ip.segments();
    let special = match parts {
        // Protocols, with Teredo among them.
        [0x2001, 0..=0x1ff, ..] => true,
        [0x2001, 0xdb8, ..] | [0x3fff, 0..=0xfff, ..] => true,
        // 6to4 and ISATAP wrap an IPv4 address.
        [0x2002, ..] | [_, _, _, _, 0 | 0x200, 0x5efe, ..] => true,
        _ => false,
    };
    parts[0] & 0xe000 == 0x2000 && !special
}

/// Whether `there` belongs to whoever has `ours`: the same computer, or in IPv6, where
/// every computer at home has a public address, the same line.
fn is_own(ours: IpAddr, there: IpAddr) -> bool {
    match (ours, there) {
        (IpAddr::V6(a), IpAddr::V6(b)) => a.to_bits() >> 72 == b.to_bits() >> 72,
        _ => ours == there,
    }
}

/// The address we would call from. None if there is no way there. Sends nothing.
fn our_end(there: SocketAddr) -> Option<IpAddr> {
    let any: IpAddr = if there.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect(there).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

/// All that a name means, if every one of them may be reached. One that may not makes the
/// others suspicious, too.
fn check(found: Vec<SocketAddr>, reach: Reach) -> Result<Vec<SocketAddr>, Refusal> {
    let refuse = |why: &str| Err(Refusal::Address(why.into()));
    if found.is_empty() {
        return Err(Refusal::Unreachable(Fail::NoName));
    }
    if !found.iter().all(|at| reach.allows(at.ip())) {
        return refuse("Not connected: the address isn't on the public internet.");
    }
    let mut good = Vec::new();
    for at in found {
        match our_end(at) {
            Some(ours) if reach == Reach::Public && is_own(ours, at.ip()) => {
                return refuse("Not connected: the address is in your own network.");
            }
            Some(_) => good.push(at),
            None => {}
        }
    }
    good.sort_by_key(SocketAddr::is_ipv6);
    good.truncate(TRIES);
    Ok(good)
}

/// Look up, check every address found, claim them all, and connect to one of them. Nothing
/// is sent. Fails with [`Refusal::Address`], [`Refusal::Unreachable`] or what `claim` says,
/// within [`PATIENCE`].
pub async fn dial(address: &Address, reach: Reach, claim: Claim) -> Result<TcpStream, Refusal> {
    let end = Instant::now() + PATIENCE;
    let found = timeout_at(end, lookup_host((address.host(), address.port()))).await;
    let found = found.map_err(|_| Refusal::Unreachable(Fail::NameTimedOut))?;
    let found = found.map_err(|_| Refusal::Unreachable(Fail::NoName))?;
    let found: Vec<SocketAddr> = found.collect();
    let sites = found.iter().map(|at| Found { ip: at.ip(), site: reach.site(*at) }).collect();
    let good = check(found, reach)?;
    let claimed = timeout_at(end, tokio::task::spawn_blocking(move || claim(sites))).await;
    let Ok(Ok(claimed)) = claimed else { return Err(Refusal::Unreachable(Fail::Other)) };
    claimed?;
    let mut fail = Fail::NoRoute;
    for (n, at) in good.iter().enumerate() {
        // Whoever doesn't answer leaves time for the next.
        let left = end.saturating_duration_since(Instant::now());
        let turn = Instant::now() + left / (good.len() - n) as u32;
        let stream = match timeout_at(turn, TcpStream::connect(at)).await {
            Ok(Ok(stream)) => stream,
            Ok(Err(e)) => {
                fail = match e.kind() {
                    ErrorKind::ConnectionRefused => Fail::Refused,
                    ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable => Fail::NoRoute,
                    ErrorKind::TimedOut => Fail::TimedOut,
                    _ => Fail::Other,
                };
                continue;
            }
            Err(_) => {
                fail = Fail::TimedOut;
                continue;
            }
        };
        let peer = stream.peer_addr().map_err(|_| Refusal::Unreachable(Fail::Other))?;
        if (peer.ip(), peer.port()) != (at.ip(), at.port()) {
            return Err(Refusal::Unreachable(Fail::Other));
        }
        // Only a matter of speed.
        let _ = stream.set_nodelay(true);
        return Ok(stream);
    }
    Err(Refusal::Unreachable(fail))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_a_name_and_a_port_and_nothing_more() {
        let one = Address::new(" Receiver.Example. ", 8073, false).expect("a name");
        assert_eq!(
            (one.host(), one.port(), one.to_string().as_str()),
            ("receiver.example", 8073, "receiver.example:8073")
        );
        assert_eq!(Address::new("receiver.example", 8073, false), Ok(one));
        for bad in [
            "",
            ".",
            "receiver",
            "http://receiver.example",
            "receiver.example:8073",
            "receiver.example/ws/",
            "me@receiver.example",
            "receiver..example",
            "-a.example",
            "a b.example",
            "receiver.example\r\nHost: x",
            "r\u{e9}ceiver.example",
            "localhost",
            "radio.localhost",
            "radio.local.",
            "radio.home.arpa",
            "127.0.0.1",
            "127.1",
            "0x7f.0x1",
            "2130706433",
            "[::1]",
            "::ffff:127.0.0.1",
            "192.168.1.5",
        ] {
            assert!(Address::new(bad, 8073, false).is_err(), "{bad:?}");
        }
        assert!(Address::new(&format!("{}example", "a.".repeat(130)), 8073, false).is_err());
    }

    #[test]
    fn each_scheme_has_its_own_usual_port() {
        for (port, http, https) in [
            (0, false, false),
            (22, false, false),
            (80, true, false),
            (443, false, true),
            (1023, false, false),
            (1024, true, true),
            (u16::MAX, true, true),
        ] {
            for (secure, good) in [(false, http), (true, https)] {
                assert_eq!(Address::new("receiver.example", port, secure).is_ok(), good, "{port} {secure}");
            }
        }
        let said = |port, secure| Address::new("receiver.example", port, secure).expect_err("a wrong port");
        assert_eq!(said(443, false), "The port must be 80, or 1024 and up.");
        assert_eq!(said(80, true), "The port must be 443, or 1024 and up.");
    }

    #[test]
    fn a_request_and_a_link_leave_out_the_usual_port_only() {
        let out = |host, port, secure| {
            let address = Address::new(host, port, secure).expect("good");
            (address.authority(), address.link())
        };
        for (port, secure, authority, link) in [
            (80, false, "receiver.example", "http://receiver.example/"),
            (8080, false, "receiver.example:8080", "http://receiver.example:8080/"),
            (443, true, "receiver.example", "https://receiver.example/"),
            (8073, true, "receiver.example:8073", "https://receiver.example:8073/"),
        ] {
            assert_eq!(out("receiver.example", port, secure), (authority.into(), link.into()));
        }
        assert_eq!(out("2003::1", 80, false).1, "http://[2003::1]/");
    }

    #[test]
    fn relays_and_all_names_below_them_are_refused() {
        for relay in RELAYS {
            for host in [relay.to_string(), format!("some.{relay}"), format!("A.b.{}.", relay.to_uppercase())] {
                for secure in [false, true] {
                    let said = Address::new(&host, 8073, secure).expect_err(&host);
                    assert!(said.contains("shared relay"), "{host}: {said}");
                }
            }
        }
        for own in ["notproxy.kiwisdr.com", "proxy.kiwisdr.com.receiver.example"] {
            assert!(Address::new(own, 8073, false).is_ok(), "only the relays themselves: {own}");
        }
    }

    fn free() -> Claim {
        Box::new(|_| Ok(()))
    }

    #[tokio::test]
    async fn an_address_that_is_taken_is_not_connected_to() {
        let ours = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let at = ours.local_addr().expect("an address");
        let taken: Claim = Box::new(move |sites| {
            assert!(!sites.is_empty() && sites.iter().all(|s| s.ip == at.ip() && s.site == at.to_string()));
            Err(Refusal::InUse)
        });
        assert_eq!(dial(&Address::here(at.port()), Reach::Here, taken).await.err(), Some(Refusal::InUse));
        ours.set_nonblocking(true).expect("set");
        assert!(ours.accept().is_err(), "nobody came");
    }

    #[test]
    fn a_site_is_a_computer_or_a_line_and_no_port() {
        let site = |at: &str| Reach::Public.site(at.parse().expect("an address"));
        assert_eq!(site("192.0.2.1:8073"), "192.0.2.1");
        assert_eq!(site("[2001:db8:1:2:3::4]:80"), "2001:db8:1:2::/64");
        assert_eq!(site("[2001:db8:1:2::9]:8073"), site("[2001:db8:1:2:3::4]:80"));
        assert_ne!(site("[2001:db8:1:3::9]:8073"), site("[2001:db8:1:2::9]:8073"));
    }

    #[tokio::test]
    async fn nothing_on_this_computer_is_reached() {
        let ours = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = ours.local_addr().expect("an address").port();
        // As if the check of the words had let it through.
        let here = Address { host: "127.0.0.1".into(), port, secure: false };
        assert!(matches!(dial(&here, Reach::Public, free()).await, Err(Refusal::Address(_))));
        ours.set_nonblocking(true).expect("set");
        assert!(ours.accept().is_err(), "nobody came");
    }

    #[tokio::test]
    async fn a_test_reaches_this_computer_and_nothing_else() {
        let ours = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = ours.local_addr().expect("an address").port();
        assert!(dial(&Address::here(port), Reach::Here, free()).await.is_ok());
        drop(ours);
        assert_eq!(
            dial(&Address::here(port), Reach::Here, free()).await.err(),
            Some(Refusal::Unreachable(Fail::Refused))
        );
        let out = Address { host: "192.0.2.1".into(), port, secure: false };
        assert!(matches!(dial(&out, Reach::Here, free()).await, Err(Refusal::Address(_))));
    }

    #[test]
    fn only_what_is_given_out_to_people_is_public() {
        let ip = |text: &str| text.parse::<IpAddr>().expect("an address");
        // The edges of each kind, so nobody's real address is needed.
        for good in [
            "1.0.0.0",
            "9.255.255.255",
            "11.0.0.0",
            "100.63.255.255",
            "100.128.0.0",
            "126.255.255.255",
            "128.0.0.0",
            "169.253.255.255",
            "172.15.255.255",
            "172.32.0.0",
            "192.0.1.0",
            "192.167.255.255",
            "192.169.0.0",
            "198.17.255.255",
            "198.20.0.0",
            "223.255.255.255",
            "2000::1",
            "2001:200::1",
            "2001:db7::1",
            "2003::1",
            "3fff:1000::1",
        ] {
            assert!(is_public(ip(good)), "{good}");
        }
        for bad in [
            "0.0.0.0",
            "0.255.255.255",
            "10.0.0.0",
            "10.255.255.255",
            "100.64.0.0",
            "100.127.255.255",
            "127.0.0.1",
            "127.255.255.255",
            "169.254.169.254",
            "172.16.0.0",
            "172.31.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.0.0",
            "192.168.255.255",
            "198.18.0.0",
            "198.19.255.255",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "239.255.255.255",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::7f00:1",
            "::ffff:127.0.0.1",
            "::ffff:9.9.9.9",
            "::ffff:0:9.9.9.9",
            "64:ff9b::9.9.9.9",
            "64:ff9b:1::1",
            "100::1",
            "2001::1",
            "2001:1ff::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "2003::5efe:10.0.0.1",
            "2003::200:5efe:10.0.0.1",
            "3fff::1",
            "3fff:fff::1",
            "4000::1",
            "5f00::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!is_public(ip(bad)), "{bad}");
        }
    }

    #[test]
    fn one_bad_address_spoils_the_name() {
        let at = |text: &str| text.parse::<SocketAddr>().expect("an address");
        assert_eq!(check(vec![], Reach::Public), Err(Refusal::Unreachable(Fail::NoName)));
        let mixed = vec![at("223.255.255.255:8073"), at("192.168.1.5:8073")];
        assert!(matches!(check(mixed, Reach::Public), Err(Refusal::Address(_))));
        let many = (1..=9).map(|n| at(&format!("127.0.0.{n}:8073"))).collect();
        assert_eq!(check(many, Reach::Here).map(|good| good.len()), Ok(TRIES));
    }

    #[test]
    fn our_own_line_is_not_elsewhere() {
        let own = |a: &str, b: &str| is_own(a.parse().expect("an address"), b.parse().expect("an address"));
        assert!(own("2001:db8:1:200::1", "2001:db8:1:2ff::9") && !own("2001:db8:1:200::1", "2001:db8:1:300::1"));
        assert!(own("192.0.2.1", "192.0.2.1") && !own("192.0.2.1", "192.0.2.2"));
    }
}
