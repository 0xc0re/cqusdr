# Working on cqusdr

A public, multi-user web radio in Rust. What it does and how to run it: `README.md` and `docs/install.md`.

How it is built: `docs/architecture.md`. How to work on it: `docs/development.md`. Why it is so: `docs/decisions.md`. What is proven and what is missing: `docs/parity.md`.

## Rules

- **Recordings** go in `recordings/`, which is not part of the repository. They are read-only and private: they hold personal conversations. Never copy their contents, transcripts or call signs into the repository, test output or messages.
- `crates/proto` is the contract. Don't change it in a branch; report what you need instead.
- No OpenWebRX or other GPL/AGPL code may be copied into this repository. Running such programs as separate processes is fine; `programs/` holds our own small ones, and those that use GPL libraries are GPL themselves. Prefer MIT, Apache, BSD or ISC crates.
- Don't contact outside services from tests, or from code except `crates/server/src/reports`, which sends what the owner switched on, from a real antenna only. crates.io is fine for building.
- The station is public. Treat everything from a browser as hostile: check it, bound it, and never panic on it.

## Code

- `. ~/.cargo/env` first. No `cmake`, `clang` or Node here, so avoid crates that need them.
- Done means `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` all pass for your crate.
- Run tests and servers through `tools/capped.sh`, for example `tools/capped.sh cargo test`. A runaway test once took all 60 GB and brought the machine's other work down with it.
- `tools/page-check.sh` runs the browser checks and waits its turn; `tools/ship.sh MESSAGE_FILE` checks everything and commits. Always use `tools/capped.sh cargo ...`: only two run at a time on this machine.
- The signal path must not allocate, lock or block per sample. `unsafe` is denied.
- Tests that need recordings read `CQ_RECORDINGS` and skip, saying so, when it is unset. Expected results are in `recordings/expected/`.
- Plain names, small modules, comments only for what the code cannot say.
- Interface words: plain, sentence case, no jargon. No rotary knobs. All AI runs locally.

Recordings are interleaved little-endian i16 I/Q; the file name gives center and rate (`80m-3750kHz-500k.cs16`).
