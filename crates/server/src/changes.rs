//! What is new in this version, from the newest part of CHANGELOG.md, which is built into
//! the program. For the owner: which version runs here is nobody else's business.

use crate::{hub::Hub, settings};
use axum::{
    Json,
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use std::sync::Arc;

const ALL: &str = include_str!("../../../CHANGELOG.md");

#[derive(Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Changes {
    version: String,
    parts: Vec<Part>,
}

/// A paragraph, or one entry of a list.
#[derive(Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ChangesPart"))]
struct Part {
    entry: bool,
    text: String,
}

/// The first part with a heading of its own, as plain words. After the version its heading may
/// have the day.
fn newest(all: &str) -> Changes {
    let mut lines = all.lines().skip_while(|l| !l.starts_with("## "));
    let version = lines.next().map_or("", |l| &l[3..]);
    let version = version.split(',').next().unwrap_or_default().trim().to_owned();
    let (mut parts, mut goes_on) = (Vec::<Part>::new(), false);
    for line in lines.take_while(|l| !l.starts_with("## ")) {
        let entry = line.starts_with("- ");
        let words = line.strip_prefix("- ").unwrap_or(line).trim();
        match parts.last_mut() {
            _ if words.is_empty() => goes_on = false,
            Some(last) if goes_on && !entry => {
                last.text.push(' ');
                last.text.push_str(words);
            }
            _ => {
                parts.push(Part { entry, text: words.to_owned() });
                goes_on = true;
            }
        }
    }
    parts.iter_mut().for_each(|p| p.text = plain(&p.text));
    Changes { version, parts }
}

/// Without the marks for bold and code, and with only the words of a link.
fn plain(marked: &str) -> String {
    let (mut out, mut rest, mut code) = (String::with_capacity(marked.len()), marked, false);
    while let Some(c) = rest.chars().next() {
        let link = || rest.strip_prefix('[')?.split_once("](").filter(|(words, _)| !words.contains(['[', ']']));
        if c == '`' {
            code = !code;
        } else if !code && rest.starts_with("**") {
            rest = &rest[2..];
            continue;
        } else if !code
            && let Some((words, after)) = link()
            && let Some((_, after)) = after.split_once(')')
        {
            out.push_str(&plain(words));
            rest = after;
            continue;
        } else {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

pub async fn show(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    match settings::owner(&hub, &headers) {
        Ok(()) => Json(newest(ALL)).into_response(),
        Err(no) => no.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_part_in_plain_words() {
        let all = "# Changes\n\nAbout `this`.\n\n## 0.2.0\n\nSee the [README](README.md),\nand **more**:\n\n\
                   - **Security:** a `[limits]` **2**\n  goes on\n- [`tools/a_b.sh`](docs/a.md#b) <b>runs</b> [x] 2 * 3\n\n## 0.1.0\n\n- Old\n";
        let part = |entry, text: &str| Part { entry, text: text.into() };
        let parts = vec![
            part(false, "See the README, and more:"),
            part(true, "Security: a [limits] 2 goes on"),
            part(true, "tools/a_b.sh <b>runs</b> [x] 2 * 3"),
        ];
        assert_eq!(newest(all), Changes { version: "0.2.0".into(), parts });
        assert_eq!(newest("## 0.3.0, 2026-12-31\n\n- New\n\n## 0.2.0\n").version, "0.3.0");
        for odd in ["", "## ", "## ,", "no heading", "## 1\n[a](", "## 1\n- `", "## 1\n**[é](é"] {
            newest(odd);
        }
    }

    #[test]
    fn it_is_about_this_version() {
        let now = newest(ALL);
        assert_eq!(now.version, env!("CARGO_PKG_VERSION"), "CHANGELOG.md begins with another version");
        assert!(now.parts.iter().any(|p| p.entry));
        let marks = |p: &&Part| p.text.contains("**") || p.text.contains('`') || p.text.contains("](");
        assert_eq!(now.parts.iter().find(marks), None);
    }
}
