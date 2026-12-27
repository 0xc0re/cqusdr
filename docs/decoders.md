# The decoders

cqusdr reads many signals with programs that others wrote. It runs them as programs of their own and holds none of their code. Aircraft (ADS-B and ACARS), ships (AIS), FM station names (RDS), APRS and packet, Morse, RTTY, PSK, SSTV, weather fax, NAVTEX, DSC and alerts need none: cqusdr reads those itself. `Dockerfile` builds most of them from source, at the commits it names, so that you get the same ones every time. WSJT-X, JS8Call and dablin come from Debian.

Build them alone, without the station:

```sh
docker build --target decoders --tag cqusdr-decoders .
tools/programs.sh data/bin
```

The second line makes a small command for each in `data/bin`. Put that folder in the server's `PATH`. Each command runs its program in a closed box: no network, no files but its own folder, little memory, and no file larger than 64 MB. FT8, WSPR and JS8 start again every few seconds, so they share boxes that are kept ready and end after ten idle minutes. Those three see the folder that holds the working folders of all decoders.

The small programs in `programs/` stand between the server and those of others. `digital-voice.py`, `js8.py` and `dab-tuning-test.py`, which only tests the first, are under the GPL, version 3 or later, because they use or belong to something that uses GPL libraries. They say so at their top. `rade.c` and what is in `programs/satellites` are under the MIT license like cqusdr. The server only runs them.

## What is in the image

| Program | For | License |
| --- | --- | --- |
| [WSJT-X](https://wsjt.sourceforge.io) `jt9`, `wsprd` | FT8, FT4, JT65, JT9, FST4, Q65, WSPR | GPL-3.0 |
| [msk144decoder](https://github.com/alexander-sholohov/msk144decoder) | MSK144 | GPL-3.0 |
| [JS8Call](https://github.com/js8call/js8call) `js8`, [js8py](https://github.com/jketterl/js8py) | JS8 | GPL-3.0 |
| [csdr](https://github.com/luarvique/csdr), [pycsdr](https://github.com/luarvique/pycsdr) | Parts of digital voice | GPL-3.0 |
| [dumphfdl](https://github.com/szpajder/dumphfdl), [dumpvdl2](https://github.com/szpajder/dumpvdl2) | Airliners | GPL-3.0 |
| [libacars](https://github.com/szpajder/libacars) | What airliners say | MIT |
| [dump978](https://github.com/flightaware/dump978) | UAT | BSD-2-Clause, with a part under the LGPL |
| [rtl_433](https://github.com/merbanan/rtl_433) | Sensors and meters | GPL-2.0 or later |
| [RS](https://github.com/rs1729/RS) | Weather balloons | GPL-3.0 |
| [dxlAPRS](https://github.com/oe5hpm/dxlAPRS) `lorarx`, from [a copy with a newer version](https://github.com/prabathbr/RTLSDR-MeshCore-LoRa-decoder) | LoRa networks | GPL-2.0 |
| [digiham](https://github.com/luarvique/digiham), [pydigiham](https://github.com/luarvique/pydigiham), [codecserver](https://github.com/jketterl/codecserver) | DMR, D-Star, Fusion, NXDN, P25 | GPL-3.0 |
| [m17-cxx-demod](https://github.com/mobilinkd/m17-cxx-demod) | M17 | GPL-3.0 |
| [codec2](https://github.com/drowe67/codec2) 1.2.0 `freedv_rx` | FreeDV 700D | LGPL-2.1 |
| [rade_c](https://github.com/freedv/rade_c), [freedv-backend](https://github.com/freedv/freedv-backend), [Opus](https://opus-codec.org) | RADE, versions 1 and 2, with call signs | BSD |
| [dream](https://github.com/rafael2k/dream) | DRM | GPL-2.0 or later |
| [nrsc5](https://github.com/theori-io/nrsc5) | HD Radio | GPL-3.0 |
| [dablin](https://github.com/Opendigitalradio/dablin), [csdr-eti](https://github.com/jketterl/csdr-eti), [pycsdr-eti](https://github.com/jketterl/pycsdr-eti) | DAB | GPL-3.0 |

If you pass the built image on, the GPL asks you to offer the sources too: the commits in `Dockerfile` and Debian's own say which.

`jt9` is for FT8, FT4 and their relatives, `wsprd` for WSPR. A mode whose program is not in the `PATH` is shown as missing.

RADE is what FreeDV 3 sends. Both its versions are heard: on the upper side, as FreeDV 3 has it everywhere, and mirrored, as older ones send it below 10 MHz. Version 2 also says the call sign.

## Only when you ask

DMR, D-Star, Fusion, NXDN and P25 also need [mbelib-neo](https://github.com/arancormonk/mbelib-neo) and [codecserver-softmbe](https://github.com/knatterfunker/codecserver-softmbe). Their sources are free, but patents may cover the codec where you are. `--build-arg VOICE_CODEC=yes` builds them. Without them the page shows these modes as not on this station.

## What is not in it

- **SDRplay's driver.** Its license doesn't let others pass it on. Install it from [sdrplay.com](https://www.sdrplay.com).
- **TETRA.** The program `tetrarx` is under the GPL, but the source of its voice part isn't published. The mode works if you have the program.
- **xHE-AAC in DRM.** The library that plays it has terms that don't go with dream's license. Other DRM stations are heard.
- **Weather satellites.** SatDump is big, so it has an image of its own. `tools/satellites.sh data/bin` downloads about 250 MB and makes a closed box for it, in which it may write up to 512 MB. SatDump is under the GPL; cqusdr only runs it.
