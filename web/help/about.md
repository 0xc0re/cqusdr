# About cqusdr

cqusdr is a web radio for many people at once: a radio hears a whole band, and everyone who opens the page listens to what they like. Its source is in its [repository on GitHub](https://github.com/0xc0re/cqusdr).

Each listener has their own receivers and filters, and can go back in time without disturbing the others. The program also reads many of the signals that aren't voices, such as FT8, Morse and weather charts. It runs on the owner's own computer. Speech recognition runs there too, or on another computer in a private network.

## What it is made of

The server is one program in Rust. It takes the radio's I/Q samples, works out one large FFT that all live listeners share, and cuts each receiver, waterfall and decoder out of that. The page is plain JavaScript and gets its sound and pictures over a websocket.

- **Its own decoders,** also in Rust, read Morse, RTTY, PSK, Olivia, MFSK and other text modes, SSTV, weather fax, NAVTEX, DSC, APRS, AIS, ADS-B, ACARS and the names of FM stations.
- **Programs of others** read the rest, such as WSJT-X for FT8 and WSPR, dumphfdl for HFDL, `rtl_433` for sensors and whisper.cpp for captions. Each runs as a process of its own, and a station reads only the modes whose programs are installed.

## The license

cqusdr is free software under the MIT license: you may use it, change it and pass it on. A few small programs that come with it, for digital voice and JS8, are under the GPL, version 3 or later. [THIRD-PARTY.txt](https://github.com/0xc0re/cqusdr/blob/main/THIRD-PARTY.txt) names the work of others that is part of cqusdr, and [the page about decoders](https://github.com/0xc0re/cqusdr/blob/main/docs/decoders.md) the separate programs of others that it runs, with their licenses.

## Run your own, or report a problem

- [The install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md) says what you need for a station of your own, and goes through it step by step.
- [Report a problem](https://github.com/0xc0re/cqusdr/issues) with the program there. Say what you did, what happened and what you expected.
- **A hole in security** doesn't belong there. Report it privately, as [SECURITY.md](https://github.com/0xc0re/cqusdr/blob/main/SECURITY.md) says.
- What is about this station alone, such as its bands, its rules or a block, is up to its owner.

<!-- also: source code license MIT GPL free software open source version project bug issue report security GitHub install own station -->
