# How it is built

One program does it all: it takes the signal of one or more radios, turns it into sound, pictures and text, and serves the page. Programs of others drive the radios and read many of the modes. They run as programs of their own.

Files without a folder are in `crates/server/src`. Why things are so is in [decisions.md](decisions.md), and how to work on it in [development.md](development.md).

## The crates

| Folder | What it does |
| --- | --- |
| `crates/proto` | The contract: messages, frames, decoders, who may see what |
| `crates/radio` | Recordings, the radio, and the last minutes of its signal |
| `crates/dsp` | From the radio's signal to sound, waterfall and a list of signals |
| `crates/decoders` | Text decoders, and what runs the programs of others |
| `crates/etheme` | Reads window frames out of Enlightenment themes |
| `crates/web` | Holds the files of the page, which are in `web`, inside the program |
| `crates/server` | Listeners, sharing, limits, votes, settings |

Beside them are `programs`, small programs of our own that the server runs, `tools`, for whoever works on it or runs a station, and `scripts`, which start a radio and captions in containers.

The other crates know nothing of the server. `parts.rs` says what it needs of them, and `connect.rs` connects the two. Tests put simple stand-ins there instead.

`hub.rs` has what everyone shares. In `hub/moving.rs` radios go to other bands and people vote on it, in `hub/saved.rs` is what the owner sets up, and `hub/arrange.rs` starts and stops radios. A radio that is on is a `Tuner` (`tuner.rs`). `room.rs` knows who listens to which.

## Threads and tasks

Work on signals has threads of its own. Everything about connections is async, on tokio.

| Thread | How many | What it does | Where |
| --- | --- | --- | --- |
| `radio`, `radio-watchdog` | One each for a radio | Reads its signal; notices when it stops, and gives back memory that is no longer needed | `crates/radio/src/radio.rs` |
| `live` | One for a radio | Everything people hear and see live | `engine.rs` |
| `radio-program`, `radio-log` | For a radio whose program the server starts | Keeps the program running; reads what it says | `programs.rs` |
| `past` | One for a listener who is back in time | The same as `live`, from another place | `engine.rs` |
| `again` | One for a replay | Plays the last seconds of one receiver a little faster | `replay.rs` |
| `backfill` | While a waterfall is drawn anew, three at work at a time | Draws the last seconds | `backfill.rs` |
| `text-…` | One for a decoder that runs | Reads text or pictures | `decoding.rs` |
| `decode-…` | A quarter of the processor's threads, at least one | Runs programs that read a file for each time slot, such as FT8 | `crates/decoders/src/host/pool.rs` |
| `decoder-feed` | One for a program that reads a stream | Feeds it, and starts it again | `crates/decoders/src/host/stream.rs` |
| `decoder-room` | One | Stops programs that write too much | `crates/decoders/src/host/room.rs` |
| `voice-in`, `voice-out` | For a channel of digital voice | Signal in, speech out | `crates/decoders/src/voice.rs` |
| `speech-watch` | One, with captions | Looks every two seconds whether the speech server answers | `crates/decoders/src/speech/mod.rs` |
| `radio-watch` | One | Looks twice a second how the radios are, and tidies up once a minute | `hub/arrange.rs` |
| `heard` | One | Writes down who was heard | `heard.rs` |
| `report-…` | One for each site, unless a recording plays | Sends reports | `reports` |
| `links` | One for each program that takes the raw signal or live sound | Makes what it asked for | `links/feed.rs` |
| `radio-again` | While a radio that failed is tried again | Looks for it, so that the others are minded meanwhile | `hub/arrange.rs` |
| `voice-aside` | For a moment | Starts and ends a program for digital voice | `crates/decoders/src/voice.rs` |
| `find-radios` | While someone looks | Lists what is plugged in | `finding.rs` |

On the async side each connection has a task (`serving.rs`), and each open page has two: one that listens to it and one that writes (`session.rs`). Another looks every 20 seconds whether a radio should go to its resting band, whether a radio's program is silent, and whether the command line made a new key (`main.rs`).

## From the radio to the browser

1. **The radio.** `ConnectorSource` takes the signal from `soapy_connector`, `rtl_connector` or `rtl_tcp` over the network. `FileSource` plays a recording. When the band changes, a new epoch begins. A place in the signal is an epoch and a number of samples in it, and everything shares that one clock. `clock.rs` beside it keeps it in step with the time of day.
2. **The history** (`crates/radio/src/history.rs`). The signal is kept in memory as pairs of 16-bit numbers, in blocks of 8192. Their memory (`pool.rs` beside it) goes back to the system when the history becomes shorter. This is what going back in time plays. The live engine reads from it like everyone else, so no reader can hold up the radio.
3. **The engine** (`engine.rs`) takes 20 ms at a time. All who listen live to one radio share one engine. If it falls more than a second behind the radio, it goes on from now and counts what it left out.
4. **One large transform for all** (`crates/dsp/src/channelizer.rs`) turns 40 ms of signal into its frequencies, every 20 ms. Everything else picks from those: each receiver with its filter and sound, the close-up in its window, each listener's waterfall, what the decoders are fed, and the list of signals. `RealPath` in `connect.rs` holds them.
5. **Sharing** (`desk.rs`). Receivers that are set the same are worked out once, and so are decoders. `audio.rs` cuts the sound into frames of 40 ms and packs it.
6. **The outbox** (`outbox.rs`). Each page has one. Adding to it never waits. Text goes first, then sound, then pictures. A waterfall row now and then goes before the sound, so that the page can tell where it is. What is older than half a second is thrown away. If text piles up, the connection ends.
7. **The line** (`line.rs`). The page is asked a few times a second how far it is behind, and gets fewer pictures until the sound is in time again.
8. **The page.** `web/connection.js` has the connection and `web/protocol.js` unpacks the frames. Sound goes through `web/audio.js` to `web/mixer-worklet.js`, which mixes all receivers on the browser's sound thread. Waterfall rows go into `web/history.js`, and `web/waterfall.js` draws them.

World is drawn by `web/world.js` and the files beside it:

![The last day played on the globe: night comes, and everybody who was heard lights up at their hour](pictures/world.png)

Frames are described in `crates/proto/src/frame.rs`, and messages, which are JSON, in `message.rs` beside it.

## From the browser back

1. **Coming in** (`http.rs`, `websocket`). The server checks that its own page asks, whether the address is blocked or belongs to a program that never loaded the page, and whether there is room. The rules for countries and time are looked at in `Hub::enter`.
2. **Hello.** The first message says which version of the protocol the page speaks. Another version is told to load again. The owner's session comes from a cookie and never from a message.
3. **A message** is at most 4096 bytes. Whoever sends too many is read more slowly. After ten that make no sense the connection ends.
4. **`Session::handle`** looks whether this person may do that (`people.rs`), whether the receiver makes sense and is on the band, and whether there is a place (`limits.rs`) and time on the processor (`budget.rs`) for it.
5. **The engine** gets a `Command`. It spends at most 4 ms on them before the next piece of signal. Of several wishes for the same receiver or view only the last counts, so dragging holds nobody up.

**Going back in time** starts an engine for that listener alone. It reads the history from another place, and ends when they come back.

**Changing the band** goes another way, because it is about everyone on that radio. `Hub::ask_band` looks for a radio that is there already or that nobody uses. Otherwise the owner, a helper, the settings or a vote decide (`room.rs`, `votes.rs`). Then `Tuner::go` moves the radio. When the new signal arrives, the engine says so through `bands.rs`, and each session tells its page.

**Settings** come over plain requests and not through the websocket: `settings.rs`, `options.rs`, `keeping.rs`, `door.rs` and `people.rs`. The page says what a setting was and what it is to be, so that two people can't undo each other's changes unseen.

## Who may see what

Everything that is decoded has a `Topic`, such as contacts of amateurs or private speech. `crates/proto/src/privacy.rs` says which topics visitors may read. There are two questions to keep apart: `Role` is what someone may read, and `Rank` what they may do. A helper reads what a visitor reads.

- **Most decoders** have one topic for all they find.
- **Captions** start as private speech, whoever is heard. `Voices::label` in `voices.rs` makes them public for nets, broadcasts and weather radio, and readable live for amateurs and CB unless the owner keeps those. It judges by what the receiver's filter lets through and not by the frequency alone, or a filter pushed aside would open the conversation next door. When in doubt it stays private.
- **Before that,** `Session::may_caption` doesn't even start captions for a visitor where they may not read them.
- **Names in digital voice** get their topic in `Desk::talker`: open for amateurs and broadcasts, for the owner everywhere else.
- **The gate** is `Outbox::send`. Whatever was decoded passes through it on its way to a page, and it leaves out what that listener may not see. Whoever adds a new way for text to reach a page has to go through it.
- **Search** also asks `can_be_searched`: nobody but the owner can look up what amateurs said.

What leaves by another way has rules of its own:

| Way out | Rule | Where |
| --- | --- | --- |
| The gallery | Recordings are for the owner, and pictures by their topic. Nothing from a band that is only for the owner | `Item::allows` in `gallery.rs` |
| Who was heard | Only contacts of amateurs, and never what they wrote. Bands only for the owner are left out | `heard.rs` |
| Sound for captions | Only to this computer, or to a private address that `--speech` names | `place.rs` in `crates/decoders/src/speech` |
| Reports and MQTT | Never speech. Only from decoders that always run, live, from a real antenna | `reports` |
| A backup | Only for a session that was opened with the owner's key. Other owners could still sign in with it after they were removed | `backup/serve.rs` |
| The version and what is new | Only for owners | `overview.rs`, `changes.rs` |
| `/healthz` | Strangers read only that something is not working | `tuner.rs`, `for_strangers` |
| `/metrics` | Only with the token, and only numbers | `metrics.rs` |

## How a program of others runs

1. `find_program` looks for its name in `PATH`. If it isn't there, the page shows the mode with the reason.
2. `Program::start` in `crates/decoders/src/host/program.rs` starts it with a low priority and with limits on memory, open files and the size of a file. Of the server's environment it gets only `PATH`. Where Linux has Landlock and `setpriv` 2.41, it can read only the system's own programs and files, and write only into its folder. The log says so if that isn't possible.
3. Each run has a folder of its own in `tmp` in the data folder, which goes afterwards. A program that writes more than 64 MB there, or 512 MB for satellite pictures, is stopped.
4. It is fed in one of two ways: a stream on its standard input, or a file with the sound of each time slot. Both skip signal rather than wait for a program that is too slow.
5. What it prints is read line by line, as something a stranger sent by radio: every field may be missing or nonsense.
6. After three failures in a row the owner's overview says so (`host/health.rs`).

`tools/programs.sh` puts a closed box from Docker around each program on top of that. The server doesn't know the difference: it sees a command with the same name.

**Digital voice** is one program, `programs/digital-voice.py`, for all its modes. It is asked once at the start which of them it can do. **Captions** are the exception: they go to a whisper.cpp server on the same computer, or to one on a private network that the command line names. `crates/decoders/src/speech/place.rs` is the only way there, and looks at the address each time.

**The program of a radio** is found in the same `PATH`, but isn't shut in like this, because it needs the radio. It gets limits on memory and open files.

## What is on the disk

All of it is in the data folder: `data`, unless `--data` says otherwise. Changed settings replace their file in one step, so a crash leaves the old one or the new one.

| Name | What is in it | Where |
| --- | --- | --- |
| `config.toml` | Settings for changing by hand. The page changes some of them and leaves the rest alone | `config.rs`, `config_edit.rs` |
| `radios.toml` | Radios and bands | `radios.rs` |
| `station.toml` | The station's name, call sign and place, and what it reports | `reports/station.rs` |
| `station-secrets.toml` | Passwords for reports | `reports/station.rs` |
| `kept.toml` | How long things are kept | `keeping.rs` |
| `owner-key` | The owner's key | `auth.rs` |
| `owner-sessions` | Who is signed in, as hashes | `auth.rs` |
| `people.json` | Owners and helpers, with their pass-phrases as hashes | `people.rs` |
| `door.json` | The rules for visitors | `door.rs` |
| `countries.bin` | Which address is from which country, if the owner made that list | `countries.rs` |
| `blocked.json` | Who is blocked, and until when | `blocked.rs` |
| `page-key` | Makes the cookie that shows a browser has loaded the page | `robots.rs` |
| `bookmarks.json` | Bookmarks for everyone | `bookmarks.rs` |
| `guide.json` | The shortwave guide | `names.rs` |
| `markers.json` | Places on the map | `markers.rs` |
| `sound-token` | The secret part of the address of the live sound | `links/mod.rs` |
| `themes` | Window themes | `themes.rs` |
| `map` | Roads and towns around the station | `map.rs` |
| `gallery` | Pictures and recordings | `gallery.rs` |
| `heard` | Who was heard in the last day | `heard.rs` |
| `tmp` | Folders of decoder programs that run | `connect.rs` |
| `restore-unfinished` | Only while a backup is brought back. If it is still there, that broke off, and the server doesn't start | `backup.rs` |
| `in-use` | Held by the server that runs, so that no second one uses the folder | `files.rs` |

Files with a line at the top that says the settings page wrote them can be changed by hand while the server is stopped.

A backup has the settings, keys, themes and the map. It leaves out `gallery`, `heard`, `tmp` and who is signed in (`backup.rs`). The settings page saves the same (`backup/serve.rs`), one at a time: it is written to a file in the data folder that loses its name at once, so nothing stays of it.

Only in memory are the radio's signal, decoded messages, the chat, and the addresses of visitors, except those that are blocked or that the owner always lets in. Personal bookmarks, the logbook and how the page looks are kept by each listener's browser.

## When something fails

- **A decoder** that crashes says so to those who read it. The rest goes on.
- **An engine** that crashes starts again after a second, then two, four and so on up to a minute. Its listeners stay. One that plays the past isn't started again: its listener goes back to live.
- **A radio's program** that ends, or sends nothing for 40 seconds, is started again if the server started it. Otherwise the server connects again when it can.
- **A radio** that fails leaves the others alone. The server also starts without any that works.
- **The server** itself is started again by systemd or Docker, if it was set up that way.
