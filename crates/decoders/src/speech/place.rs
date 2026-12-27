//! Where what is said on the air may be sent to be written down. Some of it is private,
//! so it never leaves for the internet: what the settings name is on this computer, and
//! only whoever starts the server can name another place, on a private network. That is
//! looked at each time, with the very address that is then connected to, because a name
//! can mean another one by now.

use std::{
    fmt, io,
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    str::FromStr,
    time::Duration,
};

/// A speech server from the command line: a name or an address, and its port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    host: String,
    port: u16,
}

impl FromStr for Named {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || format!("{text} is not HOST:PORT");
        let (host, port) = text.rsplit_once(':').ok_or_else(wrong)?;
        let port = port.parse().ok().filter(|p| *p != 0).ok_or_else(wrong)?;
        let inside = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
        let host = inside.unwrap_or(host);
        let is_name = |h: &str| !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        match host.parse::<IpAddr>() {
            Ok(ip) if !is_private(ip) => Err(format!("{ip} is not on a private network: {WHY}")),
            Ok(ip) if ip.is_ipv6() == inside.is_some() => Ok(Self { host: host.into(), port }),
            Err(_) if inside.is_none() && is_name(host) => Ok(Self { host: host.into(), port }),
            _ => Err(wrong()),
        }
    }
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

const WHY: &str = "what is said on the air is sent there, and some of it is private";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// From the settings: this computer and nowhere else.
    Here(SocketAddr),
    Named(Named),
}

impl Place {
    /// The error is `NotFound` if nobody knows the name, and `PermissionDenied` if
    /// nothing may be sent there.
    pub fn connect(&self, patience: Duration) -> io::Result<TcpStream> {
        self.connect_with(patience, |host, port| Ok((host, port).to_socket_addrs()?.collect()))
    }

    fn connect_with(
        &self,
        patience: Duration,
        look_up: impl Fn(&str, u16) -> io::Result<Vec<SocketAddr>>,
    ) -> io::Result<TcpStream> {
        let (all, may): (_, fn(IpAddr) -> bool) = match self {
            Self::Here(at) => (vec![*at], |ip| ip.to_canonical().is_loopback()),
            Self::Named(Named { host, port }) => {
                let all = look_up(host, *port).map_err(|e| io::Error::new(io::ErrorKind::NotFound, e))?;
                (all, is_private)
            }
        };
        let allowed = |at: SocketAddr| {
            let refuse =
                || io::Error::new(io::ErrorKind::PermissionDenied, format!("{} may not be used: {WHY}", at.ip()));
            may(at.ip()).then_some(()).ok_or_else(refuse)
        };
        // One that is elsewhere spoils them all: whoever answers for this name is not to be trusted.
        all.iter().try_for_each(|at| allowed(*at))?;
        let mut failed = io::Error::new(io::ErrorKind::NotFound, "that name has no address");
        for at in all {
            match TcpStream::connect_timeout(&at, patience) {
                Ok(stream) => return allowed(stream.peer_addr()?).map(|()| stream),
                Err(e) => failed = e,
            }
        }
        Err(failed)
    }
}

/// This computer and private networks. Not those that providers and VPNs share.
fn is_private(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io::ErrorKind, net::TcpListener};

    const PATIENCE: Duration = Duration::from_secs(1);

    fn at(text: &str) -> SocketAddr {
        text.parse().expect("an address")
    }

    #[test]
    fn a_place_is_a_name_or_a_private_address_with_a_port() {
        for good in ["speech:8178", "speech.cqusdr.internal:8178", "127.0.0.1:1", "192.168.1.5:80", "[fd00::1]:80"] {
            assert_eq!(good.parse::<Named>().expect(good).to_string(), good);
        }
        for bad in ["", "speech", ":1", "speech:0", "speech:x", "http://speech:80", "a b:1", "fd00::1:80", "[speech]:1"]
        {
            assert!(bad.parse::<Named>().is_err(), "{bad}");
        }
        for elsewhere in ["8.8.8.8:80", "100.64.0.1:80", "169.254.1.1:80", "0.0.0.0:80", "[2001:db8::1]:80"] {
            assert!(elsewhere.parse::<Named>().is_err_and(|e| e.contains("private")), "{elsewhere}");
        }
    }

    #[test]
    fn a_name_is_looked_at_again_for_every_connection() {
        let socket = TcpListener::bind("127.0.0.1:0").expect("a port");
        let here = socket.local_addr().expect("an address");
        socket.set_nonblocking(true).expect("set");
        let came = || std::iter::from_fn(|| socket.accept().ok()).count();
        let place = Place::Named("speech:8178".parse().expect("a name"));

        // It is ours at first, and somebody else's the next time.
        let asked = Cell::new(0);
        let changes = |_: &str, _: u16| {
            asked.set(asked.get() + 1);
            Ok(vec![if asked.get() == 1 { here } else { at("203.0.113.9:80") }])
        };
        assert!(place.connect_with(PATIENCE, changes).is_ok_and(|s| s.peer_addr().is_ok_and(|p| p == here)));
        assert_eq!(
            place.connect_with(PATIENCE, changes).map_err(|e| e.kind()).err(),
            Some(ErrorKind::PermissionDenied)
        );
        assert_eq!((asked.get(), came()), (2, 1));

        // One of several is enough to refuse, wherever it stands.
        for elsewhere in
            ["203.0.113.9:80", "[2001:db8::1]:80", "[::ffff:203.0.113.9]:80", "100.64.0.1:80", "0.0.0.0:80"]
        {
            for all in [vec![here, at(elsewhere)], vec![at(elsewhere), here]] {
                let no = place.connect_with(PATIENCE, |_, _| Ok(all.clone()));
                assert_eq!(no.map_err(|e| e.kind()).err(), Some(ErrorKind::PermissionDenied), "{elsewhere}");
            }
        }
        assert_eq!(came(), 0);
        for nothing in [Ok(vec![]), Err(())] {
            let no = place.connect_with(PATIENCE, |_, _| nothing.clone().map_err(|()| io::Error::other("unknown")));
            assert_eq!(no.map_err(|e| e.kind()).err(), Some(ErrorKind::NotFound));
        }
    }

    #[test]
    fn the_settings_only_ever_mean_this_computer() {
        for elsewhere in ["192.168.1.5:80", "203.0.113.9:80", "[fd00::1]:80"] {
            let no = Place::Here(at(elsewhere)).connect(PATIENCE);
            assert_eq!(no.map_err(|e| e.kind()).err(), Some(ErrorKind::PermissionDenied), "{elsewhere}");
        }
    }
}
