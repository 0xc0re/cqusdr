//! Ports without passwords: who may connect, and how many at once.

use crate::{
    address::shortened,
    limits::{Slots, Who},
};
use std::{future::Future, net::IpAddr, sync::Arc, time::Duration};
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::sleep,
};

/// Serve everyone from the owner's own network, no more than there are slots.
/// Hanging up is the only answer these protocols have for the others. Whoever is
/// there is cut off when this is dropped.
pub async fn accept<F>(socket: TcpListener, room: Arc<Slots>, serve: impl Fn(TcpStream) -> F)
where
    F: Future<Output = ()> + Send + 'static,
{
    let mut here = JoinSet::new();
    loop {
        let accepted = tokio::select! {
            accepted = socket.accept() => accepted,
            Some(_) = here.join_next() => continue,
        };
        let (stream, peer) = match accepted {
            Ok(accepted) => accepted,
            Err(e) => {
                tracing::warn!("cannot accept a program: {e}");
                sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let ip = peer.ip().to_canonical();
        if !is_near(ip) {
            tracing::warn!("{}", turned_away(ip));
            // Whoever keeps trying shall not fill the log.
            sleep(Duration::from_millis(200)).await;
            continue;
        }
        let Ok(slot) = room.take(Who::Visitor(ip)) else { continue };
        let _ = stream.set_nodelay(true);
        let work = serve(stream);
        here.spawn(async move {
            let _slot = slot;
            work.await;
        });
    }
}

/// For the log, which is on the disk.
fn turned_away(ip: IpAddr) -> String {
    format!("a program at {} is not on your own network, so it is turned away", shortened(ip))
}

/// This machine and private networks, with those of providers and VPNs that share
/// 100.64.0.0/10. Never an address from the internet, should a router let one in.
fn is_near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_has_only_the_beginning_of_an_address() {
        for (ip, shown) in [("203.0.113.77", "203.0.x.x"), ("2001:db8:1:2::77", "2001:db8:…")] {
            let line = turned_away(ip.parse().expect("address"));
            assert_eq!(line, format!("a program at {shown} is not on your own network, so it is turned away"));
        }
    }

    #[test]
    fn only_the_owners_own_network_gets_in() {
        let near = |s: &str| is_near(s.parse().expect("address"));
        assert!(
            ["127.0.0.1", "192.168.1.9", "10.1.2.3", "172.20.0.1", "100.90.1.1", "::1", "fd00::1", "fe80::1"]
                .into_iter()
                .all(near)
        );
        assert!(!["8.8.8.8", "172.32.0.1", "100.128.0.1", "2001:db8::1", "0.0.0.0"].into_iter().any(near));
    }
}
