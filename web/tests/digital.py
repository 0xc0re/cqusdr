"""Digital signals for the stand-in station: what they say, what the station writes down of it by itself, and how they look from close by.

Nothing of it is there unless a check asks for it:

    from digital import twenty
    twenty()                                    # adds 20 m, before fresh()
    fresh("visitor", band="20m", digital=True)  # with all of SENDERS on the air, or digital=("psk1", "ft8")
    server.station.stop("psk1")                 # it falls silent
    server.station.send("new", "pskskim", 14.0731e6, "CQ de K1ABC ", speed=5)  # another one, or the same anew
"""
import math, random, time

COLUMNS, MOST = 24, 32  # as crates/proto has it
CQ = "CQ CQ CQ de K1ABC K1ABC K1ABC pse K\n"
# name: decoder, hertz, words, and then letters a second, or seconds from message to message. `snr` in dB.
# Words of messages are a list of (from, text).
SENDERS = {
    "psk1": ("pskskim", 14.07042e6, CQ + "K1ABC de W9XYZ Good morning and thanks for the call. You are 599 599 here near Chicago. Name is Lee, Lee. How copy? BTU K1ABC de W9XYZ K\n", dict(speed=5, snr=22)),
    "psk2": ("pskskim", 14.07091e6, "CQ CQ CQ de Q4PLM Q4PLM Q4PLM pse K\n", dict(speed=5, snr=15)),
    "psk3": ("pskskim", 14.07136e6, "Station here is a homebrew transceiver and an end fed wire at 40 feet. BTU Q6WAV de Q7RDO K\nQ7RDO de Q6WAV Very nice signal, no errors at all. 73 Q7RDO de Q6WAV SK\n", dict(speed=5, snr=27)),
    "cw1": ("cwskim", 14.0251e6, "CQ CQ DE Q9XYZ Q9XYZ K  Q9XYZ DE Q4LMN GM UR 579 579 NAME PAT K  ", dict(speed=2, snr=24)),
    "cw2": ("cwskim", 14.0417e6, "CQ POTA DE Q0PRK Q0PRK K  ", dict(speed=2, snr=16)),
    "rtty": ("rttyskim", 14.08315e6, "CQ TEST Q0TTY Q0TTY CQ\nQ7RS 599 014 014 Q7RS\nTU Q0TTY CQ\n", dict(speed=6, snr=26)),
    "olivia": ("olivia8_500", 14.1065e6, "CQ CQ de Q2OLV Q2OLV Boston pse K\n", dict(speed=2, snr=12)),
    "rsid": ("rsid", 14.1065e6, [("", "Olivia 8/500")], dict(every=30, snr=20)),
    "ft8": ("ft8", 14.074412e6, [("K1ABC", "CQ K1ABC FN42"), ("K1ABC", "W9XYZ K1ABC -07"), ("K1ABC", "W9XYZ K1ABC RR73")], dict(every=15, snr=18)),
    "ft8b": ("ft8", 14.075702e6, [("Q8GHJ", "CQ Q8GHJ EN80")], dict(every=15, snr=12)),
    "js8": ("js8", 14.07912e6, [("Q8JSC", "Q8JSC: @ALLCALL CQ CQ CQ EM89"), ("Q8JSC", "Q8JSC: Q4LMN SNR -08")], dict(every=15, snr=14)),
}
# What the finder of signals lists as well, as it does with the narrow ones: passband, and the decoder it thinks of.
LISTED = {"pskskim": (-40, 40, "psk31"), "cwskim": (-50, 50, None), "rttyskim": (-120, 120, "rtty")}


def twenty():
    """Add 20 m, with two voices on it, to the bands of the station."""
    import standin
    if "20m" not in standin.SIGNALS:
        standin.BANDS.append({"id": "20m", "name": "20 m", "low_hz": 14.0e6, "high_hz": 14.35e6, "center_hz": 14.175e6, "rate": standin.RATE,
                              "segments": [[14.0e6, "Morse"], [14.07e6, "Data"], [14.15e6, "Voice"]]})
        standin.SIGNALS["20m"] = [(14.205e6, 200, 2700, "usb", None, "Morning <b>net</b>", 28), (14.262e6, 200, 2700, "usb", None, None, 20)]


class Sender:
    def __init__(self, decoder, hz, words, speed=0, every=0, snr=20, topic="ham_contact"):
        self.decoder, self.hz, self.words, self.speed, self.every, self.snr, self.topic = decoder, hz, words, speed, every, snr, topic
        self.since = int(time.time())

    def heard(self, second):
        """What is written down at a whole second: None, or the payload and how many seconds ago it began."""
        n = second - self.since
        if n < 0:
            return None
        if self.speed:
            at = n * self.speed
            return {"type": "stream", "text": "".join(self.words[i % len(self.words)] for i in range(at, at + self.speed))}, 1
        if second % self.every:
            return None
        who, text = self.words[second // self.every % len(self.words)]
        return {"type": "message", "text": text, "from": who or None, "to": None, "position": None}, self.every if self.every == 15 else 0

    def tones(self, ms):
        """What is on the air at a moment: (from, to) in hertz."""
        f, luck = self.hz, lambda step, many: hash((int(ms / step), self.hz)) % many
        if ms / 1000 < self.since or self.decoder == "rsid":
            return []
        if self.decoder == "cwskim":
            return [(f - 8, f + 8)] if luck(125, 5) < 3 else []
        if self.decoder == "pskskim":
            return [(f - 16, f + 16)]
        if self.decoder == "rttyskim":
            return [(f + 85 - 15, f + 85 + 15) if luck(125, 2) else (f - 85 - 15, f - 85 + 15)]
        if self.decoder == "olivia8_500":
            return [((at := f - 250 + luck(32, 8) * 62.5), at + 62.5)]
        return [((at := f + luck(160, 8) * 6.25), at + 7)] if ms % 15000 < 12700 else []


def voice(f, low, high, mode, ms):
    """The same for a signal of SIGNALS, with how strong each part is."""
    if mode in ("usb", "lsb"):
        if math.sin(ms / 2250 + f) < -0.6:
            return []
        at = hash((int(ms / 250), f)) % 100 / 100
        return [(f + low + (high - low) * p, f + low + (high - low) * (p + .12), .4 + .6 * at) for p in ((0, .3 + at * .2, .7) if mode == "usb" else (.88, .6 - at * .2, .2))]
    return [] if mode == "cw" and int(ms / 200) % 3 == 0 else [(f - 15, f + 15, 1)] if mode == "cw" else [(f + low, f + high, .5), (f - 60, f + 60, 1)]


def trace(ms, spots, band, signals, senders):
    """The levels of one frame of traces, lowest frequency first in each."""
    lit = [(a, b, snr * part) for f, low, high, mode, _, _, snr in signals for a, b, part in voice(f, low, high, mode, ms)]
    lit += [(a, b, s.snr) for s in senders for a, b in s.tones(ms)]
    out = bytearray()
    for spot in spots:
        per, low = spot["width_hz"] / COLUMNS, spot["freq_hz"] - spot["width_hz"] / 2
        for i in range(COLUMNS):
            at = low + i * per
            if not band["low_hz"] <= at + per / 2 <= band["high_hz"]:
                out.append(0)
                continue
            # A signal that fills only a part of a column is weaker there.
            level = max((snr + 10 * math.log10(min(1, (min(b, at + per) - max(a, at)) / min(per, b - a))) for a, b, snr in lit if a < at + per and b > at), default=0)
            out.append(max(1, min(255, int(46 + random.gauss(0, 4) + max(0, level) * 1.7 * random.uniform(.85, 1)))))
    return bytes(out)
