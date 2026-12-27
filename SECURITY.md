# Security

**Found a hole?** Please don't open an issue. Use "Report a vulnerability" under the repository's Security tab on GitHub, which only the maintainers can read. Say what someone could do with it and how. You will get an answer as soon as someone has read it; this is made in spare time.

Only the newest version gets fixes.

## What counts

A station is open to strangers. So these are holes, whoever finds them:

- A visitor, or a helper, does what only the owner may, or reads what only the owner may: private speech, positions, addresses of listeners, recordings, keys.
- A visitor stops the station for others with less effort than a flood of traffic takes.
- Something sent by radio, or in a file the owner loads, runs as a program or gets out of its limits.

## What is known, and as it should be

- The links for other programs, `control` and `raw`, have no password. They are off until the owner switches them on, and are for one's own network only. See [docs/install.md](docs/install.md#other-programs-on-your-network).
- Without a proxy in front the station speaks plain http, so nobody but this computer should reach it then.
- Whoever has the owner's key, or a backup made with `--backup`, is the owner. `cqusdr --new-owner-key --data DIR` makes a new key and ends all sessions, also while the server runs. It names the other owners there are.
- The programs that decode signals read what strangers send by radio. On Linux with Landlock and `setpriv` 2.41 or newer, as in the Docker image, they find only the system's own programs and a folder that is emptied afterwards; without it the log says so at the start of the first one. One that writes more than 64 MB there, or 512 MB for satellite pictures, is stopped. They can still use the network, and they run as the same user as the server, so one that was taken over could also stop it. Don't keep the data folder inside `/opt`, `/usr` or `/etc`, which they can read; the log warns of that. Those made with `tools/programs.sh` run in closed boxes of their own.
- One address can ask for 120 things at the same time. Whoever has many addresses can still fill a station.
- A program that loads the page like a browser does gets in, and a VPN gets around the rules for countries.
