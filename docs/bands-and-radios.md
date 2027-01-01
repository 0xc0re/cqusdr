# Bands and radios

All of this is built. Only one SDRplay has ever been used; everything about several radios, other kinds and starting programs has been tried with made-up ones only. The owner finds it under ⋯, "Settings", "Radios and bands". Every change there counts at once, with Undo for a few seconds. If two devices change something at the same time, both changes are kept; where it was the very same thing, the later one counts and says so. It is kept in `radios.toml` in the data folder.

## The idea

**Each radio has its own list of bands.** A band is a center frequency and a sample rate, with the part to show and what to decode there. A listener only sees band buttons and never has to know about radios. Several radios can be on at once, each on a band of its own.

## What a band is

| Setting | Example | State |
|---|---|---|
| Name, and the part to show | 40 m, 7.000 to 7.300 MHz | Works. Center and sample rate are worked out from the edges; both can be set by hand. The rate has to be a multiple of 100 |
| Opens with | 7.200 MHz, LSB, or the strongest signals | Works |
| Always decode | FT8, FT4, WSPR | Works. All bands are on one page of the settings, with the modes of each to tap |
| Only for me | Visitors don't see the button | Works |
| Gain | The same as the radio, or its own | Works against a stand-in, not yet tried on the antenna |
| Named parts | Morse, Data, Voice | Filled in from a built-in band plan for the part of the world the station is in |

Not needed: waterfall levels (automatic) and tuning step (follows the mode).

## What a radio is

| Setting | Example | State |
|---|---|---|
| Kind | SDRplay, RTL-SDR, Airspy, HackRF, LimeSDR, PlutoSDR, another | Sets which frequencies, rates and gains are possible. Only the SDRplay has been used; the page says so |
| Antenna, gain, frequency correction | Antenna A, automatic, 0 | Changed without a restart; not yet tried on the antenna |
| FM and digital broadcast filters | On | The same. Off by themselves on bands they would block |
| Which one | Serial number, from what is plugged in | "Find radios" lists them. Tried with made-up programs only |
| Its program | This server starts it, or it runs already | Off unless chosen. Tried with made-up programs only. The first radio that is on without a choice gets what `--radio` says |
| When nobody listens | 20 m from 30 minutes before sunrise, 80 m from sunset | Works by the clock and by the sun, five minutes after the last listener leaves |

What the settings accept for each kind, from `crates/server/src/radios.rs`. The server takes at most 10 million samples a second, whatever the radio can do.

| Kind | Tunes | Samples a second |
|---|---|---|
| SDRplay | 1 kHz to 2 GHz | 62,500 to 10 million |
| RTL-SDR | 24 MHz to 1.766 GHz; [below 24 MHz](#a-stick-below-24-mhz) from 500 kHz, or from 1 kHz with an upconverter | 900,100 to 3.2 million |
| Airspy | 24 MHz to 1.7 GHz | 2.5, 3, 6 or 10 million |
| Airspy HF+ | 1 kHz to 31 MHz, 60 to 260 MHz | 192,000, 256,000, 384,000, 456,000, 768,000 or 912,000 |
| HackRF | 1 MHz to 6 GHz | 2 to 10 million |
| LimeSDR | 100 kHz to 3.8 GHz | 100,000 to 10 million |
| PlutoSDR | 325 MHz to 3.8 GHz | 521,000 to 10 million |
| Another | 1 kHz to 6 GHz | 50,000 to 10 million |

Of what a radio takes in, the middle 98 % count as clean up to 500,000 samples a second, and the middle 80 % above that, as measured with the RSP1a. What a band has beyond that isn't shown.

### A stick below 24 MHz

What to choose is in [install.md](install.md#an-rtl-sdr-stick-on-shortwave). In `radios.toml` these are two lines of a radio of the kind `rtl_sdr`, and both are left out unless chosen:

| Line | Meaning |
|---|---|
| `stick = "v4"` | The driver library does it. Nothing but the frequency is sent |
| `stick = "direct"` | For a center below 24 MHz `rtl_tcp` gets command 9 with the value 2, direct sampling on the Q input, and 0 from there on. The sample rate and the frequency follow, and the gain after coming back, because the tuner forgets it |
| `stick = { upconverter = 125000000.0 }` | So many hertz, from 24 to 1,700 MHz, are added to a center below 60 MHz when the radio is tuned, and nowhere else |
| `bias_tee = true` | Command 14 with the value 1 |

After a connection was lost all of it is sent again. When the radio is switched off or another stick is chosen, direct sampling and the bias tee are switched off first. Direct sampling and the bias tee are refused with a program other than `rtl_tcp`.

## Its program

A radio is driven by `cqusdr-soapy` (any kind SoapySDR knows), `rtl_connector` or `rtl_tcp` (sticks). Where only OpenWebRX's `soapy_connector` is installed, it is used in place of the first. `rtl_tcp` sends I/Q as unsigned bytes, the others as 32-bit floats, all over TCP. `--radio HOST:PORT` says where one runs, and `--radio rtl_tcp:HOST:PORT` for `rtl_tcp`. `cqusdr-soapy`, `soapy_connector` and `rtl_connector` take commands on a second port, the next one up unless you give it: `HOST:PORT:CONTROL`. Only one program can use a radio at a time. On the radio's page, under "Its program", you can choose instead that this server starts it, or an address to connect to; that then counts more than `--radio`, and `--radio settings` is enough on the command line. With several radios on, all but one need such a choice.

- A program that ends is started again after 1 second, then 2, 4 and so on up to a minute. One that runs but sends nothing for 40 seconds is started again too.
- It has limits on memory and open files, is given its arguments as a list, and ends with the server. The same page shows the last 200 lines it said.
- `cqusdr-soapy` sends nothing while the radio is not where it was told to be, such as for a sample rate it doesn't take, and says so. It ends, to be started again, when the radio has sent nothing for 6 seconds or its driver doesn't answer for 45. Up to 4 programs can read at once; one that is more than half a second behind loses samples.
- All changes count at once. For another program or address, the old one lets go of the radio first; those who listen hear nothing for a moment.

## Finding radios

"Find radios" runs `cqusdr-soapy --find`, or `SoapySDRUtil --find` without it, for one driver after another and `rtl_test` for sticks, if they are installed, each for at most 12 seconds. Looking opens a radio for a moment. So radios of a kind that is on are left out, unless you press "Look for these too". The server can't know about other programs on the computer that use a radio.

`tools/programs.sh --radios FOLDER` makes these programs from an OpenWebRX+ image, like the decoders. That has not been tried with a radio.

Sticks are often sold with the serial number 00000001. With two of them `rtl_tcp` and `rtl_connector` can't tell which is meant: give each its own number first, with `rtl_eeprom -s`.

## The part of the world

Taken from the grid square, and changeable under Station. It decides the edges and named parts of new bands, where digital modes are looked for, and what counts as an amateur frequency that everyone may read. The sources are named in `crates/server/src/plan.rs`. Bands you have stay as they are.

## Import from OpenWebRX+

Choose its `settings.json` under "Radios and bands", or run `cqusdr --import-openwebrx PATH --data DIR` while the server is stopped. It reads only radios and profiles, says what it brought, which Undo takes away again, and never changes that file. Bands that are there already stay as they are.

## Several radios at once

Works against stand-ins, not yet tried with two real radios.

- Each radio is driven by a program of its own, and has its own engine, history and votes in the server (`tuner.rs`), so one that hangs or vanishes can't stop the others.
- Each listener is on one band. The time machine, World, Search and Activity follow it.
- A band that is already on opens at once and disturbs nobody; a small dot marks it. Otherwise the server takes a radio nobody listens to, the longest idle first. Asking and voting happen only when every radio that has the band is in use, and only the listeners of that radio are asked (`room.rs`).
- The same band on several radios, with the same name and edges, is one button.
- Newcomers begin where most listeners are, which leaves the other radios free.
- With several radios, visitors are never put on a band that is only for the owner. If no other is on, a radio the owner isn't listening to goes to a band for everyone. If the owner listens to all of them, visitors wait, are told so, and hear the first radio that is free. A single radio takes its listeners along to such a band.
- Somebody has one question open at a time, whichever radio it is about, and after a no waits a minute before asking anyone else. If the band comes on somewhere while the others vote, only the one who asked goes there.
- If a radio's engine crashes, it starts again after 1 second, then 2, 4 and so on up to a minute; a minute of good work starts that count anew. Its listeners stay and hear it again by themselves. Tested with crashes made on purpose.
- The server starts without any radio that works, and radios join in when they can.
- A radio in trouble is not offered; choosing one of its bands says so. Its listeners stay, are told after five seconds, and hear it again when it is back.
- Turning a radio on or off needs no restart. Its listeners go to a band that is on and are told why.
- Memory for the time machine is shared out by the highest sample rate among each radio's bands. So it changes only with the settings, and nobody's change of band shortens the past of another radio. A radio with one wide band among narrow ones reaches back further on the narrow ones. Half of the decoder places and of the processor budget are promised to the radios in equal parts, and the rest goes to whoever comes first.
- `/healthz` lists all `radios` and answers 200 as long as one of them works. What exactly is wrong, and the band of a radio that is on one only for the owner, it tells only the owner, signed in.

To try it without a radio, give `--file` twice.
