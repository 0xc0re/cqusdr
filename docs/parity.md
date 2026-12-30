# Matching OpenWebRX+

Taken from the running OpenWebRX+ 1.2.126 on 2026-12-24. Tick an item only when a signal on air, or a sample from outside our own code, proves it; a packet or picture we made up ourselves is not enough. "Not proven on air" means that this antenna has not received it. The words in brackets say with which part of the work a mode came, and what reads it: Rust is cqusdr itself, the others are programs.

## Modes (73)

- [x] USB (workflow 1 Listen; Rust): FT8 on air goes through it
- [x] LSB (workflow 1 Listen; Rust): a net on air, read back by Whisper
- [x] CW (workflow 1 Listen; Rust): Morse on air
- [x] AM (workflow 1 Listen; Rust): aircraft messages on air go through it
- [x] FM (workflow 1 Listen; Rust): weather radio on air, read back by Whisper
- [x] SAM (steady AM) (workflow 1 Listen; Rust): five fading stations on air between 9.265 and 10 MHz, WWV among them (2026-12-26), each heard as AM and as SAM from the same 48 seconds: what fading adds to the sound that was not sent is 7 to 21 dB less in SAM. For two weaker ones it is 7 and 11 dB; the weakest, at 9.5 MHz, gains nothing. That recording is not kept. In the kept one around 11.08 MHz it is less: 1 to 7 dB for 12 of the 14 strongest carriers, WWV 1 dB, two nothing
- [x] DATA (flat USB for decoders) (workflow 1 Listen; Rust): FT8 on air goes through it
- [x] WFM with station names (RDS) (workflow 2 Station; Rust): five local stations on air, with more read from noise than redsea does. In stereo: three local stations, recorded, lock and have a second channel; how far left and right are apart is measured with signals of our own making
- [x] PSK31 (workflow 1 Listen; Rust): a contact on air at 14.0706 MHz (2026-12-26), 142 letters in 48 seconds
- [ ] PSK63 (workflow 1 Listen; Rust): built; only signals of our own making so far
- [ ] PSK125 (Rust): built; only signals of our own making so far
- [ ] PSK31 and PSK63 Skimmer (Rust): built; not yet heard on air, and no recording of PSK by others was at hand. Ten made-up signals at once are read, also with slow fading, and two PSK31 ones 100 Hz apart, one of them up to 20 dB weaker. No letter from noise, made-up Morse, FT8 and voices, from recordings by others of RTTY, SITOR-B, Morse and JS8, or from 14 places on two real bands, 80 m and 40 m, FT8 among them
- [ ] RTTY 170, 450 and 85 (workflow 1 Listen; Rust): 170 reads a recording from the Signal Identification Wiki; 450 and 85 are built, only signals of our own making so far; not proven on air
- [x] Olivia 8/250, 8/500, 16/500, 16/1000 and 32/1000 (Conversations; Rust; not in OpenWebRX+'s list): each size reads a sample from the Signal Identification Wiki, all 54 letters plain text, and a made-up call sent by fldigi, tuned 45 Hz off, too; 16/500 and 32/1000 also read the samples in Wikipedia, word for word as given there; all of these are clean signals, weak and fading ones were only of our own making; not proven on air
- [x] Contestia, the same sizes (Conversations; Rust; not in OpenWebRX+'s list): the same two kinds of samples, for each size; not proven on air
- [x] RSID (Conversations; Rust; not in OpenWebRX+'s list): the bursts fldigi sends before Olivia, Contestia, MFSK 16 and THOR 16, named rightly and within 1 Hz; nothing said in an hour of noise; not proven on air
- [x] CW decoder (workflow 1 Listen; Rust): a practice recording by W1AW, compared with its published text
- [x] CW Skimmer (workflow 2 Station; Rust): the same recording by W1AW, placed in a wide band; silent on noise; no false letter in a minute among voices on 40 m, where it printed 44 before; two made-up stations 100 Hz apart are both read, one of them up to 20 dB weaker; on air ten signals at once between 14.020 and 14.040 MHz (2026-12-26); from 14.014 to 14.055 MHz in the same 48 seconds 17, of which 12 gave call signs or the usual ham words
- [x] RTTY Skimmer (workflow 2 Station; Rust): several stations at once in a contest, recorded by others (Signal Identification Wiki); silent on noise and on two real bands without teletype
- [x] FT8 (workflow 2 Station; jt9, wsprd): 100 of 106 known messages on air
- [x] FT4 (workflow 2 Station; jt9, wsprd): tones worked out by WSJT-X's own ft4code; on air on 20, 40 and 80 m (2026-12-25 and 26), over 24,000 messages in a day, nearly all of 20 m's 598 stations more than once
- [x] WSPR (workflow 2 Station; jt9, wsprd): tones worked out by WSJT-X's own wsprsim; on air on 20, 40 and 80 m (2026-12-25 and 26), over 3,400 beacons in a day, 230 different ones on 20 m
- [x] JT65 (workflow 2 Station; jt9, wsprd): the recording that comes with WSJT-X (kind A); on air one station at 14.0778 MHz (2026-12-25), 12 messages; most of what else it read in that day were single messages from nobody heard again, so most likely false
- [x] JT9 (workflow 2 Station; jt9, wsprd): two recordings that come with WSJT-X; not received by this antenna
- [x] FST4 (workflow 2 Station; jt9, wsprd): the recording that comes with WSJT-X (60 seconds); not received by this antenna
- [x] FST4W (workflow 2 Station; jt9, wsprd): 120 seconds, made with WSJT-X's own transmitter fst4sim; its recording is of the 1800-second kind, which is not offered here; not proven on air
- [x] Q65 (workflow 2 Station; jt9, wsprd): the moon-bounce recording that comes with WSJT-X (60A, the only kind offered here); not received by this antenna
- [x] JS8Call (workflow 3 Modes; js8, msk144decoder): recordings from the air that come with JS8Call (normal speed, the only one offered here); on air on 20, 40 and 80 m (2026-12-25 and 26), 640 messages in a day
- [x] MSK144 (workflow 3 Modes; js8, msk144decoder): two recordings of meteors that come with WSJT-X; not received by this antenna
- [x] HFDL (workflow 2 Station; dumphfdl): airliners in a recording from this antenna, through the server's own signal path
- [x] ADS-B (workflow 2 Station; Rust): aircraft with their places on air; more messages than dump1090 from this antenna and from published recordings of Madrid and Porto
- [x] ACARS (workflow 3 Modes; Rust): on air; at least as many messages as acarsdec from published recordings and among made noise
- [x] VDL2 (workflow 3 Modes; dumpvdl2): on air
- [ ] UAT (workflow 3 Modes; dump978): reads real messages from dump978's sample data, but sent with a modulator of our own; no recording found
- [x] Speech Transcriber (workflow 2 Station; whisper.cpp): a net and the weather on air, as captions
- [x] DMR (workflow 3 Modes; outside programs; some need a voice codec): two published test calls (dsd-samples) read back by Whisper, with their numbers; not proven on air
- [x] D-Star (workflow 3 Modes; outside programs; some need a voice codec): two published recordings of a repeater (dsdcc) with call signs, the same speech as a hardware codec makes of them; not proven on this antenna
- [x] YSF (workflow 3 Modes; outside programs; some need a voice codec): a published recording of a repeater (dsdcc) with call signs, the same speech as a hardware codec makes of it; not proven on this antenna
- [x] NXDN (workflow 3 Modes; outside programs; some need a voice codec): speech and talkers on air
- [x] P25 (workflow 3 Modes; outside programs; some need a voice codec): three published test calls (dsd-samples) read back by Whisper, with their numbers; recognizes encrypted talk on air, no clear speech there yet
- [x] M17 (workflow 3 Modes; outside programs; some need a voice codec): speech sent with the transmitter m17-mod, with its call sign, the same words as the original; not proven on air
- [x] FreeDV (workflow 3 Modes; outside programs; some need a voice codec): 700D only; a published off-air recording (codec2 project) read back by Whisper; both sides with codec2's transmitter; not proven on this antenna
- [x] RADE (upper and lower) (workflow 3 Modes; outside programs; some need a voice codec): version 1 from the FreeDV project's off-air recording; version 2, which FreeDV 3 sends, with its call signs, with its reference transmitter, and off the air at 7.160 MHz (2026-12-26), where it says the same as FreeDV's own decoder; version 1 mirrored, too
- [x] TETRA (workflow 3 Modes; outside programs; some need a voice codec): what sounds like speech, and the network's number, from a published recording (Signal Identification Wiki); the words were not checked; callers are not named; not proven on air
- [x] DAB (workflow 3 Modes; dablin, dream, nrsc5): sound and names from published recordings of blocks in Sydney and Britain (DAB-Radio project); 48 of 48 starts after noise or on a busy computer, where 10 of 48 were silent before; not sent in the United States
- [x] DRM (workflow 3 Modes; dablin, dream, nrsc5): sound and the station's name from a published recording (Signal Identification Wiki), 10 kHz wide; not proven on this antenna
- [x] HD Radio (workflow 3 Modes; dablin, dream, nrsc5): sound, titles and second programs of local stations on air
- [x] Packet and APRS (workflow 3 Modes; Rust): places on air; more packets than Dire Wolf from the TNC test disc of WA8LMF; packet on shortwave on air at 14.1033 MHz (2026-12-26), one packet with words and one that only ends a connection, which is not shown; the newer IL2P is read beside it, proven by the examples in its specification and packets of our own, by none from a real radio, and not at 9600 bits a second, where no packets are read yet
- [x] AIS (workflow 3 Modes; Rust): 5,510 messages from seven minutes near London (SDRangel's example), where Dire Wolf found 3,612 as this station ran it and finds 4,340 behind a channel filter, and all 12 messages and 11 places from a recording of the Signal Identification Wiki; not proven on air, ships are 300 miles away
- [ ] Pagers (workflow 3 Modes; direwolf, multimon-ng): left out on purpose: here they carry the names and illnesses of hospital patients
- [x] SelCall (workflow 3 Modes; Rust): CCIR, with recordings from the Signal Identification Wiki, one of them from the air; EEA only generated; not received by this antenna
- [x] ZVEI (workflow 3 Modes; Rust): ZVEI-1, with a recording from the Signal Identification Wiki; ZVEI-2 and 3 use other tones and are not read; not received by this antenna
- [ ] EAS (workflow 3 Modes; Rust): built; only signals of our own making so far
- [x] NAVTEX (workflow 3 Modes; Rust): a coastal warning recorded by others (Signal Identification Wiki); not received by this antenna
- [x] SITOR-B (workflow 3 Modes; Rust): the same recording; not received by this antenna
- [x] DSC (workflow 3 Modes; Rust): five calls in four recordings from the Signal Identification Wiki; not received by this antenna
- [x] SSTV (workflow 3 Modes; Rust): 37 whole pictures on air at 14.230 MHz in four hours (2026-12-25), by their length 18 of Martin 2, 8 of Scottie 2, 5 of Martin 1, 3 of Scottie 1 and 3 of Robot 36; joined midway, 107 clear lines of a Scottie 1 and 63 noisy ones of a Martin 1 (2026-12-26); the 9 other kinds only with signals of our own making
- [x] Weather fax (workflow 3 Modes; Rust): a chart from Boston on air
- [x] Meteor-M2 LRPT (workflow 3 Modes; satdump): a pass of Meteor-M2-2 from the recording published at blog.chaospixel.com, line by line as it passes; not proven on air, nor with the satellites that fly today
- [ ] Elektro-L LRIT (workflow 3 Modes; satdump): built; reads a picture from a signal of our own making, no recording of the satellite was found
- [x] ISM sensors (workflow 3 Modes; rtl_433): five gadgets from the recordings of rtl_433; not received by this antenna
- [x] Wireless M-Bus (workflow 3 Modes; rtl_433): kinds C and T, from the recordings of rtl_433; not received by this antenna
- [ ] LoRaWAN (workflow 3 Modes; outside programs): reads a packet of our own, sent with the test transmitter loratx; none from a real device yet
- [ ] LoRa APRS (workflow 3 Modes; outside programs): reads a packet of our own, sent with the test transmitter loratx; none from a real radio yet
- [ ] LoRa FANET (workflow 3 Modes; outside programs): reads packets we made after its description and sent with the test transmitter loratx, in both widths; no packet from a real device yet
- [ ] Meshtastic (workflow 3 Modes; outside programs): reads a packet of our own, sent with the test transmitter loratx; none from a real radio yet
- [x] MeshCore (workflow 3 Modes; outside programs): the packet of a real repeater, published with meshcore-decoder, sent with the test transmitter loratx; not proven on air
- [ ] MeshCom (workflow 3 Modes; outside programs): built; reads packets made with a test transmitter after the published format, one of them the example in the firmware's own tests; none from a real radio
- [ ] Radiosondes: RS41, DFM9, DFM17, MTS01, M10, M20 (workflow 3 Modes; rs1729 decoders): RS41, DFM9, MTS01, M10 and M20 proven with recordings by Project Horus (the M10 had no place yet); DFM17 is not, the one recording found is too poor; none received by this antenna
- [x] Audio recorder (workflow 1; Rust): each transmission of a net on shortwave, from a recording; for the owner only

Not in the list of OpenWebRX+ above:

- [x] MFSK16, MFSK32, DominoEX 8, 11, 16 and 22, and THOR 16 (Rust): read all that fldigi 4.1.23 sent into a file, up to 30 Hz off (THOR with up to two stray letters before it), and the sentence about the fox in the recordings of the Signal Identification Wiki; none received on air yet
- [x] NORA V2, NORA V1 and Mondrian (nora-vocoder and mondrian-vocoder, each in a box of its own): all overs in their author's simulated band, with their call signs, among them a NORA V2 one sinking to -8 dB and two 100 Hz off tune beside a voice, and Mondrian with fast fading; none speaks on another's signal alone or on noise, but beside a strong neighbor NORA V1 once spoke for 10 seconds and Mondrian for one, without a call sign; none received on air yet
- [ ] The HamDV map of who hears whom on them: built after its author's description, tried only with a stand-in of our own
- [x] QPSK31, 63 and 125, MT63-500, 1000 and 2000 with short and long spread, Throb 1, 2 and 4, ThrobX 1, 2 and 4 (Rust): read all that fldigi 4.2.06 sent into a file, up to 15 to 35 Hz off; none received on air yet
- [x] Feld Hell, FM Hell 105 and 245, Hell 80 (Rust): draw what fldigi 4.2.06 sent into a file, readable by eye; none received on air yet
- [ ] PSK Hell, PSK with other speeds or several carriers, MFSK and Olivia in other sizes: not built

## Everything else

- [x] Waterfall with zoom, color choices and automatic levels: the noise is followed along the band and kept dark; compared on 80 m on air (2026-12-29), static became half as bright and signals stayed within a shade
- [x] Waterfall in 3D (not in OpenWebRX+): the owner used it on a computer with a graphics chip (2026-12-29); how smooth it is and what it takes from a battery was not measured, and it was not tried on a real phone
- [x] Per-listener tuning, filter, squelch, noise reduction and volume
- [x] Scanner: step through bookmarks and stop on activity: goes to whoever is talking, instead of stepping
- [ ] Bookmarks: shared, personal, by region, and from repeater and shortwave lists: shared, personal and imported ones work; a shortwave guide names stations and lists what is on now; repeater lists come from a CSV file of CHIRP or a directory, tested with made-up ones
- [ ] Band plan by region: built for all three from the IARU plans, not yet used by a station outside the Americas
- [ ] Map with aircraft, ships, APRS, grid squares, receivers and markers: a globe that becomes a road map, with contacts, aircraft, ships, APRS, balloons, small radio networks, the station, grid squares and markers the owner makes or reads from a file, which may be the saved map of receiverbook.de; nothing is fetched from other sites
- [ ] A day of who was heard, on every band and across restarts: tested with made-up call signs through the real server; not yet with a day of real FT8
- [ ] Phones: a layout of their own, controls on the lock screen and an icon on the home screen: tested in a browser that acts like a phone, never yet on a real one
- [x] Chat between listeners, with frequencies to click
- [ ] Windows docked beside the band (not in OpenWebRX+): tested in a browser with a mouse and the keyboard; not with real fingers on a tablet
- [x] Recording from the browser
- [x] File gallery for received pictures and recordings: kept on the server up to a limit; a chart from Boston and a net, from recordings
- [x] Background decoding with its own list of modes
- [ ] Scheduled band changes by time and by daylight: by time of day works; by sunrise and sunset is built and tested against the almanac, not yet run for a day
- [ ] Reporting: PSKReporter, WSPRnet, APRS gateway, AIS, SondeHub, MQTT: MQTT works with a real broker (Mosquitto 2.0, over the whole way from a made-up stick playing packets by Dire Wolf's generator). The APRS gateway and SondeHub are built and tested against stand-ins of our own only; the gateway's rules also on those packets by Dire Wolf. SondeHub has to let the program in first. PSKReporter and WSPRnet are built. AIS is left out: not wanted
- [ ] Settings pages: general, radio devices and profiles, decoding, background decoding, reporting, bookmarks: radios, bands, always-on decoding, reporting, bookmarks, people and the limits for visitors, the station's name, nets, chat, captions, links to other programs and the proxy; how many listen at once, and how long everything is kept; the finer limits and the token for numbers are still in `config.toml`
- [x] User accounts and pass-phrase reset from the command line: owners and helpers by name; every route and message is tested as each of them, and new keys were made from the command line of a running server, with Docker and without
- [ ] Limits: listeners, per address, session time, country and robot blocking: all built, tested, and held against `tools/attack.py`; countries with a made-up list as long and untidy as what the registries publish, never yet with theirs
- [x] Metrics for Prometheus and JSON: read by Prometheus' own `promtool check metrics` and its Python reader
- [x] Client list with disconnect and block
- [x] Rig control (rigctl): Hamlib 4.5.4's own rigctl and rigctld work with it; not tried with WSJT-X itself
- [x] rtl_tcp-compatible output: tests measure the signal, a second cqusdr used it as its radio, and with two radios on a program hears the one that has its frequency; not tried with GQRX
- [ ] Other radios: RTL-SDR, Airspy, HackRF and the rest, through SoapySDR: built, with finding them and starting their programs; tested only against made-up programs
- [ ] Several radios at once: each listener on a band of their own, with going back in time, search, always-on decoding and links to other programs on each radio. Proven with two made-up radios; never tried with two real ones
- [ ] Browser plug-ins in use here: colored spectrum, notifications, frequency jump and screen reader support work; no profile sorting
- [ ] Picking receivers of others on the map (not in OpenWebRX+): tested only with made-up lists and made-up OpenWebRX+ and KiwiSDR receivers on the same computer, two of them behind TLS, through the real server and a browser. The two real lists were read once from saved copies; nobody has asked either site with this program yet. **No KiwiSDR has been heard yet:** the client follows what is written about the protocol, and the order of its messages, its level control and how it refuses other programs are guesses. Nor has any real https address been tried
- [ ] Listening from other receivers as well (not in OpenWebRX+): beside each other, the clearest, or a blend. Tested only with made-up voices and made-up OpenWebRX+ and KiwiSDR sites on the same computer, through the real server and a browser: ours and theirs are within 0.1 ms of each other after lining up, Best is about 10 dB where ours is 3.5, and a blend of three equal places is 3 dB clearer than the best of them. Best and Blend can't tell a second talker who is on top at one place from a clearer voice there: if that one is as loud as ours or louder, Best is 5 to 13 dB worse than ours alone. The way out is to choose one place by hand. If the second talker is only at our own antenna, Best goes to the other place, as it should. Never yet with a real receiver, a real voice or a real delay
- [x] Import of profiles and bookmarks from OpenWebRX+
