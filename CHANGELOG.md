# Changes

The version is in `Cargo.toml`, in one place for all crates; `cqusdr --version` says it. Settings of older versions load unchanged.

## 0.1.0

The first release. What it does is in the [README](README.md), and what is proven in [docs/parity.md](docs/parity.md).

Since the first people used it:

- Captions work with Docker Compose: `docker compose --profile captions up --detach`, once [the model is there](docs/install.md#captions-with-docker-compose). For that, `--speech HOST:PORT` names a speech server on a private network. The settings still can't send sound to another computer.
- When the owner keeps less of the radio for going back in time, the memory goes back to the system at once. Before, it was only used again.
- **Security:** behind a proxy that adds to `X-Forwarded-For`, as nginx usually does, a visitor could pass for the proxy itself, so that blocks, the rules for countries and the limits for each address did not hold. Whoever has such a proxy should take this version.
- “Save a copy” under “What is kept” in the settings saves all settings and keys in one file, the same as `--backup` makes. It is only for whoever signs in with the owner's key, because that key is in it.
- The overview in the settings says which version runs, and what is new in it.
- FT8, WSPR and the like are still read when the radio has been on one band for days. The time of the signal went by the radio's own clock, which with an RTL-SDR stick can be seconds off after a day. It stays within about 0.3 seconds now. For that a quarter of a second of sound is left out or silent now and then: every few hours with a usual stick, and every few days or less with a good radio.
- A receiver on the whole screen has “Remove” at the top. On a phone that was only to be found among its controls, below the strip.
- What a receiver on the whole screen says or opens is no longer hidden behind it: messages, Undo and "Go to" lie above it, and Bookmarks and the Logbook lead back to the band first.
- Your own bookmarks have a button to rename them. Renaming never opens the bookmark any more, which could move the radio to another band for everyone.
- A locked receiver can be unlocked where the page says that it is locked, with every theme.
- A chat message that the station refuses is back in the field, and never over what was written since.
- The search says how far back the station can reach, instead of always 10 minutes.
- Pictures and recordings stay on the disk when their description can't be read. Before, going back to an older version could delete them, and versions before this one still do: copy the `gallery` folder first.
- A backup is looked at in full before it is brought back, so one that is damaged can't leave a station that doesn't start. If the power fails in the middle, cqusdr says so at the next start and where the old settings are, and doesn't begin as a new station.
- The container for captions has no way out to the internet. It gets a Docker network of its own, `cqusdr-speech`, at its next start.
- With `tools/cqusdr.service`, one decoder that runs out of memory no longer stops the station.
- Helpers see only roughly how far away repeaters are, and visitors no longer see where a decoder runs that only the owner can open.
- Programs that decode signals reach no devices any more, such as a radio on USB. For those made with `tools/programs.sh` that was always so. The log warns when the data folder is where such programs can read it.
- Morse, all at once reads two stations only 100 Hz apart, also when one is much weaker, which took 200 Hz before. Voices and data hardly make it print letters any more.
- APRS and packet also read IL2P, the newer way to send packets, in which wrong bits can be put right. There is nothing to choose. In noise that lets one in seven of the old ones through, two in three of the new ones are read.
- `tools/services.sh` keeps a station running by itself: the server, the radio's program and the captions start with the computer and again when they end, and what hangs is noticed within two minutes. It needs no root, and one line takes it all away: [keep it running by itself](docs/install.md#keep-it-running-by-itself).
- The overview tells the owner, too, when a decoder's program is there but fails every time, as when Docker or its image is gone, and when the disk is nearly full.
- A decoder program that writes without end into its folder is stopped at 64 MB, those for satellite pictures at 512 MB, and the folder goes. Whoever made the commands with `tools/programs.sh` should make them again: then the boxes know the limit as well.
- `tools/countries.py` no longer makes a list of half the world when a download breaks off, and isn't stopped by nonsense in a file.
- Everything the station keeps has a limit by size and one by time, and goes by itself: [what stays, and for how long](docs/install.md#what-stays-and-for-how-long). New is that pictures and recordings go after 30 days; `gallery_days` in `config.toml` changes that. Going back in time takes only the memory it was given, where it took up to a third more.
- RADE, the voice of FreeDV 3, has its full sound up to 8 kHz instead of 4, and no longer speaks nonsense for two seconds after somebody stops talking.
- DAB starts every time. It could settle one carrier beside the right one and stay silent for good, most often when there was noise before the signal. Now it tries the next one, also after a long fade. Programs in mono have sound, too. When the computer is too busy to keep up, DAB and DRM leave out whole frames and go on sooner.
- Broadcast FM is in stereo. A weak station goes over to mono little by little, so it never hisses more than before. The second channel is sent only while the sides differ and the line carries it with ease; phones on mobile data stay in mono. "Stereo" among all the controls of a receiver switches it. Files made with Record have both channels. Outside the Americas the treble of FM is now cut as stations there raise it, by the band plan chosen in the settings.
- The owner chooses in the settings how long the station keeps the radio itself, messages, who was heard, pictures and recordings, and can clear each. Messages stay for 15 minutes at first, no longer for as long as the radio reaches back. Pages that still show cleared messages load again.
- SSTV pictures are drawn for whoever tunes in midway, too, from the next line on. Before, a picture was only drawn if its very start was heard.
- SAM holds on to weak stations and through fades, where it used to go back to plain AM.
- Packet on shortwave is listened for where it is sent, at 10.1493 MHz. The dial in the list was 1.7 kHz too high, outside the band. 14.1033 MHz is new in the list.
- JT65 no longer shows call signs that nobody sent, as far as they are told by an impossibly weak signal.
- The waterfall has the room. On a computer it takes about three quarters of the screen instead of half: all bands are behind one button, four actions are left at the bottom (Find, Activity, Bookmarks, Chat), captions are one line until they are pressed, and the zoom buttons show only while zoomed in.
- A receiver opens with its picture, the volume and what is done most, and "All controls" shows the rest. The line in its title makes it a small bar with frequency, mode and mute, and the window there opens it up again. Themes frame a receiver only while it is open.
- The front door has one button, “Start listening”. It turns the sound on and opens what is on the band. Whoever comes by a shared link finds that above it.
- Any receiver can have the whole screen: its picture, and under the thumb a strip to tune with and small steps beside it. After a few seconds only the frequency stays. Sideways changes the picture, up shows the controls, down leads back.
- A button on the picture shows all six looks, moving, and all colors.
- On a phone the time is a thin line that opens when a finger comes near.
- All settings are in one window over the waterfall, for everyone: what is yours on this device, and for the owner the station's. On a phone it is a list and then one page. Every change counts at once, with Undo for a few seconds; what nobody could bring back, such as a password that is replaced, waits those seconds first. "Find a setting" finds them by other words, too. The menu is short again, and Captions is a button in the bar.
- What each band always decodes is on one page, with its modes to tap. How long everything is kept is on another, and can be cleared there.
- Two devices that change something at the same time both get their way. Where it was the very same thing, the later one counts and says so.
- The settings are only fetched when somebody opens the menu, so the page starts with a sixth less. What is said stays readable beside them, on phones above the page for the look. Finding a setting understands whole wishes such as “turn off the chat”, and Ctrl+Z is Undo while that is offered.
- The settings also have the chat, captions, nets, links to other programs, and the proxy the station is reached through. They are written into `config.toml`, which keeps its comments. If a proxy isn't listed, the page names its address and lists it with one press.
- A frequency can be typed in kHz or MHz wherever the settings ask for one, with or without the unit. Where it could be either, the page asks. Bookmarks are found by both, and a net's page says if none of your bands has its frequency.
- Undo of a change to a band no longer leaves behind the names of its parts, such as Voice and Data. Bands without any get them when the server starts, and when their edges move.
- The settings never cover the Captions button or what is said, also in low windows and with several lines of captions, on phones above the page for the look. With a finger the page says tap, not click.
- The tags of receivers that are close together no longer lie on each other.
- A notification can tell you when your call sign is heard, and voices can be about as loud as each other.
- With programs from an image, FT8, WSPR and JS8 use one box that is kept ready instead of a new one every few seconds.
- At most three messages of a decoder stand at one place on the waterfall, so that aircraft don't cover the signals.
- On a phone the waterfall is the screen. One receiver, or one window, lies in a tray at the bottom that follows the thumb; swiping goes to the next receiver. Held sideways the tray is a column at the right. Whatever a finger presses is big enough for it, on tablets, too.
- It starts without a radio. The page then leads the owner to the settings, and a radio that is plugged in later plays without a restart. `cqusdr` without options does what the settings say.
- If the part that works on a radio's signal crashes, it starts again by itself. Its listeners stay, and other radios don't notice. `/healthz` and `/metrics` count it.
- The owner can let others sign in by name, as helpers or as owners, and make new keys from the command line.
- Rules for visitors: how long they listen in one go, pages nobody touches, countries, and programs that never load the page. Only the last is on from the start.
- The settings open on an overview: whether all is well, in one sentence, and otherwise what needs the owner, each with a button that leads there. A small dot on ⋯ says so without looking, to the owner alone.
- Settings changed on two devices are put together. Only where both changed the same does the page ask which counts.
- "Always decode" shows which programs are missing and how to add them, and what each decoder has heard.
- The station's name and a sentence for visitors are on the Station page, and count at once. The name in `config.toml` is used until then.
- `--backup` and `--restore` keep all settings and keys in one file, or move them.
- Two servers can no longer use the same data folder at once.
- Lost sound no longer makes the player stop and wait, and there is no click where it goes on.
- Signals say what they are: a small mark for voice, Morse, data and broadcasts on the signal line, with a word or a name for the strongest. Hum gets none. "Words on the waterfall" switches them off.
- With the keyboard on the waterfall, Page Up and Page Down go from signal to signal and say each aloud, Enter opens it and P plays it while held.
- Dragging and zooming keep up with the hand on big screens. Every jump is a short glide, so you see where you go. Quiet parts stay equally dark at every zoom. A new window grows out of its line.
- What you listen to is no longer covered by its color: a line, a bracket on the scale and a slightly darker band around it show where it is. A thin line under each window's title shows how strong the signal is.
- The station remembers for a day who it heard, on every band and across restarts: call sign, time, band, frequency, strength and place, from FT8, WSPR and the like, and never what was said or written. World opens with them, Activity goes on with them, and `GET /api/heard` gives them to everyone. They are in the `heard` folder, for the server alone. The owner can have them forgotten, or switch it off, under "What is kept".
- World plays the last day in 30 seconds: night sweeps round the globe, and everybody who was heard lights up at their hour. Drag along the line to go by hand, click a dot to stop there; Space pauses and Escape ends it.
- The globe has a real night with the lights of towns, a dusk, and air that glows where the sun shines. The graphics card draws it if there is one. Receivers line up at its left and go back when World is closed, pointing at a dot says who it is, and "Globe" also turns home.
- Tuning by hand on the waterfall goes to round numbers, where people are: 3.848 and not 3.8483. Zoomed in, the places between can be reached, too.
- The magnifier in a receiver's window zooms the waterfall in on its signal, and pressed again it goes back to what was in view before.
- A new name or sentence for visitors no longer holds up reception reports.
- The map can show grid squares, finer the closer you look, with a tint where somebody was heard today, and markers: repeaters, clubs, towers and other people's receivers that the owner adds or reads from a file.
- In a theme that has its own close button, windows no longer show a second one.
- On the globe, the line to a station from a signal outside the zoomed view starts at the waterfall's edge.
- Decoded messages leave Activity after 15 minutes, or 5, 30 or 60 if you like. The same message again is counted, not listed twice. Several modes can be shown at once, and only CQ, messages with a call sign, or strong signals. The words are the ones that were sent, without explanations.
- A window that reads opens with the last lines already decoded there.
- Phones are made to keep playing with the screen off, with controls on the lock screen, and the page can be put on the home screen. A page nobody looks at is sent about half as much, and a first visit loads less than half as much as before.
- Copy link, among all the controls of a receiver and on a grabbed piece, makes a link that opens on the same signal, as in `/#3860-lsb`. While you listen back it leads to that very moment, for as long as the station keeps it. Whoever opens it hears it after one click, and a link alone never moves the band. The address of the page follows the receiver, so it can be copied from there, too.
- Two servers that start on one computer at the same moment can no longer give their radios' programs the same port.
- Moving the globe or the map while it still zooms moves it there. Until now it slid back to where the zoom had begun.
- A receiver that is closed is seen going back to its signal on slow devices, too.
- Programs that follow a receiver always get its last frequency. On a slow line an older one could arrive last and stay.
