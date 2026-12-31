# FT8, FT4, JS8 and WSPR

FT8, FT4, JS8 and WSPR are made for weak signals: amateurs send short messages at set times.

FT8 looks like many thin, wriggling lines side by side, each 50 Hz wide. They all start together, every 15 seconds. FT8 can be read at -21 dB, far too weak to hear. Tune to the usual frequency, and one receiver reads all signals up to 3 kHz above it.

| Mode | Some usual frequencies in MHz |
| --- | --- |
| FT8 | 3.573, 7.074, 14.074, 21.074, 28.074, 50.313 |
| FT4 | 3.575, 7.0475, 14.080, 21.140, 28.180 |
| JS8 | 3.578, 7.078, 14.078, 21.078, 28.078 |
| WSPR | 3.5686, 7.0386, 14.0956, 21.0946, 28.1246 |

## What the messages say

This is a contact in FT8 or FT4. After CQ comes who is calling. In the answers the first call sign is who is meant, and the second who is sending. WSPR, JS8 and free text don't follow this.

| Sent | Meaning |
| --- | --- |
| `CQ K1ABC FN42` | K1ABC calls anyone, from grid square FN42 |
| `K1ABC W9XYZ EN37` | W9XYZ answers, from EN37 |
| `W9XYZ K1ABC -07` | K1ABC hears W9XYZ at -7 dB |
| `K1ABC W9XYZ R-12` | R for roger, received. W9XYZ hears K1ABC at -12 dB |
| `W9XYZ K1ABC RR73` | Report received, best regards |
| `K1ABC W9XYZ 73` | Best regards |

Decibels compare a signal with the noise in 2500 Hz, so -07 is weaker than that noise. `<...>` stands for a call sign sent in short form that wasn't recognized.

## The others

- **FT4** is twice as fast and needs stronger signals, for contests.
- **JS8** carries typed conversations. Only its normal speed, 15 seconds, is read.
- **WSPR** is a beacon of two minutes. `K1ABC FN42 37` gives call sign, square and power: 37 dBm, or 5 watts.
- **JT65, JT9, FST4, FST4W, Q65 and MSK144** are for the moon, the lowest bands and meteor trails.

FT8, FT4, JS8, WSPR and JT65 were read off the air, the rest from recordings and test signals.

<!-- also: CQ 73 RR73 RRR R-12 report weak signal WSJT dB grid square locator beacon moon EME meteor scatter -->
<!-- modes: FT8; FT4; JS8; WSPR; JT65; JT9; FST4; FST4W; Q65; MSK144 -->
