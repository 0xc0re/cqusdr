# The decoders

Two lists: what this repository implements in Rust, and what it runs or links from others. How far each mode is proven is in [features.md](features.md). `tools/docs-check.py` compares both lists with the source.

- **[Implemented in Rust](#implemented-in-rust):** part of the server, always there. No code of other decoder programs is in it.
- **[Programs and libraries of others](#programs-and-libraries-of-others):** each runs as a process of its own, never inside the server. All are optional. A mode whose program is not in the `PATH` is shown as missing.

Names of modes are those of the decoder registry (`OWN` in `crates/decoders/src/lib.rs`, `ALL` in `crates/decoders/src/outside/mod.rs`), with another usual name in brackets.

## Implemented in Rust

### Demodulators

In `crates/dsp/src`. All channels are cut out of one shared transform: a 40 ms FFT every 20 ms (overlap-save, 25 Hz bins, `channelizer.rs`), then a filter by multiplying bins (Kaiser design for 70 dB) and a small inverse FFT (`extract.rs`).

| Mode | File | Method |
| --- | --- | --- |
| USB, LSB, CW | `demod.rs` | The channel filter selects the sideband; the real part is the sound. CW is heard at 500 Hz |
| AM | `demod.rs` | Envelope, then removal of the carrier level (15 Hz) |
| SAM | `demod.rs` | Second-order PLL on the carrier (8 Hz natural frequency), with a search within 500 Hz. Without lock it fades over to the envelope |
| FM | `demod.rs` | Phase discriminator, 5 kHz deviation at full scale, 530 µs de-emphasis, 250 Hz high-pass against CTCSS |
| WFM | `demod.rs`, `stereo.rs` | Phase discriminator, 75 kHz deviation, 50 or 75 µs de-emphasis. Stereo: PLL on the 19 kHz pilot (5 Hz), L-R from the suppressed carrier at 38 kHz. L-R is turned down by the noise measured in quadrature to it |

After them, for listeners only (`listen`): notches for up to four steady whistles, log-spectral amplitude noise reduction of up to 12 dB, level control, voice equalizer and limiter. Decoders get the sound without these and without de-emphasis.

### Decoders

In `crates/decoders/src`. "I/Q" is the complex signal centered on the tuned frequency; "audio" is that of the demodulator named. Text modes, SSTV and fax get I/Q at 12 kS/s.

**Text modes**

| Decoder | Module | Signal | Method |
| --- | --- | --- | --- |
| PSK31; PSK63; PSK125 | `psk` | BPSK, 31.25, 62.5 and 125 baud, Varicode | Carrier from the FFT of the squared signal, bit clock from the envelope ripple, both over 64 bits. Raised-cosine pulse filter corrected for its neighbors, then differential detection against a reference averaged over several bits |
| QPSK31; QPSK63; QPSK125 | `psk`, `psk/quad.rs` | The same rates, convolutional code of rate 1/2, K=5 | As PSK, with the fourth power. Soft Viterbi (16 states, 32 bits deep), run for all four phase ambiguities; the one that agrees best with the code and Varicode is shown |
| RTTY; RTTY 450; RTTY 85 | `rtty` | FSK, 45.45 baud and 170 Hz shift; 50 baud and 450 or 85 Hz. ITA2 with start and stop bits | Tone pair tracked by averaged FFTs within 25 Hz. Noncoherent correlator over one bit for each tone, soft bits as log-likelihood with a strength of its own for each tone (selective fading). Both polarities are framed, and the better one is shown |
| NAVTEX; SITOR-B | `rtty`, `rtty/twice.rs` | FSK, 100 baud, 170 Hz shift, 7-bit code with four marks, everything sent twice (time diversity) | The same tone detector. Both copies are added as soft values and matched against the 35 valid codes, at every bit phase and both polarities |
| DSC | `rtty`, `rtty/twice.rs` | FSK, 100 baud, 170 Hz shift, 10-bit code (7 bits and a count of zeros), everything sent twice | The same, against 128 codes; a call counts only when its final check symbol is right |
| MFSK16; MFSK32 | `multitone` | 16 tones, 15.625 and 31.25 baud, Gray code, convolutional code of rate 1/2, K=7, diagonal interleaver of 10 tones a stage | FFT in steps of 1/8 of the tone width and 1/16 of its length. Soft bits, deinterleaving and soft Viterbi (64 states, 45 bits deep) for every tone offset within reach |
| DominoEX 8; DominoEX 11; DominoEX 16; DominoEX 22 | `multitone` | 18 tones, incremental FSK, 7.81, 10.77, 15.625 and 21.53 baud, no FEC | The same tone tracker; the step between tones gives four bits, so the tuning doesn't matter. Prints only while one tone at a time stands out and the steps are ones of the mode |
| THOR 16 | `multitone` | As DominoEX 16, with the convolutional code and interleaver of MFSK16 | Soft bits from pairs of tones, then as MFSK16 |
| Olivia 8/250, 8/500, 16/500, 16/1000 and 32/1000 | `olivia` | 8, 16 or 32 tones in 250 to 1000 Hz, 31.25 or 62.5 baud, blocks of 64 symbols, a 64-bit Walsh function for each character | FFT with the shaped pulse of the mode, four looks for each symbol and four steps for each tone. Soft bits, descrambling and a fast Walsh-Hadamard transform for every block start and every offset within 55 Hz. The best fit wins, and noise is told by the known spread of its fit |
| Contestia 8/250, 8/500, 16/500, 16/1000 and 32/1000 | `olivia` | The same tones, blocks of 32 symbols, 32-bit Walsh functions, capitals only | The same |
| RSID | `rsid` | 15 tones out of 16, 10.77 baud, Reed-Solomon code over GF(16). USB audio, 12 kS/s | FFT four times a tone and in steps of a quarter tone from 100 to 3000 Hz. The strongest tones are compared with each code on the list; up to two may be wrong |
| MT63-500; MT63-1000; MT63-2000 | `mt63` | 64 carriers in 500, 1000 or 2000 Hz, 5, 10 or 20 characters a second, differential BPSK on each, a 64-bit Walsh function for each character, interleave over 32 or 64 characters | 512-point FFT, eight looks for each character. Differential phase of each carrier, fast Walsh-Hadamard transform for both interleaves and every whole carrier of mistuning within 40 Hz |
| Throb 1, 2 and 4; ThrobX 1, 2 and 4 | `throb` | One or two of 9 tones (ThrobX 11), about 1, 2 and 4 characters a second, shaped amplitude, no FEC | FFT with the pulse shape of the mode, for 16 character starts and every offset within 30 Hz. The share of the power in the strongest one or two tones decides |

**Morse and many signals at once**

| Decoder | Module | Signal | Method |
| --- | --- | --- | --- |
| Morse | `morse` | 5 to 45 words a minute, by hand or machine, within 150 Hz | Tone from averaged FFTs, three filter lengths, log-likelihood of key down every 4 ms. Viterbi search over whole marks and gaps at 15 speeds side by side; the speed that explains the signal best is shown |
| Morse, all at once; RTTY, all at once | `skim` | 20 kHz of I/Q at 48 kS/s | 4096-point FFT, averaged over 2.5 seconds, finds tones or pairs of tones. Up to 16 channels, each with the single-signal engine above, which first hears the last five seconds again |
| PSK31, all at once; PSK63, all at once | `skim`, `psk/reversals.rs` | 4 kHz of I/Q at 48 kS/s | The same. A signal gets a channel once its squared spectrum shows the sidebands of phase reversals at the right rate and no carrier is in it |

**Pictures**

| Decoder | Module | Signal | Method |
| --- | --- | --- | --- |
| SSTV | `picture/sstv.rs` | FM of a subcarrier, sync at 1200 Hz, black to white 1500 to 2300 Hz: Martin 1 and 2, Scottie 1, 2 and DX, Robot 36 and 72, PD 50, 90, 120, 160, 180, 240 and 290 | Phase discriminator behind an 850 Hz filter around 1750 Hz. VIS code with parity, tuning error of up to 150 Hz taken from the leader. Lines are placed by time and corrected by the sync pulses. Without VIS the kind is told from the spacing of 7 of 8 sync pulses |
| Weather fax | `picture/fax.rs` | The same subcarrier, 120 lines a minute, 300 Hz start tone, 450 Hz stop tone | The same discriminator, 1200 dots a line, phasing over 16 lines. Without the start tone a picture begins after four lines that resemble each other |
| Feld Hell; FM Hell 105; FM Hell 245; Hell 80 | `hell` | 14 dots a column, 17.5 columns a second (Hell 80: 35). On-off keying, or two tones 55, 122.5 and 300 Hz apart | Windowed tone correlators, one value a dot: strength for Feld Hell, difference of the two tones for the others, which are tuned by FFT. Each column is drawn twice, because nothing marks its start |

**Packet, ships and aircraft**

| Decoder | Module | Signal | Method |
| --- | --- | --- | --- |
| APRS | `packet` | AFSK, 1200 baud, 1200 and 2200 Hz, on FM audio at 12 kS/s; AX.25 and IL2P | Two tone correlators with 3 window lengths, with and without pre-emphasis, and 8 weights between the tones: 48 slicers side by side, each with a clock of its own. AX.25: NRZI, bit stuffing and CRC-16, with up to two of the 8 weakest bits turned over. IL2P (draft 0.6): descrambler, Reed-Solomon over GF(256) with 2 check bytes for the header and 16 for each block, CRC in Hamming code |
| Packet | `packet` | AFSK, 300 baud, 1600 and 1800 Hz, on USB audio; AX.25 and IL2P | The same with 5 frequency offsets of up to 60 Hz, 3 window lengths and 3 weights: 45 slicers |
| Ships (AIS) | `ais` | GMSK, 9600 baud, one 25 kHz channel of I/Q at 48 kS/s, ITU-R M.1371 | Correlation with 24 bits of training sequence and flag gives time, frequency and phase. Then coherent detection with a phase tracker (matched filter, half-cosine and Gaussian), and if that fails, differential detection. NRZI, bit stuffing, CRC-16, up to two weak bits turned over. Message types 1 to 5, 9, 18, 19, 21 and 24 are shown |
| ACARS | `acars` | MSK, 2400 baud, 1200 and 2400 Hz, on AM audio at 12 kS/s, ARINC 618 | Half-cosine matched filter at 1800 Hz, correlation with the 48 bits before the text, decision-directed phase and clock. If that fails, again through a least-squares equalizer fitted to the bits. Odd parity and CRC-16 together repair a few weak bits. Messages in several blocks are joined |
| ADS-B | `aircraft`, `outside/adsb.rs` | PPM, 1 Mbit/s on 1090 MHz, I/Q at 2.4 MS/s | Magnitude at five places for each sample through a least-squares sharpening filter, preamble correlation, bits by comparing half bits. CRC-24, and one wrong bit put right. Mode S formats 0, 4, 5, 11, 16 to 18, 20 and 21 are checked and passed on raw. Only format 17 is read for name, position (CPR, even and odd pair), altitude and speed |

**Broadcast FM, calls and alerts**

| Decoder | Module | Signal | Method |
| --- | --- | --- | --- |
| Station names (RDS) | `rds` | 1187.5 bit/s biphase on 57 kHz, from I/Q at 192 kS/s, IEC 62106 and NRSC-4-B | Phase discriminator, matched filter for one biphase bit. Clock and frequency (10 Hz either way) from the squared signal. Each block of 26 bits is decoded softly over a trellis of all 1024 syndromes, which also gives the chance of error. Two RDS signals on top of each other are told apart. Station name, radio text and kind of program, and call signs in North America |
| Tone calls | `tones` | Five-tone calls ZVEI-1, CCIR and EEA, and DTMF, on FM audio at 12 kS/s | Correlation with each tone over 20 ms, every 10 ms. The tones must hold 60 % of the power, and their length tells CCIR from EEA |
| Alerts (EAS, SAME) | `alerts` | AFSK, 520.83 baud, 2083.3 and 1562.5 Hz, on FM audio at 12 kS/s | Sliding correlators over one bit, clock from the changes of tone. The first whole burst counts. The three copies are not combined |

The transmission recorder (`recorder.rs`) is Rust, too. It keeps sound and decodes nothing.

## Programs and libraries of others

### What Rust does and what the program does

In these modes Rust tunes, filters, resamples and hands over the signal, starts and limits the program, and reads what it prints. Demodulation and error correction are the program's work.

| Decoder | Program | It gets | Rust reads |
| --- | --- | --- | --- |
| FT8; FT4; JT65; JT9; FST4; FST4W; Q65 | `jt9` | WAV files of one time slot, USB audio at 12 kS/s | Lines of text: who, to whom, grid square, strength (`wsjt`) |
| WSPR | `wsprd` | The same, 120 seconds each | The same, with drift |
| JS8 | `js8-text`, which runs `js8` and js8py | The same, 15 seconds each | Lines of text |
| MSK144 | `msk144decoder` | USB audio at 12 kS/s, without end | Lines of text |
| Captions | `whisper-server` | Pieces of speech at 16 kS/s, over HTTP. Rust (`speech`) finds speech and pauses and cuts there | JSON. Rust drops doubtful segments, joins words and measures the pauses |
| HFDL | `dumphfdl` | I/Q at 12 kS/s | JSON |
| VDL2 | `dumpvdl2` | I/Q at 105 kS/s | JSON |
| UAT | `dump978` | I/Q at 2.0833 MS/s | JSON |
| Sensors | `rtl_433` | I/Q at 250 kS/s | JSON |
| Meters | `rtl_433`, protocols 104 to 107 | I/Q at 1.2 MS/s | JSON. Values count only if the meter doesn't encrypt them |
| Weather balloon RS41 | `rs41mod` | I/Q at 48 kS/s | JSON |
| Weather balloon DFM | `dfm09mod` | I/Q at 48 kS/s | JSON |
| Weather balloon M10 | `m10mod` | I/Q at 48 kS/s | JSON |
| Weather balloon M20 | `m20mod` | I/Q at 48 kS/s | JSON |
| Weather balloon MTS01 | `mts01mod` | I/Q at 48 kS/s | JSON |
| Meshtastic | `lorarx`, 250 kHz, SF 7 to 11 | I/Q at 500 kS/s | The bytes of the packet. Rust decrypts the public channel (AES-128-CTR with the default key) and reads its protocol buffers |
| MeshCore | `lorarx`, 62.5 kHz, SF 7 and 8 | I/Q at 250 kS/s | The bytes; Rust reads the announcements of stations |
| MeshCom | `lorarx`, 250 kHz, SF 11 | I/Q at 500 kS/s | The bytes; Rust reads text and position |
| LoRaWAN | `lorarx`, 125 kHz, SF 7 to 12 | I/Q at 250 kS/s | The bytes; Rust reads the address only, the contents stay encrypted |
| LoRa APRS | `lorarx`, 125 kHz, SF 9 and 12 | I/Q at 250 kS/s | The bytes; Rust reads the APRS packet |
| FANET | `lorarx`, 250 kHz (500 kHz from 902 to 923 MHz), SF 7 | I/Q at 500 kS/s | The bytes; Rust reads type, position and weather |
| Meteor; Elektro | `satellite-pictures`, which runs SatDump | I/Q at 144 and 600 kS/s | JSON with lines of pictures |

Digital voice and broadcasts are modes for listening and not decoders of that registry. Rust (`voice.rs`, `dab.rs`) makes the I/Q, starts `digital-voice` and plays the sound it returns. Everything between is done by others:

| Mode | I/Q | Chain in `programs/digital-voice.py` |
| --- | --- | --- |
| DMR, D-Star, Fusion (YSF), NXDN, P25 | 48 kS/s | csdr (FM discriminator, DC block), digiham (root raised cosine filter, FSK or GFSK demodulator, frame decoder), codecserver with softmbe and mbelib-neo (voice codec), csdr (level) |
| M17 | 48 kS/s | csdr (FM discriminator), `m17-demod` |
| FreeDV 700D | 8 kS/s | `freedv_rx` |
| RADE 1 and 2 | 8 kS/s | `rade-speech`: our `rade.c` around rade_c, parts of Opus, and the text decoder of freedv-backend |
| NORA V2, NORA V1, Mondrian | 8 kS/s | `nora-speech`, `nora1-speech`, `mondrian-speech`: our `nora.c` around their author's receivers |
| TETRA | 96 kS/s | `tetrarx` |
| DRM | 48 kS/s | `dream` |
| DAB | 2.048 MS/s | csdr-eti (demodulator, ETI), `dablin` (sound). Which carrier is the middle is found by our script |
| HD Radio | 1.4884 MS/s, 8 bits | `nrsc5` |

### Where they come from

Pinned commits are those in [Dockerfile](../Dockerfile), shortened here; `programs/satellites/Dockerfile` has SatDump's. "Debian" is the package of Debian trixie at the time the image is built. Licenses are those this project has noted; "see upstream" means that none is noted.

| Program or library | Used for | Version | License |
| --- | --- | --- | --- |
| [WSJT-X](https://wsjt.sourceforge.io): `jt9`, `wsprd` | FT8, FT4, JT65, JT9, FST4, FST4W, Q65, WSPR | Debian | GPL-3.0 |
| [msk144decoder](https://github.com/alexander-sholohov/msk144decoder): `msk144decoder` | MSK144 | `761d0b3a61cd` | GPL-3.0 |
| [JS8Call](https://github.com/js8call/js8call): `js8` | JS8 demodulator | Debian | GPL-3.0 |
| [js8py](https://github.com/jketterl/js8py), run by our `js8.py` as `js8-text` | JS8 messages | `f7e394b7892d` | GPL-3.0 |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp): `whisper-server`, with the model `ggml-small.en-q5_1.bin` | Captions | Image `sha256:c45c0fc61b19` | See upstream |
| [dumphfdl](https://github.com/szpajder/dumphfdl): `dumphfdl` | HFDL | `bb7234bdf12f` | GPL-3.0 |
| [dumpvdl2](https://github.com/szpajder/dumpvdl2): `dumpvdl2` | VDL2 | `686e87f2294e` | GPL-3.0 |
| [libacars](https://github.com/szpajder/libacars), linked by the two above | Contents of their messages | `88402846bd05` | MIT |
| [dump978](https://github.com/flightaware/dump978): `dump978` | UAT | `f40aa9a0d2d0` (11.1) | BSD-2-Clause, with a part under the LGPL |
| [rtl_433](https://github.com/merbanan/rtl_433): `rtl_433` | ISM sensors, wireless M-Bus | `ea7d504877df` | GPL-2.0 or later |
| [RS](https://github.com/rs1729/RS): `rs41mod`, `dfm09mod`, `m10mod`, `m20mod`, `mts01mod` | Radiosondes | `a69621005be4` | GPL-3.0 |
| [dxlAPRS](https://github.com/oe5hpm/dxlAPRS): `lorarx`, from [a copy with a newer version](https://github.com/prabathbr/RTLSDR-MeshCore-LoRa-decoder) | LoRa | `075ed16d2b31` of the copy | GPL-2.0 |
| [csdr](https://github.com/luarvique/csdr), [pycsdr](https://github.com/luarvique/pycsdr) | Signal processing for digital voice and DAB | `2684a5cc3301`, `8a0b78c67309` | GPL-3.0 |
| [digiham](https://github.com/luarvique/digiham), [pydigiham](https://github.com/luarvique/pydigiham), [codecserver](https://github.com/jketterl/codecserver) | DMR, D-Star, Fusion, NXDN, P25 | `beec78229edb`, `9ab0f239130d`, `8caf36aab936` | GPL-3.0 |
| [mbelib-neo](https://github.com/arancormonk/mbelib-neo), [codecserver-softmbe](https://github.com/knatterfunker/codecserver-softmbe) | Their voice codec, [only on request](#only-when-you-ask) | `dc9fd9e61333`, `66397fcff051` | See upstream |
| [m17-cxx-demod](https://github.com/mobilinkd/m17-cxx-demod): `m17-demod` | M17 | `9b8cec24d3f8` | GPL-3.0 |
| [codec2](https://github.com/drowe67/codec2): `freedv_rx` | FreeDV 700D | `06d4c11e699b` (1.2.0) | LGPL-2.1 |
| [rade_c](https://github.com/freedv/rade_c), [freedv-backend](https://github.com/freedv/freedv-backend), linked into our `rade-speech` | RADE, call signs | `9d7a950dd613`, `43761e389200` | BSD |
| [Opus](https://opus-codec.org), linked into our `rade-speech` | The FARGAN vocoder and neural network code | 1.6.1, by checksum | BSD |
| [nora-vocoder](https://github.com/ibelinp/nora-vocoder), [mondrian-vocoder](https://github.com/ibelinp/mondrian-vocoder), linked into our `nora-speech`, `nora1-speech` and `mondrian-speech` | NORA V2, NORA V1, Mondrian | `7b4b3d1b586c`, `e99a1733c375` | MIT |
| `tetrarx` | TETRA | Not in the image | GPL, but its voice part has no published source |
| [dream](https://github.com/rafael2k/dream): `dream` | DRM | `6a1380ac94ea` | GPL-2.0 or later |
| [nrsc5](https://github.com/theori-io/nrsc5): `nrsc5` | HD Radio | `5c0de4d593de` | GPL-3.0 |
| [csdr-eti](https://github.com/jketterl/csdr-eti), [pycsdr-eti](https://github.com/jketterl/pycsdr-eti) | DAB demodulator | `0aba1a333e3e`, `676663b4d796` | GPL-3.0 |
| [dablin](https://github.com/Opendigitalradio/dablin): `dablin` | DAB sound | Debian | GPL-3.0 |
| [SatDump](https://github.com/SatDump/SatDump), run by our `pictures.py` as `satellite-pictures` | Meteor LRPT, Elektro LRIT | 1.2.2, by checksum, in an image of its own | GPL |

Libraries that these need at build time or while they run, such as FFTW, liquid-dsp, libfec and Qt, come from Debian and are listed at the top of `Dockerfile`. If you pass an image on that you built, the GPL asks you to offer the sources too: the commits in `Dockerfile` and Debian's own say which. For the ready-made image `tools/image.sh source` collects them, and they are [published beside it](install.md#what-is-in-the-ready-made-image).

Radios are driven by `rtl_tcp` (Debian's package `rtl-sdr`, GPL-2.0 or later), by our own `cqusdr-soapy`, or by `soapy_connector` and `rtl_connector`, which are part of OpenWebRX. The server speaks to them over TCP. `cqusdr-soapy` uses SoapySDR (Boost license) and the drivers it finds; some of those and the libraries of the makers are under the GPL. In the station's image is only `rtl-sdr`. `programs/radio/Dockerfile` makes an image for the radio alone. It has Debian's drivers, [SoapyAirspyHF](https://github.com/pothosware/SoapyAirspyHF) (MIT, commit `0b3daf0b47c3`) and [SoapyPlutoSDR](https://github.com/pothosware/SoapyPlutoSDR) (LGPL-2.1, commit `0046115838a3`), or SDRplay's software and [SoapySDRPlay3](https://github.com/pothosware/SoapySDRPlay3) (MIT, commit `6cc31316b730`).

Our own small programs in `programs/` stand between the server and those of others. `digital-voice.py`, `js8.py` and `dab-tuning-test.py`, which only tests the first, are under the GPL, version 3 or later, because they use or belong to something that uses GPL libraries. They say so at their top. `rade.c`, `nora.c` and what is in `programs/radio` and `programs/satellites` are under the MIT license like cqusdr. The server only runs them.

### Rust crates

Linked into the server. These are the notable ones; [THIRD-PARTY.txt](../THIRD-PARTY.txt) lists all of them with their licenses, and `Cargo.lock` has the exact versions.

| Crate | Used for |
| --- | --- |
| `rustfft` 6.4, `num-complex` 0.4 | All transforms, in the signal path and in the decoders |
| `tokio` 1.55, `axum` 0.8, `hyper` 1.13 | Connections, HTTP and websockets of the page |
| `tokio-tungstenite` 0.29 | Websockets to other receivers and to the HamDV map |
| `rustls` 0.23, `tokio-rustls` 0.26 | TLS on those connections, with `ring` |
| `serde` 1, `serde_json` 1, `toml` 0.9 | Messages, output of the programs, settings |
| `aes` 0.8 | The public channel of Meshtastic |
| `argon2` 0.5, `sha2` 0.10, `subtle` 2 | Pass-phrases, keys and comparing them |
| `rustix` 1, `tempfile` 3 | Limits and folders of the programs that are run |
| `png` 0.18, `flate2` 1.1, `tar` 0.4 | Pictures, compression, backups and themes |

## Getting the programs

`Dockerfile` builds most of them from source, at the commits it names, so that you get the same ones every time. WSJT-X, JS8Call and dablin come from Debian. Build them alone, without the station:

```sh
docker build --target decoders --tag cqusdr-decoders .
tools/programs.sh data/bin
```

The second line makes a small command for each in `data/bin`. Put that folder in the server's `PATH`. Each command runs its program in a closed box: no network, no files but its own folder, little memory, and no file larger than 64 MB. FT8, WSPR and JS8 start again every few seconds, so they share boxes that are kept ready and end after ten idle minutes. Those three see the folder that holds the working folders of all decoders.

`--build-arg DECODERS=few` builds an image with only `jt9` and `wsprd` of WSJT-X and rtl_433, all from Debian. The ready-made image is this one. Decoders of AMBE (`mbelib-neo`) and AAC (`nrsc5`, `dablin`, `dream`) stay out of it, because patents may cover them: `tools/image.sh check` fails if one gets in.

## Only when you ask

DMR, D-Star, Fusion, NXDN and P25 also need mbelib-neo and codecserver-softmbe. Their sources are free, but patents may cover the codec where you are. `--build-arg VOICE_CODEC=yes` builds them. Without them the page shows these modes as not on this station.

## What is not in the image

- **SDRplay's software.** Two versions of its license are around, and we don't pass it on. `tools/sdrplay.sh` fetches it from SDRplay once you have accepted the license: see [install.md](install.md#with-an-sdrplay).
- **TETRA.** The program `tetrarx` is under the GPL, but the source of its voice part isn't published. The mode works if you have the program.
- **xHE-AAC in DRM.** The library that plays it has terms that don't go with dream's license. Other DRM stations are heard.
- **Weather satellites.** SatDump is big, so it has an image of its own. `tools/satellites.sh data/bin` downloads about 250 MB and makes a closed box for it. The box has no folder of this computer. What it writes goes to a `/tmp` in memory, of up to 256 MB. SatDump is under the GPL; cqusdr only runs it.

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

## Olivia, Contestia and RSID

These are in `crates/decoders/src/olivia` and `crates/decoders/src/rsid`, written from the published descriptions: Olivia's by Pawel Jalocha, as Wikipedia gives it, and that of RSID by Patrick Lindecker. For Contestia no full description was found, so its scrambling and letters were checked against what fldigi sends, and so was the arithmetic of the RSID codes. fldigi ran as a separate program; none of its code is here.

- **Sizes:** 8/250, 8/500, 16/500, 16/1000 and 32/1000 (tones/width in Hz) for both. Others, such as 4/250 or 8/125, are not read.
- **Tuning** may be off by 50 Hz; the frequency shown is the measured middle of the signal. Where a block begins is found from the signal. A block takes 1 to 2 seconds, or half that at 62.5 symbols a second, and is shown half a block after it ends. A weak first block waits for the second.
- **Reach**, with signals of our own making in steady noise, measured in 2500 Hz: fewer than 1 of 50 letters wrong at -14.5 dB for Olivia 8/250, -13.5 for 16/500, -12.5 for 32/1000, -11.5 for 8/500 and -10.5 for 16/1000. Contestia: none wrong at -11.5 dB for 8/250 and 16/500, -8.5 for 8/500 and 16/1000, and 1 of 300 at -10.5 for 32/1000. Fading costs much more: with slow fading (0.1 Hz) about 1 of 4 letters is wrong at -11.5 dB in Olivia 8/250.
- **Strength** of strong signals is shown too low, because the tones leak into each other: 10 dB is shown as 3 with 8/250 and as 7 to 9 with the others.
- **On noise** no size printed a letter in two hours. Each needs about 0.4 % of a processor core, RSID about 1 %.
- **RSID** hears the bursts in 3 kHz above the dial, down to about -14 dB, and names the mode and its middle frequency. It doesn't open a decoder, but Conversations gives a signal in a mode for typed text a row, and a click there opens its decoder, if the station reads that mode. Modes beyond the published list, which newer versions of fldigi announce with a second burst, are not named.

## MFSK, DominoEX and THOR

cqusdr reads MFSK16, MFSK32, DominoEX 8, 11, 16 and 22, and THOR 16 itself, one signal at a time, tuned to its middle within 30 Hz. The code follows the published descriptions by Murray Greenman and Nino Porcino. What it does with a signal of our own making in noise, measured in 2500 Hz:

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

cqusdr reads these itself, one signal at a time, tuned to its middle. The code follows the published descriptions by Peter Martinez (QPSK), Pawel Jalocha (MT63), Lionel Sear (Throb) and Murray Greenman (Hellschreiber). What the descriptions leave open was measured on the sound that fldigi sends: which turn of the phase stands for which bits, how MT63 spreads its bits in time, and Throb's alphabet. No code of fldigi was used.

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

## RADE, NORA and Mondrian

RADE is what FreeDV 3 sends. Both its versions are heard: on the upper side, as FreeDV 3 has it everywhere, and mirrored, as older ones send it below 10 MHz. Version 2 also says the call sign.

NORA V2 is another voice by a neural network, 0.8 kHz wide, by Pieter Ibelings. By its author's measurements, on a simulated channel, a speech recognizer still gets 64 of 100 words right at -8 dB in 3 kHz, where RADE version 2 gets 7. The receiver here is the one of 27 December 2026, which is better on weak and fading signals than the first. It finds a signal up to 150 Hz off tune on the upper side, and says the call sign. While it hears only noise it takes about 5% of a processor core.

NORA V1 (1.4 kHz wide) and Mondrian (2.3 kHz) are by the same author. The three don't hear each other, so each is a mode of its own. Mondrian sounds better when the signal is good. Whom you hear on them can go to their author's public map of stations, if you switch that on: see "Tell others what you hear" in [install.md](install.md).
