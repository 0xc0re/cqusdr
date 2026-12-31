//! Who is really connecting, and from which page.

use axum::http::{HeaderMap, header};
use std::net::{IpAddr, Ipv6Addr};

/// The address limits are counted against. X-Forwarded-For is believed only as
/// far as it was written by proxies we trust.
pub fn client(peer: IpAddr, headers: &HeaderMap, trusted: &[IpAddr]) -> IpAddr {
    let trusts = |ip: &IpAddr| trusted.iter().any(|t| t.to_canonical() == *ip);
    let mut client = peer.to_canonical();
    // One odd byte must not hide what the proxy wrote behind it.
    let lines: Vec<_> =
        headers.get_all("x-forwarded-for").iter().map(|v| String::from_utf8_lossy(v.as_bytes())).collect();
    let joined = lines.join(",");
    let mut hops = joined.rsplit(',').map(str::trim);
    while trusts(&client) {
        match hops.next().map(str::parse::<IpAddr>) {
            Some(Ok(ip)) => client = ip.to_canonical(),
            _ => break,
        }
    }
    network(client)
}

/// Whether this came through a proxy of the owner's own that isn't among those we
/// trust. From the internet anyone can say so, which means nothing.
pub fn is_unlisted_proxy(peer: IpAddr, headers: &HeaderMap, trusted: &[IpAddr]) -> bool {
    let peer = peer.to_canonical();
    headers.contains_key("x-forwarded-for") && is_near(peer) && !trusted.iter().any(|t| t.to_canonical() == peer)
}

/// Whether this came from near without a proxy's word for whom.
pub fn is_direct(peer: IpAddr, headers: &HeaderMap) -> bool {
    !headers.contains_key("x-forwarded-for") && is_near(peer.to_canonical())
}

/// One home usually has a whole IPv6 /64, so that counts as one address.
pub fn network(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => {
            let s = v6.segments();
            Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0).into()
        }
    }
}

/// The networks an address belongs to, as address and prefix length, and how
/// many times one address's share each may use. Providers give a home anything
/// from an IPv6 /64 to a /48, so one person can hold thousands of /64s.
pub fn networks(ip: IpAddr) -> Vec<((IpAddr, u8), u32)> {
    match ip {
        IpAddr::V4(_) => vec![((ip, 32), 1)],
        IpAddr::V6(v6) => {
            let part = |length: u8| Ipv6Addr::from_bits(v6.to_bits() & (u128::MAX << (128 - length))).into();
            [(64, 1), (56, 2), (48, 4)].map(|(length, times)| ((part(length), length), times)).into()
        }
    }
}

/// The most that can belong to one home. Used where one person gets one say.
pub fn home(ip: IpAddr) -> IpAddr {
    networks(ip).last().map_or(ip, |((widest, _), _)| *widest)
}

/// This computer or a network at home, which no address on the internet can claim.
/// IPv6 addresses may be cut to their first half already.
pub fn is_near(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            // The last is for home networks joined over the internet, and for providers' own.
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || (a == 100 && b & 0xC0 == 64)
        }
        IpAddr::V6(ip) => ip.is_unspecified() || ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

/// Enough of an address to tell two visitors apart, and not where they are.
pub fn shortened(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(ip) => format!("{}.{}.x.x", ip.octets()[0], ip.octets()[1]),
        IpAddr::V6(ip) => format!("{:x}:{:x}:…", ip.segments()[0], ip.segments()[1]),
    }
}

/// Whether the visitor reached the proxy over HTTPS.
pub fn is_https(peer: IpAddr, headers: &HeaderMap, trusted: &[IpAddr]) -> bool {
    trusted.iter().any(|t| t.to_canonical() == peer.to_canonical())
        && headers.get("x-forwarded-proto").is_some_and(|p| p.as_bytes() == b"https")
}

/// Browsers always say which page opened a websocket. Only our own may.
pub fn origin_allowed(headers: &HeaderMap, origins: &[String]) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return false };
    if origins.iter().any(|o| o.trim_end_matches('/').eq_ignore_ascii_case(origin)) {
        return true;
    }
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    let page = origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://"));
    matches!((host, page), (Some(host), Some(page)) if host.eq_ignore_ascii_case(page))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in pairs {
            map.append(*k, v.parse().expect("header"));
        }
        map
    }
    fn ip(s: &str) -> IpAddr {
        s.parse().expect("address")
    }

    #[test]
    fn a_proxy_that_is_not_listed_is_noticed() {
        let (h, near) = (headers(&[("x-forwarded-for", "6.6.6.6")]), ip("::ffff:172.18.0.1"));
        assert!(is_unlisted_proxy(near, &h, &[]) && is_unlisted_proxy(near, &h, &[ip("127.0.0.1")]));
        assert!(!is_unlisted_proxy(near, &h, &[ip("172.18.0.1")]), "it is listed");
        assert!(!is_unlisted_proxy(near, &headers(&[]), &[]), "no proxy");
        assert!(!is_unlisted_proxy(ip("9.9.9.9"), &h, &[]), "a stranger who makes it up");
    }

    #[test]
    fn forwarded_addresses_need_a_trusted_proxy() {
        let h = headers(&[("x-forwarded-for", "6.6.6.6, 9.9.9.9")]);
        assert_eq!(client(ip("1.2.3.4"), &h, &[]), ip("1.2.3.4"));
        // The leftmost entry is whatever the visitor claims, so it is ignored.
        assert_eq!(client(ip("10.0.0.1"), &h, &[ip("10.0.0.1")]), ip("9.9.9.9"));
        assert_eq!(client(ip("::ffff:10.0.0.1"), &h, &[ip("10.0.0.1"), ip("9.9.9.9")]), ip("6.6.6.6"));
        let junk = headers(&[("x-forwarded-for", "hello")]);
        assert_eq!(client(ip("10.0.0.1"), &junk, &[ip("10.0.0.1")]), ip("10.0.0.1"));
    }

    #[test]
    fn an_odd_byte_does_not_hide_a_visitor() {
        let proxy = ip("127.0.0.1");
        for line in [&b"\xff, 203.0.113.9"[..], b"6.6.6.6\xff, 203.0.113.9", b"\x80,\xfe\xff,203.0.113.9"] {
            let mut h = HeaderMap::new();
            h.append("x-forwarded-for", axum::http::HeaderValue::from_bytes(line).expect("header"));
            assert_eq!(client(proxy, &h, &[proxy]), ip("203.0.113.9"));
        }
    }

    #[test]
    fn ipv6_neighbors_count_together() {
        let none = HeaderMap::new();
        assert_eq!(client(ip("2001:db8:1:2:3::1"), &none, &[]), client(ip("2001:db8:1:2:ffff::9"), &none, &[]));
    }

    #[test]
    fn a_home_is_one_whatever_its_provider_gave_it() {
        assert_eq!(home(ip("2001:db8:1:2::")), home(ip("2001:db8:1:ff02::")));
        assert_ne!(home(ip("2001:db8:1::")), home(ip("2001:db8:2::")));
        assert_eq!(home(ip("10.0.0.7")), ip("10.0.0.7"));
        let widths: Vec<_> = networks(ip("2001:db8:1:203::")).into_iter().map(|(n, _)| n).collect();
        assert_eq!(widths, [(ip("2001:db8:1:203::"), 64), (ip("2001:db8:1:200::"), 56), (ip("2001:db8:1::"), 48)]);
    }

    #[test]
    fn home_is_near_and_the_internet_is_not() {
        for near in
            ["127.0.0.1", "192.168.1.1", "10.1.2.3", "172.18.0.1", "100.64.0.1", "::1", "::", "fd12::1", "fe80::"]
        {
            assert!(is_near(ip(near)), "{near}");
        }
        for far in ["203.0.113.1", "100.128.0.1", "100.63.0.1", "172.32.0.1", "0.0.0.0", "2001:db8::1", "fec0::1"] {
            assert!(!is_near(ip(far)), "{far}");
        }
        // The machine itself, over IPv6, as limits count it.
        assert!(is_near(client(ip("::1"), &HeaderMap::new(), &[])));
        assert_eq!(
            (shortened(ip("203.0.113.9")), shortened(ip("2001:db8:1::"))),
            ("203.0.x.x".into(), "2001:db8:…".into())
        );
    }

    #[test]
    fn only_our_own_pages_may_connect() {
        let ours = |o: &str| {
            origin_allowed(&headers(&[("host", "radio.test:8095"), ("origin", o)]), &["https://cq.example/".into()])
        };
        assert!(ours("http://radio.test:8095"));
        assert!(ours("https://cq.example"));
        assert!(!ours("http://evil.test"));
        assert!(!ours("null"));
        assert!(!ours("http://radio.test:8095.evil.test"));
        assert!(!origin_allowed(&headers(&[("host", "radio.test")]), &[]));
    }
}
