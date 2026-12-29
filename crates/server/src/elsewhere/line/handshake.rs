//! Asks for a websocket. Our own few lines, because the library takes an answer in
//! HTTP/1.0 for a broken one, and a ban must not look like that.

use super::super::{Fail, Refusal, dial::Address};
use std::io::ErrorKind;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};

const LONGEST_HEAD: usize = 16 * 1024;

/// The caller limits the time.
pub async fn ask<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    address: &Address,
    path: &str,
    config: WebSocketConfig,
) -> Result<WebSocketStream<S>, Refusal> {
    let host = address.authority();
    let key = generate_key();
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n\r\n",
        super::NAME
    );
    stream.write_all(request.as_bytes()).await.map_err(|_| Refusal::HungUp)?;
    let (mut answer, mut piece) = (Vec::new(), [0; 2048]);
    let end = loop {
        // The end may lie across two pieces.
        let from = answer.len().saturating_sub(3);
        let came = match stream.read(&mut piece).await {
            Ok(came) => came,
            Err(e) if e.kind() == super::meter::TOO_MUCH => return Err(Refusal::Stranger),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => 0,
        };
        if came == 0 {
            // Some say no and hang up without finishing.
            return Err(if answer.is_empty() { Refusal::HungUp } else { refusal(&answer) });
        }
        answer.extend_from_slice(&piece[..came]);
        if let Some(at) = answer[from..].windows(4).position(|w| w == b"\r\n\r\n") {
            break from + at + 4;
        }
        if answer.len() > LONGEST_HEAD {
            return Err(Refusal::Stranger);
        }
    };
    let head = &answer[..end];
    if status(head) != Some(101) {
        return Err(refusal(head));
    }
    let accept = derive_accept_key(key.as_bytes());
    let head = String::from_utf8_lossy(head);
    let fits = |line: &str| {
        line.split_once(':')
            .is_some_and(|(name, value)| name.eq_ignore_ascii_case("Sec-WebSocket-Accept") && value.trim() == accept)
    };
    if !head.lines().any(fits) {
        return Err(Refusal::Stranger);
    }
    Ok(WebSocketStream::from_partially_read(stream, answer.split_off(end), Role::Client, Some(config)).await)
}

pub fn status(head: &[u8]) -> Option<u16> {
    let line = head.split(|b| *b == b'\r').next()?;
    let line = std::str::from_utf8(line).ok()?.strip_prefix("HTTP/1.")?;
    line.split(' ').nth(1)?.parse().ok()
}

pub fn refusal(head: &[u8]) -> Refusal {
    match status(head) {
        Some(status @ 300..=399) => Refusal::Redirect(status),
        Some(status @ (403 | 404)) => Refusal::Shut(status),
        Some(429) => Refusal::TooMany,
        // From what stands before a site that is off.
        Some(status @ 502..=504) => Refusal::Unreachable(Fail::Http(status)),
        _ => Refusal::Stranger,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_answer_means() {
        let means = |line: &str| refusal(line.as_bytes());
        assert_eq!(means("HTTP/1.0 404 Not Found\r\n\r\n"), Refusal::Shut(404));
        assert_eq!(means("HTTP/1.1 403\r\n"), Refusal::Shut(403));
        assert_eq!(means("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1/\r\n\r\n"), Refusal::Redirect(302));
        assert_eq!(means("HTTP/1.1 503 Busy\r\n\r\n"), Refusal::Unreachable(Fail::Http(503)));
        assert_eq!(means("HTTP/1.1 429 Slow down\r\n\r\n"), Refusal::TooMany);
        for odd in ["", "HTTP/1.1", "HTTP/1.1 x", "SSH-2.0-x\r\n", "HTTP/1.1 200 OK\r\n\r\n", "HTTP/1.1 99999 \r\n"] {
            assert_eq!(means(odd), Refusal::Stranger, "{odd}");
        }
    }

    /// What we make of an answer. `KEY` in it is the right one.
    async fn answered(answer: &str) -> Result<WebSocketStream<tokio::io::DuplexStream>, Refusal> {
        let (mut there, here) = tokio::io::duplex(1 << 20);
        let address = Address::new("receiver.example", 80, false).expect("an address");
        let asked = async {
            let mut asked = Vec::new();
            while !asked.ends_with(b"\r\n\r\n") {
                asked.push(there.read_u8().await.expect("a request"));
            }
            let asked = String::from_utf8(asked).expect("text");
            assert!(asked.starts_with("GET /ws/ HTTP/1.1\r\nHost: receiver.example\r\nUser-Agent: cqusdr\r\n"));
            let key = asked.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key: ")).expect("a key");
            let answer = answer.replace("KEY", &derive_accept_key(key.as_bytes()));
            there.write_all(answer.as_bytes()).await.expect("room");
            drop(there);
        };
        tokio::join!(ask(here, &address, "/ws/", WebSocketConfig::default()), asked).0
    }

    #[tokio::test]
    async fn only_a_right_answer_opens_it() {
        for version in ["1.0", "1.1"] {
            // The first message comes in the same breath.
            let answer = format!("HTTP/{version} 101 Yes\r\nsec-websocket-accept: KEY\r\n\r\n\u{1}\u{2}Hi");
            let mut socket = answered(&answer).await.expect("a websocket");
            let first = futures_util::StreamExt::next(&mut socket).await;
            assert!(first.is_some(), "HTTP/{version}");
        }
        let long = format!("HTTP/1.1 101 Yes\r\n{}", "X: y\r\n".repeat(100_000));
        for (answer, want) in [
            ("HTTP/1.1 101 Yes\r\n\r\n", Refusal::Stranger),
            ("HTTP/1.1 101 Yes\r\nSec-WebSocket-Accept: x\r\n\r\n", Refusal::Stranger),
            (&long, Refusal::Stranger),
            ("HTTP/1.0 404 No", Refusal::Shut(404)),
            ("", Refusal::HungUp),
        ] {
            assert_eq!(answered(answer).await.err(), Some(want));
        }
    }
}
