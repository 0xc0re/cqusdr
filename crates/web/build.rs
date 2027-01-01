//! Makes the list of the files of the app, and JavaScript from its TypeScript. No Node is needed for it.

#[path = "src/sources.rs"]
mod sources;

use std::{env, fs, path::PathBuf, process::exit};

fn main() {
    // The folder, so that new files are noticed, too.
    println!("cargo::rerun-if-changed=../../web");
    println!("cargo::rerun-if-changed=src/sources.rs");
    let folder = |name: &str| PathBuf::from(env::var_os(name).unwrap_or_default());
    let out = folder("OUT_DIR");
    let made = sources::list(&folder("CARGO_MANIFEST_DIR").join("../../web"), &out)
        .and_then(|list| fs::write(out.join("files.rs"), list).map_err(|e| format!("files.rs: {e}")));
    if let Err(what) = made {
        println!("cargo::error={what}");
        exit(1);
    }
}
