# cqusdr

A multi-user web SDR in Rust. The server takes wideband I/Q from one or more radios; everyone who opens the page tunes receivers of their own within it, with their own mode, filter, waterfall and place in time. Several radios can be on different bands at once.

**To run it** you need a radio, such as an RTL-SDR stick, and a computer with 64-bit Linux and 4 GB of memory: [install it](#install-it). Without a radio you can [look at the made-up station](#try-it-without-a-radio).

![The waterfall of a band with two receivers open and live captions below](docs/pictures/station.png)

![The band in 3D with a receiver, Activity and Bookmarks docked beside it](docs/pictures/docked.png)

The pictures show the made-up station that every server has at `/?demo`. All signals, words and call signs in them are invented.

## How it works

- **Input:** I/Q over TCP from our own `cqusdr-soapy`, `soapy_connector` or `rtl_connector` (32-bit float) or `rtl_tcp` (unsigned 8-bit), or a recording as interleaved little-endian 16-bit I/Q. The server takes 50,000 to 10 million samples a second from a radio.
- **History:** the raw I/Q stays in memory as 16-bit pairs, 4 bytes a sample. 3 GB hold 25 minutes at 500,000 samples a second. Going back in time demodulates it again, so signals nobody listened to can be heard, too.
- **Channelizer:** one FFT over 40 ms every 20 ms, with bins of 25 Hz, is shared by all who listen live to a radio. Each receiver and decoder is cut out of it by overlap-save with a filter and a small inverse FFT of its own.
- **Demodulators:** USB, LSB, CW, AM, synchronous AM, FM, and broadcast FM in stereo. Sound has 12,000 samples a second, broadcast FM 48,000. Notches, noise reduction and automatic level can be set for each receiver.
- **To the browser:** one websocket, with JSON messages and binary frames. Waterfall rows come 20 times a second with a byte for each column; sound is IMA ADPCM in frames of 40 ms, 53 kbit/s for a voice. On a slow line pictures give way before sound.
- **The page:** TypeScript modules without a framework, embedded in the server's binary. Building them needs no Node. An AudioWorklet mixes the receivers, and WebGL draws the waterfall in 3D.

[docs/architecture.md](docs/architecture.md) has the details.

## Decoders

**In Rust, part of cqusdr:**

- Morse, RTTY, PSK31, PSK63, PSK125 and QPSK; for Morse, RTTY, PSK31 and PSK63 also every signal in a stretch of band at once
- Olivia, Contestia, MFSK, DominoEX, THOR, MT63, Throb, Hellschreiber and RSID
- SSTV and weather fax
- NAVTEX, SITOR-B, DSC and AIS
- APRS and packet, ADS-B, ACARS
- RDS, EAS alerts, and the selective calls ZVEI, CCIR and EEA

**With outside projects,** which run in processes of their own:

- **Weak signals:** WSJT-X (FT8, FT4, WSPR, JT65, JT9, FST4, Q65), JS8Call with js8py, msk144decoder
- **Aircraft, balloons and sensors:** dumphfdl, dumpvdl2, libacars, dump978, RS, rtl_433
- **LoRa networks:** lorarx from dxlAPRS (Meshtastic, MeshCore, MeshCom, LoRaWAN, LoRa APRS, FANET)
- **Digital voice:** csdr, digiham and codecserver (DMR, D-Star, Fusion, NXDN, P25), m17-cxx-demod, codec2 (FreeDV 700D), rade_c and freedv-backend (RADE), nora-vocoder, mondrian-vocoder, tetrarx (TETRA)
- **Digital broadcasts:** dream (DRM), nrsc5 (HD Radio), dablin and csdr-eti (DAB)
- **Weather satellites:** SatDump
- **Captions:** whisper.cpp

Not all of them come with the Docker image. [docs/decoders.md](docs/decoders.md) has versions, licenses, and how weak a signal our own decoders still read.

## Features and readiness

[docs/features.md](docs/features.md) lists every mode and feature with what proves it. The main levels are **On air**, a signal received by our own antenna; **Samples**, signals or files made by others; and **Simulated**, only signals of our own making or stand-ins.

| Feature | Readiness |
| --- | --- |
| Waterfall and receivers with their own tuning, filter, squelch and noise reduction | On air |
| FT8, FT4, WSPR, JS8, Morse (all signals at once), PSK31, SSTV, weather fax, APRS, ADS-B, ACARS, HFDL, VDL2, RDS, HD Radio | On air |
| Captions by speech recognition on your own computer | On air |
| Morse (one signal), RTTY, Olivia, Contestia, MFSK, MT63, AIS, NAVTEX, DSC, DMR, D-Star, M17, DAB, DRM | Samples |
| PSK63, PSK125, EAS alerts, Meshtastic, LoRaWAN | Simulated |
| Radios other than the RSP1a, and several radios at once | Simulated |
| Listening from OpenWebRX and KiwiSDR receivers beside your own, lined up in time | Simulated |

Around the signals:

- Going back in time, replay, search in what was decoded, and links to a signal or a moment of it.
- Conversations: a row for each signal of voice, Morse, PSK31, RTTY, FT8 and other modes, with its trace and its text. The waterfall is flat or a landscape in 3D.
- World: a globe that becomes a road map, with who was heard, aircraft, ships, APRS and markers.
- Chat, votes on changing the band, bookmarks, a logbook, and a gallery of received pictures and recordings.
- For the owner: settings on the page, helpers with a sign-in of their own, limits for visitors, and metrics for Prometheus.
- Links, off until you switch them on: Hamlib's rigctl for WSJT-X, fldigi and loggers, an `rtl_tcp` server, live sound as WAV, MQTT, and reports to PSKReporter, WSPRnet, APRS-IS and SondeHub. Those to the first two are confirmed to arrive; the other two have only been tried against stand-ins.
- A layout for phones, and window themes from Enlightenment e16.

## Hardware

It is made with, and proven on, an **SDRplay RSP1a**. RTL-SDR, Airspy, HackRF, LimeSDR, PlutoSDR and whatever else SoapySDR drives are built in, but have only been tested against made-up programs, so tell us how it goes. [docs/bands-and-radios.md](docs/bands-and-radios.md) has the frequencies and sample rates for each kind.

The server runs on 64-bit Linux with at least 4 GB of memory.

## Install it

With an RTL-SDR stick and Docker:

```sh
git clone https://github.com/0xc0re/cqusdr.git cqusdr
cd cqusdr
docker compose up --detach
```

Then open <http://localhost:8095>. It downloads a ready-made image, or builds one in 10 to 30 minutes if it can't get it. [docs/install.md](docs/install.md) goes through it step by step, with Docker or without, and says how to let others in.

## Try it without a radio

You need Rust 1.90 or newer, on Debian 13 and Ubuntu 24.04 with `sudo apt install build-essential rustup` and `rustup default stable`. In a copy of this repository:

```sh
cargo run --release --package cq-server
```

Then open <http://127.0.0.1:8095/?demo> for the made-up station. To hear a recording of your own, add `-- --file FOLDER/80m-3750kHz-500k.cs16`: [how such a file has to be](docs/install.md#on-a-recording).

## Documents

| Document | What is in it |
| --- | --- |
| [web/help/README.md](web/help/README.md) | Help, as the page shows it: using it, the signals and modes, running a station |
| [docs/features.md](docs/features.md) | Every mode and feature, and how ready it is |
| [docs/install.md](docs/install.md) | Setting up, settings, captions, letting others in, keeping it running |
| [docs/bands-and-radios.md](docs/bands-and-radios.md) | Radios, their programs and their bands |
| [docs/decoders.md](docs/decoders.md) | Our own decoders and the outside programs, with licenses |
| [docs/map-data.md](docs/map-data.md) | Where the map comes from, and roads and towns around you |
| [docs/architecture.md](docs/architecture.md) | How it is built |
| [docs/development.md](docs/development.md) | Working on it, and testing it |
| [docs/decisions.md](docs/decisions.md) | Why it is as it is |
| [CHANGELOG.md](CHANGELOG.md) | What changed |

[CONTRIBUTING.md](CONTRIBUTING.md) says how to take part, and [SECURITY.md](SECURITY.md) what to do about a security hole.

## License

cqusdr is under the [MIT license](LICENSE). Three files are not: `programs/digital-voice.py`, `programs/js8.py` and `programs/dab-tuning-test.py` are under the GPL, version 3 or later, because of the GPL libraries around them. They are programs of their own, which cqusdr only runs. [THIRD-PARTY.txt](THIRD-PARTY.txt) names the work of others that is part of cqusdr.
