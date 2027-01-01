# Working on it

The rules are in [AGENTS.md](../AGENTS.md), and how to send a change in [CONTRIBUTING.md](../CONTRIBUTING.md). How the parts fit together is in [architecture.md](architecture.md).

## What you need

Linux, Rust 1.90 or newer and a C linker, as in `build-essential`. The page checks also need Docker and Python 3. Nothing needs cmake. Only checking the types of the page needs Node, 26 or newer; building and running never does. Python scripts use only what comes with Python.

## Run it

- **Without a radio:** `cargo run --package cq-server`, then open <http://127.0.0.1:8095/?demo>. The made-up station there is part of the page (`web/demo.ts`).
- **On a recording:** add `-- --file FOLDER/80m-3750kHz-500k.cs16`. The name gives the center and the sample rate, and the file holds pairs of 16-bit numbers, the lower byte first. It repeats forever. Give `--file` twice for two radios.
- **The page alone:** `python3 web/tests/standin.py 8099` serves the page with a made-up station that speaks the real protocol. After a change, load the page again: `tools/page.sh` builds the files anew in about a second, and a mistake that stops the build is shown in place of the page.

The page is built into the server, so without the stand-in you have to build again to see a change.

- **With places elsewhere:** `cargo test --package cq-server --lib -- a_station_to_look_at --ignored --nocapture` runs the real server for half an hour at <http://127.0.0.1:8801/> with a made-up voice, two made-up receivers on the owner's list and 60 on the map, and says the owner's key. On the map, Canyon Pond, Maple Ridge and Two Rivers are KiwiSDRs that hear the voice, Meadow Hill (over https) and Lantern Hill are OpenWebRX. Elm Court is on another band, Willow Farm is full, Pine Shelf wants a password, Sandy Point has a daily limit, Foggy Bay is off, and Cedar Bend's certificate has expired. Nobody is at the rest. Type `break NAME`, `close NAME` or `count NAME` to break its line, to let it hang up, or to see who is there. `CQ_LISTS=old`, `half` or `missing` before the command lets lists fail. No other build can listen from this computer. `cargo run --package cq-server --example made_up_receiver` is one such receiver by itself.

## Before a commit

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
tools/types.sh
tools/page-check.sh
```

`tools/ship.sh MESSAGE_FILE` does all of this, looks at the licenses and the documents, builds the server and lets `tools/attack.py` attack it. It commits only if everything passes. It uses the recordings and samples of the main checkout if they are there, and says how many tests were skipped. Add new files with `git add` first: it stops at any other file that git doesn't know, and at any that changes while the checks run.

`tools/capped.sh COMMAND` runs a command with an end to its memory, 6 GB unless `CQ_MEMORY` says otherwise, so that a runaway test only ends itself. It also lets only two cargo commands run at a time. It needs systemd.

## The tests

| What | Command | What it needs |
| --- | --- | --- |
| Rust | `cargo test --workspace` | Nothing. Tests that want recordings or programs are skipped without them and say so |
| The types of the page | `tools/types.sh`, and `tools/types-test.py` for the check itself | Node 26, and TypeScript from `npm ci --ignore-scripts` |
| The page | `tools/page-check.sh` | Docker with the image that `tools/page-check.sh --image` names, for `docker pull`, and Python 3 |
| The whole program | `tools/accept.sh` | Private recordings, Docker with three images, a Whisper model |
| Attacks by strangers | `tools/attack.py` | A release build. Two minutes |
| A long time | `tools/soak.py RECORDING.cs16 FOLDER [HOURS]` | A release build with `--examples`, and a recording. A day unless you say less; `tools/soak.py report FOLDER` tells how it went |
| `cqusdr-soapy` | `cargo test -p cq-server --test soapy` | gcc, g++, pkg-config and `libsoapysdr-dev`, or it is skipped and says so |
| The services | `tools/services-check.py` | systemd, a release build. Ten minutes |
| A bad line | `tools/slow_line.py PORT KBIT DELAY_MS` | A server that runs at that port |
| Finding DAB | `python3 programs/dab-tuning-test.py` | Python 3 |
| The guard of the public copy | `tools/private-words-test.py` | Python 3 and git |
| Making a release | `tools/release-test.py` | Python 3 and git |
| The documents | `tools/docs-check.py`, and `tools/docs-check-test.py` for the check itself | Python 3 and git |

`tools/docs-check.py` fails when the documents and the source part: a link to a file or heading that isn't there, an option of the server that neither [install.md](install.md) nor [bands-and-radios.md](bands-and-radios.md) names, a finer limit whose table says another number, a page check that one of its three lists lacks, a decoder without a row in the mode tables of [features.md](features.md), a row there without a readiness level, a decoder or program that is not in its list in [decoders.md](decoders.md), or a module of the page that is still called `web/NAME.js` somewhere when it is `web/NAME.ts` now.

`cargo run --package cq-server --example client` is a listener without a browser that saves what it hears; without options it says which there are. The example `load` is many listeners at once.

### The page checks

Each is a file in `web/tests`, and all run side by side against a station of their own. `--only NAME` runs one and shows all it says, `--logs FOLDER` keeps what each says, `--shots FOLDER` its pictures, and `--themes FOLDER` tries themes that were read in before.

| Name | What it does |
| --- | --- |
| `check` | The page as visitors and the owner use it |
| `check_more` | Captions, search, World, recording, bookmarks, chat and the demo |
| `check_line` | Cuts and slows the line |
| `check_sound` | Gives the player late and lost sound at exact moments |
| `check_pocket` | Leaves the page alone and uses its controls on the lock screen |
| `check_glide` | Moves along the band and compares what is shown with a full drawing |
| `check_morning` | The owner looks whether all is well, and changes settings on two devices |
| `check_settings` | Opens every page of the settings, changes what is there and puts it back |
| `check_room` | Floods the page for three days, in a minute, and looks whether it gives everything back |
| `check_elsewhere` | The owner listens from other places as well |
| `check_map` | The owner picks a receiver of somebody else on the map |
| `check_private` | What only the owner may read is gone from the page once they sign out |
| `check_dock` | Windows docked at the sides: each way in and out, what the band does beside them, and what is remembered |
| `check_help` | Help: a topic for every mode, window and page of the settings, each way in and back, its search, who gets which topics, and what it says when it can't be loaded |
| `check_first` | The first minute: the line for somebody new, the film behind it, what the menu of the bands says of a change, and a short drag back in time on a phone |
| `check_log` | Taking the logbook along: each mode as ADIF names it, notes with anything in them read back from the file, and what is left out and why |
| `check_activity` | Activity: what is known of a station, who is new, call signs watched for, the order, and any size of window |
| `check_rows` | Conversations: a row for each signal, voice or digital, its trace and its text, looking for some of them, and following one |
| `check_talk` | Conversations with voices alone: its lanes, the words in them, going back, and what it costs |
| `check_traces` | The fine traces of single signals: asking for them, keeping and drawing them. Also the digital signals of the stand-in station and of the demo |
| `check_pump` | The large digits of a receiver's frequency: rolling, and tuning by them |
| `check_quiet` | The quiet background: what is leveled, and what must not be |
| `check_marks` | Chat and bookmarks: frequencies in messages, what is unread, folders, notes, order and scanning a folder |
| `check_reader` | What a receiver reads: time slots, running text and reports, following, holding, saving, and every size |
| `check_relief` | Folds the waterfall into 3D and back, and taps, drags and leans the land |

The station they talk to is `web/tests/standin.py`. `web/tests/digital.py` has digital signals for it, which it reads by itself as the real one does: `twenty()` adds the 20 m band, `fresh("visitor", band="20m", digital=True)` puts all of them on the air, and `station.send` and `station.stop` add and end one. To look at it by hand: `DIGITAL=1 python3 web/tests/standin.py 8099`.

`tools/page-check.sh --only pictures --shots docs/pictures` takes the pictures of the documents again.

### The types of the page

`tools/types.sh` checks `web/*.ts` with TypeScript and says what is wrong by file and line, in about two seconds. Every module is TypeScript, and a new one in JavaScript is refused. The rules are in `tsconfig.json`; `mixer-worklet` runs on the audio thread and has its own in `web/types`. Node comes from `PATH` or from nvm, and `npm ci --ignore-scripts` puts TypeScript into `node_modules`, once in every worktree. Nothing of that is in the program, in the Docker image or in the repository.

- **What comes from outside is `unknown`:** `JSON.parse` and `response.json()` give that here, and not `any` (`web/types/outside.d.ts`).
- **`any`, `@ts-ignore` and `@ts-nocheck` are refused,** and so is an `any` that nobody wrote. The browser's own words give one for `history.state` or `Reflect.get()`, and all that is made of it goes unchecked. The script names each place where one is read. Take it as `unknown` (`const kept: unknown = history.state`) and look at it: `isThing(v)` tells whether it has fields at all. What the browser always gives in one kind can be said once in `web/types/outside.d.ts`.
- **Casts are counted** for each file in `tools/casts.txt`: `as` except `as const`, `!`, and `@ts-expect-error`. The script writes that file itself, so commit it. A file that is new there brings its own number; the sum of the others can only go down. `tools/types.sh --list web/NAME.ts` shows them all. Each needs its reason beside it.
- **Better types may not change what the browser gets.** `tools/ts-same.py REF` compares that with what it got at the commit REF, for all modules or for those you name. Only white space, comments, a comma at the end of a list and a `;` too many may differ. If the types ask for other code, commit that by itself.
- **`import type` if nothing else comes from a file.** `import { type A } from './a.js'` alone still loads the file, so it is refused.
- **A type belongs to the module that owns the thing.** Those that many use are below. Write down what a value really can be, `null` and `undefined` too, and look at where it comes from first.

#### The types everyone uses

| Name | What it is | Unit | Where |
|---|---|---|---|
| `Khz` | A frequency or a width in the page | kHz | everywhere, `web/types/units.d.ts` |
| `Hz` | The same at the server: every field of a message with `_hz` | Hz | everywhere, `web/types/units.d.ts` |
| `SignalMs` | A moment of the signal: `playhead()`, `live()`, `timeOf()`, and what the server dates with `_ms` | ms since 1970, by the server's clock | everywhere, `web/types/units.d.ts` |
| `ClockMs` | A moment of this computer: `performance.now()` | ms since the page was opened | everywhere, `web/types/units.d.ts` |
| `PageElements` | The elements of `index.html` by their ids, for `$('id')` | | everywhere, `web/types/elements.d.ts`, made by `tools/types.sh` |
| `ServerMsg`, `ClientMsg`, `Api` | Messages, and what each route takes and gives | Hz, ms, s | `protocol-types.ts`, made from the Rust types |
| `At` | A place in the raw signal; `timeOf()` makes a moment of it | samples | `protocol-types.ts` |
| `Mode` | The server's word for a sound: `'usb'`, `'dstar'` | | `protocol-types.ts` |
| `ServerOf<'signals'>`, `ClientOf<'view'>` | One kind of message | | `connection.ts` |
| `RowFrame`, `TraceFrame`, `AudioFrame` | What comes as bytes | Hz | `protocol.ts` |
| `Samples` | Sound, from -1 to 1 | | `types/mixer.d.ts` |
| `Band`, `Station`, `Store` | A band, what the station told us, what this browser remembers | kHz | `state.ts` |
| `LogEntry`, `Mark`, `Item` | An entry of the logbook and a bookmark as this page writes them, and what both have: an `id` | kHz | `state.ts` |
| `Kept<LogEntry>`, `Kept<Mark>` | The same as they are in `store`. An older page wrote less, so all but the `id` is `unknown` until it was looked at | | `state.ts` |
| `ModeName`, `ModeInfo` | A mode as people know it, `'USB'`, and its line in `MODES` | kHz | `modes.ts` |
| `Listener` | Whatever listens: a receiver's window, a peek, a grabbed clip | kHz | `link.ts` |
| `FromElsewhere` | What `elsewhere.ts` keeps on a `Listener`: what was asked of other places, the search for more, and the place of the map that is being tried. A `Listener` has all of it | kHz | `elsewhere.ts` |
| `Linkable` | A receiver that other programs can have | kHz | `link-out.ts` |
| `Rid` | A receiver's number at the server; none while it doesn't run | | `audio.ts` |
| `Signal`, `Lately` | Something seen on the band, and how it did in the last half minute | kHz, dB | `signals.ts` |
| `Entry` | A decoded message or line | kHz | `heard.ts` |
| `Row` | A row of the waterfall as it is kept | kHz | `history.ts` |
| `View` | A part of the band: `lo` and `w` | kHz | `view.ts` |
| `Place` | Where somebody was in the past | | `clock.ts` |
| `AnyWindow`, `ReceiverWindow`, `SideWindow` | A window, of a receiver or such as the logbook; `w.side` tells which. A receiver's is a `Listener` with a window, and whoever makes it adds more | pixels | `windows.ts` |
| `Receiver` | A receiver of the listener's own: a `ReceiverWindow` with what `receivers.ts`, `receiver-window.ts` and `reader.ts` keep on it. `Wanted` is what `add()` takes | kHz | `receivers.ts` |
| `KeptReceiver`, `KeptLayout` | What the browser keeps of a receiver, and the receivers of a band as they come back: each field is `unknown` until it was looked at | kHz | `receivers.ts`, `state.ts` |
| `Reader` | What a receiver's window shows of what it read, and how | | `reader.ts` |
| `Stand` | Where a window stands over the band; none before it got a place | pixels | `windows.ts` |
| `Dockable`, `Docked`, `Berth` | What a window has in a dock, the record that is kept of that, and the place it shares with other tabs | pixels | `dock.ts` |
| `Held` | What Help took the place of, and how it comes back | | `hold.ts` |
| `LookName`, `Looked` | A picture of a receiver, and what has one | | `looks.ts` |
| `Strip` | A strip on the ground in 3D | kHz | `relief.ts` |
| `Ear`, `Spot` | How loud a lane was, and a place to ask a fine trace of | kHz; the width of a `Spot` Hz | `loud.ts`, `traces.ts` |
| `Job<T>` | Work done bit by bit, a generator that gives a `T` in the end | | `hum.ts` |
| `Rgb` | A color, from 0 to 255 each | | `ramps.ts` |
| `LatLon`, `Placed` | A place on the Earth, and the same with how far up it is on the flat map. The `Place` of `clock.ts` is one in time | degrees | `map-view.ts` |
| `Item`, `Marker`, `Past`, `Spot<Item>` | What tells its place, what the owner marked, somebody on the day that is played, and where one of them is on the screen | kHz; pixels | `map-items.ts`, `markers.ts`, `play-day.ts` |
| `Chosen`, `SiteThere`, `RingSpot` | What the card of the map is about, a receiver of somebody else there, and the ring it is part of | degrees; pixels | `map-panel.ts`, `map-receivers.ts` |
| `Heard` | That a station was heard in a quarter of an hour, from the last day | kHz, `SignalMs` | `day.ts` |
| `Over`, `Said`, `SaidOver` | What was said until a long pause, a word of it, and the same as it is shown | kHz, `SignalMs` | `overs.ts`, `said.ts` |
| `Label` | A signal and its mark on the signal line | kHz, `SignalMs` | `labels.ts` |
| `Lane` | A voice in Conversations | kHz | `lanes.ts` |
| `Row`, `TextRow` | A signal in Conversations; `r.lane` tells a voice from what is read, and only what is read has a `decoder` | kHz, `SignalMs` | `on-air.ts` |
| `Reading`, `Rules`, `Meant` | What a typed frequency can mean | kHz; `Rules` and `Meant` Hz | `frequencies.ts` |
| `Heard`, `Offer` | What a link to a frequency means, and what can become of it now | kHz | `share.ts` |
| `OptionsNow`, `NetNow` | What `config.toml` says, and one of its nets, as the pages of the settings have them: less is known until the server has answered | Hz | `station-store.ts` |
| `Picture`, `Pictured` | A picture as it is received, and what a receiver keeps of the one it draws | kHz, `SignalMs`; pixels | `pictures.ts` |
| `Topic`, `Help` | A topic of Help as it was read, and all of them that somebody may read | | `help-text.ts` |
| `ViewName` | `'fall'`, `'talk'` or `'world'` | | `views.ts` |
| `PageId` | A page of the settings. `openPage()` takes any words, and an id that there isn't is an error only when it is pressed | | `settings.ts` |
| `Shelf`, `Answer`, `Failed`, `Field` | Something the server keeps, what `ask()` gives, a field of the settings | | `settings-kit.ts` |

`Band` and `Signal` exist twice: from `protocol-types.ts` in hertz, from `state.ts` and `signals.ts` in kilohertz. `Marker` does, too: the page's is in `markers.ts`. Where a module needs both, it calls the first `ServerBand` or `ServerSignal`: `import type { Band as ServerBand } from './protocol-types.js'`.

A unit is refused where another one belongs: `send('view', { low_hz: view.lo, … })` is an error. A plain number fits every unit, and whatever was calculated is a plain number again. So say the unit where a value gets its name, at parameters, fields and what a function gives; inside of a calculation nothing watches. Neither does anything when two units are compared. In `protocol-types.ts` moments are plain numbers: whatever ends with `_ms` there, but for `late_ms`, is a `SignalMs`, so name it that where you take it out.

What comes up again and again:

- **`ask()` knows the routes.** One below `/api/` that `Api` doesn't have is refused, and so is a missing body, or one that the route doesn't take. A `?query` and `/api/themes/${slug}` are understood.
- **`Object.assign(a, { … })` checks nothing,** neither names nor types. Write the fields one by one, or `{ … } satisfies Partial<typeof a>`, which checks both where `a` is something of ours.
- **`station.band` is `null` until the station has said which.** `if (!station.band) return;` is enough where nothing is to be done without one. What can only happen while there is one calls `theBand()`.
- **Names of modes.** `modeNames` has them all, and `isMode(name)` tells whether something from a link, a file or the store is one. `keysOf(table)` gives the names of any other table of ours.
- **What was clicked:** `hit(e)?.closest('button')`. `e.target` can be the page itself, which has no `closest`.
- **Elements the page makes later** aren't in `PageElements`, so `$()` refuses them: keep them in a variable, or ask `document.getElementById`, which may give `null`.
- **Parts of our own markup:** `e.querySelector('button')!`, with the reason at the first of them in a function. For anything but a plain tag name say what it is: `querySelector<HTMLInputElement>('.find')`. That is a cast too, though it isn't counted.
- **Places in arrays** can be `undefined`. Ask with `for … of`, `at(-1)` and `??` where that costs nothing. In loops over samples and pixels `!` is right, with one line that says why no place lies outside.
- **`textContent` and `value` want words:** `String(n)`. `setAttribute` takes numbers and `true` as well.
- **Something that several modules keep fields on** is put together with `interface … extends A, B`, as `ReceiverWindow` is. That is an error where two of them use one name for different things. `A & B` only makes such a field `never`, and nothing complains: a window's `tab` was once its order in a dock and the kind of its controls.
- **Fields of a class** are declared with `declare`, which leaves nothing in the script.

`tools/page.sh` says the folder with the files as the server has them, which the page checks serve. It builds only when something in `web` changed, and otherwise takes a moment. With `CQ_PAGE=FOLDER` the checks take what was made before and need no Rust.

### Signals for the tests

They are in no repository, because some of them hold what people said. Never add any. For new tests make signals up, and call people K1ABC or W9XYZ.

- `CQ_RECORDINGS` is a folder of recordings from a radio. Expected results are in its folder `expected`.
- `CQ_SAMPLES` is a folder of signals that others offer for testing. In `text` are those for `crates/server/tests/samples.rs` and for the tests of AIS, ACARS, ADS-B, RDS, packet, the MFSK family (`multitone`), PSK, MT63, Throb and Hellschreiber in `crates/decoders`. `pictures` is for `crates/server/tests/programs.rs`. `voice` is for `voice.rs`, with a list in `cases.json`. `reports` is for the reports to APRS-IS.
- `CQ_THEMES_ORIGINAL` is a folder with `e13.etheme` and `OldE-Black.etheme`. What becomes of them is compared with an older result in `data/try/themes` inside it.

`tools/accept.sh` runs the real server on such recordings. It checks speech with Whisper, FT8 against known messages, going back in time, slow and far lines, 20 listeners with 4 receivers each, and the page in headless Chrome. Name one or more of `net weather captions ft8 time slow load browser` to run only those. For `captions`, `scripts/speech.sh` has to run. The images are named in `tools/accept.py` and `tools/accept_browser.py`, and the model is in `data/models`. It downloads nothing.

### Settings from the environment

| Name | For | What it does |
| --- | --- | --- |
| `CQ_RECORDINGS`, `CQ_SAMPLES`, `CQ_THEMES_ORIGINAL` | Tests | See above |
| `CQ_WRITE_TYPES` | `page_types.rs` | Writes `web/protocol-types.ts` again |
| `CQ_SEEN` | Tests of the server, page checks | A file for all messages and answers of the tests, for `tools/types-seen.py` |
| `CQ_VOICE` | `voice.rs` | Only the cases whose name has this in it |
| `CQ_LOOK` | `samples.rs` | Looks at one sample by hand; the test says how |
| `CQ_MEMORY` | `tools/capped.sh` | The most memory, such as `12G` |
| `CQ_PAGE` | Page checks | A folder that `tools/page.sh` made, instead of building the page |
| `CQ_SLOW` | Page checks | Set on a slow machine: speed is told but doesn't count |
| `PAGE_CPUS` | `tools/page-check.sh` | Gives the browser only so many cores, such as `1.5` |
| `CQ_PORT` | `accept.sh`, `attack.py` | Another port than 8195 or 8123 |
| `CQ_FILM` | `film.py` | Makes only `film-pc` or `film-phone` |
| `CQ_SHOTS` | `accept.sh` | Where its pictures go |
| `CQ_WSJTX_IMAGE` | `accept.sh` | Another image that has `jt9` |
| `CQ_GAIN` | `scripts/radio.sh` | `auto`, or a number |
| `CQ_RADIO_PROGRAM`, `CQ_RADIO_IMAGE` | `scripts/radio.sh` | The path of a `cqusdr-soapy` to try in place of the image's own program, and another image |
| `CQ_SPEECH_MODELS`, `CQ_SPEECH_MODEL`, `CQ_SPEECH_CPU` | `scripts/speech.sh` | The model's folder and file, and staying off the graphics card |

The server itself reads none of these. It looks for the programs of others in `PATH`. The services and the image also set `MALLOC_ARENA_MAX=8` for it, so that memory it no longer needs doesn't lie about.

## How to add things

- **A decoder in Rust.** Implement `Decoder` from `crates/proto`, and add it to `OWN` and `open` in `crates/decoders/src/lib.rs`. Say in `DIALS` in `crates/server/src/plan.rs` where it is used, and what the settings call it in `web/decode-page.ts`. Its `Topic` decides who may read it. A mode it brings to the page needs a topic of Help that claims it, as under “A topic of Help” below.
- **A decoder that is a program.** Add it to `ALL` in `crates/decoders/src/outside/mod.rs` with a function that reads a line of what it prints. Build it in `Dockerfile`, name it in `tools/programs.sh`, and add it and its license to [decoders.md](decoders.md). The rest is as above.
- **A decoder for conversations** also needs a line in `web/families.ts`, or Conversations leaves it out: its family, the width of its trace, and how near counts as the same signal.
- **Digital voice** is a mode for listening and not in those lists. The server's side is `crates/decoders/src/voice.rs`, and the program that decodes is `programs/digital-voice.py`. A new one needs a topic of Help that claims it.
- **A mode for listening.** `Mode` is in `crates/proto/src/types.rs`, the sound is made in `crates/dsp/src/demod.rs`, and the page knows modes from `web/modes.ts`. A new one needs a topic of Help that claims it.
- **A setting for the owner.** Those of `config.toml` are in `crates/server/src/options.rs`, those of the station in `crates/server/src/reports/station.rs`. Then add a row to its page in `web`, other words to find it by in `web/settings-words.ts`, and what the made-up station answers in `web/tests/standin.py`. Say in the topic of Help for that page what the setting is for. A new main page of the settings needs a topic that claims it.
- **A topic of Help.** Every new mode, side window or main page of the settings needs a topic that claims it. Write `web/help/NAME.md` with `# Title` on its first line, in the format that `check` in `crates/web/src/help.rs` allows, add `- [Title](NAME.md)` under its group in [web/help/README.md](../web/help/README.md), which gives the order, and add the name to `TOPICS` in `help.rs`. Notes at the end of the file, each after `<!--` and before `-->`, say the rest:
  - `modes: FT8; Morse, all` are the names in `MODES` of `web/modes.ts` that it explains.
  - `explains: act view:talk settings:radios` are the side windows (by their id), views and settings pages whose “?” leads to it.
  - `also: axis colors` are other words that the search finds it by.
  - `for: owner` or `for: helper owner` says who gets it; without it, everybody.
  - `needs: chat` names what a station has to have, or it is left out.

  The ids of side windows, the views and the features that `explains` and `needs` may name are lists in `note` in `crates/web/src/help.rs`. A new one goes there, too.

  The Rust tests of `cq-web` check the format, that the folder, `TOPICS` and the contents name the same files and titles, that links between topics lead somewhere, and that each topic has at least 60 words besides headings, tables and notes. They also count the topics, so change that number in `help.rs` and in `lib.rs`. The page check `check_help` tries that every mode, side window and main settings page has exactly one topic for each visitor, helper and owner who can get there.
- **A message between page and server.** The contract is `crates/proto`, and [AGENTS.md](../AGENTS.md) says when it may change. A change of shape needs a new `PROTOCOL_VERSION`, there, in `web/protocol.ts` and in `web/tests/standin.py`. `web/demo.ts` speaks it, too.
- **The types of messages and answers.** `web/protocol-types.ts` is made from the Rust types and never changed by hand: `CQ_WRITE_TYPES=1 tools/capped.sh cargo test -p cq-server --lib page_types` writes it, and without `CQ_WRITE_TYPES` the same test fails when it is out of date. It has `ServerMsg`, `ClientMsg`, and `Api` with what each route takes and gives. A new route goes into `routes` in `crates/server/src/page_types.rs`, which also says what to write at a field that may be left out or is a frequency. To hold the types against what the server says in its tests, run them with `CQ_SEEN=/tmp/seen.txt`, a new file, and then `tools/types-seen.py /tmp/seen.txt`, which needs Node. `tools/ship.sh` and GitHub do that with the tests they run anyway.
- **The made-up station of the page checks.** What `web/tests/standin.py` says and takes is held against the same types, so that it can't part from the server unnoticed: `CQ_SEEN=/tmp/page.txt PAGE_LANE=1 tools/page-check.sh --only check_more`, then `tools/types-seen.py /tmp/page.txt`. Whatever a check sends by itself counts, too. A message that is wrong on purpose goes out with `odd()` in place of `text()`.
- **A file of the page.** Put it into `web`, and the next build has it. Its name has small letters, digits and hyphens. A file of a kind that `crates/web/src/sources.rs` doesn't know stops the build, since it may be there by mistake.
- **A module of the page** is `web/NAME.ts`, in TypeScript. It is imported and served as `NAME.js`: the Rust build puts blanks where the types were, so lines and columns stay the same, and it needs no Node. It doesn't check whether the types are right: `tools/types.sh` does, see “The types of the page” above. What is more than a type, such as `enum`, `namespace` or `private` at a parameter, stops the build with file and line, as a syntax error does.
- **The films behind “See how it works”.** `tools/page-check.sh --only film --shots web` makes `web/film-pc.webm` and `web/film-phone.webm` again, from the made-up station behind `?demo`. Never film a real station: its call signs and words would become public. Each new film adds up to 3 MB to the repository for good, so do it only when a scene no longer looks like the page. The scenes are in `story` in `web/tests/film.py`, and their words also in `SCENES` in `web/film.ts`, for those who can't see the picture.
- **A crate.** Run `tools/licenses.py`, which writes [THIRD-PARTY.txt](../THIRD-PARTY.txt) and refuses licenses we don't accept.

A new decoder needs a row in [features.md](features.md), with its name as in the registry, and one in [decoders.md](decoders.md), under what is implemented in Rust or under what programs do. When a mode is proven by a signal from outside our own code, change its readiness and evidence in features.md.

## A new version

1. The version is in `Cargo.toml`, in one place for all crates. Any cargo build then puts it into `Cargo.lock`.
2. Write what someone who runs a station would notice into [CHANGELOG.md](../CHANGELOG.md), under a heading with the version and the day: `## 0.2.0, 2026-12-31`. The settings show its first part under “What is new”, and a test fails if that is about another version.
3. Look at `/?demo`, and take the pictures again if the page looks different.
4. Run `tools/accept.sh` and `tools/soak.py`.
5. `tools/ship.sh MESSAGE_FILE`. Further words after the file are a command that runs once it is committed, such as one that restarts a server.
6. `tools/release.sh VERSION` shows what would become public, and `tools/release.sh VERSION --push` releases it. The tag then has GitHub [make the image](#the-ready-made-image).

## The public copy

`tools/public-copy.sh DIR NAME EMAIL` makes a repository with one commit at `DIR`, without the notes about one station and without the script itself. It sends nothing. NAME and EMAIL are who the commit says made it. Your own git settings and hooks have no part in it: what git would commit is written out byte for byte, `tools/private-words.py` searches that, and exactly that is committed.

It looks for the patterns of `data/private-words.txt` in all names and in every byte of the files, also in words split over a line end, inside gzip and in the texts of PNG pictures. Only the project's own address and that of its images may be there. What the program can't read in full is refused as well: links, archives, UTF-16, damaged files. So are files that don't belong in it by their name, such as sound, databases, and all that have "key" in it or begin with `id_`; only `crates/` and `web/help/keys.md` may have "key". A file with the header of a private key is refused wherever it is. If it refuses, there is no commit, and `DIR` stays with what was refused: delete it.

It can't find words in other encodings such as base64, in HTML entities, or in what a picture shows, so look at each picture.

A place on the maps of the world may have a name that is on the list. `data/private-words-allowed.txt` can allow it, with lines of `web/map-world.bin` or `web/map-detail.bin`, a tab and the exact name. It counts only where that is the whole name of the place, and in no other file.

The list has one pattern a line, as `grep -iE` reads them, without empty lines. Of the escapes with a letter only `\b` is understood, and classes such as `[[:space:]]` are not; the program names the line it can't use.

## A release

`tools/release.sh VERSION` makes the public copy of the last commit of `main`, puts exactly its files as one commit on top of the public `main`, and gives it the tag `vVERSION`. So `git pull` always works for others. It shows which files change, and sends nothing: the result stays in a folder to look at. With `--push` it does all of it again and sends the commit and the tag, both or neither, and never by force. Then it makes the page of the release on GitHub, with `gh`: its text is the newest section of `CHANGELOG.md`, and links to files lead to those of the tag. Where `gh` is missing or fails, it says what to do by hand and leaves the text in a folder; the version is released all the same. It is not in the public copy.

It refuses if `main` isn't checked out or has something that isn't committed, if `Cargo.toml`, `Cargo.lock` or the newest heading of `CHANGELOG.md` has another version, if the tag is public already, or if the files aren't exactly those that passed all checks in `tools/ship.sh`, which notes them in `cqusdr-passed` in the folder of git. So the last commit before a release has to be made with it. What somebody changed in the public repository alone, such as a proposal of Dependabot, is undone: it is in the list of what changes, so take it over into `main` first.

Who the commit says made it and where it goes are in the private file `data/release.env`, one a line and without quotes, or in the environment: `RELEASE_NAME`, `RELEASE_EMAIL` and `RELEASE_REPOSITORY`, which is an address for `git push`.

## The ready-made image

`.github/workflows/image.yml` runs for each tag such as `v0.3.0` and publishes `ghcr.io/0xc0re/cqusdr`. It can't run for a pull request. While the repository is private it only says that it did nothing; by hand, for a tag that is there: `gh workflow run image.yml --ref v0.3.0`. Its steps are in `tools/image.sh`, and all can be tried here:

1. `tools/image.sh build VERSION`, on a machine of each architecture, builds the image with `DECODERS=few`. `VERSION` has to be that of `Cargo.toml`.
2. `tools/image.sh check IMAGE VERSION` starts it with a made-up radio and no more rights than in `compose.yml`. It fails if `--version`, the page, `/healthz` or a program isn't right, or if a decoder of AMBE or AAC is in it. `check.yml` does these two steps for each change.
3. `tools/image.sh packages IMAGE` lists Debian's source packages for all that is in it, and `tools/image.sh source VERSION FILE...` gets exactly these from Debian, for both architectures, checks them and puts them into an image of their own. They are whole and for every package, whatever its license. If one can't be had, nothing is published.
4. `tools/image.sh publish REPOSITORY VERSION` sends the source first, then the images, and last the names `VERSION` and, if no newer version has a tag, `latest`. A version is published once. To try it, run a registry of your own: `docker run --publish 127.0.0.1:5000:5000 registry:2`. Only this job may write, and it builds nothing.

**Keep `VERSION-source` as long as anybody can get `VERSION`.** That is what the GPL asks for.

`compose.yml` takes `latest` and builds only with `--build` or if there is no image to be had. So it works before the first image is published, and in a fork without one.

## What runs on GitHub

`.github/workflows/check.yml` runs the format, clippy, the tests, the licenses, the documents, the types of the page, every page check and `tools/attack.py` for each change. What the server and the made-up station said in those tests is held against the types. It also builds with the oldest Rust we name, and the small image, which it starts. `image.yml` [publishes that one](#the-ready-made-image) for a tag. `decoders.yml` builds the big image when something about the decoders changes, and `audit.yml` looks every week whether a hole has become known in a crate. `dependabot.yml` proposes newer actions and Docker images; the browser of the page checks, the Rust version and TypeScript are changed by hand. None of them has recordings or a radio, so `tools/accept.sh` never runs there.

`image.yml` always runs on GitHub's machines. So do the others unless the repository has the variable `RUNNER`, which names the labels of a machine of one's own:

- Use it: `gh variable set RUNNER --body '["self-hosted", "LABEL"]'`. Go back: `gh variable delete RUNNER`.
- Such a machine needs Docker, `git`, `python3`, `curl` and a C compiler. `tools/get-rustup.sh` fetches Rust if there is none.
- With one runner the jobs run one after another. Work on the same computer meanwhile disturbs the checks that measure time, so don't run `tools/ship.sh` beside them.
- Pull requests always run on GitHub's machines. **Before the repository becomes public, remove the runner itself**, not only the variable: a pull request can change the workflow and ask for any runner that is registered.
