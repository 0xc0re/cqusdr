# The decoders

cqusdr reads many signals with programs that others wrote. It runs them as programs of their own and holds none of their code. Aircraft (ADS-B and ACARS), ships (AIS), FM station names (RDS), APRS and packet, Morse, RTTY, PSK, Olivia, Contestia, RSID, MFSK, DominoEX, THOR, MT63, Throb, Hellschreiber, SSTV, weather fax, NAVTEX, SITOR-B, DSC, tone calls and alerts need none: cqusdr reads those itself. `Dockerfile` builds most of them from source, at the commits it names, so that you get the same ones every time. WSJT-X, JS8Call and dablin come from Debian.

Build them alone, without the station:

```sh
docker build --target decoders --tag cqusdr-decoders .
tools/programs.sh data/bin
```

The second line makes a small command for each in `data/bin`. Put that folder in the server's `PATH`. Each command runs its program in a closed box: no network, no files but its own folder, little memory, and no file larger than 64 MB. FT8, WSPR and JS8 start again every few seconds, so they share boxes that are kept ready and end after ten idle minutes. Those three see the folder that holds the working folders of all decoders.

The small programs in `programs/` stand between the server and those of others. `digital-voice.py`, `js8.py` and `dab-tuning-test.py`, which only tests the first, are under the GPL, version 3 or later, because they use or belong to something that uses GPL libraries. They say so at their top. `rade.c`, `nora.c` and what is in `programs/satellites` are under the MIT license like cqusdr. The server only runs them.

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
| [nora-vocoder](https://github.com/ibelinp/nora-vocoder), [mondrian-vocoder](https://github.com/ibelinp/mondrian-vocoder), both by Pieter Ibelings N4IP | NORA V2, NORA V1 and Mondrian, with call signs | MIT |
| [dream](https://github.com/rafael2k/dream) | DRM | GPL-2.0 or later |
| [nrsc5](https://github.com/theori-io/nrsc5) | HD Radio | GPL-3.0 |
| [dablin](https://github.com/Opendigitalradio/dablin), [csdr-eti](https://github.com/jketterl/csdr-eti), [pycsdr-eti](https://github.com/jketterl/pycsdr-eti) | DAB | GPL-3.0 |

If you pass the built image on, the GPL asks you to offer the sources too: the commits in `Dockerfile` and Debian's own say which.

`jt9` is for FT8, FT4 and their relatives, `wsprd` for WSPR. A mode whose program is not in the `PATH` is shown as missing.

## Olivia, Contestia and RSID

These are in `crates/decoders/src/olivia` and `crates/decoders/src/rsid`, written from the published descriptions: Olivia's by Pawel Jalocha, as Wikipedia gives it, and that of RSID by Patrick Lindecker. For Contestia no full description was found, so its scrambling and letters were checked against what fldigi sends, and so was the arithmetic of the RSID codes. fldigi ran as a separate program; none of its code is here.

- **Sizes:** 8/250, 8/500, 16/500, 16/1000 and 32/1000 (tones/width in Hz) for both. Others, such as 4/250 or 8/125, are not read.
- **Tuning** may be off by 50 Hz; the frequency shown is the measured middle of the signal. Where a block begins is found from the signal. A block takes 1 to 2 seconds, or half that at 62.5 symbols a second, and is shown half a block after it ends. A weak first block waits for the second.
- **Reach**, with signals of our own making in steady noise, measured in 2500 Hz: fewer than 1 of 50 letters wrong at -14.5 dB for Olivia 8/250, -13.5 for 16/500, -12.5 for 32/1000, -11.5 for 8/500 and -10.5 for 16/1000. Contestia: none wrong at -11.5 dB for 8/250 and 16/500, -8.5 for 8/500 and 16/1000, and 1 of 300 at -10.5 for 32/1000. Fading costs much more: with slow fading (0.1 Hz) about 1 of 4 letters is wrong at -11.5 dB in Olivia 8/250.
- **Strength** of strong signals is shown too low, because the tones leak into each other: 10 dB is shown as 3 with 8/250 and as 7 to 9 with the others.
- **On noise** no size printed a letter in two hours. Each needs about 0.4 % of a processor core, RSID about 1 %.
- **RSID** hears the bursts in 3 kHz above the dial, down to about -14 dB, and names the mode and its middle frequency. It doesn't open a decoder, but Conversations gives a signal in a mode for typed text a row, and a click there opens its decoder, if the station reads that mode. Modes beyond the published list, which newer versions of fldigi announce with a second burst, are not named.

RADE is what FreeDV 3 sends. Both its versions are heard: on the upper side, as FreeDV 3 has it everywhere, and mirrored, as older ones send it below 10 MHz. Version 2 also says the call sign.

NORA V2 is another voice by a neural network, 0.8 kHz wide, by Pieter Ibelings N4IP. By its author's measurements, on a simulated channel, a speech recognizer still gets 64 of 100 words right at -8 dB in 3 kHz, where RADE version 2 gets 7. The receiver here is the one of 27 December 2026, which is better on weak and fading signals than the first. It finds a signal up to 150 Hz off tune on the upper side, and says the call sign. While it hears only noise it takes about 5% of a processor core.

NORA V1 (1.4 kHz wide) and Mondrian (2.3 kHz) are by the same author. The three don't hear each other, so each is a mode of its own. Mondrian sounds better when the signal is good. Whom you hear on them can go to their author's public map of stations, if you switch that on: see "Tell others what you hear" in [install.md](install.md).

## Every signal at once

Four decoders read all signals of a kind in a stretch of band, up to 16 side by side: Morse and RTTY within 20 kHz, PSK31 and PSK63 within 4 kHz. "Always decode" offers them where they are used. The Morse ones lie side by side from the lower edge of each band, for 60 kHz or to the end of the Morse part. On 17 m the last 7 kHz of it are left out, because FT8 is beside them. They also run where a part of their stretch is beyond what the radio takes in, and read the rest of it.

PSK is looked for in 4 kHz only, 14.070 to 14.074 MHz on 20 m, so that FT8 beside it takes no places. A signal gets a place once its strength is seen to sink with every reversal of its phase, at the right speed, and no carrier is in it. That keeps out Morse, voices, FT8, RTTY and PSK of another speed, and lets a station that idles keep its place. The first six letters of a signal are held back until all are there.

Measured with signals of our own making over noise, strength in 2500 Hz as for FT8:

| | PSK31 | PSK63 |
| --- | --- | --- |
| Under 6% of letters wrong, down to | -9 dB | -6 dB |
| Two equally strong ones both read, down to | 60 Hz apart | 150 Hz apart; not at 100 Hz |
| One 20 dB weaker beside a strong one read | 100 Hz apart | not at 150 Hz |
| Of a processor core, without signals | 0.03% | 0.03% |
| With 10 signals | 1.8% | 2.0% |

The strength it tells is one or two dB low, because a quarter of the power is gone in the reversals. PSK125 at -5 dB, too weak to be read, was once taken for PSK63 for 10 letters.

## MFSK, DominoEX and THOR

cqusdr reads MFSK16, MFSK32, DominoEX 8, 11, 16 and 22, and THOR 16 itself, one signal at a time, tuned to its middle within 30 Hz. The code follows the published descriptions by Murray Greenman ZL1BPU and Nino Porcino IZ8BLY. What it does with a signal of our own making in noise, measured in 2500 Hz:

| Mode | Fewer than 5 of 100 letters wrong down to | Text comes after |
| --- | --- | --- |
| MFSK16 | -13 dB | 5 seconds |
| MFSK32 | -11 dB | 3 seconds |
| DominoEX 8 | -13 dB | 4 seconds |
| DominoEX 11 | -11 dB | 3 seconds |
| DominoEX 16 | -11 dB | 2 seconds |
| DominoEX 22 | -9 dB | 2 seconds |
| THOR 16 | -11 dB | 5 seconds |

- Fading costs more: at 0 dB with fast fading (1 Hz) DominoEX 11 gets 19 of 100 letters wrong, MFSK16 less than 1.
- An hour of noise prints nothing in any of them. In 15 minutes of recorded voices on 80 m each printed 0 to 16 letters.
- Only ASCII is shown. Pictures sent within MFSK, other speeds, and signals on the wrong sideband are not read. What DominoEX and THOR stations send while nobody types is left out.
- THOR 16 opened as DominoEX 16 prints a few wrong letters before it notices.
- Amateurs have no fixed frequency for these modes, so only MFSK32 is offered for always-on decoding: where Shortwave Radiogram is broadcast.

## QPSK, MT63, Throb and Hellschreiber

cqusdr reads these itself, one signal at a time, tuned to its middle. The code follows the published descriptions by Peter Martinez G3PLX (QPSK), Pawel Jalocha SP9VRC (MT63), Lionel Sear G3PPT (Throb) and Murray Greenman ZL1BPU (Hellschreiber). What the descriptions leave open was measured on the sound that fldigi sends: which turn of the phase stands for which bits, how MT63 spreads its bits in time, and Throb's alphabet. No code of fldigi was used.

With a steady signal of our own making in noise, measured in 2500 Hz:

| Mode | Fewer than 5 of 100 letters wrong down to | Tuning may be off by |
| --- | --- | --- |
| QPSK31, QPSK63, QPSK125 | -8, -5 and -1 dB | 18 Hz |
| MT63-500, MT63-1000, MT63-2000 | -8, -4 and -2 dB | 37 Hz |
| Throb 1, 2 and 4 | -16 dB or less, -16 dB or less, -10 dB | 30 Hz |
| ThrobX 1, 2 and 4 | the same | 30 Hz |

- An hour of noise prints nothing in any of them. In 15 places of recorded voices on 80 m MT63 and most speeds of Throb print nothing, Throb 2 printed 4 letters and Throb 4 printed 45.
- Fading costs more. With fast fading (1 Hz) at 0 dB QPSK31 gets 6 of 100 letters wrong and QPSK125 half of them; MT63-1000 gets none wrong at 2 dB. MT63 also reads through a second of nothing at all, if the bits are spread over the longer time.
- MT63 finds out by itself whether bits are spread over 32 characters or 64, so there is one mode for each width. In MT63-1000 text comes 4 seconds late, or 7 with the longer spread; in MT63-500 twice that and in MT63-2000 half.
- Throb text comes 7 characters late, which is 7 seconds in Throb 1. Its alphabet has no capitals.
- MT63's 8-bit characters, its very short spread, and signals on the wrong sideband are not read.
- Hellschreiber is a picture of letters, for the eye to read, so it has no text to search, and it isn't kept in the gallery. Each line is drawn twice, one above the other, because nothing marks where a column begins: one of the two is always whole. Text that climbs or falls comes from a sender whose clock runs fast or slow. The kinds are Feld Hell, FM Hell 105 and 245, and Hell 80. PSK Hell and the fast and slow kinds of Feld Hell are not read.
- Amateurs have no fixed frequency for these modes, so none is offered for always-on decoding. When a station announces one with RSID, Conversations shows it, and a click opens it.

## Only when you ask

DMR, D-Star, Fusion, NXDN and P25 also need [mbelib-neo](https://github.com/arancormonk/mbelib-neo) and [codecserver-softmbe](https://github.com/knatterfunker/codecserver-softmbe). Their sources are free, but patents may cover the codec where you are. `--build-arg VOICE_CODEC=yes` builds them. Without them the page shows these modes as not on this station.

## What is not in it

- **SDRplay's driver.** Its license doesn't let others pass it on. Install it from [sdrplay.com](https://www.sdrplay.com).
- **TETRA.** The program `tetrarx` is under the GPL, but the source of its voice part isn't published. The mode works if you have the program.
- **xHE-AAC in DRM.** The library that plays it has terms that don't go with dream's license. Other DRM stations are heard.
- **Weather satellites.** SatDump is big, so it has an image of its own. `tools/satellites.sh data/bin` downloads about 250 MB and makes a closed box for it. The box has no folder of this computer. What it writes goes to a `/tmp` in memory, of up to 256 MB. SatDump is under the GPL; cqusdr only runs it.
