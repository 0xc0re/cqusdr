//! Talks to whisper.cpp's own server, over plain HTTP. It goes where [`Place`] lets it and
//! nowhere else: it knows of no proxies, and an answer that points elsewhere is an error.

use super::{RATE, place::Place};
use serde::Deserialize;
use std::{
    io::{self, Read, Write},
    net::SocketAddr,
    time::Duration,
};

const PATIENCE: Duration = Duration::from_secs(20);
const LARGEST_ANSWER: u64 = 1 << 20;
const BOUNDARY: &str = "cqusdr-7d1f3a";
/// Above this Whisper itself doubts that anyone spoke.
const NO_SPEECH: f32 = 0.6;
/// Average confidence below which a sentence is mostly guesses.
const GUESSING: f32 = -1.0;
/// Learned from the ends of videos, and "heard" in static.
const MADE_UP: [&str; 6] =
    ["thanks for watching", "thank you for watching", "subscribe", "subtitles by", "see you next time", "www."];

pub struct Heard {
    /// Seconds into the piece.
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub sure: f32,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    segments: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    #[serde(default)]
    text: String,
    #[serde(default)]
    words: Vec<Part>,
    #[serde(default)]
    avg_logprob: f32,
    #[serde(default)]
    no_speech_prob: f32,
}

/// A word or a piece of one; only the first piece of a word has a space before it.
#[derive(Deserialize)]
struct Part {
    word: String,
    start: f64,
    #[serde(default)]
    end: f64,
    probability: f32,
}

pub fn answers(server: &Place) -> io::Result<()> {
    server.connect(Duration::from_millis(200)).map(drop)
}

pub fn ask(server: &Place, audio: &[f32]) -> io::Result<Vec<Heard>> {
    let mut stream = server.connect(Duration::from_secs(1))?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(&request(stream.peer_addr()?, audio))?;
    let mut reply = Vec::new();
    stream.take(LARGEST_ANSWER).read_to_end(&mut reply)?;
    read(&reply)
}

fn request(server: SocketAddr, audio: &[f32]) -> Vec<u8> {
    // Looking only as far as there is sound takes a fifth of the time: 50
    // steps are one second, plus some room.
    let steps = (audio.len() / (RATE as usize / 50) + 64).min(1500);
    let mut body = Vec::new();
    for (name, value) in
        [("response_format", "verbose_json"), ("temperature", "0.0"), ("audio_ctx", &steps.to_string())]
    {
        body.extend(
            format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes(),
        );
    }
    let head = "Content-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\n";
    body.extend(format!("--{BOUNDARY}\r\n{head}").bytes());
    body.extend(crate::host::wav_file(audio, RATE));
    body.extend(format!("\r\n--{BOUNDARY}--\r\n").bytes());
    let mut request = format!(
        "POST /inference HTTP/1.1\r\nHost: {server}\r\nConnection: close\r\nContent-Type: multipart/form-data; boundary={BOUNDARY}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    request.extend(body);
    request
}

fn read(reply: &[u8]) -> io::Result<Vec<Heard>> {
    let bad = |why: &str| io::Error::other(format!("the speech server {why}"));
    let split = reply.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| bad("sent no answer"))?;
    if !reply.starts_with(b"HTTP/1.1 200") {
        return Err(bad("refused the request"));
    }
    let answer: Answer = serde_json::from_slice(&reply[split + 4..]).map_err(|_| bad("sent something unreadable"))?;
    let believed = answer.segments.into_iter().filter(Segment::is_believable);
    Ok(join(believed.flat_map(|s| s.words)))
}

impl Segment {
    fn is_believable(&self) -> bool {
        let text = self.text.trim().to_lowercase();
        // Things like [BLANK_AUDIO] and (static) are not words.
        let aside = text.starts_with(['[', '(', '*', '♪']);
        !aside
            && self.no_speech_prob <= NO_SPEECH
            && self.avg_logprob >= GUESSING
            && !MADE_UP.iter().any(|m| text.contains(m))
    }
}

/// Whisper may break off in the middle of a word, even between sentences.
fn join(parts: impl Iterator<Item = Part>) -> Vec<Heard> {
    let mut words: Vec<Heard> = Vec::new();
    for part in parts {
        let text = part.word.trim();
        if text.is_empty() {
            continue;
        }
        match words.last_mut() {
            Some(word) if !part.word.starts_with(char::is_whitespace) => {
                word.text.push_str(text);
                word.end = word.end.max(part.end);
                if text.chars().any(char::is_alphanumeric) {
                    word.sure = word.sure.min(part.probability);
                }
            }
            _ => {
                let start = part.start.max(0.0);
                words.push(Heard { start, end: part.end.max(start), text: text.into(), sure: part.probability });
            }
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn texts(json: &str) -> Vec<(String, f32)> {
        let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{json}");
        read(reply.as_bytes()).expect("readable").into_iter().map(|h| (h.text, h.sure)).collect()
    }

    #[test]
    fn pieces_of_words_are_joined() {
        let json = r#"{"segments":[{"text":" Hello there.","avg_logprob":-0.2,"no_speech_prob":0.1,"words":[
            {"word":" Hel","start":0.1,"end":0.2,"probability":0.9},{"word":"lo","start":0.2,"end":0.3,"probability":0.4},
            {"word":" the","start":0.4,"end":0.6,"probability":0.8}]},
            {"text":"re.","avg_logprob":-0.1,"words":[{"word":"re","start":0.6,"end":0.7,"probability":0.7},{"word":".","start":0.7,"end":0.7,"probability":0.1}]}]}"#;
        assert_eq!(texts(json), [("Hello".into(), 0.4), ("there.".into(), 0.7)]);
    }

    #[test]
    fn inventions_are_dropped() {
        let one = |text: &str, sure: f32, silent: f32| {
            format!(
                r#"{{"segments":[{{"text":"{text}","avg_logprob":{sure},"no_speech_prob":{silent},"words":[{{"word":" {text}","start":0,"end":1,"probability":0.9}}]}}]}}"#
            )
        };
        assert_eq!(texts(&one("Good morning", -0.3, 0.1)).len(), 1);
        for (text, sure, silent) in [
            ("Good morning", -1.4, 0.1),
            ("Good morning", -0.3, 0.8),
            ("Thanks for watching!", -0.3, 0.1),
            ("[static]", -0.1, 0.1),
        ] {
            assert!(texts(&one(text, sure, silent)).is_empty(), "{text}");
        }
    }

    #[test]
    fn it_never_follows_to_another_place() {
        let (socket, other) = (TcpListener::bind("127.0.0.1:0"), TcpListener::bind("127.0.0.1:0"));
        let (socket, other) = (socket.expect("a port"), other.expect("a port"));
        let at = |socket: &TcpListener| socket.local_addr().expect("an address");
        let (here, elsewhere) = (at(&socket), at(&other));
        let answers = std::thread::spawn(move || {
            let (mut client, _) = socket.accept().expect("somebody");
            let mut asked = Vec::new();
            while !asked.ends_with(format!("--{BOUNDARY}--\r\n").as_bytes()) {
                let mut some = [0; 4096];
                let n = client.read(&mut some).expect("a request");
                asked.extend(&some[..n]);
            }
            write!(client, "HTTP/1.1 307 Go\r\nLocation: http://{elsewhere}/inference\r\n\r\n").expect("sent");
        });
        assert!(ask(&Place::Here(here), &[0.0; 1600]).is_err());
        answers.join().expect("no crash");
        other.set_nonblocking(true).expect("set");
        assert!(other.accept().is_err(), "somebody followed");
    }

    #[test]
    fn a_broken_server_is_an_error_and_not_a_crash() {
        assert!(read(b"").is_err());
        assert!(read(b"HTTP/1.1 500 No\r\n\r\n{}").is_err());
        assert!(read(b"HTTP/1.1 200 OK\r\n\r\n<html>").is_err());
        assert!(read(b"HTTP/1.1 200 OK\r\n\r\n{}").is_ok_and(|w| w.is_empty()));
    }
}
