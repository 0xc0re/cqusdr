//! Connections to other sites: everything about them has an end.

use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(20);
const LARGEST_ANSWER: usize = 64 * 1024;

pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub kind: &'a str,
    /// More headers, each with its line end.
    pub more: &'a str,
}

pub fn connect(host: &str, port: u16, patience: Duration) -> io::Result<TcpStream> {
    let mut last = io::Error::other("its address is unknown");
    for at in (host, port).to_socket_addrs()?.take(3) {
        match TcpStream::connect_timeout(&at, patience) {
            Ok(stream) => {
                stream.set_read_timeout(Some(patience))?;
                stream.set_write_timeout(Some(patience))?;
                return Ok(stream);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Sends one request. Gives the status and what follows the headers.
pub fn ask(host: &str, port: u16, request: &Request<'_>, body: &[u8]) -> io::Result<(u16, String)> {
    ask_within(host, port, request, body, PATIENCE)
}

fn ask_within(
    host: &str,
    port: u16,
    request: &Request<'_>,
    body: &[u8],
    patience: Duration,
) -> io::Result<(u16, String)> {
    let Request { method, path, kind, more } = request;
    let mut stream = connect(host, port, patience)?;
    let head = format!(
        "{method} {path} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: cqusdr\r\nContent-Type: {kind}\r\n\
         Content-Length: {}\r\n{more}Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(&[head.as_bytes(), body].concat())?;
    let answer = whole(&mut stream, Instant::now() + patience)?;
    let answer = String::from_utf8_lossy(&answer);
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
    let status = head.split(' ').nth(1).and_then(|s| s.get(..3)?.parse().ok());
    status.map(|s| (s, body.to_owned())).ok_or_else(|| io::Error::other("its answer makes no sense"))
}

/// All it answers, unless that takes too long: one letter now and then must not keep anyone.
fn whole(stream: &mut TcpStream, until: Instant) -> io::Result<Vec<u8>> {
    let (mut answer, mut piece) = (Vec::new(), [0; 4096]);
    while answer.len() < LARGEST_ANSWER {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => answer.extend_from_slice(&piece[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(answer)
}

/// Whether nothing was there to read yet, rather than something being wrong.
pub fn is_quiet(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    #[test]
    fn a_site_that_answers_a_letter_at_a_time_is_given_up() {
        let site = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = site.local_addr().expect("an address").port();
        thread::spawn(move || {
            let (mut stream, _) = site.accept().expect("someone");
            while stream.write_all(b"H").is_ok() {
                thread::sleep(Duration::from_millis(50));
            }
        });
        let request = Request { method: "PUT", path: "/", kind: "text/plain", more: "" };
        let began = Instant::now();
        assert!(ask_within("127.0.0.1", port, &request, b"x", Duration::from_millis(400)).is_err());
        assert!(began.elapsed() < Duration::from_secs(3));
    }
}
