# cqusdr

A web radio for many people at once, in Rust. A radio hears a whole band; everyone who opens the page sees its waterfall and listens to what they like, each with their own receivers, filters and place in time. Several radios can be on different bands at once.

![The waterfall of a band with two receivers open and live captions below](docs/pictures/station.png)

![The band in 3D with a receiver, Activity and Bookmarks docked beside it](docs/pictures/docked.png)

The pictures show the made-up station that every server has at `/?demo`. All signals, words and call signs in them are invented.

## What it does

- Voice, broadcast FM in stereo, digital voice, HD Radio, DAB and DRM.
- FT8, Morse and many other text modes, pictures and weather charts, aircraft, ships and balloons.
- The band in three views: the waterfall, flat or as a landscape in 3D; Conversations, a row for each signal of voice, Morse, PSK31, RTTY, FT8 and other modes, with its trace and what it says; and World.
- Going back in time: what was missed can be heard again, and a link leads to a signal or to a moment of it.
- Live captions, written on your own computer, in lines and entries by the pauses in the talk.
- Windows that float, or dock at the sides of the band and share them, and frequencies in large digits that roll as on a gas pump.
- Who was heard: every station with its times, strength, distance and direction, call signs to watch for, and contacts in FT8 to follow message by message.
- A globe that plays back who was heard in the last day and becomes a map from close by.
- A chat in which a frequency is a click away, and bookmarks with folders, notes and the strength of the signal on each.
- A page made for phones as well, and window themes from Enlightenment e16.
- For the owner: settings on the page, helpers with a sign-in of their own, votes on changing the band, limits for visitors, a gallery of received pictures and recordings, and an overview that says whether all is well.
- Links to WSJT-X, fldigi, loggers, GQRX and players, and reports to PSKReporter and others. All of these are off until you switch them on.

[docs/parity.md](docs/parity.md) lists what is proven and what is missing.

It works with an SDRplay RSP1a, which it was made with. RTL-SDR sticks, other kinds of radio and several radios at once have only been tested against made-up ones, so tell us how it goes.

## Install it

With an RTL-SDR stick and Docker: `docker compose up --detach`, then open <http://localhost:8095>. The first time takes 10 to 30 minutes. [docs/install.md](docs/install.md) goes through it step by step, with Docker or without, and says how to let others in.

## Try it without a radio

You need Rust 1.90 or newer.

```sh
cargo run --release --package cq-server
```

Then open <http://127.0.0.1:8095/?demo> for the made-up station. To hear a recording of your own, add `-- --file FOLDER/80m-3750kHz-500k.cs16`: [how such a file has to be](docs/install.md#on-a-recording).

## Read more

| Document | What is in it |
| --- | --- |
| [web/help/README.md](web/help/README.md) | Help, as the page shows it: using it, the signals and modes, running a station |
| [docs/install.md](docs/install.md) | Setting up, settings, captions, letting others in, keeping it running |
| [docs/bands-and-radios.md](docs/bands-and-radios.md) | Radios, their programs and their bands |
| [docs/decoders.md](docs/decoders.md) | The programs of others that read many of the modes |
| [docs/map-data.md](docs/map-data.md) | Where the map comes from, and roads and towns around you |
| [docs/architecture.md](docs/architecture.md) | How it is built |
| [docs/development.md](docs/development.md) | Working on it, and testing it |
| [docs/decisions.md](docs/decisions.md) | Why it is as it is |
| [CHANGELOG.md](CHANGELOG.md) | What changed |

[CONTRIBUTING.md](CONTRIBUTING.md) says how to take part, and [SECURITY.md](SECURITY.md) what to do about a security hole.

## License

cqusdr is under the [MIT license](LICENSE). Three files are not: `programs/digital-voice.py`, `programs/js8.py` and `programs/dab-tuning-test.py` are under the GPL, version 3 or later, because of the GPL libraries around them. They are programs of their own, which cqusdr only runs. [THIRD-PARTY.txt](THIRD-PARTY.txt) names the work of others that is part of cqusdr.
