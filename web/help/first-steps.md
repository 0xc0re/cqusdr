# From the first radio to a public station

A station goes from its first radio to the public in a few steps, best in this order.

- **The radio.** If you installed with Docker and an RTL-SDR stick, it is there already. Otherwise “Find radios” under [Radios and bands](settings:radios) looks for what is plugged in. Add yours, switch “In use” on for it, and off for the example that was there. [More about radios](radios.md)
- **The bands.** Keep the ones your antenna can hear, and add others.
- **The station.** On the page [Station](settings:station) give it a name and a sentence for visitors. Reports need your call sign and grid square; the square also gives distances and sunrise. “Bookmarks for everyone” takes repeaters from a file.
- **What it reads.** Choose under [Always decode](settings:decode) what is read even while nobody listens. [More](decoding.md)
- **Captions,** if you like. They need a program of their own. [More](nets.md)
- **What visitors may do.** Under [Listeners](settings:listeners), the chat and captions of amateurs are open to everyone until you switch them off. [More](listeners.md)
- **The way in.** Browsers play live sound only over https, so others need a proxy with a certificate. The [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#let-others-in) shows one. Then list it under [Address and proxy](settings:outside), or everyone shares one person's limits.
- **A copy.** Save the settings under [What is kept](settings:kept), and keep the file private.

Before you tell others, look around with “See it as a visitor” in the settings. Find out what the law where you live says about listening, recording and passing on.

<!-- also: setup install begin start publish name call sign grid square public https new station -->
<!-- for: owner -->
<!-- explains: settings:station -->
