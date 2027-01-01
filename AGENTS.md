# Working on cqusdr

A public, multi-user web radio in Rust. What it does and how to run it: `README.md` and `docs/install.md`.

How it is built: `docs/architecture.md`. How to work on it: `docs/development.md`. Why it is so: `docs/decisions.md`. What it does, how far each part is proven and what is missing: `docs/features.md`. The decoders, ours and those of others: `docs/decoders.md`.

## Rules

- **Recordings** go in `recordings/`, which is not part of the repository. They are read-only and private: they hold personal conversations. Never copy their contents, transcripts or call signs into the repository, test output or messages.
- `crates/proto` is the contract. Don't change it in a branch; report what you need instead.
- No OpenWebRX or other GPL/AGPL code may be copied into this repository. Running such programs as separate processes is fine; `programs/` holds our own small ones, and those that use GPL libraries are GPL themselves. Prefer MIT, Apache, BSD or ISC crates.
- Don't contact outside services from tests, ever. Code may do so in two places, and only with a real antenna: `crates/server/src/reports` sends what the owner switched on, and `crates/server/src/elsewhere` listens to receivers on the owner's list or picked on the map, only when somebody starts it by hand, and fetches the two lists of receivers for the map only when somebody opens that layer. Somebody is the owner, and visitors if the owner lets them. crates.io is fine for building.
- Never write a real address, name or call sign of another station into the repository. Use receiver.example.
- The station is public. Treat everything from a browser as hostile: check it, bound it, and never panic on it.

## Code

- `. ~/.cargo/env` first. No `cmake` or `clang` here, so avoid crates that need them.
- Done means `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` all pass for your crate. What is new on the page has its topic in Help: [docs/development.md](docs/development.md) says how.
- The page is TypeScript, whose types the Rust build takes out. `tools/types.sh` checks them and needs Node 26 and `npm ci --ignore-scripts`; nothing else may need Node. No `any`, and a cast only with its reason beside it. TypeScript is the only npm package.
- Run tests and servers through `tools/capped.sh`, for example `tools/capped.sh cargo test`. A runaway test once took all 60 GB and brought the machine's other work down with it.
- `tools/page-check.sh` runs the browser checks and waits its turn; `tools/ship.sh MESSAGE_FILE` checks everything and commits. Always use `tools/capped.sh cargo ...`: only two run at a time on this machine.
- The signal path must not allocate, lock or block per sample. `unsafe` is denied.
- Tests that need recordings read `CQ_RECORDINGS` and skip, saying so, when it is unset. Expected results are in `recordings/expected/`.
- Plain names, small modules, comments only for what the code cannot say.
- Interface words: plain, sentence case, no jargon. Status and error messages are exact: what happens, why, and the numbers. The users are technical. No rotary knobs. All AI runs locally.

Recordings are interleaved little-endian i16 I/Q; the file name gives center and rate (`80m-3750kHz-500k.cs16`).
