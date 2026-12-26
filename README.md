# cqusdr

A web radio for many people at once, in Rust. A radio hears a whole band; everyone who opens the page sees its waterfall and listens to what they like, each with their own receivers, filters and place in time. Several radios can be on different bands at once.

It works with an SDRplay RSP1a, which it was made with, and with RTL-SDR sticks, which has only been tested against a made-up one. [docs/install.md](docs/install.md) says how to set it up.

Voice, digital voice and HD Radio, live captions, going back in time, weather charts, FT8 and many other text modes, aircraft, a globe that plays back who was heard in the last day and becomes a map from close by, links to a signal or to a moment of it, a page made for phones as well, votes on changing the band, an owner's sign-in and helpers with one of their own, an overview that says whether all is well, and a gallery of received pictures and recordings. [docs/parity.md](docs/parity.md) lists what is proven and what is missing.

![The waterfall of a band with two receivers open and live captions below](docs/pictures/station.png)

![The last day played on the globe: night comes, and everybody who was heard lights up at their hour](docs/pictures/world.png)

Both show the made-up station that every server has at `/?demo`. All signals, words and call signs in it are invented.

## Install it

[docs/install.md](docs/install.md) goes through it step by step, with Docker or without. In short, with an RTL-SDR stick and Docker: `docker compose up --detach`, then open <http://localhost:8095>.

## Run it on a recording

You need Rust 1.90 or newer.

```sh
cargo run --release -p cq-server -- --file recordings/80m-3750kHz-500k.cs16
```

Then open <http://127.0.0.1:8095>. The recording repeats forever. Give `--file` again to add a second radio. Its name must give the center and sample rate, and it holds interleaved 16-bit I/Q.

- Without `--file` it uses radios, in the way the settings say. It also starts when there is none, so that you can set one up on the page.
- Settings are in `data/config.toml`, the radios and their bands in `data/radios.toml` (use the page: ⋯, "Settings", "Radios and bands"), and the owner's key in `data/owner-key`. All are made on the first start. `--backup` and `--restore` keep them in one file.
- Browsers play sound only from `localhost` or over https, so anyone else needs a proxy with https in front. List it in the settings, under "Connections", "Address and proxy".
- FT8 and FT4 need `jt9`, and WSPR needs `wsprd`, both from WSJT-X. Without them on the `PATH` these modes are shown as missing.
- Sensors, balloons, LoRa and MSK144 need other programs. `docker build --target decoders --tag cqusdr-decoders .` builds all of them from source, and `tools/programs.sh data/bin` makes them available, each in a closed box: [docs/decoders.md](docs/decoders.md).
- Digital voice runs `programs/digital-voice.py` the same way. That one file is under the GPL, because it uses the GPL libraries digiham and csdr; cqusdr itself is MIT and only runs it.
- `tools/map-data.py region` adds roads, counties and towns around your station to the map, for the United States: [docs/map-data.md](docs/map-data.md).
- WSJT-X, fldigi, loggers, GQRX and players can use the station from your own network: [docs/install.md](docs/install.md#other-programs-on-your-network). All of it is off until you switch it on.
- Enlightenment e16 themes dress the windows. The owner adds `.etheme` files under ⋯, "Settings", "Look", "Themes for everyone"; they are kept in `data/themes`. Without them the page has its plain look.
- RADE is what FreeDV 3 sends. Both its versions are heard, on the upper side as FreeDV 3 has it everywhere, and mirrored, as older ones send it below 10 MHz. Version 2 also says the call sign.
- Weather satellites need SatDump. `tools/satellites.sh data/bin` downloads it, about 250 MB, and makes a closed box of its own for it. SatDump is under the GPL; cqusdr only runs it.

A live SDRplay goes through `soapy_connector`: `scripts/radio.sh start`, then `--radio 127.0.0.1:4590:4591` instead of `--file`. An RTL-SDR stick goes through `rtl_tcp`: `--radio rtl_tcp:127.0.0.1:1234`. With `--radio settings` each radio is used the way its page in the settings says: the server starts its program, or connects to one that runs. Several radios can be on at once: [docs/bands-and-radios.md](docs/bands-and-radios.md). Only one program can use a radio at a time.

## Test it

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
CQ_RECORDINGS=$PWD/recordings CQ_SAMPLES=$PWD/data/samples tools/capped.sh cargo test --workspace
tools/accept.sh
```

`tools/accept.sh` runs the real server on private recordings, which are not in this repository. It checks speech with Whisper, FT8 against known messages, going back in time, slow and far lines, 20 listeners with 4 receivers each, and the page in headless Chrome. Name one or more of `net weather captions ft8 time slow load browser` to run only those. It needs Docker, the three images named in `tools/accept.py` and `tools/accept_browser.py`, and the Whisper model in `data/models`; it downloads nothing.

Tests that need signals others offer for testing look for them in `CQ_SAMPLES`, and are skipped without it: `text` for `crates/server/tests/samples.rs`, `pictures` for `programs.rs`, and `voice`, listed in its `cases.json`, for `voice.rs`.

`tools/attack.py` attacks a server of its own while someone listens, and `tools/soak.py` runs one for a day. `tools/ship.sh` commits only what passes every check, and `.github/workflows/check.yml` does the same for changes from elsewhere. `tools/licenses.py --check` makes sure that [THIRD-PARTY.txt](THIRD-PARTY.txt) names every crate.

With `CQ_THEMES_ORIGINAL` set to a folder that has `e13.etheme` and `OldE-Black.etheme`, the tests also compare what becomes of them with the older `data/try/themes` there.

`tools/page-check.sh` tests the page alone, against a made-up station: `web/tests/check.py`, `check_more.py`, `check_line.py`, which cuts and slows the line, `check_sound.py`, which gives the player late and lost sound at exact moments, `check_pocket.py`, which leaves the page alone and uses its controls on the lock screen, `check_glide.py`, which moves along the band and compares what is shown with a full drawing, `check_morning.py`, which is the owner looking whether all is well and changing settings on two devices, `check_settings.py`, which opens every page of the settings, changes what is there and puts it back, and `check_room.py`, which floods the page for three days and looks whether it gives everything back. `tools/page-check.sh --only pictures --shots docs/pictures` takes the pictures above again.

## Where things are

| Folder | What it does |
| --- | --- |
| `crates/proto` | The contract: messages, frames, decoder plug-ins, who may see what |
| `crates/radio` | Recordings, the radio, and the last minutes of raw signal |
| `crates/dsp` | From raw signal to sound, waterfall and a list of signals |
| `crates/decoders` | Text decoders, and the host for outside programs |
| `crates/etheme` | Reads window frames out of Enlightenment themes |
| `crates/server` | Listeners, sharing, limits, votes; `connect.rs` joins the parts, `tuner.rs` is one radio, `room.rs` who listens to which |
| `web` | The page, built into the server |

Rules for working on it are in [AGENTS.md](AGENTS.md).

What changed is in [CHANGELOG.md](CHANGELOG.md), how to take part in [CONTRIBUTING.md](CONTRIBUTING.md), and what to do about a security hole in [SECURITY.md](SECURITY.md). cqusdr is under the [MIT license](LICENSE).
