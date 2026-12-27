# Why it is as it is

What was decided, and what it rests on. How it is built is in [architecture.md](architecture.md).

## The page

- **One band at a time,** with the waterfall filling the screen and small windows on top. People complain less about too many controls than about everyday ones that are buried, windows that cover the signal, and not knowing which receiver is which.
- **What is used most is in sight,** everything else one press away or automatic. Listeners get no gain and no settings of the transform. The gain of the radio is the same for everyone, so it belongs to the owner.
- **No knobs.** Levels are wide bars that work the same with a mouse, a finger or the keyboard.
- **A listener never has to know about radios.** They see bands. If a band is on somewhere, they go there.
- **A phone has a layout of its own,** not a smaller one of the same.

## The sound

- **Nothing makes speech up.** Programs that generate speech anew can produce [words that sound right and are wrong](https://arxiv.org/abs/2509.19495).
- **Noise is lowered gently and never all of it.** Usual noise reduction [rarely makes speech easier to understand](https://doi.org/10.1121/1.2766778), but listening [takes less effort](https://doi.org/10.1044/1092-4388(2009/08-0111)). The sound as it was received is always one choice.
- **Voices are spread from left to right.** With two or three people talking at once that is worth [about 6 to 7 dB](https://doi.org/10.1121/1.1639908), with headphones, and costs the server nothing.
- **Decoders get the clean signal,** never the one that is treated for listening.
- **The order for a voice** is: filter, whistles, noise, loudness, tone, and a limit at the end.

## Going back in time

The radio itself is kept, not the sound of each receiver. So people can go back to signals nobody listened to. A sample takes 4 bytes: 10 minutes are 1.2 GB at 500 thousand samples a second and 14 GB at 6 million. Narrow bands therefore reach back much further than wide ones.

The memory comes in lumps of 33 MB. The usual allocator keeps what is freed for itself, and only what is larger than 32 MB surely goes back to the system. So a history that becomes shorter can keep up to two lumps more than it needs, and one after a while.

## The time of the signal

Time is counted in samples, and no radio takes exactly as many a second as it says. Once the count is a quarter of a second off, that much signal is left out, or silence is put in, where the samples come from the radio's program (`crates/radio/src/clock.rs`). The count itself goes on without a jump. A jump would start every decoder afresh, and with it a picture half drawn, a recording and the FT8 of the last 15 seconds.

Samples can come late but not early, so a delay is told from a drift by the promptest ones: only what each of the last five minutes agrees on is corrected. That happens in the last two seconds of every other minute, when WSPR, FT8 and FT4 are silent. If more than half a second is missing, the radio's program lost it, and it becomes a gap as after an outage. If the computer's clock was set back by more than three seconds, or forward by more than a minute, a new epoch begins, as with a change of band. Recordings that are played are left alone.

## Captions

Everything that listens to people runs on the station's own computer. Neither sound nor words go to a service.

In a container, "its own computer" is only the inside of that container. So the command line, and nothing else, can name another speech server. The page can't, or whoever gets hold of the owner's session could have private talk sent to themselves. A name may mean another address a minute later, so each connection looks it up, refuses if any of its addresses is not private, and goes to the very address it looked at. Addresses that providers and VPNs share, 100.64.0.0/10, don't count as private.

Captions prefer silence to guessing. This is why. One clip of clear speech with added noise was given to Whisper three times at each level:

| Noise below the voice | The model `small.en` | The smaller `base.en` |
| --- | --- | --- |
| 20 dB | Every word right | A wrong word in two of three |
| 10 dB | One of three nearly right, two fluent and wrong | All wrong |
| 5 dB | Useless, and sometimes invented | Useless |
| Only noise | "Blank", all three times | Heard music and a motorcycle |

Between 5 and 10 dB is the dangerous part, because what is wrong still reads like English. Real radio does worse than this: the clip was a famous speech. The better model ran 3.4 times as fast as speech on four threads, and one conversation took about 1.2 processor cores.

## Who may see what

- **Hearing is not the same as reading or searching.** Some talk on the air is deeply personal. Visitors can listen to it, but words are written down for them only on nets, broadcasts and weather radio, and live for amateurs and CB. Only the first three can be searched by visitors. The owner can keep the words of amateurs and CB, too.
- **Business, police and all other talk** is written down for the owner alone. That is a fixed rule and no setting.
- **Aircraft, ships, APRS, sensors and mesh chat** are for the owner. The law of the United States [permits receiving](https://www.law.cornell.edu/uscode/text/18/2511) many signals, but [restricts passing on](https://www.law.cornell.edu/uscode/text/47/605) what was intercepted, and a [study of two million messages of airliners](https://petsymposium.org/popets/2018/popets-2018-0023.php) found serious leaks of private matters. This is no legal advice, and other countries have other laws.
- **Pagers are left out on purpose.** They can carry the names and illnesses of patients.
- **Reports to other sites start off,** and never contain speech.

## Outside programs

- **Proven programs do much of the decoding,** as programs of their own. One that crashes takes nothing else with it, and their licenses stay theirs. What is small enough, or where ours does better, is written in Rust.
- **The radio's program is one of them.** SDRplay's background service can hang without ending. So the server talks to a program over the network and can start it again.
- **SDRplay's driver can't be in an image** that others download, because its license doesn't clearly allow passing it on.
- **Names of signals are guesses.** Grab gives the reasons with them, and the list of signals leaves out what it isn't sure of.

## Data of others

- **The server asks no other site for anything.** It only sends the reports that the owner switches on. Lists, maps and guides come from files that the owner brings. So there are no storm warnings from the internet either: cqusdr reads those that weather radio sends.
- **Nets.** [NetLogger](https://www.netlogger.org/api/) publishes the nets in progress. Its guidelines ask for no more than one request a minute, and say nothing of showing its data on a public page. Ask them before doing that, and leave out names and addresses of those who check in. ARRL's directory of nets [may not be copied](https://www.arrl.org/arrl-net-directory-search).
- **Shortwave stations.** The schedules of [EiBi](http://www.eibispace.de/dx/README.TXT) are free to use. A schedule alone doesn't say what can be heard: most of what is listed is too weak at any one place.
- **Not wanted:** a public view of the neighbors' sensors or mesh chat, and maps of lightning, whose data is not free.
