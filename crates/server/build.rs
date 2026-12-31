//! Which commit this is and what day it is, for `updates.rs`. Without git, as in Docker,
//! `CQ_BUILD` can say the commit. If nobody knows it, nothing is said.

use std::{env, fs, path::Path, process::Command, time::SystemTime};

const LONGEST: usize = 40;

fn main() {
    println!("cargo::rerun-if-env-changed=CQ_BUILD");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src");
    let given = env::var("CQ_BUILD").ok().filter(|b| !b.is_empty());
    if let Some(commit) = given.or_else(from_git).filter(|c| is_plain(c)) {
        println!("cargo::rustc-env=CQ_COMMIT={commit}");
    }
    let since_1970 = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    println!("cargo::rustc-env=CQ_BUILT_MS={}", since_1970.as_millis());
}

/// It goes into what cargo reads line by line, and onto the page.
fn is_plain(commit: &str) -> bool {
    commit.len() <= LONGEST && commit.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn from_git() -> Option<String> {
    // Not of a repository somewhere above, which would be another program's.
    let ours = fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).ok()?;
    if fs::canonicalize(git(&["rev-parse", "--show-toplevel"])?).ok()? != ours {
        return None;
    }
    // It grows with every commit. Named without being there, it would have cargo build each time.
    let log = git(&["rev-parse", "--path-format=absolute", "--git-path", "logs/HEAD"])?;
    if Path::new(&log).exists() {
        println!("cargo::rerun-if-changed={log}");
    }
    git(&["rev-parse", "--short=9", "HEAD"])
}

fn git(args: &[&str]) -> Option<String> {
    let mut git = Command::new("git");
    git.args(args).current_dir(env!("CARGO_MANIFEST_DIR")).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE");
    let done = git.output().ok().filter(|done| done.status.success())?;
    String::from_utf8(done.stdout).ok().map(|said| said.trim().to_owned())
}
