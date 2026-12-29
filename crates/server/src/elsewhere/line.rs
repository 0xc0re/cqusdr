//! One connection to a computer of somebody else, for every kind of receiver and for the lists
//! of them. What to say there is up to whoever asks for it. All that comes is counted.

pub(super) mod handshake;
#[cfg(test)]
pub mod made_up;
pub mod meter;
mod tls;

use super::{
    Claim, Fail, Refusal,
    dial::{Address, PATIENCE, Reach, dial},
};
use meter::{Allowance, Metered};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::{Instant, timeout, timeout_at},
};
use tokio_tungstenite::{WebSocketStream, tungstenite::protocol::WebSocketConfig};

/// What we call ourselves, everywhere.
pub const NAME: &str = "cqusdr";

/// Whatever carries bytes both ways.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
/// With or without encryption.
pub type Stream = Box<dyn Io>;

/// How much may come, in bytes.
#[derive(Debug, Clone, Copy)]
pub struct LineLimits {
    /// In one message.
    pub message: usize,
    /// In the long run.
    pub each_second: usize,
    /// After a pause.
    pub at_once: usize,
}

/// Look up, check, claim and connect, see [`dial`], and encrypt if the address says so. All
/// of it within [`PATIENCE`]. Nothing of ours is sent yet. The caller counts what comes, and
/// `most` is what it will take: only this can count what TLS adds to it.
pub async fn reach(address: &Address, reach: Reach, claim: Claim, most: Allowance) -> Result<Stream, Refusal> {
    if !address.is_secure() {
        return Ok(Box::new(dial(address, reach, claim).await?));
    }
    let end = Instant::now() + PATIENCE;
    let mute = Refusal::Unreachable(Fail::Mute);
    // First, so that nobody is bothered whom we couldn't trust anyway.
    let trust = timeout_at(end, tls::trust()).await.unwrap_or(Err(mute.clone()))?;
    let stream = Metered::new(dial(address, reach, claim).await?, most.below_tls());
    timeout_at(end, tls::wrap(stream, address.host(), trust)).await.unwrap_or(Err(mute))
}

/// The same and then a websocket at `path`, for which there is as much time again.
pub async fn open(
    address: &Address,
    reach: Reach,
    claim: Claim,
    path: &str,
    limits: LineLimits,
) -> Result<WebSocketStream<Metered<Stream>>, Refusal> {
    let allowance = Allowance::new(limits.each_second as f64, limits.at_once as f64);
    let stream = Metered::new(self::reach(address, reach, claim, allowance.clone()).await?, allowance);
    let config = WebSocketConfig::default()
        .read_buffer_size(32 << 10)
        .write_buffer_size(4 << 10)
        .max_write_buffer_size(64 << 10)
        .max_message_size(Some(limits.message))
        .max_frame_size(Some(limits.message));
    let asked = handshake::ask(stream, address, path, config);
    timeout(PATIENCE, asked).await.unwrap_or(Err(Refusal::Unreachable(Fail::Mute)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elsewhere::list::{Kind, Place};

    #[tokio::test]
    async fn an_https_place_never_gets_a_plain_connection() {
        let there = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = there.local_addr().expect("an address").port();
        let place = Place {
            id: "one".into(),
            name: "One".into(),
            kind: Kind::OpenWebRx,
            host: "receiver.example".into(),
            port,
            secure: true,
        };
        let address = Reach::Here.address(&place).expect("here");
        let limits = LineLimits { message: 1000, each_second: 1000, at_once: 1000 };
        let came = tokio::spawn(async move {
            let (mut stream, _) = there.accept().await.expect("somebody");
            let mut all = Vec::new();
            let _ = tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut all).await;
            all
        });
        // Whoever never answers is not waited for any longer than without encryption.
        let began = Instant::now();
        let said = open(&address, Reach::Here, Box::new(|_| Ok(())), "/ws/", limits).await.err();
        assert_eq!(said, Some(Refusal::Unreachable(Fail::Mute)));
        assert!(began.elapsed() < PATIENCE + std::time::Duration::from_secs(2));
        let came = came.await.expect("no panic");
        assert_eq!(came.first(), Some(&0x16), "the beginning of TLS, and no request");
    }
}
