# Install cqusdr

You need a computer with Linux, 64 bits and at least 4 GB of memory, and a radio. There are two ways:

- **With Docker,** for an RTL-SDR stick. The least work.
- **Without Docker,** for every kind of radio.

Both begin with a copy of this repository. If `git` is missing: `sudo apt install git`.

```sh
git clone https://github.com/0xc0re/cqusdr.git cqusdr
cd cqusdr
```

You can start before you have a radio. The page then says that no radio works, and shows its owner where to set one up.

## With Docker

You need Docker with its Compose plugin. If `docker compose version` gives an error, on Debian install `docker.io` and `docker-compose`, on Ubuntu `docker.io` and `docker-compose-v2`, and let yourself use it: `sudo usermod --append --groups docker $USER`, then sign out and in again.

1. Plug the stick in.
2. `docker compose up --detach`. The first time takes 10 to 30 minutes, because it builds the program and everything that reads signals from their sources, and needs about 15 GB of disk while it does. With `DECODERS=few docker compose up --detach` it is done in a few minutes, but leaves out digital voice and digital broadcasts, HFDL, VDL2, UAT, balloons, LoRa, MSK144 and JS8.
3. Open <http://localhost:8095> on the same computer, or [from another computer](#from-another-computer).
4. Your key as the owner: `docker compose exec cqusdr cat /data/owner-key`. Sign in with it under ⋯, "Settings", "Sign in".

If the page says that no radio works, `docker compose logs stick` says why:

- "No supported devices found": check the cable, then `docker compose restart stick`.
- "usb_claim_interface error": Linux has taken the stick as a television receiver. Unplug it, run `echo "blacklist dvb_usb_rtl28xxu" | sudo tee /etc/modprobe.d/rtl-sdr.conf`, restart the computer and plug it back in.

For everything else there is [a check](#when-something-doesnt-work) that says what is missing and what is wrong.

If Docker complains that `/dev/bus/usb` doesn't exist, this computer has no USB at all, as many rented servers.

For another radio, whose program runs on this computer or another, leave the stick out: remove the part `stick` and the line `depends_on` from `compose.yml`, and `"--radio", "rtl_tcp:stick:1234",` from the line `command`. Then choose its address in the settings: "Radios and bands", "Gain, antenna and filters", "Its program", "It runs already". The container reaches this computer as `172.17.0.1`, if the program listens there.

**A newer version:** see [update](#update).

## Without Docker

These steps are for Debian 13, Ubuntu 24.04 and anything newer.

1. What it takes to build, and Rust 1.90 or newer:

   ```sh
   sudo apt update
   sudo apt install build-essential rustup
   rustup default stable
   ```

2. Build it. This takes some minutes, 2 GB of disk and about as much memory.

   ```sh
   cargo build --release --locked --package cq-server
   sudo install target/release/cqusdr /usr/local/bin/
   ```

3. The programs around it, as you need them. FT8, FT4 and WSPR come with `wsjtx`, sensors with `rtl-433`. For RTL-SDR sticks take `rtl-sdr`, which also lets everyone in the group `plugdev` use them. The user who installed Linux usually is in it.

   ```sh
   sudo apt install --no-install-recommends wsjtx rtl-433 rtl-sdr
   ```

4. Start it, in a folder of your choice: `cqusdr`. Settings go into a folder `data` there. It says where to open the page, <http://127.0.0.1:8095>, and that your key as the owner is in `data/owner-key`. It answers this computer only: see [from another computer](#from-another-computer).
5. Open the page and sign in with the key, under ⋯, "Settings", "Sign in". Then press "Set up a radio", or open ⋯, "Settings", "Radios and bands".
6. Under "Find radios", look, and add yours. Back under "Radios and bands", switch "In use" on for it, and off for the radio that was there as an example. Everything counts at once. The page plays as soon as the radio does; nothing has to be restarted.

If a stick isn't found, see the television receiver above. For another kind of radio, its maker's driver, SoapySDR (`sudo apt install soapysdr-tools`) and `soapy_connector` have to be installed. The last is part of OpenWebRX and not in Debian.

**Start it with the computer.** This runs it as a user of its own, with its settings in `/var/lib/cqusdr`:

```sh
sudo useradd --system --home-dir /var/lib/cqusdr --shell /usr/sbin/nologin cqusdr
sudo cp tools/cqusdr.service /etc/systemd/system/
sudo systemctl enable --now cqusdr
sudo cat /var/lib/cqusdr/owner-key
```

`journalctl --unit cqusdr` shows what it says.

If the radio's program and the captions run beside it in containers, take [the services of your own user](#keep-it-running-by-itself) instead.

**A newer version:** see [update](#update).

## From another computer

The station answers only the computer it runs on, at `127.0.0.1:8095`, with Docker and without. On a computer without a screen, reach it through SSH. Run this on the computer in front of you, then open <http://localhost:8095> there:

```sh
ssh -L 8095:127.0.0.1:8095 USER@COMPUTER
```

For everyone else, put a proxy with https in front: [Let others in](#let-others-in).

Without Docker, `--listen ADDRESS:PORT` changes where the station answers, as for a proxy on another computer. It is `127.0.0.1:8095` if you don't say. `--listen 0.0.0.0:8095` answers your whole network, but browsers play no sound from a plain `http://` address other than `localhost` or `127.0.0.1`. With the service, add it to the line `ExecStart` in `/etc/systemd/system/cqusdr.service`, then `sudo systemctl daemon-reload` and `sudo systemctl restart cqusdr`. `tools/services.sh` takes `--listen` too. `cqusdr --help` lists all options, and `cqusdr --version` says which version it is.

## With an SDRplay

SDRplay's driver may not be passed on with other programs, so you have to install it yourself, from their site. cqusdr then talks to `soapy_connector`. `scripts/radio.sh` shows how both can run in a container; then start cqusdr with `--radio HOST:4590:4591`. `scripts/radio.sh start` begins at 7.15 MHz with 500,000 samples per second and automatic gain; the top of the script says how to choose others. It uses an image that has to be on this computer already and that you have to find yourself, for the same reason. If they are installed on this computer instead, "Find radios" finds it, as above.

## Keep it running by itself

`tools/services.sh` makes services of the server, the radio's program and the captions, as your own user and without root. They start with the computer, also when nobody logs in, and stay when you log out.

```sh
tools/services.sh show      # print them and change nothing
tools/services.sh try       # run them until the computer restarts, to see whether all is right
tools/services.sh remove    # the way back, from either
tools/services.sh install   # run them now and from now on
```

It takes this folder's `target/release/cqusdr`, its settings in `data`, and `scripts/radio.sh run` for the radio. The top of the script lists what can be said otherwise. A station with an SDRplay, captions and the programs of `tools/programs.sh`:

```sh
tools/services.sh install --data data/live --history-gb 3 --decoders data/bin \
    --radio-program "scripts/radio.sh run 3750000 500000" --speech-program "scripts/speech.sh run"
```

With `--radio settings` the server starts the radio's program itself, and there is no service for it. Anything else that you started by hand with `systemd-run` has to make way: name it with `--instead-of "OLD.service OLD.timer"`.

- **What ends is started again:** the server after 3 seconds, the others after 10. After a restart of the computer the containers have to wait for Docker, so those are tried until they run. The server doesn't wait for them, and goes on by itself when they come.
- **What hangs, too.** Twice a minute `tools/watch.py` looks whether the server answers, the radio sends and the captions answer. What fails twice in a row is started again, and nothing else. It leaves alone what has only just started, and what you have stopped. What is no better afterwards, such as a radio that is unplugged, is tried again every five minutes. A server so full that it hangs up on others is not one that hangs, and goes on. `journalctl --user --unit cqusdr-watch` says what it did.
- **Memory:** 6 GB for the server together with the programs it starts (`--memory`), 1 GB for the radio's container and 3 GB for the captions. What needs more is ended and started again. The containers keep 5 MB of what they say.
- **For a while without:** `tools/services.sh stop`, then `start`.
- **A newer version:** see [update](#update).

`tools/services-check.py` tries all of this out with a made-up radio, beside a station that runs.

## Other radios

Airspy, HackRF, LimeSDR and PlutoSDR are set up as their makers describe them. We have none of them, so tell us how it goes.

## On a recording

```sh
cqusdr --file FOLDER/80m-3750kHz-500k.cs16
```

It plays the recording over and over. The file holds interleaved I/Q as little-endian signed 16-bit numbers, without a header. Its name ends in the center and the sample rate, as in `-3750kHz-500k.cs16` or `-1090MHz-2400k.cs16`. The rate has to be a multiple of 100, from 24,000 to 20 million. Given twice, `--file` makes two radios. No recording comes with cqusdr.

## Make it yours

1. **Your key.** Whoever has it can change everything, so keep it to yourself. Sign in with it and leave the name empty. Others can get a name and pass-phrase of their own: [People](#people-who-help-you).
2. **Settings.** Signed in, open ⋯ and then "Settings": the station's name and a sentence for visitors, your call sign, your bands, who is listening. Every change counts at once, and Undo puts it back for a few seconds. "Find a setting" finds them by other words, too.
3. **Repeaters.** Under "Station", "Bookmarks for everyone" takes a CSV file from CHIRP or a repeater directory. It shows what it would add, with how far away each is if the file says where they are. Visitors don't see the distances, but adding only what is within 50 km still shows roughly where you are.
4. **The gallery.** "Always decode" in the settings has pictures and weather charts received all the time, and a band's page has what is said on a frequency recorded. Pictures are for everyone, recordings for you alone. They are in the `gallery` folder; `gallery_gb` in `config.toml` says how much room they may take, and "What is kept" in the settings how long they stay.
5. **Themes.** Enlightenment e16 themes dress the windows. Add `.etheme` files under "Look", "Themes for everyone"; they are kept in the `themes` folder. Without them the page has its plain look.
6. **The map.** In the United States, `tools/map-data.py region` adds the roads and towns around you: see [map-data.md](map-data.md). In World, "Show" and then "Add markers" puts repeaters, clubs or towers on it for everyone, one by one or [from a list](map-data.md#markers).
7. **More in the settings:** the chat, captions and nets under "Listeners", other programs on your network and how the station is reached from outside under "Connections", and how long everything is kept under "What is kept".
8. **The rest** is in `config.toml` in the data folder: the finer limits, and a token for numbers. [The finer limits](#the-finer-limits) are below. Restart after changing it by hand. The page writes its settings into the same file and leaves your comments and other lines alone, so both ways can be used.

With Docker the data folder is inside a volume. To change `config.toml` there by hand:

```sh
docker compose exec cqusdr cat /data/config.toml > config.toml
# change it, then
docker compose cp config.toml cqusdr:/data/config.toml
docker compose restart cqusdr
```

[What is on the disk](architecture.md#what-is-on-the-disk) lists every file in the data folder.

### The finer limits

These are under `[limits]` in `config.toml`. The first and the third are in the settings, too.

| Setting | Usual | What it limits |
| --- | --- | --- |
| `listeners` | 100 | Pages open at the same time. Two more places are kept for the owner |
| `listeners_per_address` | 8 | The same from one address |
| `receivers` | 4 | Receivers for each visitor |
| `owner_receivers` | 6 | Receivers for the owner |
| `receivers_total`, `receivers_per_address` | 240, 24 | All receivers together, and those from one address |
| `receiver_load`, `receiver_load_per_address` | 40, 10 | How busy receivers may keep one processor core, in percent. The first can be 1 to 90. Two people who hear exactly the same cost only once |
| `messages_per_second` | 40 | What one browser may ask. What comes faster waits, and nothing is lost |
| `playheads`, `playheads_per_address` | 8, 2 | Listeners who are back in time or play something again |
| `decoders`, `decoders_per_address` | 32, 6 | Text decoders and digital voice. Those that always run count, too |

With IPv6 a whole home network, a /64, counts as one address. With several radios, half of the places for receivers and decoders and half of the load are promised to the radios in equal parts.

A net under `[[nets]]` can also have `within_hz`, which is how far beside its frequency someone may tune and still read its captions. It is 500 if you leave it out. The other settings for nets are explained in the file.

## What stays, and for how long

Everything has a limit by size and one by time, and goes by itself when it reaches either. "What is kept" in the settings changes how long the radio itself, messages, who was heard, pictures and recordings stay, at once and without a restart, and can clear each of them. Your choices are in `kept.toml` in the data folder; until you make one, the table holds.

| | At most | For how long |
| --- | --- | --- |
| The radio itself, for going back, at 4 bytes a sample | `--history-gb`, 1.5 GB if you don't say; the whole server needs about 0.3 GB more | as long as that lasts: 25 minutes of 500 kHz in 3 GB. The settings can choose less, never more. What you take away goes back to the system at once, except up to 66 MB for each radio |
| Decoded messages and captions, for searching | 10,000 for each radio | 15 minutes, also when the radio itself doesn't reach back that far |
| Who was heard | 20,000 entries | a day |
| Chat | 50 lines, never on the disk | a day |
| Pictures and recordings in the gallery | `gallery_gb`, 1 GB, and 5000 of them | `gallery_days`, 30 days |
| What waits for your broker or SondeHub while it is away | 1000 messages for each | a day |
| What waits for the other sites | 400 stations for PSKReporter, 100 beacons for WSPRnet, 100 packets for APRS-IS | until the next report; packets 20 seconds |
| Addresses of visitors, never on the disk but for those you block or always let in | at most 20,000 in each list | while they are connected, then at most a day and about a minute; those you block or always let in, until that ends, and longer in [copies of the settings](#keep-a-copy-or-move), also those made before [an update](#update); where an owner signed in, 30 days |
| Signed in | 8 for each person, 32 with your key | a week |

The log has no addresses of visitors. If a program from the internet tries the ports for other programs, it has the beginning of that address, such as `203.0.x.x`.

`compose.yml` sets `--history-gb 1`, on the line `command`. For more, change the number there, and raise `mem_limit`, which holds the whole station and its programs, then `docker compose up --detach`.

An open page keeps messages for as long as its reader chose, at most an hour, and captions, pictures and who was heard for a day. Bookmarks, the logbook, settings and themes stay until somebody removes them.

## Keep a copy, or move

All settings and keys fit into one file:

```sh
cqusdr --backup station.tar --data data
```

The settings page does the same: “What is kept”, “Save a copy”. There you have to be signed in with the owner's key, not by name, because that key is in the file.

It has your key and your passwords in it, and whoever has it can sign in as the owner. On the command line only you can read it; what a browser saves is as private as your downloads. Keep it somewhere safe. It can be made while the server runs. The gallery is not in it: copy that folder yourself if you want to keep it. Neither is who was heard, which is gone after a day anyway.

On the new computer, before the first start:

```sh
cqusdr --restore station.tar --data data
```

If there are settings already it changes nothing, unless you add `--overwrite`; the old ones are then put into a folder `before-restore-…` beside the new. Stop the server first.

With the service, the folder is `/var/lib/cqusdr`, and both commands begin with `sudo --user cqusdr`. Let the file go through a pipe, because that user can't write into your folder:

```sh
(umask 077; sudo --user cqusdr cqusdr --backup - --data /var/lib/cqusdr > station.tar)
```

On the new computer, follow the steps for the service up to where it is started. The folder comes with the first start, so make it yourself before you restore:

```sh
sudo install --directory --owner cqusdr --group cqusdr --mode 700 /var/lib/cqusdr
sudo --user cqusdr cqusdr --restore - --data /var/lib/cqusdr < station.tar
```

With Docker:

```sh
(umask 077; docker compose exec -T cqusdr cqusdr --backup - --data /data > station.tar)

docker compose stop cqusdr
docker compose run --rm --no-deps -T cqusdr --restore - --overwrite < station.tar
docker compose start cqusdr
```

## Update

[CHANGELOG.md](../CHANGELOG.md) and the [releases](https://github.com/0xc0re/cqusdr/releases) say what is new. The station never asks anybody whether there is a newer version. “Overview” in the settings shows which one runs, of which commit, and how old it is, and so does `cqusdr --version`.

With Docker, in the folder of the repository:

```sh
git pull
CQ_BUILD=$(git rev-parse --short HEAD) docker compose up --detach --build
```

`CQ_BUILD` only tells the program its commit. If you chose `DECODERS` or `VOICE_CODEC`, give them again, or write them into the file `.env`.

Without Docker, then the line for how you run it:

```sh
git pull
cargo build --release --locked --package cq-server

sudo install target/release/cqusdr /usr/local/bin/ && sudo systemctl restart cqusdr   # the service with a user of its own
systemctl --user restart cqusdr-server                                               # tools/services.sh
```

**The settings are kept first.** When another version than the last one starts, it puts a [backup](#keep-a-copy-or-move) of the settings into `before-updates` in the data folder before it changes anything, such as `0.2.0-20261231-140509.tar`: the version the settings are from, and the day and time in UTC. The name begins with `unknown` if that version was older than 0.2.0. Your keys are in it, so only the server's user can read it, and so are the addresses blocked at the time. The last three stay; you can delete them at any time. If there is less than 100 MB of room beside it, or the folder can't be written, the server starts without one, and its log says why.

## Go back

Take the older version, build it as above, and start it. Each release has a tag:

```sh
git checkout v0.2.0      # and later, for the newest again: git checkout main
```

If it can read the settings as they are, it goes on with them, after keeping those of the newer version in `before-updates`, too. If it can't, it doesn't start and changes nothing. Its log then says which version wrote them and what to type to bring back the ones from before the update. With Docker, for example:

```sh
docker compose logs --tail 20 cqusdr
docker compose stop cqusdr
docker compose run --rm --no-deps cqusdr --restore /data/before-updates/0.2.0-20261231-140509.tar --data /data --overwrite
docker compose start cqusdr
```

With the service, stop it with `sudo systemctl stop cqusdr`, put `sudo --user cqusdr` before the command, and start it again. With `tools/services.sh` it is `tools/services.sh stop`, the command as it is, and `tools/services.sh start`.

What you changed since the update isn't in those settings. It isn't lost: it is put aside into a folder `before-restore-…`. The gallery stays as it is.

A version from before 0.2.0 can't say any of this. It stops with “mistake in” and the name of a file. Bring back the newest file in `before-updates` that begins with `unknown`, as above.

## Let others in

Browsers play live sound only over https, so put a proxy with a certificate in front, such as Caddy or nginx. Then tell cqusdr about it in the settings, under "Connections", "Address and proxy":

- **Your proxy:** where its connections come from, such as `127.0.0.1`. Open the station through the proxy once, and the page names the address and asks whether it is yours. With Docker it is usually `172.18.0.1`; `docker network inspect cqusdr_default` shows it as "Gateway". Without it, everyone seems to come from one address and shares one person's limits. Don't list anything that isn't your proxy.
- **Web address:** what people type, such as `https://radio.example.org`. Only needed if the proxy doesn't pass that name on; Caddy does. If the page opens and never connects, add it from a browser that reaches the station directly.

The proxy you come through and the address you are at can't be taken away from there, so you can't lock yourself out. In `config.toml` these are `trusted_proxies` and `origins`.

For Caddy on the same computer, this is all its `Caddyfile` needs:

```
radio.example.org {
    reverse_proxy 127.0.0.1:8095
}
```

The proxy must pass websockets on, which Caddy does by itself and nginx with `proxy_http_version 1.1` and the `Upgrade` and `Connection` headers. A proxy still has buffers of its own, which can hold seconds of sound for somebody on a slow line. cqusdr can't make them smaller, but it notices: it asks every browser a few times a second how far it is behind, right through the proxy, and sends fewer pictures until the sound is in time again. So don't let the proxy answer or drop websocket pings.

There is no need to switch compression on in the proxy. cqusdr sends the files of the page compressed by itself, and leaves out whatever depends on who asks.

On a phone the page can go on the home screen, with "Add to Home Screen" in the browser's share or ⋯ menu. It then opens without the browser's bars, under the station's name. The sound is made to go on when the screen is off, with pause, "the last 10 seconds again" and "next voice" on the lock screen, and while nobody looks at the page it is sent little more than the sound.

Before you do:

- **Mind the law.** It differs between countries what may be listened to, written down and passed on. Aircraft, APRS and sensor messages, and the words of business and police channels, are shown to the owner only.
- **Reports** to other sites are off until you switch them on; see below.
- `tools/attack.py` attacks a copy of the server on your own computer the way strangers might. `tools/soak.py` runs one for a day.

### Limits for visitors

All of this is in the settings under "Listeners": "How long visitors stay" and "Robots and countries". It is never about you and those you added. The last two are not about your own network either (addresses like 192.168.1.10).

- **How long someone listens in one go** is off until you choose a time. Visitors are told five minutes before. Afterwards they have to pause. The station recognizes nobody: whoever comes from the address that someone just left goes on with that one's time, so people who share an address can get in each other's way. Two pages open at once have a time each, or a family would share one; whoever takes turns between two of them can stay longer.
- **Pages nobody touches** can be let go after a while. The page asks first, and one click brings it back.
- **Programs** that never load the page, or don't behave like it, are turned away unless you switch that off. A cookie shows that a browser has loaded the page. It is the same for everyone that day, so it says nothing about who they are. A program that takes the trouble to load the page like a browser does gets in.
- **Countries** need a list of addresses, which you make yourself: `tools/countries.py countries.bin` fetches what the five regional registries publish and packs it. If one of the files breaks off on the way it says so and keeps the list you had. Then choose the file under "Robots and countries". The registries say where an address was registered. That is a good guess at best, and a VPN gets around it. Without a list everyone comes in. If you save a rule that would keep out the network you are in, that network is put among those always let in.

This needs your proxy to be listed, as above. Without it everyone seems to come from one address in your own network: they share one pause, and programs and countries are not kept out.

## People who help you

Under ⋯, "Settings", "Listeners", "Owners and helpers" you can let others sign in with a name and a pass-phrase of their own:

| | Visitor | Helper | Owner |
| --- | --- | --- | --- |
| Listen, chat, ask for another band | yes | yes | yes |
| Change the band without asking | | yes *, unless a radio is on a band of yours alone | yes |
| Take lines out of the chat, change everyone's bookmarks | | yes * | yes |
| End connections and block them | | yes *, seeing only the beginning of an address | yes |
| Private captions, recordings, aircraft and positions | | | yes |
| Radios, station, passwords, people, limits, themes, markers on the map | | | yes |

\* A helper has these four rights at first: the band, the chat, the bookmarks, and ending and blocking connections. Click a helper's name to switch any of them off. That counts at once, also in pages that are open, and signs nobody out. `people.json` keeps only what is missing, as `"without": ["band", "chat", "bookmarks", "listeners"]`. **If you go back to an older version, every helper has all four rights again**, because it doesn't know that list, and drops it when you next change somebody there. Remove a helper first if that matters.

"What helpers did" on the same page lists when a helper used one of these rights, who it was and what they did, for 30 days at most. What somebody repeats within 5 minutes is one entry with how often. There is room for 1,000 entries, 600 of them for ended connections, blocks and removed messages. When it is full, entries of whoever has the most are put together, so nobody can push out what others did. It has the beginning of an address and no chat texts. It is in `deeds.json` in the data folder, and in backups.

Changing someone's pass-phrase, making them an owner or a helper, or removing them signs them out at once. If you remove an owner who knew the address of the live sound, press "New address" there too. Pass-phrases are kept as Argon2id hashes in `people.json`.

If a key is lost, or someone else has it, make a new one. This also works while the server runs, within half a minute:

```sh
cqusdr --new-owner-key --data DIR            # signs everyone out
cqusdr --new-person-key "Ann" --data DIR     # only Ann
```

With Docker that is `docker compose exec cqusdr cqusdr --new-owner-key --data /data`. The first command also names the other owners there are, in case one of them should not be.

## Other programs on your network

Three links to other programs are off until you switch them on in the settings, under "Connections", "WSJT-X, loggers and other programs". That page shows where each one is and how many programs use it. They start and stop at once. In `config.toml` they are under `[links]`.

**The first two have no passwords.** That is how these protocols are. With "For this computer" only programs on the same computer can use them. If a program runs on another computer at home, choose "For my whole network"; then everyone on that network can use it. For just one of several networks, write this computer's address there into `config.toml`, such as `192.168.1.10:4532`, and restart. Never open these ports in your router. cqusdr turns addresses from the internet away as well.

With Docker, "this computer" is the inside of the container. Choose "For my whole network" there, and publish the port in `compose.yml` as `"127.0.0.1:4532:4532"`, or for your whole network as `"192.168.1.10:4532:4532"`. cqusdr can't always see through Docker where a program connects from, so there the port you publish is what decides who gets in.

### Tune a receiver from another program

"Tune a receiver" is at port 4532 unless you choose another. It is for WSJT-X, fldigi, loggers and everything else that knows Hamlib. Signed in, open the controls of a receiver and press "Control". Then choose "Hamlib NET rigctl" as the radio in the other program, with that address.

- It reads and sets that one receiver's frequency, mode and filter. The page shows it at once, and tuning by hand goes on working.
- It can't change the band: a frequency off the band is refused. In WSJT-X, stay on bands your radio is on. This is also so with several radios: the receiver stays with its own, even while you look at another band.
- There is nothing to transmit with, so "Split operation" has to be "None" or "Fake It".
- After you close the page the program can still tune. After a restart of the server, open the page or press "Control" again.

### The raw signal

This is at port 1235 unless you choose another. It looks like an RTL-SDR stick on the network, for programs that know `rtl_tcp`, such as GQRX, SDR++ and rtl_433.

- They tune within what the radio hears now. Anywhere else there is silence. They can't move the radio or set its gain; the level finds itself.
- With several radios on, a program hears the one that has the frequency it tunes to. If two have it, it stays with the one it had.
- Samples are unsigned 8-bit I/Q, as from a stick. They can have the usual rates from 240 thousand to 3.2 million samples per second. Where that is more than the radio hears at once, the rest is empty.
- Up to four programs, and each may need up to 6.4 MB per second. One that is too slow loses signal; nobody else does.

### Live sound

This gives the sound of the receiver chosen with "Control" as a WAV file without an end, for players such as VLC, mpv and ffplay. To bring it into a program that listens to a sound card, let the player play into a virtual one.

- The address is in the settings under "Connections", "WSJT-X, loggers and other programs". It has a token in it, so it works from anywhere, and whoever has it can listen. "New address" makes the old one useless.
- It is the plain signal, one channel of 16-bit PCM at 48,000 samples a second, without Clarity and Quiet. The level moves slowly.
- Up to four programs at once. Digital voice and digital broadcasts are silent here.
- The same address with `ws://` or `wss://` sends it over a websocket.

## Listen from elsewhere

Signed in as the owner, you can hear a voice from other people's antennas as well as from yours, and so can visitors [if you let them](#listen-from-elsewhere). These are OpenWebRX+ and KiwiSDR receivers: some that you wrote on a list, or any that you pick on the map.

**You are a guest there.** You take a place on somebody else's receiver for as long as you listen, and an OpenWebRX can't change its band by itself meanwhile. If its page has rules, follow them, and turn it off when you are done. They see your station's address on the internet and what you tune to.

1. Under ⋯, "Settings", "Connections", "Listen from elsewhere", add the receiver with the address you open it with in a browser, and say whether it is an OpenWebRX or a KiwiSDR. Only addresses on the public internet work, and none that go through KiwiSDR's own relay. For `https://` the package `ca-certificates` has to be installed (`sudo apt install ca-certificates`), which it nearly always is; the Docker images have it.
2. Open a receiver on USB, LSB, AM or SAM, and "All controls". Beside "Elsewhere" choose one:
   - **Beside:** yours in the left ear, the other in the right. It needs a line good enough for two channels; until it has shown that, you hear one.
   - **Best:** whichever is clearest at the moment.
   - **Blend:** all that are clear enough, made into one. Two that are equally good give up to 3 dB; if one is much better, choose Best.

**Or pick one on the map.** In World, under “Show”, press “Receivers”. Each ring is a receiver that can hear your band, by the lists of [Receiverbook](https://www.receiverbook.de/map) and [linkfanel.net](http://rx.linkfanel.net/). A number says how many share a ring; press it to go nearer until they part. Press a ring, and the card says what is known of the receiver. “With ours” hears it by the way you used last, at first Best, and “Instead of ours” only that one. “Keep” puts it on your list.

- Only opening that layer, “Try again” and “Get 40 m” ask the two sites for their lists, each at most once in 15 minutes. They see your station's address. No receiver is asked before you press its button.
- How many places are free is what the list said, with its age. An OpenWebRX can be on another band when you get there.
- Pick another, and you go on hearing the first until the new one plays. A place from your list is never replaced.
- One that you picked doesn't come back by itself after its connection broke. Press “Try again” on its card after two minutes.
- Where a ring stands is what the receiver's owner wrote. “About here” says how far that is rounded.

- “Only those on 40 m now”, below “Receivers”, leaves out those that may be on another band. A KiwiSDR always hears all of its range. An OpenWebRX is on one of its bands at a time, and nobody says on which, so it is only shown if this station was there within the last hour, or knows that all of its bands have the frequency.

**For visitors.** Nobody but you can do any of this until you switch on “Visitors may listen from elsewhere”, on the same page of the settings. Then visitors can pick receivers on the map and use those places on your list that say “Shared”. One that says “Only you” they never see, not even on the map. What you “Keep” from the map is shared at once, since it is public already. Visitors can read the address of every place that is shared, as their page gets it from the station.

- All visitors together have 3 of the 4 connections, and one is always left for you. Each visitor has one receiver from elsewhere at a time, and one place for it.
- After 15 minutes they are asked whether they are still there, and after 60 it ends. Each can begin 20 connections an hour, and all together 60.
- All of it is at your station's address. If somebody there complains or blocks it, that is about you, so use “Never use” or switch it off.

**Never use.** If somebody asks you to leave their receiver alone, write its address there, on the same page of the settings. It counts for all names below it and, if you write the IP address, for every name that leads to it. It also counts for the two sites with the lists for the map: write `receiverbook.de` or `linkfanel.net` there, and that one is never asked again. Whoever is heard from there at the moment is left at once.

It syncs by itself once both receivers hear the same speech, mostly within 10 seconds. Below each place it says how: “Synced: 1,240 ms behind ours, tuned 14 Hz off”, or what it waits for. All of it is then 1 to 5 seconds late, because the others are.

- The first time it begins with up to three places that can hear your frequency, those that were on this band lately first. After that it begins with the ones you had last. If one is on another band, busy or refuses, it tries the next by itself, up to 8 for one press; so does “The next best one” under “Add another place”. A place you choose by name stays, and says why. “Add another place” has the same order, and at its end, under “Not on this band”, those that can't hear it.
- For that, cqusdr reads the list of bands that each receiver on your list offers to anybody, `/status.json`. It does so when you open “All controls” or choose there, at most once a day for each, or after an hour if it got no answer. They see your station's address then, but not what you tune to. Which band is on right now that list doesn't say, so a place can still turn out to be on another one.
- One receiver can be heard from up to three places, and a place by one receiver of the station at a time. The whole station has four such connections at most.
- After an hour it asks whether you are still there, and ends if nobody answers. It also ends after a minute with the sound off or the receiver muted.
- Best and Blend can't tell somebody who talks over the voice at one place from a clearer voice. Press one place to hear only that one.
- Once left, a receiver has a reconnect hold-off of two minutes, and the page counts it down. If it has no free slot or hangs up, it is three minutes, 12 hours after HTTP 403 or 404 or if it wants a password, and a day if its daily limit for your address is used up. Many receivers ban whoever comes back too soon.
- If it goes to another band, the page says so and leaves. cqusdr never moves its radio.
- Replay, Grab, Record and going back in time are only for your own sound.
- With `--file` it isn't offered.

The list is in `elsewhere.toml` in the data folder, its KiwiSDRs and `https://` places in `elsewhere-more.toml`, which older versions can't read, what visitors may do in `elsewhere-visitors.toml`, and the addresses never to use in `elsewhere-never.toml`.

**If a KiwiSDR gives no sound,** start cqusdr with `--debug` and try once more. The log then has a line for each kind of message the KiwiSDR sent before its first sound, by name only.

## Tell others what you hear

Everything here is off until you switch it on under ⋯, "Settings", "Connections". Only what bands with "Always decode" hear live from a real antenna is told, and for the HamDV map what you hear yourself. A recording never is, nor what people say, nor what your visitors do.

| Site | What it gets | What goes public about you |
| --- | --- | --- |
| PSKReporter | Stations heard in FT8 and its relatives | Your call sign and grid square |
| WSPRnet | WSPR beacons | Your call sign and grid square |
| APRS-IS | APRS packets as they were sent, with the places and words of other amateurs | Your call sign with `-10` behind it |
| SondeHub | Where weather balloons are and what they measure | Your call sign, and the middle of a grid square of six characters |
| [HamDV map](https://hamdv.rfcake.com) | Whom you hear on NORA V1, NORA V2 and Mondrian, and how strongly | Your call sign, your grid square, and the frequency and mode you listen to, while you do |
| Your own MQTT broker | The kinds of messages you allow, one by one | Nothing, if the broker is yours |

- **APRS-IS.** cqusdr only listens: nothing goes from the internet to the air. Packets marked NOGATE or RFONLY, and those that came from the internet before, stay here. The passcode is worked out from your call sign unless you type your own. Some areas have enough gateways that only listen, so ask the amateurs near you.
- **SondeHub** lets only programs in that it knows, and it doesn't know cqusdr yet. Ask its makers first; [their notes](https://github.com/projecthorus/sondehub-infra/wiki) say how. Then give a band around 400 to 406 MHz the frequency of your nearest launch site on the band's page, under "Weather balloons". The reports go over plain http.
- **HamDV map.** It is run by the author of NORA and Mondrian. You are on it only while you are signed in as the owner and a receiver of yours is on one of these modes, live, on a band that visitors may hear too. With several receivers it is the one that heard something. A signal is told of once its call sign was read. It doesn't show FreeDV and RADE from here.
- **MQTT.** Messages are JSON and are called `cqusdr/KIND/DECODER`, such as `cqusdr/ham_contact/ft8`. The connection is not encrypted, so the password and everything else can be read on the way: use a broker on your own network. What was decoded while the broker was away is sent when it is back, up to 1000 messages.

Your settings are in `station.toml` in the data folder, and the passcode and password in `station-secrets.toml`, which only the server's own user can read.

## Watch over it

The settings open on an overview. If all is well it says so in one sentence, with a few numbers below. If something needs you, ⋯ has a small dot, and the overview has a sentence and a button for each: a radio that has sent nothing for half a minute, a decoder that is switched on without its program or whose program fails every time, captions that don't answer, a site that has refused your reports for a day, a gallery that is nearly full, a disk with less than 2 GB left (or a tenth, if it is a small one), radio that was left out again and again because the computer was too busy, and a proxy that isn't listed. Only you see any of this.

`/healthz` says whether the radio works. Strangers read only "not working" there; the reason is in the settings and in the server's log. If the part that works on a radio's signal crashes, it starts again by itself, after a second at first and up to a minute later if it goes on; `crashes` counts that. Please tell us when it happens, with the lines from the log. For numbers, put a token of at least 16 characters into `config.toml` and restart:

```toml
metrics_token = "SOMETHING-LONG-THAT-NOBODY-GUESSES"
```

Then `/metrics` has them for Prometheus and `/metrics.json` as JSON: listeners, receivers, decoders and what they found, samples left out, and memory. Whether a radio works, how busy it is, what it left out and what was decoded on it are given for each radio, by its id in the settings. Without a token in `config.toml` there is no such page.

```yaml
scrape_configs:
  - job_name: cqusdr
    authorization: { credentials: "SOMETHING-LONG-THAT-NOBODY-GUESSES" }
    static_configs: [{ targets: ["localhost:8095"] }]
```

Whoever can read `config.toml` can read the token, so run `chmod 600 config.toml`. Once the settings page has changed something in it, it is that way already.

## When something doesn't work

`cqusdr --check` looks at everything the station needs and says one line for each: the data folder and the room on its disk, the settings, the address, each radio in use, the programs for the modes, the captions if they are set up, and the proxy if others can reach the station. Give it the options that the server runs with, above all `--data`, `--listen` and `--radio`. As the owner you get the same lines on the page: "Settings", "Overview", "Check this station".

```
ok       Settings: All of them can be read, and 1 radio is in use.
wrong    Radio RTL-SDR: 2,160,312 samples a second came where 2,400,000 are set (-9.99 %), …
missing  Program rtl_433: It isn't in the PATH, so these can't be read: …
```

- `ok`: it is as it should be.
- `missing`: it isn't there. That may be as you want it, such as a program for a mode you don't use.
- `wrong`: it is set up and can't work like this. The line ends with what to do.
- `skipped`: it wasn't looked at, and the line says why.

The exit status is 1 if a line is `wrong`, 0 if none is, and 2 if an option makes no sense. It changes no settings. To see whether the folder can be written, it writes a file there for a moment.

**A radio is only measured while the server doesn't have it.** Otherwise its line has what `/healthz` says, and is `wrong` if the server has trouble with it. To measure it, stop the server. The check then sets the radio to its first band and counts for five seconds. More than 2 % off the sample rate that is set is wrong, and so are more than 0.1 % of the samples at full scale, or none at all. If another program than cqusdr uses the same radio, stop that first: the check would take the radio to another band.

- **With Docker,** while the station runs, and then with the stick measured:

  ```sh
  docker compose exec cqusdr cqusdr --data /data --check
  docker compose stop cqusdr
  docker compose run --rm cqusdr --radio rtl_tcp:stick:1234 --check
  docker compose up --detach
  ```

- **As a service,** as the user the folder belongs to, or it can't read the settings:

  ```sh
  sudo systemctl stop cqusdr
  sudo --user cqusdr --group plugdev cqusdr --data /var/lib/cqusdr --check
  sudo systemctl start cqusdr
  ```

It looks for programs in the `PATH` of whoever starts it. The server's may be another one, as with `tools/services.sh --decoders`; the page has the server's.

Docker calls the station "healthy" as long as the server answers, also when no radio works. Whether the radio works is in `/healthz`, for a monitor, and in the overview.

## More modes

Modes whose program is missing are shown as "Not on this station". The image has nearly all of them; [decoders.md](decoders.md) says which, and how to use them without running the station itself in Docker.

DMR, D-Star, Fusion, NXDN and P25 need a voice codec that patents may cover where you are, so it is only built when you ask for it: `VOICE_CODEC=yes docker compose up --detach --build`.

Pictures from weather satellites need SatDump: `tools/satellites.sh FOLDER` downloads it and puts it in a closed box. Meteor passes a few times a day on 137.9 MHz and is heard with a simple antenna under open sky. Elektro stands over Africa and Asia on 1691 MHz and needs a dish; it can't be seen from the Americas.

## Captions

Captions are written by [whisper.cpp](https://github.com/ggml-org/whisper.cpp)'s server on the same computer. Nothing that is said leaves it. If the station itself runs with `docker compose`, go to [the end of this chapter](#captions-with-docker-compose). You need Docker for these steps. `scripts/speech.sh` downloads nothing by itself, so get the two parts first, in the folder of this repository:

1. The program. This is the version it was tried with:

   ```sh
   docker pull ghcr.io/ggml-org/whisper.cpp@sha256:c45c0fc61b198c0e9d360ddeffa3c6964c6713dce55ea79bdf07e29f148a9e7e
   ```

2. The model, 190 MB, from [whisper.cpp's own page](https://huggingface.co/ggerganov/whisper.cpp). It understands English.

   ```sh
   mkdir -p data/models
   curl --location --fail --output data/models/ggml-small.en-q5_1.bin \
       https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en-q5_1.bin
   echo "bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30  data/models/ggml-small.en-q5_1.bin" | sha256sum --check
   ```

   The last line has to say "OK".

3. `scripts/speech.sh start`. It answers at `127.0.0.1:8178`, for this computer only, and its container has no way out to the internet. It may use 3 GB of memory and four processor cores.
4. In the settings, under "Listeners", "Captions and nets", switch "Write captions" on.

`scripts/speech.sh stop` ends it. It doesn't start with the computer by itself; [the services](#keep-it-running-by-itself) see to that.

- **Another model:** `CQ_SPEECH_MODELS` is the folder and `CQ_SPEECH_MODEL` the file name, as in `CQ_SPEECH_MODEL=ggml-base.en.bin scripts/speech.sh start`. The script asks for English.
- **With an NVIDIA graphics card** that Docker may use, get the other version as well: `docker pull ghcr.io/ggml-org/whisper.cpp@sha256:49cca87204813de4fca8476163c1bbe60ee04a7cda0ef6b33c6ae73841e4c40f`. The script then takes that one and leaves the processor alone. `CQ_SPEECH_CPU=1` keeps it off the card.

### Captions with Docker Compose

`compose.yml` has whisper.cpp as a part of its own, which only starts when you ask for it. Get the model as in step 2 above, then:

```sh
docker compose --profile captions up --detach
```

The first time this downloads the program, about 500 MB. There is nothing to switch on: captions are there within half a minute. The line `COMPOSE_PROFILES=captions` in a file `.env` beside `compose.yml` saves you from typing the profile each time. To end them, `docker compose --profile captions stop speech`. `CQ_SPEECH_MODELS` and `CQ_SPEECH_MODEL` work here, too. This uses the processor and no graphics card.

Its container has no port on your computer and no way out to the internet. Only the station's container reaches it.

### Where sound may go

Some of what is said on the air is private. So cqusdr sends sound only to its own computer, and the settings can name no other place. Whoever starts the server can name one with `--speech HOST:PORT`, as `compose.yml` does. It then counts instead of the one in the settings. All addresses of that name have to be of this computer or of a private network, such as 192.168.1.5. That is looked at again for every piece of sound; if one of them is elsewhere, nothing is sent and the log says so. The way there is not encrypted, so name only a computer of your own on a network of your own.
