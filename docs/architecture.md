# How it is built

One Rust program, `cqusdr`, takes I/Q samples from one or more radios, keeps the last minutes of them in memory, turns them into sound, spectra and text, and serves the page over HTTP and a websocket. The page is TypeScript without a framework or packages of others; the Rust build only takes the types out. Demodulators, waterfall and many decoders are our own code; other modes are read by outside programs, and outside programs drive the radios. They run as processes of their own.

The numbers here are constants in the source, in the files named beside them.

Files without a folder are in `crates/server/src`. Why things are so is in [decisions.md](decisions.md), and how to work on it in [development.md](development.md).

## The crates

| Folder | What it does |
| --- | --- |
| `crates/proto` | The contract: messages, frames, decoders, who may see what |
| `crates/radio` | Recordings, the radio, and the last minutes of its signal |
| `crates/dsp` | From the radio's signal to sound, waterfall and a list of signals |
| `crates/decoders` | Text decoders, and what runs the programs of others |
| `crates/etheme` | Reads window frames out of Enlightenment themes |
| `crates/web` | Holds the files of the page, which are in `web`, inside the program. Its `build.rs` lists them and takes the types out of its modules, and its program `page` writes them into a folder for the page checks |
| `crates/server` | Listeners, sharing, limits, votes, settings |

Beside them are `programs`, small programs of our own that the server runs, `tools`, for whoever works on it or runs a station, and `scripts`, which start a radio and captions in containers.

The other crates know nothing of the server. `parts.rs` says what it needs of them, and `connect.rs` connects the two. Tests put simple stand-ins there instead.

`hub.rs` has what everyone shares. In `hub/moving.rs` radios go to other bands and people vote on it, in `hub/saved.rs` is what the owner sets up, and `hub/arrange.rs` starts and stops radios. `plan.rs` has what is sent where in each part of the world, and new bands are filled in from it. A radio that is on is a `Tuner` (`tuner.rs`). `room.rs` knows who listens to which.

## Threads and tasks

Work on signals has threads of its own. Everything about connections is async, on tokio.

| Thread | How many | What it does | Where |
| --- | --- | --- | --- |
| `radio`, `radio-watchdog` | One each for a radio | Reads its signal; notices when it stops, and gives back memory that is no longer needed | `crates/radio/src/radio.rs` |
| `live` | One for a radio | Everything people hear and see live | `engine.rs` |
| `radio-program`, `radio-log` | For a radio whose program the server starts | Keeps the program running; reads what it says | `programs.rs` |
| `past` | One for a listener who is back in time | The same as `live`, from another place | `engine.rs` |
| `again` | One for a replay | Plays the last seconds of one receiver a little faster | `replay.rs` |
| `elsewhere`, `elsewhere-aside` | Two for a receiver that is also heard from other places | The first lines all of them up and mixes them; the second searches for how late they are, connects and hangs up | `elsewhere/run` |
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

1. **The radio.** `ConnectorSource` (`crates/radio/src/connector.rs`) takes the signal over TCP: from `cqusdr-soapy`, `soapy_connector` and `rtl_connector` as pairs of little-endian 32-bit floats, with commands on a second port, and from `rtl_tcp` as pairs of unsigned bytes, with commands on the same connection. It takes 50,000 to 10 million samples a second from the first two, and 900,100 to 3.2 million from `rtl_tcp`. `FileSource` plays a recording of interleaved little-endian i16 I/Q. A rate has to be a multiple of 100. After 3 seconds of silence the connection is made anew, at first after 250 ms and then at most every 5 seconds. When the band changes, a new epoch begins. A place in the signal is an epoch and a number of samples in it, and everything shares that one clock. `clock.rs` beside it keeps it in step with the time of day.
2. **The history** (`crates/radio/src/history.rs`). The signal is kept in memory as pairs of i16, 4 bytes a sample, in blocks of 8192 samples (16 ms at 500,000 samples a second). `--history-gb` limits it, 1.5 GB for all radios together if nothing is said. The memory of the blocks (`pool.rs` beside it) goes back to the system when the history becomes shorter. This is what going back in time plays. The live engine reads from it like everyone else, so no reader can hold up the radio.
3. **The engine** (`engine.rs`) takes 20 ms at a time, 50 blocks a second at every sample rate. All who listen live to one radio share one engine. If it falls more than a second behind the radio, it goes on from now and counts what it left out.
4. **One large transform for all** (`crates/dsp/src/channelizer.rs`) turns 40 ms of signal into its frequencies, every 20 ms: a complex FFT of `rate / 25` points with 50 % overlap, 20,000 points at 500,000 samples a second and 400,000 at 10 million. Bins are 25 Hz apart at every rate. Everything else picks from those: each receiver with its filter and sound, the close-up in its window, each listener's waterfall, what the decoders are fed, the traces for Conversations, and the list of signals. `RealPath` in `connect.rs` holds them.
   - **A channel** (`extract.rs`) is fast convolution by overlap-save. It takes the bins around its frequency, multiplies them by its filter, transforms them back with a small inverse FFT at its own lower rate, and keeps the middle 20 ms. What is left of the tuning below 25 Hz is done by a mixer afterwards. The filter is a sinc with a Kaiser window, ±10 ms long, designed for 70 dB of rejection from 110 Hz beyond its edge (`filter.rs`).
   - **Sound** (`channel.rs`, `demod.rs`) has 12,000 samples a second, and 48,000 for broadcast FM. That of digital voice and digital broadcasts comes from outside programs at 8,000 to 48,000. USB, LSB and CW come straight out of the filter. AM is an envelope, SAM a PLL on the carrier, and FM a discriminator; these work at twice the sound's rate or more. Then come notches for whistles, noise reduction by at most 12 dB, automatic level, tone and a limiter (`listen`). Decoders get the signal without any of that.
   - **A waterfall row** (`spectrum.rs`) comes 20 times a second. The Blackman-Harris window is applied to the shared bins as a sum over 7 neighbors. A column shows its strongest bin, averaged over the blocks since the last row. Columns finer than 25 Hz get a transform of their own, 2, 4 or 8 times as long, so their bins are down to 3.125 Hz apart. A view has at most 4096 columns (`view.rs` in the server); the page asks for 2048 at most.
   - **A close-up** (`close_up.rs`) is the same with 512 columns over 3.6 times the filter's width, and at least 6 kHz.
   - **The list of signals** (`finder.rs`) is made once a second from averages over 4 to 8 seconds, with 40 signals at most.
5. **Sharing** (`desk.rs`). Receivers that are set the same are worked out once, and so are decoders. `audio.rs` cuts the sound into frames of 40 ms and packs it as IMA ADPCM, 4 bits a sample. Each frame has its own start value, so a lost one doesn't damage the next. A receiver with 12,000 samples a second takes 264 bytes for each frame, 53 kbit/s; broadcast FM takes 197 kbit/s, and 390 in stereo. Of our own decoders, `crates/decoders/src/skim.rs` reads every Morse, RTTY or PSK signal in a stretch of band side by side.
6. **The outbox** (`outbox.rs`). Each page has one. Adding to it never waits. Text goes first, then sound, then pictures. A waterfall row now and then goes before the sound, so that the page can tell where it is. Frames older than half a second are thrown away, and so is the oldest when a queue is full: 224 frames each for sound, rows and close-ups, 4 for traces. Rows from before, which fill the picture, wait in a queue of 32 until nothing else does. With 256 messages of text waiting, the connection ends.
7. **The line** (`line.rs`). A websocket ping goes out every 500 ms, and every 200 ms on a line in trouble. How much later than usual the answer comes is how far the page is behind. Above 300 ms it gets fewer pictures, in four steps down to one row in 8, until the sound is in time again. Only above 2 seconds is sound held back. A second channel of sound is the first thing to go.
8. **The page.** `web/connection.ts` has the connection and `web/protocol.ts` unpacks the frames. Sound goes through `web/audio.ts` to `web/mixer-worklet.ts`, which mixes all receivers on the browser's sound thread. It holds 120 to 500 ms of sound ready for each, brings it to the rate of the sound card by a windowed sinc of 16 taps, and takes up the drift between the two clocks by playing up to 0.5 % faster or slower. Waterfall rows go into `web/history.ts`, and `web/waterfall.ts` draws them. In 3D `web/relief.ts` does, on the graphics chip: it reads the same rows into two rings of 512, one for the whole band and one for what is in view, and hands only new ones on. A point's color and height come from its level by one small table, so other colors cost nothing. Nothing of it exists before somebody switches it on. `land` in `web/view.ts` tells everything else where the front edge is.

**Traces** (`crates/dsp/src/traces.rs`) are the fine pictures beside the rows in Conversations: a page sends up to 32 places (`traces`, checked in `crates/server/src/traces.rs`) and gets 24 columns for each, eight times a second.

- The band is cut into slabs of 96 kHz around its center. Only a slab that somebody looks at is taken out of the shared transform, brought down to 100,000 samples a second, and turned into bins of 6.25 Hz over 160 ms. All listeners at one playhead share them, and without listeners there are none.
- So detail and levels are the same for every radio, and those of a narrow mode's close-up. The work grows with the slabs in use: about 0.12 % of a core for each. A radio with 500,000 samples a second has at most 7, one with 10 million at most 105.
- Each column shows its strongest bin. Where columns are finer than the bins, those without one of their own lie between their neighbors. What the radio doesn't hear is 0.
- New places in a slab that nobody looked at before begin up to 0.29 s later.
- An engine that starts, a seek and a change of playhead keep the places. A change of band forgets them, and the page asks anew.
- While paused no engine runs, so `backfill.rs` draws the traces that led up to that moment, once for each request or seek, with the waterfall. They go out like earlier rows, and `at` tells where they belong.
- In the outbox they have a queue of four frames, and `line.rs` thins them with the other pictures, before any sound is lost.

**The noise** is taken care of in two places. `web/ground.ts` learns from the rows of the whole band how high the noise lies at each place, by the lower levels of those around it, and `sampleRow` in `web/history.ts` takes that off, so everything that reads rows gets them level. `web/tones.ts` gives a level its color: it knows by how much the noise swings, and brings down what stays within that. The rows of a receiver's window are finer and swing more, so `web/close-up.ts` measures them by themselves.

**A receiver's window** is built by `web/receiver-window.ts`. Its large digits are `web/pump.ts`, which draws only while one of them rolls. What a mode reads is shown by `web/reader.ts`, in one of three ways: by time slots, as running text, or by sender. `web/overs.ts` divides speech into overs and lines, for the captions and for Conversations alike. Activity (`web/activity.ts`) shows the same log for all of them, `web/station-card.ts` what is known of one station, from the log and from the day in `web/day.ts`, and `web/watch.ts` keeps the call signs somebody waits for.

**What may be private** is forgotten in one place, `web/forget.ts`, when somebody signs out or in and when a session ends. A new module that keeps words of others has to be named there.

**The windows** float over the band (`web/windows.ts`) or are docked beside it (`web/dock.ts`). What somebody chose for the docks and what is shown are two things: `layOut` works out the second from the first and the room there is, changes nothing, and also says where a dragged window would land. The band keeps 360 by 240 pixels. For that the docks get smaller first, and then their windows become tabs of one another. The docks take their room from the page by the margins of `#desk`, so everything on the band measures its own box and never the screen, in `style.css` by `@container band`. While a border is dragged the waterfall is stretched, and it is drawn anew when the hand rests (`stretching` in `web/view.ts`). Each docked window has a record of its side, its place and its tab. That of a receiver is stored with the receivers of its band, those of the others in `docks`. A place that a receiver leaves with its band goes, and comes back with it.

Which view is shown is up to `web/views.ts`. While it is Conversations (`web/talk.ts`) the waterfall rests and the page asks for the whole band. It has a row for each signal, voice or digital, grouped by mode and in order of frequency: its trace on the left and what was read of it on the right. With only voice chosen it shows a lane for each, with time running sideways. What the rows of digital modes say is what the station reads all the time for everybody, which comes as `decoded` without a receiver's id and is kept by `web/heard.ts`; no receiver has to be open for it. The words of a voice come from the receivers that are open and from nowhere else. `web/on-air.ts` makes one row of all that is known of one signal: what was decoded, what the server's list has, and the voices. `web/talk-list.ts` draws those in sight, `web/talk-bar.ts` chooses among them, `web/families.ts` says which decoders read conversations, and `web/follow-along.ts` has the one receiver that goes from row to row. `web/lanes.ts` decides which voices there are, by the server's list, and `web/said.ts` keeps what our receivers read by its place on the band, also while another view is shown. How loud somebody was is worked out in `web/loud.ts` from the rows in `web/history.ts`.

**The traces** of those rows are far finer than the waterfall, so the station sends them apart. The page says which places it shows, at most 32, by `ClientMsg::Traces`, and gets eight frames a second with 24 levels for each place. `web/traces.ts` asks only when something changed, asks again after a new connection, and keeps a minute of each. It takes the noise of each place from the lower levels of that minute, so that noise is dark even where a signal fills most of the width, and it draws only the columns that are new. The serial of the question comes back in each frame, so one that was on its way when the rows changed still goes to the right places.

World is drawn by `web/world.ts` and the files beside it:

![The last day played on the globe: night comes, and everybody who was heard lights up at their hour](pictures/world.png)

### Frames

Messages are JSON in text frames, described in `crates/proto/src/message.rs`. For the page `web/protocol-types.ts` has the same as TypeScript, made from the Rust types. Sound and pictures are binary, little-endian, and described in `frame.rs` beside it. Each has a header of 20 bytes: kind (u8), codec (u8), count (u16), stream (u32), epoch (u32) and sample (u64). The last two are the place in the signal.

| Kind | What follows the header |
| --- | --- |
| 1, waterfall row | A byte for each column, then the edges of the view as two f64 in Hz. Stream 1 marks an earlier row |
| 2, sound | Codec 0 is i16 PCM. Codec 1 is IMA ADPCM: start value (i16), step index (u8), a zero, then 4 bits a sample. Codec 2 has that twice, for half the sum and half the difference of left and right. The server sends 1 and 2 |
| 3, close-up | The same as a row, for the receiver in `stream` |
| 4, traces | 24 bytes for each place asked for |

A level is one byte: `(dB + 140) * 1.7`, cut to 0 to 255, so a step is about 0.6 dB and 0 dB is a steady signal at full scale.

## From the browser back

1. **Coming in** (`http.rs`, `websocket`). The server checks that its own page asks, whether the address is blocked or belongs to a program that never loaded the page, and whether there is room. The rules for countries and time are looked at in `Hub::enter`.
2. **Hello.** The first message says which version of the protocol the page speaks. Another version is told to load again. The owner's session comes from a cookie and never from a message.
3. **A message** is at most 4096 bytes. Whoever sends too many is read more slowly. After ten that make no sense the connection ends.
4. **`Session::handle`** looks whether this person may do that (`people.rs`), whether the receiver makes sense and is on the band, and whether there is a place (`limits.rs`) and time on the processor (`budget.rs`) for it.
5. **The engine** gets a `Command`. It spends at most 4 ms on them before the next piece of signal. Of several wishes for the same receiver or view only the last counts, so dragging holds nobody up.

**Going back in time** starts an engine for that listener alone. It reads the history from another place, and ends when they come back.

**Listening from elsewhere** is like a replay: it holds the live sound of one receiver for one listener and sends its own. [How that goes](#listening-from-elsewhere) is below.

**Changing the band** goes another way, because it is about everyone on that radio. `Hub::ask_band` looks for a radio that is there already or that nobody uses. Otherwise the owner, a helper who has the right to, the settings or a vote decide (`room.rs`, `votes.rs`). Then `Tuner::go` moves the radio. When the new signal arrives, the engine says so through `bands.rs`, and each session tells its page.

**Settings** come over plain requests and not through the websocket: `settings.rs`, `options.rs`, `keeping.rs`, `door.rs` and `people.rs`. The page says what a setting was and what it is to be, so that two people can't undo each other's changes unseen. Every route, and who may use it, is in a table in `crates/server/tests/server/people.rs`; a test fails when one is missing there.

## Listening from elsewhere

The owner, and visitors if the owner lets them, can hear a voice from receivers of other people as well. All of it is in `elsewhere`, and only that folder makes such connections.

1. **The list** (`list.rs`, `web.rs`) is the owner's. A page sends ids, never addresses. An id is of this list, or of [the lists for the map](#receivers-on-the-map).
2. **The registry** (`registry.rs`) has the only way to a connection. A site gets one at a time, none within two minutes of the end of the last, and none by itself after it refused or hung up on purpose. There are four at most in the whole station, three of them for visitors. Whom the owner wrote on “Never use” (`never.rs`) gets none: the name is compared before it is looked up, and then every address it leads to. A new entry there ends the visits that go on. Two names that lead to one address are one site. Which sites are in use and how long each is left alone is written down before it is asked, so neither a restart nor a crash forgets it: what was in use then has its two minutes from the next start.
3. **The connection** (`dial.rs`, `line.rs`). The name is looked up once, every address it has must be a public one that is neither in use nor left alone, and the connection goes to the address that was checked. With https the certificate has to be good for the name and signed by somebody whom this computer trusts (`line/tls.rs`); there is no way around that. At such a site a rest of more than two minutes goes by its name only, since many can stand behind one address.
   - `owrx.rs` speaks to OpenWebRX+, `kiwi.rs` to a KiwiSDR, and `kinds.rs` knows which is asked. What they send is as hostile as what a browser sends: each kind has a limit. What comes is counted below the messages, and with https once more below TLS, where a record can be nothing but padding. We never send what would move a site's radio, nor a password. To a KiwiSDR we go by the path for other programs and not by that of its own page, so that its owner's limit for them holds.
   - A KiwiSDR counts its samples a little off 12,000 or 20,250 a second and says by how much. `kiwi/rate.rs` makes exactly 12,000 of it, since the lining up expects clocks that are nearly alike. Until the measured rate comes it goes by the nominal one, and a correction of less than 100 millionths makes no gap.
   - `--debug` writes down which messages a KiwiSDR sends before its first sound, by name only.
4. **Ours, late** (`run/ours.rs`). A thread takes the receiver's signal from the history, without the listening aids, and holds it back by as much as the others are late, 1 to 5 seconds. It counts samples and never looks at the clock.
5. **Lining up** (`crates/dsp/src/lineup.rs` and `follow.rs`). Finds the same talk in both, by delay and tuning together, and keeps track of it. A pause is no reason to doubt it. When both have speech and it doesn't match, it searches anew: our own signal can lack up to half a second without a mark.
6. **Mixing** (`blend.rs`, `clearness.rs`). Beside each other, the clearest, or a blend in which each part of the spectrum is turned into phase first. Two voices on a side band are never simply added up, and so a second channel is only made while the line takes one. Then `finish.rs` does Clarity and Quiet, once.
7. **The stage** (`run/stage.rs`). Everything on its way to the listener goes through one lock. Once it has ended nothing follows, and no hold stays.

What a place is doing is said in `why`, also while it lines up and once it has: `Other::why` for what goes on, with the numbers of the tracker, and `Refusal::why` and `End::why` for how it ended. How far it is behind is the least that was measured on arrival, and is said anew every 5 seconds at most.

The live sound goes on until there is something else to hear. While the receiver is tuned it is back at once, and the others follow when it has been still for 0.3 seconds. Going back in time, pausing, another band, another mode than USB, LSB, AM and SAM, and an hour without an answer end it. So do a minute without sound on the page, ten seconds without any from our own radio, a computer too slow to keep up, and a minute with nobody left to hear.

**Who hears the frequency** (`bands.rs`, `owrx/status.rs`). Two things are known of a place, both in memory only, and `GET /api/elsewhere` gives them to the owner's page, which puts the choice in order:

- *What it can be set to.* Its `status.json` lists that, but not what is on now. The page asks with `?choosing` when the owner opens the row, turns it on or opens the choice; never when it loads, and never by a clock. Then the server asks the places it doesn't know this of, four at a time, each for at most 8 seconds, 256 KB and 200 bands, over the same `dial.rs` as a connection. An answer is good for a day, and a failure for an hour. The page is answered at once and asks again after 1.5 and 3 more seconds if more may be known by then. It is no visit and changes no rest, but whoever is left alone at the moment, for whatever reason, isn't asked, nor is a site where we are: that would be a second connection.
- *Where it was.* The band it told us at our last visit, and when that ended. Only a hint, since sites change their band. Nobody is connected to just to find out.

When a place that the page chose itself comes to nothing, the page asks for the next (`goOn` in `web/elsewhere.ts`). For that the answer also says which places are in use or left alone now.

**Visitors** (`guests.rs`). Closed until the owner opens it. Then `GET /api/elsewhere` and `POST /api/elsewhere/map` answer them, too, without the places that aren't shared and whatever else is at the same host, and `Session::wish` treats those as if they weren't there. Shared places are kept by kind and address, not by id. The registry counts the connections of visitors by `Who`, and the player ends theirs sooner. The owner's own session is told the feature either way.

### Receivers on the map

The layer “Receivers” in World is for whoever has the feature `elsewhere` (`web/map-receivers.ts`). Switching it on, and a button on the line under the map, send `POST /api/elsewhere/map`; nothing else does.

- **The lists** (`directory.rs` and its folder). Receiverbook is asked for OpenWebRX on one band, linkfanel.net for all KiwiSDRs, and that only below 30 MHz. A copy is good for a day and for an hour. From one request to the next at the same site pass 15 minutes at least, and 24 hours after HTTP 403 or 429. When that was is written down before it is asked. While the server runs it also counts by a clock that nobody sets, so a computer whose clock is put right asks no sooner. A site that is on “Never use”, by name or by address, isn't asked, and the page is told `never`. When a list didn't come the page also gets what came of the last request (`why`, not kept over a restart) and when the next one is possible (`again_ms`). A page that comes chunked, packed, redirected, cut or too long is no list, and a copy goes on counting for 30 days, with its age beside it.
- **What is taken.** Each entry by itself, so a bad one spoils nothing: KiwiSDRs whose owners let other programs in, OpenWebRX from 1.2.3 on, only public addresses, no relays, nobody on “Never use”.
- **Ids.** Those of the map begin with `at:` and are made of kind, scheme, host and port (`Place::site_id`). `Session::wish` looks for an id among the places that the receiver has already, then on the owner's list, then in the lists for the map. So “Keep” and new lists end nothing: `Use::follow` gives a kept place its id on the list, and when that is undone the one of the map again. The page follows by the owner's list, and gets that again when the station names an id it doesn't know, as after “Keep” on another page.
- **Guests.** One that was picked never comes back by itself, neither when the line broke nor when it was too soon. Once it is kept it goes by the rules for the list, and when it is taken off again a reconnect that was planned is off, too.
- **On this band** (`on_band`). True for a KiwiSDR. For an OpenWebRX only from what `bands.rs` knows, and else it is left out. Nobody is asked for it.
- **Rings.** They stand exactly at the coordinates of the list. What is nearer than 17 pixels to another shares a ring with a number, and at the closest zoom only those at one spot do.

`Parts::elsewhere` and `Parts::directory` are None without a real antenna, so recordings and tests never connect to anybody. `elsewhere/stand_in.rs` has made-up places. The tests in `elsewhere/together.rs` are the only ones that use the real client in the whole server, and it can reach nothing but this computer there.

## Who may see what

Everything that is decoded has a `Topic`, such as contacts of amateurs or private speech. `crates/proto/src/privacy.rs` says which topics visitors may read. There are two questions to keep apart: `Role` is what someone may read, and `Rank` and `Right` what they may do. A helper reads what a visitor reads. `Standing` in `people.rs` puts a person's rank and rights together, and is asked anew for each request and message, so a right that is taken away is gone at once. The page only hears of them, as `helper`, `may:band`, `may:chat`, `may:bookmarks` and `may:listeners` among its features, and offers less.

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
| Reports and MQTT | Never speech. Only from decoders that always run, live, from a real antenna. The HamDV map is fed by the owner's own receivers instead, and only while they are on a band that visitors may hear too | `reports` |
| Listening from elsewhere | For owners, and for visitors if the owner lets them. The other site learns this station's address and what it is tuned to, and gets no sound | `session/elsewhere.rs` |
| The lists for the map | Only when somebody who may opens that layer. The two sites learn this station's address, and Receiverbook the band | `elsewhere/directory/net.rs` |
| A backup | Only for a session that was opened with the owner's key. Other owners could still sign in with it after they were removed | `backup/serve.rs` |
| The version, its commit and what is new | Only for owners. Nobody is asked whether there is a newer one | `overview.rs`, `changes.rs`, `updates.rs` |
| A check of the station | Only for owners. The program itself tells whoever may read the data folder | `check.rs` |
| `/healthz` | Strangers read only that something is not working | `tuner.rs`, `for_strangers` |
| `/metrics` | Only with the token, and only numbers | `metrics.rs` |

## A check of the station

`check.rs` has a line for each thing the station needs, for `cqusdr --check` and for `POST /api/check`, one at a time there. `check/place.rs` looks at the folder, the settings, the address and the proxy, `check/radios.rs` at the radios and `check/programs.rs` at the programs of others.

- **Whether a server is at work** is told by the lock on `in-use` in the data folder, or by cqusdr answering at the address. If either is so, or if this user may not look at the lock, no radio is touched. The line then has what `/healthz` says. A disk without locks, as some network folders, leaves only the address to tell.
- **A measurement** is `ConnectorSource::measure`. It counts what really comes. `read` can't tell, because it fills gaps to keep the time. It begins once the gain has stayed for a second. All radios are measured at the same time, as they have to work.
- **Nothing is written** but a file without a name in the data folder, for a moment.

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
| `people.json` | Owners and helpers, with their pass-phrases as hashes, and the rights a helper doesn't have | `people.rs` |
| `deeds.json` | What helpers did with their rights: 1,000 entries at most, for 30 days | `deeds.rs` |
| `door.json` | The rules for visitors | `door.rs` |
| `countries.bin` | Which address is from which country, if the owner made that list | `countries.rs` |
| `blocked.json` | Who is blocked, and until when | `blocked.rs` |
| `page-key` | Makes the cookie that shows a browser has loaded the page | `robots.rs` |
| `elsewhere.toml` | Receivers of other people that the owner may listen from | `elsewhere/list.rs` |
| `elsewhere-more.toml` | Those of them that versions before KiwiSDR and https can't read, and the order of all. Such a version starts without them | `elsewhere/list.rs` |
| `elsewhere-visitors.toml` | Whether visitors may listen from elsewhere, and which places on the list are shared with them | `elsewhere/guests.rs` |
| `elsewhere-never.toml` | Addresses never to connect to. Bringing back a backup keeps those of both | `elsewhere/never.rs` |
| `elsewhere-map.json` | The lists of receivers for the map, and when they were asked for. In no backup | `elsewhere/directory/store.rs` |
| `elsewhere-rest.json` | Which of them are in use, and how long to leave each alone. In no backup | `elsewhere/registry.rs` |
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
| `version` | The version that last started with these settings | `updates.rs` |
| `before-updates` | Backups of the settings, each made before another version changed anything. The last three. In no backup | `updates.rs` |
| `in-use` | Held by the server that runs, so that no second one uses the folder | `files.rs` |

**Another version.** Right after the server has the folder for itself, `updates.rs` compares `version` with its own. If it is another one, it writes a backup into `before-updates` and then its own version. An older one first tries to read everything a backup has. If it can't, it writes nothing and stops, with the command that brings back the newest backup of a version that isn't newer than itself. `crates/server/build.rs` finds the commit and the day of the build.

Files with a line at the top that says the settings page wrote them can be changed by hand while the server is stopped.

A backup has the settings, keys, themes and the map. It leaves out `gallery`, `heard`, `tmp`, `before-updates` and who is signed in (`backup.rs`). The settings page saves the same (`backup/serve.rs`), one at a time: it is written to a file in the data folder that loses its name at once, so nothing stays of it.

Only in memory are decoded messages, the chat, the radio's signal (but decoder programs get short pieces of it as files in `tmp`), and the addresses of visitors, except those that are blocked or that the owner always lets in. Personal bookmarks, the logbook and how the page looks are kept by each listener's browser.

## When something fails

- **A decoder** that crashes says so to those who read it. The rest goes on.
- **An engine** that crashes starts again after a second, then two, four and so on up to a minute. Its listeners stay. One that plays the past isn't started again: its listener goes back to live.
- **A place elsewhere** that is lost is tried once more after two minutes. One that hung up on purpose is not, nor one that was picked on the map. Until then, and when nothing is left, ours is heard.
- **A radio's program** that ends, or sends nothing for 40 seconds, is started again if the server started it. Otherwise the server connects again when it can.
- **A radio** that fails leaves the others alone. The server also starts without any that works.
- **The server** itself is started again by systemd or Docker, if it was set up that way.
