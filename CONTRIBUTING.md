# Taking part

Reports of what works and what doesn't are as welcome as code, most of all with radios we don't have: any but the SDRplay RSP1a. For RTL-SDR sticks on shortwave there is [a list of what to try](docs/install.md#if-you-have-such-a-stick).

**Something is wrong?** Open an issue with what you did, what you saw, `cqusdr --version`, and the lines from the log. Leave out your owner's key, addresses of visitors, and what people said on the air. If it is about security, see [SECURITY.md](SECURITY.md) instead.

**Changing something?** For more than a small fix, open an issue first, so that nobody works for nothing.

1. The rules are in [AGENTS.md](AGENTS.md). They hold for people too. Paths and radios named there are those of one computer.
2. Add a test that fails without your change.
   The page is TypeScript; what its types ask for is under [The types of the page](docs/development.md#the-types-of-the-page).
3. All of this has to pass. The page check needs Docker and Python 3, and `tools/types.sh` needs Node 26 and once `npm ci --ignore-scripts`.

   ```sh
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   tools/types.sh
   tools/page-check.sh
   ```

   After adding a crate, run `tools/licenses.py` too. Only MIT, Apache, BSD, ISC and alike, and no crate that needs a C compiler.
4. Write a line in [CHANGELOG.md](CHANGELOG.md) if someone who runs a station would notice.

Never add recordings, transcripts, or call signs of real people. For tests, make signals up, and call people K1ABC or W9XYZ.

What you contribute is under the [MIT license](LICENSE), like the rest. Don't copy code from OpenWebRX or other programs under the GPL.
