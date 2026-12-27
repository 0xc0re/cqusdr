# Bands and radios

Built: all four steps below. Only one SDRplay has ever been used; everything about several radios, other kinds and starting programs has been tried with made-up ones only. The owner finds it under ⋯, "Settings", "Radios and bands". Every change there counts at once, with Undo for a few seconds. If two devices change something at the same time, both changes are kept; where it was the very same thing, the later one counts and says so. It is kept in `radios.toml` in the data folder.

## The idea

As in OpenWebRX+, **each radio has its own list of bands**. A listener only sees band buttons and never has to know about radios. Several radios can be on at once, each on a band of its own.

## What a band is

| Setting | Example | State |
|---|---|---|
| Name, and the part to show | 40 m, 7.000 to 7.300 MHz | Works. Center and sample rate are worked out; both can be set by hand |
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
| When nobody listens | 20 m from 30 minutes before sunrise, 80 m from sunset | Works by the clock and by the sun |

## Its program

A radio is driven by `soapy_connector` (any kind SoapySDR knows), `rtl_connector` or `rtl_tcp` (sticks). As before, `--radio HOST:PORT` says where one runs, and `--radio rtl_tcp:HOST:PORT` for `rtl_tcp`. `soapy_connector` and `rtl_connector` take commands on a second port, the next one up unless you give it: `HOST:PORT:CONTROL`. Only one program can use a radio at a time. On the radio's page, under "Its program", you can choose instead that this server starts it, or an address to connect to; that then counts more than `--radio`, and `--radio settings` is enough on the command line. With several radios on, all but one need such a choice.

- A program that ends is started again after 1 second, then 2, 4 and so on up to a minute. One that runs but sends nothing for 40 seconds is started again too.
- It has limits on memory and open files, is given its arguments as a list, and ends with the server. The same page shows the last 200 lines it said.
- All changes count at once. For another program or address, the old one lets go of the radio first; those who listen hear nothing for a moment.

## Finding radios

"Find radios" runs `SoapySDRUtil --find` for one driver after another and `rtl_test` for sticks, if they are installed, each for at most 12 seconds. Looking opens a radio for a moment. So radios of a kind that is on are left out, unless you press "Look for these too". The server can't know about other programs on the computer that use a radio.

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

## Order of work

1. ~~Settings pages for one radio, with the import. Bands apply without a restart.~~
2. ~~Gain, antenna and filters per radio and per band~~; ~~then the schedule: which band to rest on by time of day~~ (five minutes after the last listener leaves).
3. ~~Starting the radio program from the server and finding what is plugged in; other kinds of radio.~~ Built, and tested only against made-up programs.
4. ~~Several radios at once.~~ Built, and tested only against made-up radios.
