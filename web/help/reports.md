# Reports and other programs

The station can tell public sites what it hears and can work with other programs, and you switch each of these on yourself. They are on the page [Connections](settings:links), and all are off at first.

## Tell others what you hear

These sites need your call sign and grid square, from the page [Station](settings:station). What bands with “Always decode” hear live is told, never speech or what visitors do. The HamDV map is about your own listening instead.

| Site | What it gets |
| --- | --- |
| PSKReporter | Stations heard in FT8 and its relatives |
| WSPRnet | WSPR beacons |
| APRS-IS | APRS packets, with the positions and words in them. Your call sign may have up to six characters, and no slash |
| SondeHub | Weather balloons. They have to let your station in first |
| HamDV map | Where you listen to NORA or Mondrian while signed in as the owner, and whom you hear. Not on bands that are only for you |

## On your own network

- **Other programs.** Under [Other programs](settings:programs), WSJT-X and loggers can tune a receiver, usually at port 4532. Others get the raw signal, usually at port 1235. Neither has a password, so never open these ports in your router. “Live sound” is for players such as VLC. Whoever has its address can listen.
- **Home automation.** Messages go to an MQTT broker of your own. You choose the kinds. It is not encrypted.

## Other people's receivers

With [Listen from elsewhere](settings:elsewhere) you hear a voice from their antennas as well. They see your station's address. Visitors can only do this if you switch it on for them.

The [install guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md#other-programs-on-your-network) has the details.

<!-- also: PSKReporter WSPRnet APRS-IS SondeHub HamDV MQTT WSJT-X fldigi Hamlib rigctl rtl-tcp VLC logger proxy KiwiSDR OpenWebRX spots upload igate home assistant port -->
<!-- for: owner -->
<!-- explains: settings:links -->
