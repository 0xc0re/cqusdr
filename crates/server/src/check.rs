//! Whether a station has all it needs, a line for each thing: `cqusdr --check`, and
//! "Check this station" under Overview.
//!
//! It changes nothing. A radio is only read while no server has it; otherwise the
//! server is asked how the radio is.

mod place;
mod programs;
mod radios;

use crate::{
    args::{Args, Source},
    hub::Hub,
    settings,
};
use axum::{
    Json,
    extract::{Request, State as Shared},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use place::Server;
use serde::Serialize;
use std::{
    fmt,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use tokio::sync::Semaphore;

/// No line gets longer than this, whatever a program or a file has to say.
const LONGEST: usize = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "CheckState"))]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ok,
    /// Not there, which may be as the owner wants it.
    Missing,
    /// Something that is set up and can't work like this.
    Wrong,
    /// Not looked at, for the reason given.
    Skipped,
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(match self {
            Self::Ok => "ok",
            Self::Missing => "missing",
            Self::Wrong => "wrong",
            Self::Skipped => "skipped",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "CheckLine"))]
pub struct Line {
    pub state: State,
    pub what: String,
    pub why: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub todo: Option<String>,
}

impl Line {
    fn new(state: State, what: &str, why: impl AsRef<str>) -> Self {
        Self { state, what: plain(what), why: sentence(why.as_ref()), todo: None }
    }
    fn ok(what: &str, why: impl AsRef<str>) -> Self {
        Self::new(State::Ok, what, why)
    }
    fn missing(what: &str, why: impl AsRef<str>) -> Self {
        Self::new(State::Missing, what, why)
    }
    fn wrong(what: &str, why: impl AsRef<str>) -> Self {
        Self::new(State::Wrong, what, why)
    }
    fn skipped(what: &str, why: impl AsRef<str>) -> Self {
        Self::new(State::Skipped, what, why)
    }
    fn todo(mut self, todo: impl AsRef<str>) -> Self {
        self.todo = Some(sentence(todo.as_ref()));
        self
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:<8} {}: {}", self.state, self.what, self.why)?;
        self.todo.iter().try_for_each(|todo| write!(f, " {todo}"))
    }
}

/// On one line and without anything that a terminal would obey.
fn plain(text: &str) -> String {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > LONGEST { text.chars().take(LONGEST - 1).chain(['…']).collect() } else { text }
}

/// Ends as a sentence does. Whoever writes one begins it with a capital, unless it begins with a name or a path.
fn sentence(text: &str) -> String {
    let mut text = plain(text);
    if !text.ends_with(['.', '!', '?', '…']) {
        text.push('.');
    }
    text
}

/// 2,400,000 is easier to read than 2400000.
fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// "a, b and c"
fn joined(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [all @ .., last] => format!("{} and {last}", all.join(", ")),
    }
}

/// An error with its reasons. What a mistake in a settings file is, without a drawing of the line it is in.
fn reasons(error: &anyhow::Error) -> String {
    let one = |e: &(dyn std::error::Error + 'static)| match e.downcast_ref::<toml::de::Error>() {
        Some(e) => {
            let text = e.to_string();
            let place = text.lines().next().and_then(|l| l.split_once(" at ")).map(|(_, place)| format!("{place}, "));
            format!("{}{}", place.unwrap_or_default(), e.message())
        }
        None => e.to_string(),
    };
    error.chain().map(one).collect::<Vec<_>>().join(": ")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "CheckReport"))]
pub struct Report {
    pub lines: Vec<Line>,
}

impl Report {
    pub fn is_wrong(&self) -> bool {
        self.lines.iter().any(|l| l.state == State::Wrong)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.lines.iter().try_for_each(|line| writeln!(f, "{line}"))
    }
}

/// From the command line, for a server that would be started with these options.
pub fn run(args: &Args) -> Report {
    let data = absolute(&args.data);
    let server = Server::look(&data, args.listen);
    let mut lines = place::folder(&data, &server);
    let (line, known) = place::settings(&data, matches!(args.source, Source::RtlTcp { .. }));
    lines.push(line);
    lines.push(place::address(args.listen, &data, &server));
    lines.extend(radios::outside(args, known.as_ref().map(|k| &k.radios), &server));
    lines.extend(programs::decoders(known.as_ref().map(|k| &k.radios)));
    lines.extend(programs::voice(cq_decoders::voice::find_missing));
    let speech = known.as_ref().and_then(|k| k.config.speech);
    lines.extend(programs::captions(args.speech.clone(), speech, true));
    if let Some(known) = &known {
        lines.extend(place::proxy(args.listen, &known.config.trusted_proxies));
    }
    Report { lines }
}

/// From the page of a server that runs.
fn inside(hub: &Hub) -> Report {
    let data = absolute(&hub.data);
    let mut lines = place::folder(&data, &Server::itself());
    let (line, known) = place::settings(&data, false);
    lines.push(line);
    let options = hub.options();
    let listens = hub.check.at.get().copied();
    if let Some(at) = listens {
        lines.push(Line::ok("Address", format!("This server answers at http://{at}")));
    }
    lines.extend(radios::inside(hub));
    lines.extend(programs::decoders(known.as_ref().map(|k| &k.radios)));
    lines.extend(programs::voice(|| {
        // What counts is what was found at the start, but a program that no longer answers has to be told.
        cq_decoders::voice::find_missing().map(|_| cq_decoders::voice::missing().to_vec())
    }));
    let given = cq_decoders::given_speech_server();
    let has_answered = given.as_ref().is_none_or(|g| g.answers.is_some());
    let named = given.and_then(|g| g.name.parse().ok());
    lines.extend(programs::captions(named, options.speech, has_answered));
    if let Some(at) = listens {
        lines.extend(place::proxy(at, &options.trusted_proxies));
    }
    Report { lines }
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.into())
}

/// What the page needs for it.
pub struct Desk {
    /// Where this server listens.
    at: OnceLock<SocketAddr>,
    /// One look at a time.
    turn: Arc<Semaphore>,
}

impl Default for Desk {
    fn default() -> Self {
        Self { at: OnceLock::new(), turn: Arc::new(Semaphore::new(1)) }
    }
}

impl Desk {
    pub fn listens_at(&self, at: SocketAddr) {
        let _ = self.at.set(at);
    }
}

pub async fn start(Shared(hub): Shared<Arc<Hub>>, request: Request) -> Response {
    if let Err(no) = settings::body(&hub, request, 64).await {
        return no.into_response();
    }
    let Ok(turn) = hub.check.turn.clone().try_acquire_owned() else {
        let why = "This station is being checked already. Try again in a moment.";
        return (StatusCode::SERVICE_UNAVAILABLE, why).into_response();
    };
    // It goes on to its end even if nobody waits for it any more, and holds its turn until then.
    let looked = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        inside(&hub)
    });
    match looked.await {
        Ok(report) => Json(report).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_stays_a_line() {
        let line = Line::wrong("Radio a\nb", "It said:\n\x1b[31mno  such\tthing").todo("Look again");
        assert_eq!(line.to_string(), "wrong    Radio a b: It said: [31mno such thing. Look again.");
        assert_eq!(Line::ok("a", "/data can be written").why, "/data can be written.");
        assert!(Line::ok("a", "é".repeat(5000)).why.chars().count() <= LONGEST + 1);
        assert_eq!(Line::ok("a", "").why, ".");
    }

    #[test]
    fn only_something_wrong_counts_as_wrong() {
        let report = |state| Report { lines: vec![Line::new(state, "a", "b")] };
        assert!(report(State::Wrong).is_wrong());
        assert!([State::Ok, State::Missing, State::Skipped].iter().all(|s| !report(*s).is_wrong()));
    }

    #[test]
    fn numbers_and_names_are_easy_to_read() {
        assert_eq!([0, 999, 1000, 2_400_000].map(count), ["0", "999", "1,000", "2,400,000"]);
        let names = |n: usize| joined(&["a", "b", "c"].map(String::from)[..n]);
        assert_eq!([0, 1, 2, 3].map(names), ["", "a", "a and b", "a, b and c"]);
    }

    #[test]
    fn a_mistake_in_a_file_is_told_in_a_few_words() {
        let error = toml::from_str::<crate::radios::Radios>("radios = []\nmore = 1").expect_err("unknown");
        let said = reasons(&anyhow::Error::from(error).context("mistake in radios.toml"));
        assert!(said.starts_with("mistake in radios.toml: line 2, column 1, unknown field `more`"), "{said}");
        assert!(!said.contains('\n'));
    }
}
