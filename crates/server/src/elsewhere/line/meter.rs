//! How much may come in how short a time.

use std::{
    io,
    pin::Pin,
    task::{Context, Poll, ready},
    time::Instant,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// The error of a stream that brought too much.
pub const TOO_MUCH: io::ErrorKind = io::ErrorKind::QuotaExceeded;

/// So much each second in the long run, and `most` at once after a pause.
#[derive(Debug, Clone)]
pub struct Allowance {
    left: f64,
    most: f64,
    each_second: f64,
    at: Instant,
}

impl Allowance {
    pub fn new(each_second: f64, most: f64) -> Self {
        Self { left: most, most, each_second, at: Instant::now() }
    }

    /// So much in all.
    pub fn once(amount: usize) -> Self {
        Self::new(0.0, amount as f64)
    }

    /// For the line below TLS, if this is for what comes out of it. A record of a few hundred
    /// bytes has 22 more, and at the beginning there are certificates.
    pub fn below_tls(&self) -> Self {
        Self::new(2.0 * self.each_second, 2.0 * self.most + f64::from(64 << 10))
    }

    /// From now on no more is left than this. More comes with time.
    pub fn leave(&mut self, most: f64) {
        self.left = self.left.min(most);
    }

    /// False if that was too much.
    pub fn take(&mut self, amount: usize, now: Instant) -> bool {
        let time = now.saturating_duration_since(self.at).as_secs_f64();
        self.at = now;
        self.left = (self.left + time * self.each_second).min(self.most) - amount as f64;
        self.left >= 0.0
    }
}

/// A stream that fails with [`TOO_MUCH`]. It counts below the messages, so that nothing
/// one is wrapped in or cut into comes for free. With TLS there is another one below that,
/// since a record may be padding and nothing else.
pub struct Metered<S> {
    stream: S,
    allowance: Allowance,
}

impl<S> Metered<S> {
    pub fn new(stream: S, allowance: Allowance) -> Self {
        Self { stream, allowance }
    }

    /// Count this much more, for the work and not for the bytes.
    pub fn charge(&mut self, amount: usize) -> bool {
        self.allowance.take(amount, Instant::now())
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Metered<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.stream).poll_read(cx, buf))?;
        let came = buf.filled().len() - before;
        if self.charge(came) {
            return Poll::Ready(Ok(()));
        }
        // Whoever reads counts on nothing being there with an error.
        buf.set_filled(before);
        Poll::Ready(Err(TOO_MUCH.into()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Metered<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn a_pause_gives_back_what_was_taken_but_no_more() {
        let mut allowance = Allowance::new(100.0, 200.0);
        let now = allowance.at;
        assert!(allowance.take(200, now) && !allowance.take(1, now));
        let later = now + Duration::from_secs(3600);
        assert!(allowance.take(200, later) && !allowance.take(1, later));
        // The clock of some computers steps back a little.
        assert!(!allowance.take(0, now));
        allowance.leave(50.0);
        assert!(!allowance.take(0, now), "that gives nothing back");
    }

    #[tokio::test]
    async fn too_much_is_an_error_and_not_a_wait() {
        let (mut there, here) = tokio::io::duplex(1 << 20);
        let mut here = Metered::new(here, Allowance::new(1.0, 1000.0));
        there.write_all(&[0; 5000]).await.expect("room");
        let error = here.read_to_end(&mut Vec::new()).await.expect_err("too much");
        assert_eq!(error.kind(), TOO_MUCH);
    }
}
