# Radios and bands

Each radio takes in one band at a time, chosen from the bands that are set up for it. Several radios can be on at once, each on a band of its own. The page is [Radios and bands](settings:radios).

## A new radio

[Find radios](settings:find-radios) looks what is plugged into this computer. A radio you add is switched off and has a few bands to begin with. One radio always stays on, so switch “In use” on for the new one before you switch the old one off. For a radio at another computer, open “Gain, antenna and filters”, “Its program”, and choose “It runs already”.

RTL-SDR sticks are driven by `rtl_tcp`, all others by `cqusdr-soapy`, which comes with cqusdr and needs the radio's SoapySDR driver. If one of them is missing, this page can't look for its radios. With Docker the radio's program runs beside the server in a container of its own, so this page can't look for radios there, and doesn't have to.

If a radio has no sound, open its “Gain, antenna and filters”, “Its program”. What the program said last stands there, such as that the radio is unplugged or doesn't take the sample rate. With Docker, `docker compose logs radio` shows it, and `docker compose logs stick` for an RTL-SDR stick.

Only the SDRplay RSP1a was tested with a real radio. The other kinds are set up as their makers describe them.

## A band

“Add a band” needs a name and where it begins and ends, in MHz. The rest is chosen to fit. On a band's own page:

- **Opens with** is what somebody hears first: the strongest signals, or a frequency you give.
- **Only for me** hides the band from visitors. With one radio they can still listen while it is there; with several they are taken to another band, or wait until there is one. Only you, or your plan for when nobody listens, can take a radio away from it.
- **Record what is said** puts each transmission on up to 8 frequencies into the gallery, for you alone.

## A stick on shortwave

The tuner of an RTL-SDR stick begins at 24 MHz. “Below 24 MHz” on the page of the radio says how yours goes lower. It is there only for sticks, and none of it was tested with a real one.

| Choice | What to know |
| --- | --- |
| The usual stick | It can't go below 24 MHz |
| RTL-SDR Blog V4 | From about 500 kHz, by its driver library: version 2.0.0 or newer, 2.0.3 for the V4L. Debian 13 and Ubuntu 24.04 have one that is new enough for the V4, Debian 12 has not |
| Direct sampling | From about 500 kHz, for the Blog V3 and others with the Q input wired. It needs `rtl_tcp`. Everything is mirrored at 14.4 MHz: a strong station at 10 MHz also shows up at 18.8 MHz. Gain does nothing there |
| With an upconverter | Give the frequency of its oscillator, often 125 or 120 MHz. It is added below 60 MHz, and you only ever see the real frequencies |

**The bias tee** puts about 4.5 volts on the antenna socket, for an amplifier or an active antenna. It can damage other radios and devices on the same cable that don't expect it, and the stick itself if the antenna is a short circuit for direct current. Leave it off unless you know that something there needs it. After a crash of the station, or if the radio is switched off while its program can't be reached, it may stay on until you unplug the stick. When you choose another stick under “Its program”, by its serial number or address, the bias tee is switched off.

The [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#an-rtl-sdr-stick-on-shortwave) has more, and a list of what to try and tell us if you have such a stick.

## What to set

| Setting | What to know |
| --- | --- |
| Gain | Automatic at first, and it backs off when a strong station overloads the radio. Set it by hand from 0 to 100, for the radio or for one band |
| Sample rate | How much is heard at once. Twice the rate, half the time to go back |
| Frequency correction | 0 if stations are where they should be |
| When nobody listens | The radio stays on the last band, or follows a plan of up to 24 times a day, after five minutes alone |
| How many | Up to 16 radios, with 100 bands each |

<!-- also: SDR device sample rate gain antenna RTL-SDR SDRplay stick shortwave hf direct sampling upconverter v3 v4 bias tee voltage add band plan schedule ppm record recorder hide private -->
<!-- for: owner -->
<!-- explains: settings:radios -->
