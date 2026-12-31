# Why it is as it is

What was decided, and what it rests on. How it is built is in [architecture.md](architecture.md).

## The page

- **One band at a time,** with the waterfall filling the screen and small windows on top. People complain less about too many controls than about everyday ones that are buried, windows that cover the signal, and not knowing which receiver is which.
- **What is used most is in sight,** everything else one press away or automatic. Listeners get no gain and no settings of the transform. The gain of the radio is the same for everyone, so it belongs to the owner.
- **No knobs.** Levels are wide bars that work the same with a mouse, a finger or the keyboard.
- **A listener never has to know about radios.** They see bands. If a band is on somewhere, they go there.
- **A phone has a layout of its own,** not a smaller one of the same.

- **Static is dark, by how it behaves and not by a fixed limit.** The noise of a band is neither the same everywhere nor from hour to hour. So the page follows it along the band, and measures by how much it swings. What stays within that is brought down to a third, and from about four times that on nothing is changed. In between it goes over smoothly, or weak signals would have hard edges. They do get darker, and so it can be switched off. The level at a place is taken from the lower quarter of what lies around it: with the middle one, a broad station would count as noise and dig a hole for itself.
- **A docked window takes room from the band and never covers it.** That is the difference to one that floats, and the reason to dock. One that floats may lie on anything, the buttons too, since it was put there by hand.
- **The digits of a frequency are drawn as lines and not taken from a font.** The page brings no font along, and with whatever a computer has they looked different and mostly bad at that size.

## The sound

- **Nothing makes speech up.** Programs that generate speech anew can produce [words that sound right and are wrong](https://arxiv.org/abs/2509.19495).
- **Noise is lowered gently and never all of it.** Usual noise reduction [rarely makes speech easier to understand](https://doi.org/10.1121/1.2766778), but listening [takes less effort](https://doi.org/10.1044/1092-4388(2009/08-0111)). The sound as it was received is always one choice.
- **Voices are spread from left to right.** With two or three people talking at once that is worth [about 6 to 7 dB](https://doi.org/10.1121/1.1639908), with headphones, and costs the server nothing.
- **Decoders get the clean signal,** never the one that is treated for listening.
- **The order for a voice** is: filter, whistles, noise, loudness, tone, and a limit at the end.

## Going back in time

The radio itself is kept, not the sound of each receiver. So people can go back to signals nobody listened to. A sample takes 4 bytes: 10 minutes are 1.2 GB at 500 thousand samples a second and 14 GB at 6 million. Narrow bands therefore reach back much further than wide ones.

The memory comes in lumps of 33 MB. The usual allocator keeps what is freed for itself, and only what is larger than 32 MB surely goes back to the system. So a history that becomes shorter can keep up to two lumps more than it needs, and one after a while.

## The signal path

- **One large transform for everybody.** Every receiver, waterfall and decoder at one place in time picks its bins from the same FFT, so the work that grows with the sample rate is done once, and one more listener costs only a small inverse FFT and what follows it. Whoever goes back in time has a transform of their own, which is why their number is limited.
- **Blocks of 20 ms and bins of 25 Hz at every sample rate.** The size of the transform follows from the rate, and nothing after it has to know the rate of the radio.
- **Sound is IMA ADPCM, and each frame decodes by itself.** A frame that was thrown away on a slow line leaves a gap of 40 ms and doesn't damage the next.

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

**Pauses are measured in the sound,** not taken from Whisper, whose times for words are up to half a second off. What counts as quiet is remembered for ten seconds and only from the part of the sound that has the voice in it, 300 to 2600 Hz. Before, it was taken from the whole sound of each piece, and the tone that a repeater sends under the voice was enough to hide every pause and to make the talker pass for static. Even sound is no speech, however loud: that is how the hiss of an empty FM channel between two talkers counts as a pause. A pause goes on through crackles and through whatever Whisper finds no words in, and one of more than an hour is given as an hour. Deep fading of static within a few seconds still passes for a voice, and then only Whisper's own doubts help.

The page divides captions by pauses alone: a middling one begins a line, a long one an entry. Nothing here can tell voices apart, so no entry says that somebody else is speaking. All the limits stand together in `web/overs.js`, which every view of talk uses. A middling pause a word or two beside the end of a sentence counts for that end, because one in nine is measured beside its place. A line or entry that people may already have read is never divided again, and a draft goes through the same division as the final words, so that nothing moves when they come.

## Who may see what

- **Hearing is not the same as reading or searching.** Some talk on the air is deeply personal. Visitors can listen to it, but words are written down for them only on nets, broadcasts and weather radio, and live for amateurs and CB. Only the first three can be searched by visitors. The owner can keep the words of amateurs and CB, too.
- **Whoever comes after the owner at the same browser finds nothing.** The page forgets all captions, and speech on the waterfall, when the role changes: signing in, signing out, or looking as a visitor does.
- **Business, police and all other talk** is written down for the owner alone. That is a fixed rule and no setting.
- **Aircraft, ships, APRS, sensors and mesh chat** are for the owner. The law of the United States [permits receiving](https://www.law.cornell.edu/uscode/text/18/2511) many signals, but [restricts passing on](https://www.law.cornell.edu/uscode/text/47/605) what was intercepted, and a [study of two million messages of airliners](https://petsymposium.org/popets/2018/popets-2018-0023.php) found serious leaks of private matters. This is no legal advice, and other countries have other laws.
- **Pagers are left out on purpose.** They can carry the names and illnesses of patients.
- **Reports to other sites start off,** and never contain speech.

- **Bookmarks for everyone come in an order that everyone may see,** by frequency, name and mode. They are kept as they were added, and repeaters from a file are added nearest first. Two that differ only in what isn't sent would tell by their order which is nearer to the station.

## Outside programs

- **Proven programs do much of the decoding,** as programs of their own. One that crashes takes nothing else with it, and their licenses stay theirs. What is small enough, or where ours does better, is written in Rust.
- **The radio's program is one of them.** SDRplay's background service can hang without ending. So the server talks to a program over the network and can start it again.
- **SDRplay's driver can't be in an image** that others download, because its license doesn't clearly allow passing it on.
- **Names of signals are guesses.** Grab gives the reasons with them, and the list of signals leaves out what it isn't sure of.
- **The dial of a voice comes from its pitch.** Where a voice seems to begin depends on how strong it is and on what was just said, and rounding hid that badly. The harmonics of vowels are counted from the dial, so over some seconds only one dial fits them all. It also tells voices from hum, which has no pitch. A whole kilohertz still wins when two dials fit about equally well.

## Data of others

- **The server asks no other site for anything,** with two exceptions. Apart from those it only sends the reports that the owner switches on. Lists, maps and guides come from files that the owner brings. So there are no storm warnings from the internet either: cqusdr reads those that weather radio sends.
- **The first is listening from elsewhere.** The server may connect to public receivers of other people whose makers and owners let other programs in, but only to those the owner wrote on a list or picked on the map, only when somebody starts it by hand or is about to, and only for as long as they listen. It takes a place that somebody else pays for. So it never goes through relays that many receivers share, never asks around which receivers have a place free, and never uses one on the “Never use” list, which is for owners who asked to be left out. One connection for each at a time, none again within two minutes, and none by itself after a refusal or when the other side hung up on purpose. That is about going back to the same site. Another one may be next: when the page chose the places itself, or the owner asked for “The next best one”, and one is on another band, busy, refuses or is gone before it was heard, the page goes on down the list. It does so one after another for each free place, asks each at most once and at most 8 for one press, and never one that can't hear the frequency, was on another band in the last 10 minutes, is in use or is left alone. Off, another choice, another band or closing the window stops it. A place that was chosen by name is not replaced. That goes by its address, whatever name the list has for it. It never moves a receiver that others are listening to. The other side sees this station's address and what it listens to. Only `crates/server/src/elsewhere` does this, never without a real antenna, and never in a test.
- **The second is the lists of receivers for the map.** [Receiverbook](https://www.receiverbook.de/) and [linkfanel.net](http://rx.linkfanel.net/) publish which receivers there are. The server asks them only when somebody who may opens that layer of the map, never twice within 15 minutes, and says nothing of the station. The map asks the receivers themselves nothing: how many places are free is what the list says, and how old that is stands beside it. A connection still begins only with a press on one receiver, and one that was picked and is not on the owner's list never comes back by itself.
- **Visitors may use both if the owner lets them,** which is off at first. Every connection is made at this station's address, so what one visitor does falls back on all. So there is less for them: 3 of the 4 connections together and one for each visitor, a question after 15 minutes, an end after 60, and at most 20 new connections an hour for each and 60 for all. They can ask for the lists only for the bands of this station, or each made-up band would be one more question to those sites. What is on the owner's list is the owner's alone until it is shared: visitors aren't told of it, and at its address nothing shows on their map either. It may be there by a favor to the owner.
- **https goes by the certificates of this computer,** and a flaw in one ends it: a button to go on anyway would make it worth nothing. It is done by [rustls](https://github.com/rustls/rustls) with ring, because its usual companion needs cmake.
- **Places are asked what they can hear, not what they hear now.** OpenWebRX+ tells anybody in `status.json` which bands it can be set to, and its usual `robots.txt` allows reading that. Which one is on shows only to who connects, and connecting just to look would take somebody's place and look like the quick returns that sites ban for. So the choice goes by what is possible, asked at most once a day and only when the owner is about to choose, and by what we saw at our last visit. Those that can't hear the frequency stay in the choice, last, because such a list can be wrong.
- **Best and Blend go by how clear a voice is, not by whose it is.** A second talker who is on top at one place counts as a clearer voice there. What two places have in common doesn't say which of them has the extra talker, and a rule built on it would also stop Best from leaving our own antenna when the second talker is only here, which is a main reason to listen elsewhere. So the way out is to choose one place by hand.
- **Nets.** [NetLogger](https://www.netlogger.org/api/) publishes the nets in progress. Its guidelines ask for no more than one request a minute, and say nothing of showing its data on a public page. Ask them before doing that, and leave out names and addresses of those who check in. ARRL's directory of nets [may not be copied](https://www.arrl.org/arrl-net-directory-search).
- **Shortwave stations.** The schedules of [EiBi](http://www.eibispace.de/dx/README.TXT) are free to use. A schedule alone doesn't say what can be heard: most of what is listed is too weak at any one place.
- **Not wanted:** a public view of the neighbors' sensors or mesh chat, and maps of lightning, whose data is not free.
