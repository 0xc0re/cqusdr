# Captions and nets

A net is a frequency, at any time or at set hours, where everyone may read along with the captions. Nets and captions are on the page [Captions and nets](settings:nets).

## Captions

They are written by whisper.cpp, on this computer or on another one in your private network. The [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#captions) says how to get it. When it runs, switch “Write captions” on. If the server was told at its start where to find it, there is nothing to switch on.

| What is heard | Who can read it |
| --- | --- |
| Broadcasts and weather radio | Everyone |
| Nets on your list, while they are on | Everyone, and everyone can search it |
| Other amateurs below 450 MHz, and CB | Everyone, live or going back in time, unless you switch “Captions of amateurs for everyone” off under [Listeners](settings:listeners). Only you can search it |
| Anything else, such as business and police | Only you. No setting changes that |

## Nets

“Add a net” takes a name and a frequency in MHz. At first the net is always on. On its page you can choose “At a time of day” instead, with its beginning, how many minutes it lasts, from 1 to 1440, and its days. No day chosen means every day.

- Ask those who run a net before you add it: what they say can then be read by strangers.
- Times are shown in your local time but kept in UTC, so check them when the clocks change.
- “Usual mode” is LSB below 10 MHz, USB up to 30 MHz and FM above, with USB on 60 m.
- A visitor may be up to 500 Hz beside the frequency and still read along.
- There can be 50 nets.

<!-- also: schedule speech transcript whisper subtitles recognition private police amateurs CB who can read -->
<!-- for: owner -->
<!-- explains: settings:nets -->
