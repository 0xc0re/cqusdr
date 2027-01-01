# Features and readiness

What cqusdr does, and how far each part is proven. How each decoder works, and which programs and libraries of others are used, is in [decoders.md](decoders.md).

## Readiness levels

| Level | Meaning |
| --- | --- |
| On air | Proven by a signal that this project's own antenna received, live or in its own recording. For a feature without a signal of its own: used on the live station |
| Samples | Proven by signals, files or programs made by others: published recordings, reference transmitters, third-party clients. Not received by this project's antenna, unless the evidence says so |
| Tested | For features that need no signal: automated tests against the real server pass, and nothing from outside was involved |
| Simulated | Only signals of our own making, or stand-ins for the other end |
| Untested | Built, but nothing usable to prove it was found |
| Not built | Missing |

Rows are split where parts of one feature have different levels. A level says that something was proven once, under the conditions named. It is no promise of sensitivity. "Samples from the wiki" are recordings of the Signal Identification Wiki. Dates are those of the reception.

In the mode tables, "Rust" is followed by the module in `crates/decoders/src`, or by a file with its path. Anything else is an outside program, which has to be installed. Mode names are those of the decoder list, with another usual name in brackets.

## Analog voice and broadcast

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| USB | Rust `crates/dsp/src/demod.rs` | On air | FT8 is decoded through it |
| LSB | Rust `crates/dsp/src/demod.rs` | On air | A net, transcribed by Whisper |
| CW | Rust `crates/dsp/src/demod.rs` | On air | Morse, heard at 500 Hz |
| AM | Rust `crates/dsp/src/demod.rs` | On air | ACARS is decoded through it |
| SAM (synchronous AM) | Rust `crates/dsp/src/demod.rs` | On air | Five fading stations between 9.265 and 10 MHz (2026-12-26), 48 seconds each: distortion from fading 7 to 21 dB lower than with AM. Two weaker ones: 7 and 11 dB. The weakest, at 9.5 MHz: no gain. That recording was not kept. In the kept one, around 11.08 MHz: 1 to 7 dB for 12 of the 14 strongest carriers, nothing for two |
| FM | Rust `crates/dsp/src/demod.rs` | On air | Weather radio, transcribed by Whisper |
| WFM, mono | Rust `crates/dsp/src/demod.rs` | On air | Five local stations |
| WFM, stereo | Rust `crates/dsp/src/stereo.rs` | On air | Three recorded local stations: the pilot locks and a second channel is there. Channel separation was only measured with signals of our own making |
| Unprocessed USB audio for decoders | Rust `crates/dsp/src/channel.rs` | On air | FT8 is decoded through it. No level control, noise reduction or de-emphasis |
| Station names (RDS) | Rust `rds` | On air | Five local stations |
| Captions (speech to text) | whisper.cpp, fed by Rust `speech` | On air | A net and weather radio. English with the model that the guide names |

## Digital voice

All of these run through `programs/digital-voice.py` or its helpers. DMR, D-Star, Fusion, NXDN and P25 also need a voice codec that is only built on request.

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| DMR | csdr, digiham, mbelib-neo | Samples | Two published test calls (dsd-samples), transcribed by Whisper, with their IDs |
| D-Star | csdr, digiham, mbelib-neo | Samples | Two published recordings of a repeater (dsdcc), with call signs; speech agrees with that of a hardware codec |
| Fusion (YSF) | csdr, digiham, mbelib-neo | Samples | One published recording of a repeater (dsdcc), with call signs; speech agrees with that of a hardware codec |
| NXDN | csdr, digiham, mbelib-neo | On air | Speech and talker IDs |
| P25 | csdr, digiham, mbelib-neo | Samples | Three published test calls (dsd-samples), transcribed by Whisper, with their IDs. On air only encrypted calls were received so far, and recognized as such |
| M17 | m17-cxx-demod | Samples | Speech sent with `m17-mod`: same words as the original, with call sign |
| FreeDV 700D | codec2 `freedv_rx` | Samples | A published off-air recording of the codec2 project, transcribed by Whisper; both sidebands with codec2's transmitter |
| FreeDV, other than 700D | None | Not built | Only `700D` is passed to `freedv_rx` |
| RADE version 1 | rade_c, through `programs/rade.c` | Samples | The FreeDV project's off-air recording, also mirrored (lower sideband) |
| RADE version 2 | rade_c, through `programs/rade.c` | On air | 7.160 MHz (2026-12-26): says the same as FreeDV's own decoder. With its reference transmitter also the call signs |
| NORA V2 | nora-vocoder, through `programs/nora.c` | Samples | All overs in its author's simulated band, with call signs, among them one that sinks to -8 dB and two 100 Hz off tune beside a voice. Silent on noise and on the two other modes |
| NORA V1 | nora-vocoder, through `programs/nora.c` | Samples | The same simulated band. Beside a strong neighbor it once spoke for 10 seconds without a signal, and gave no call sign |
| Mondrian | mondrian-vocoder, through `programs/nora.c` | Samples | The same simulated band, also with fast fading. Beside a strong neighbor it once spoke for one second without a signal, and gave no call sign |
| TETRA | `tetrarx` | Samples | A published recording (wiki): sounds like speech, and the network number is read. The words were not checked. Callers are not named |

## Digital broadcast

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| HD Radio, programs 1 to 4 | nrsc5 | On air | Sound, titles and second programs of local stations |
| DAB | csdr-eti, dablin | Samples | Published recordings of blocks in Sydney and Britain (DAB-Radio project): sound and names, and 48 of 48 starts after noise or on a busy computer. Not transmitted in the United States |
| DRM | dream | Samples | A published recording (wiki), 10 kHz wide: sound and station name |
| DRM with xHE-AAC | None | Not built | The image has no library for it, because of its license |

## WSJT family

Rust cuts the time slots, writes WAV files and reads the results. The programs demodulate.

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| FT8 | WSJT-X `jt9` | On air | 100 of 106 known messages, off air |
| FT4 | WSJT-X `jt9` | On air | 20, 40 and 80 m (2026-12-25 and 26): over 24,000 messages in a day; nearly all of the 598 stations on 20 m more than once. Also tones worked out by WSJT-X's `ft4code` |
| WSPR | WSJT-X `wsprd` | On air | 20, 40 and 80 m (2026-12-25 and 26): over 3,400 beacons in a day, 230 different ones on 20 m. Also tones worked out by WSJT-X's `wsprsim` |
| JT65 (submode A) | WSJT-X `jt9` | On air | One station at 14.0778 MHz (2026-12-25), 12 messages, and the recording that comes with WSJT-X. Most of what else it read that day were single messages from stations never heard again, so most likely false. Lines of -30 dB and less are dropped |
| JT9 | WSJT-X `jt9` | Samples | Two recordings that come with WSJT-X |
| FST4 (60 s) | WSJT-X `jt9` | Samples | The 60 second recording that comes with WSJT-X. Other periods are not offered |
| FST4W (120 s) | WSJT-X `jt9` | Samples | 120 seconds made with WSJT-X's transmitter `fst4sim`. Its own recording is of the 1800 second kind, which is not offered |
| Q65 (60A) | WSJT-X `jt9` | Samples | The moon-bounce recording that comes with WSJT-X. Other periods and submodes are not offered |
| MSK144 | msk144decoder | Samples | Two meteor scatter recordings that come with WSJT-X |
| JS8 (JS8Call, normal speed) | JS8Call `js8`, js8py | On air | 20, 40 and 80 m (2026-12-25 and 26): 640 messages in a day. Also the off-air recordings that come with JS8Call. Other speeds are not offered |

## PSK, RTTY, MFSK and other text modes

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| PSK31 | Rust `psk` | On air | A contact at 14.0706 MHz (2026-12-26): 142 letters in 48 seconds |
| PSK63; PSK125 | Rust `psk` | Simulated | Only signals of our own making |
| PSK31, all at once; PSK63, all at once | Rust `skim`, `psk` | Simulated | Ten made-up signals at once, also with slow fading; two PSK31 signals 100 Hz apart, one up to 20 dB weaker. No letter from noise, made-up Morse, FT8 or voices, from others' recordings of RTTY, SITOR-B, Morse and JS8, or from 14 places on two real bands, 80 and 40 m. Never heard PSK on air, and no recording by others was at hand |
| QPSK31, 63 and 125 | Rust `psk` | Samples | All that fldigi 4.2.06 sent into a file, up to 15 to 35 Hz off, depending on the mode |
| PSK at other speeds or with several carriers | None | Not built | |
| RTTY (45.45 baud, 170 Hz) | Rust `rtty` | Samples | A recording from the wiki |
| RTTY 450; RTTY 85 | Rust `rtty` | Simulated | 50 baud; only signals of our own making |
| RTTY, all at once | Rust `skim`, `rtty` | Samples | Several stations at once in a contest (wiki). Silent on noise and on two real bands without teletype |
| MFSK16, 32 | Rust `multitone` | Samples | All that fldigi 4.1.23 sent into a file, up to 30 Hz off, and the test sentence in recordings from the wiki |
| DominoEX 8, 11, 16 and 22 | Rust `multitone` | Samples | The same two sources |
| THOR 16 | Rust `multitone` | Samples | The same two sources, with up to two stray letters before the text when mistuned |
| MFSK at other speeds, and pictures in MFSK | None | Not built | |
| Olivia 8/250, 8/500, 16/500, 16/1000 and 32/1000 | Rust `olivia` | Samples | Each size: a recording from the wiki, all 54 letters, and a call sent by fldigi, tuned 45 Hz off. 16/500 and 32/1000 also the samples in Wikipedia, word for word. All of these are clean; weak and fading ones were only of our own making |
| Contestia 8/250, 8/500, 16/500, 16/1000 and 32/1000 | Rust `olivia` | Samples | The same two kinds of samples, for each size |
| Olivia and Contestia in other sizes | None | Not built | |
| RSID | Rust `rsid` | Samples | The bursts fldigi sends before Olivia, Contestia, MFSK16 and THOR 16: named rightly and within 1 Hz. Nothing in an hour of noise |
| MT63-500, 1000 and 2000 | Rust `mt63` | Samples | All that fldigi 4.2.06 sent into a file with short and long interleave, up to 15 to 35 Hz off, depending on the mode. The very short interleave and 8-bit characters are not built |
| Throb 1, 2 and 4; ThrobX 1, 2 and 4 | Rust `throb` | Samples | All that fldigi 4.2.06 sent into a file, up to 15 to 35 Hz off, depending on the mode |
| NAVTEX | Rust `rtty` | Samples | A coastal warning (wiki) |
| SITOR-B | Rust `rtty` | Samples | The same recording |

## Morse

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| Morse | Rust `morse` | Samples | A published code practice recording, compared with its text |
| Morse, all at once | Rust `skim`, `morse` | On air | 14.020 to 14.040 MHz (2026-12-26): ten signals at once. From 14.014 to 14.055 MHz in the same 48 seconds 17, of which 12 gave call signs or usual words. Two made-up stations 100 Hz apart, one up to 20 dB weaker. Silent on noise; no false letter in a minute among voices on 40 m |

## Pictures

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| SSTV (Martin 1 and 2, Scottie 1 and 2, Robot 36) | Rust `picture` | On air | 37 whole pictures at 14.230 MHz in four hours (2026-12-25), by length: 18 Martin 2, 8 Scottie 2, 5 Martin 1, 3 Scottie 1, 3 Robot 36. Joined midway (2026-12-26): 107 clear lines of a Scottie 1 and 63 noisy ones of a Martin 1 |
| SSTV (Scottie DX, Robot 72, PD 50, 90, 120, 160, 180, 240 and 290) | Rust `picture` | Simulated | Only signals of our own making |
| Weather fax | Rust `picture` | On air | A chart from Boston. 120 lines a minute only |
| Feld Hell; FM Hell 105 and 245; Hell 80 | Rust `hell` | Samples | Draw what fldigi 4.2.06 sent into a file, readable by eye |
| PSK Hell, and Feld Hell at other speeds | None | Not built | |

## Packet and APRS

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| APRS (AX.25, 1200 baud) | Rust `packet` | On air | Positions on air, and the packets of a published TNC test disc |
| Packet (AX.25, 300 baud on shortwave) | Rust `packet` | On air | 14.1033 MHz (2026-12-26): one packet with text, and one that only ends a connection, which is not shown |
| IL2P on both | Rust `packet` | Simulated | The examples of its specification, bit for bit, and packets of our own; none from a real radio |
| Packet at 9600 baud | None | Not built | Neither AX.25 nor IL2P |

## Aircraft

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| ADS-B | Rust `aircraft` | On air | Aircraft with their positions; also published recordings from Madrid and Porto |
| ACARS | Rust `acars` | On air | Messages on air; also published recordings, and made-up messages in noise |
| VDL2 | dumpvdl2 | On air | Messages on air |
| HFDL | dumphfdl | On air | Airliners in a recording from this antenna, through the server's own signal path |
| UAT | dump978 | Simulated | Real messages from dump978's sample data, but modulated by us; no recording was found |

## Maritime

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| Ships (AIS) | Rust `ais` | Samples | 5,510 messages in seven minutes near London (SDRangel's example), and all 12 messages and 11 positions of a recording from the wiki. This antenna has no ships in range |
| DSC | Rust `rtty` | Samples | Five calls in four recordings from the wiki |

NAVTEX and SITOR-B are under text modes, weather fax under pictures.

## Sondes, satellites, sensors and LoRa

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| Weather balloon RS41 | rs1729/RS `rs41mod` | Samples | Recordings by Project Horus |
| Weather balloon DFM (DFM9) | rs1729/RS `dfm09mod` | Samples | Recordings by Project Horus |
| Weather balloon DFM (DFM17) | rs1729/RS `dfm09mod` | Untested | The one recording found is too poor to read |
| Weather balloon MTS01 | rs1729/RS `mts01mod` | Samples | Recordings by Project Horus |
| Weather balloon M10 | rs1729/RS `m10mod` | Samples | Recordings by Project Horus; the sonde had no position yet |
| Weather balloon M20 | rs1729/RS `m20mod` | Samples | Recordings by Project Horus |
| Meteor (Meteor-M2 LRPT) | SatDump | Samples | A pass of Meteor-M2-2, published at blog.chaospixel.com, line by line as it passes. Not tried with the satellites that fly today |
| Elektro (Elektro-L LRIT) | SatDump | Simulated | A picture from a signal of our own making; no recording of the satellite was found |
| Sensors (ISM) | rtl_433 | Samples | Five devices from the recordings of rtl_433 |
| Meters (wireless M-Bus) | rtl_433 | Samples | Modes C and T, from the recordings of rtl_433 |
| LoRaWAN | `lorarx` | Simulated | A packet of our own, sent with the test transmitter `loratx`; none from a real device |
| LoRa APRS | `lorarx` | Simulated | A packet of our own, sent with `loratx`; none from a real radio |
| FANET | `lorarx` | Simulated | Packets made after its description and sent with `loratx`, in both bandwidths; none from a real device |
| Meshtastic | `lorarx` | Simulated | A packet of our own, sent with `loratx`; none from a real radio |
| MeshCore | `lorarx` | Samples | The packet of a real repeater, published with meshcore-decoder, sent with `loratx` |
| MeshCom | `lorarx` | Simulated | Packets made after the published format, one of them the example in the firmware's own tests; none from a real radio |

## Selective calls, alerts and pagers

| Mode | Implementation | Readiness | Evidence |
| --- | --- | --- | --- |
| Tone calls (CCIR) | Rust `tones` | Samples | Recordings from the wiki, one of them off air |
| Tone calls (ZVEI-1) | Rust `tones` | Samples | A recording from the wiki |
| Tone calls (EEA, and DTMF telephone keys) | Rust `tones` | Simulated | Only signals of our own making |
| ZVEI-2 and ZVEI-3 | None | Not built | They use other tones |
| Alerts (EAS, SAME) | Rust `alerts` | Simulated | Only signals of our own making |
| Pagers | None | Not built | Left out on purpose: here they carry the names and illnesses of hospital patients |

## Receiver and signal processing

| Feature | Readiness | Evidence and gaps |
| --- | --- | --- |
| Frequency, filter, squelch, noise reduction and volume for each listener | On air | Used on the live station; no figures were kept |
| Waterfall with zoom, color maps and automatic levels | On air | The noise floor is followed along the band. On 80 m (2026-12-29) static became half as bright, and signals stayed within a shade |
| Waterfall in 3D | On air | Used on a computer with a graphics chip (2026-12-29). Frame rate and battery use were not measured; not tried on a real phone |
| Scanner | On air | Goes to whoever is talking on the band. It does not step through bookmarks |
| Transmission recorder, for the owner only | On air | Each transmission of a shortwave net, from a recording |
| Background decoding with its own list of modes | On air | Used on the live station; no figures were kept |
| Recording in the browser | On air | Used on the live station; no figures were kept |
| Listening from other receivers as well: beside each other, the clearest (Best), or a blend | Simulated | Made-up voices, and made-up OpenWebRX+ and KiwiSDR sites on the same computer, through the real server and a browser. Lined up within 0.1 ms. Best is about 10 dB where ours is 3.5. A blend of three equal places is 3 dB better than the best of them. Never with a real receiver, voice or delay |

**Known gap in Best and Blend:** they can't tell a second talker who dominates at one place from a clearer voice there. If that one is as loud as ours or louder, Best is 5 to 13 dB worse than ours alone. The way out is to choose one place by hand. If the second talker is only at our own antenna, Best goes to the other place, as it should.

## User interface

| Feature | Readiness | Evidence and gaps |
| --- | --- | --- |
| Bookmarks, shared, personal and imported | Tested | They work, as does the shortwave guide, which names stations and lists what is on now |
| Repeater lists from a CSV file, of CHIRP or a directory | Simulated | Only made-up files |
| The logbook as a file, ADIF for logging programs and CSV | Simulated | Each mode and the length of each value checked against the ADIF 3.1.8 specification, and read back by a small reader of our own. Not yet read in by a real logging program |
| Band plans for the three ITU regions | Tested | Built from the IARU plans. No station outside the Americas has used them |
| Map: globe and road map, with contacts, aircraft, ships, APRS, balloons, LoRa networks, the station, grid squares and the owner's markers | Tested | Markers are placed by hand or read from a file, which may be the saved map of receiverbook.de. The map fetches nothing from other sites, except for its layer "Receivers" |
| Receivers of others on the map | Simulated | Made-up lists, and made-up OpenWebRX+ and KiwiSDR receivers, two of them behind TLS, through the real server and a browser. The two real lists were read once, from saved copies; neither site was asked yet. **No KiwiSDR has been heard yet:** the order of its messages, its level control and how it refuses other programs are guesses from what is written about the protocol. No real https address was tried |
| Who was heard in the last day, on every band and across restarts | Simulated | Made-up call signs through the real server; not a day of real FT8 |
| Phone layout, lock screen controls and home screen icon | Simulated | A browser that acts like a phone; never a real one |
| Windows docked beside the band | Simulated | A browser with mouse and keyboard; no real fingers on a tablet |
| Chat with frequencies to click | On air | Used on the live station; no figures were kept |
| Gallery of received pictures and recordings | On air | A chart from Boston and a net, from recordings. Kept on the server up to a limit |
| Notifications, colored spectrum, jump to a frequency, screen reader support | Tested | They work |
| Sorting of bands by the listener | Not built | |

## Server and operation

| Feature | Readiness | Evidence and gaps |
| --- | --- | --- |
| Accounts for owners and helpers, new keys from the command line | Tested | Every route and message is tried as each of them, and as a helper without each of the four rights. New keys were made while the server ran, with Docker and without |
| Limits on listeners, per address and on session time, and robot blocking | Tested | Held against `tools/attack.py` |
| Blocking by country | Simulated | A made-up list as long and untidy as what the registries publish; never theirs |
| Client list with disconnect and block | On air | Used on the live station; no figures were kept |
| Settings pages | Tested | Radios, bands, always-on decoding, reporting, bookmarks, people, limits for visitors, station name, nets, chat, captions, links to other programs, proxy, number of listeners, and how long everything is kept. The finer limits and the token for metrics are only in `config.toml` |
| Band changes by time of day | Tested | They work |
| Band changes by sunrise and sunset | Tested | Checked against the almanac; not yet run for a day |
| Import of radios, profiles and bookmarks from OpenWebRX+ | Tested | Files in the format of its `settings.json` and `bookmarks.json`. No figures from a real installation were kept |

## Interfaces and protocols

| Feature | Readiness | Evidence and gaps |
| --- | --- | --- |
| Metrics for Prometheus and as JSON | Samples | Read by Prometheus' `promtool check metrics` and its Python reader |
| Receiver control (Hamlib NET rigctl) | Samples | Hamlib 4.5.4's `rigctl` and `rigctld`. Not tried with WSJT-X itself |
| Raw signal for `rtl_tcp` clients | Simulated | Tests measure the signal, and a second cqusdr used it as its radio. With two radios on, a client hears the one that has its frequency. Not tried with GQRX |
| MQTT 3.1.1 | Samples | A real broker (Mosquitto 2.0), over the whole way from a made-up stick that plays packets of Dire Wolf's generator |
| APRS-IS gateway, receive only | Simulated | Only stand-ins for the network. Its rules were also tried on the packets of Dire Wolf's generator |
| SondeHub | Simulated | Only stand-ins. SondeHub has to admit the program first |
| PSKReporter | On air | On 20 m (2026-12-31) 160 of 161 reports, FT8 and FT4, were on its site two and a half minutes after they were sent, and none that this station had not heard |
| WSPRnet | On air | Counted only when the site answers that the spot was added, which it did (2026-12-31) |
| HamDV map of who hears whom on NORA and Mondrian | Simulated | Built after its author's description; only a stand-in |
| Reporting of AIS | Not built | Not wanted |

## Radios

| Feature | Readiness | Evidence and gaps |
| --- | --- | --- |
| SDRplay RSP1a, through `soapy_connector` or our own `cqusdr-soapy` | On air | The only radio that was ever used. With `cqusdr-soapy` on 2027-01-01: bands at 250,000, 500,000 and 2 million samples a second, gain by hand and automatic, and 9 minutes without a lost sample |
| RTL-SDR, Airspy, HackRF and others, through SoapySDR or `rtl_tcp`, with finding them and starting their programs | Simulated | Only made-up programs |
| Our own `cqusdr-soapy` with any other SoapySDR radio | Simulated | A made-up radio in SoapySDR, up to 10 million samples a second, with lost samples, a radio that goes away and slow readers (`crates/server/tests/soapy.rs`) |
| SDRplay and other SoapySDR radios with Docker | Simulated | `compose.sdrplay.yml` with the real SoapySDRPlay3 around a made-up installer and a made-up RSP1a, and waiting for a checksum somebody trusts. `compose.soapy.yml` with its drivers and no radio |
| RTL-SDR Blog V4 below 24 MHz | Simulated | Only a made-up `rtl_tcp`. That the library tunes it is from its source, not tried |
| RTL-SDR Blog V3 and others below 24 MHz, by direct sampling | Simulated | A made-up `rtl_tcp` gets the right commands in the right order, also after the connection was lost. Never heard |
| RTL-SDR with an upconverter | Simulated | The same. The offset shows nowhere but in the commands |
| Bias tee of an RTL-SDR | Simulated | The same. No voltage was ever measured |
| Several radios at once, each listener on a band of their own, with going back in time, search, always-on decoding and links to other programs for each | Simulated | Two made-up radios; never two real ones |
