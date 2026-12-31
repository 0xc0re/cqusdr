# What is kept, and copies

Everything the station keeps goes by itself when its time is up or its space is full. The page [What is kept](settings:kept) sets for how long. What is older than you choose there is gone at once.

| What | At first |
| --- | --- |
| Time machine, the radio signal itself | 1.5 GB of memory for all radios, or what the server was started with. You can choose less here, but not more |
| Messages and captions | 15 minutes, and 10,000 for each radio |
| Who was heard | 24 hours, or not at all |
| Pictures and charts | 30 days |
| Recordings | 30 days |
| Chat | 50 messages, for a day at most, only in memory |

Pictures and recordings share 1 GB on the disk, and there can be 5000. When it is full, the oldest go first. How much room they have is in a file, which the [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#make-it-yours) explains.

[Clear now](settings:clear) forgets one kind or all of it. That can't be undone. Bookmarks and settings stay.

## A copy of the settings

“Save a copy” puts the settings, bookmarks, themes and keys into one file, to keep or to move to another computer.

- You have to be signed in with the owner's key. A name and pass-phrase aren't enough, because the key is in the file.
- Whoever has the file can sign in as the owner, so keep it private.
- Pictures, recordings and who was heard are not in it.
- The file also has the addresses you blocked, the networks you always let in and the people you added.
- To bring it back, stop the server and follow the [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#keep-a-copy-or-move).

## Before an update

When another version of cqusdr starts than the last time, it first saves the same copy by itself, into the folder `before-updates` beside the settings. The last three stay there, and the owner's key is in them, too. The install guide says how to [update](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#update) and how to [go back](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#go-back).

What visitors can read about all this is in [What this station keeps about you](privacy.md).

<!-- also: backup restore export disk space history delete clear retention time machine memory gallery move copy forget update upgrade version older -->
<!-- for: owner -->
<!-- explains: settings:kept -->
