//! With `CQ_SEEN`, a file, what the server says and takes in the tests goes there as well, for
//! `tools/types-seen.py` to hold the types of the page against.

#![allow(dead_code)] // each kind of test has its own part of it

use serde_json::Value;
use std::{env, fs::OpenOptions, io::Write};

/// `what` is the type in `web/protocol-types.ts`.
pub fn message(what: &str, json: &str) {
    let Some(path) = env::var_os("CQ_SEEN") else { return };
    // One line, and in one piece, since tests run side by side.
    let line = format!("{what}\t{}\n", json.trim().replace(['\n', '\r'], " "));
    let mut file = OpenOptions::new().create(true).append(true).open(path).expect("a file");
    file.write_all(line.as_bytes()).expect("written");
}

/// What a route took and gave, if all went well. `what` is like "GET /api/map".
pub fn request(what: &str, body: &str, status: u16, answer: &str) {
    let route = what.split('?').next().unwrap_or_default();
    if !route.contains(" /api/") || !(200..300).contains(&status) {
        return;
    }
    let slug = "DELETE /api/themes/";
    let route = if route.starts_with(slug) { format!("{slug}{{slug}}") } else { route.into() };
    for (which, json) in [("body", body), ("answer", answer)] {
        if serde_json::from_str::<Value>(json).is_ok() {
            message(&format!("Api['{route}']['{which}']"), json);
        }
    }
}
