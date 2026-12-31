# When something doesn't work

The [overview](settings:overview) says whether all is well, and what to do if it isn't. A small dot on ⋯ tells you when something needs you. It only tells what has lasted for a while.

| What it says | What to do |
| --- | --- |
| A radio “has sent nothing” | It has been silent for half a minute. Check the cable. If this server starts the radio's program, “Its program” on the radio's page shows what it said last and can start it again. Otherwise look at that program itself. With Docker, the [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#with-docker) says how |
| A mode “is switched on, but its program isn't on this computer” | “Show me” leads to it, and says what to add |
| A mode's program “fails every time” | The server's log says why |
| “Captions don't answer” | Start the speech recognition again |
| A site “has taken nothing for a day” | Its line under [Connections](settings:links) says what the trouble is |
| “The gallery is nearly full” | Save what you want to keep. The oldest go by themselves |
| “The disk is nearly full” | Less than 2 GB are free, or less than a tenth of a small disk. Keep less under [What is kept](settings:kept), or make room |
| “The computer was too busy” | Choose a lower sample rate for that band, or decode less |
| “Everyone seems to come from one address” | List your proxy under [Address and proxy](settings:outside) |

The last line says which version runs, of which commit, and when it was built. Compare it with the [releases](https://github.com/0xc0re/cqusdr/releases): the station never looks for a newer one by itself.

## Check this station

“Check this station” in the [overview](settings:overview) looks at everything the station needs, one line for each: its folder and disk, the settings, the address, the radios, the programs for the modes, the captions and the proxy.

| What it says | What it means |
| --- | --- |
| OK | As it should be |
| Missing | Not there, which is fine if you don't need it |
| Wrong | It is set up and can't work like this. The line ends with what to do |
| Skipped | Not looked at, and the line says why |

It never measures a radio that the station is using. To have one measured, stop the server and run `cqusdr --check` on that computer: it counts the samples for five seconds and tells how far they are from the rate that is set, and how many are at full scale. The [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#when-something-doesnt-work) has the commands, also for Docker.

## What the overview can't see

- **There is no sound for others.** Browsers play it only over https. The [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#let-others-in) says how.
- **The page opens and never connects.** The proxy hides the station's address, or doesn't pass on websockets. Add the address people type under [Address and proxy](settings:outside).
- **Only noise, or one strong station everywhere.** Look at the antenna first, then at the gain under [Radios and bands](settings:radios).
- **It doesn't start after going back to an older version.** That one can't read the newer settings. Its log says what to type to bring back the ones from before the update.
- **You lost the owner's key.** It can be made anew at the computer itself, as the [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#people-who-help-you) shows.

If it is a mistake in cqusdr, [tell us](https://github.com/0xc0re/cqusdr/issues), with the lines from the server's log. Take addresses and keys out of them first.

<!-- also: problem error broken fix silent radio no sound not working help log overview dot busy check wrong missing skipped sample rate full scale lost key connect https -->
<!-- for: owner -->
<!-- explains: settings:overview -->
