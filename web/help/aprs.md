# APRS and packet

APRS and other packet networks send positions and short messages as small bursts of data.

**Only the owner of the station can read these.** They often tell where a private person's car or home is. As a visitor you can see the bursts on the waterfall and hear them.

## APRS

Amateurs send where they are, the weather at their station or a short message, from home, from the car or on foot. Each burst is a short rasp in FM. Relay stations repeat it, so you may hear it several times. The frequency depends on the country:

| Region | APRS in MHz |
| --- | --- |
| Americas | 144.390 in the United States and Canada |
| Europe and Africa | 144.800 |
| Asia and Oceania | 144.390, 144.640, 144.800 or 145.175 |

On shortwave it is four times slower, 300 bits a second, around 10.1493 and 14.1033 MHz. The mode for that is Packet.

## LoRa networks

LoRa signals are slanted strokes that sweep across 60 to 250 kHz.

- **LoRa APRS** and **MeshCom** are for amateurs, on 433.775 and 433.175 MHz.
- **Meshtastic** and **MeshCore** are for anyone, in most countries without a license. In the Americas they are near 906.875 and 910.525 MHz, in Europe near 869.5 and 869.6 MHz. Of the messages on these two, cqusdr reads only those on Meshtastic's public channel. Private channels stay sealed. Those on MeshCore's public channel aren't secret either: anyone with a suitable program can read them.

APRS and Packet were read off the air, MeshCore from the packet of a real repeater. The other three were tried only with test packets.

<!-- also: AX.25 IL2P mesh LoRa position beacon digipeater TNC off-grid -->
<!-- modes: APRS; Packet; LoRa APRS; Meshtastic; MeshCore; MeshCom -->
