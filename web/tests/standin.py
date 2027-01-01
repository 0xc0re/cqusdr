"""A stand-in station: serves the page and speaks the websocket protocol with a generated signal.

Standard library only. All signals, sound and text are invented.
Run it by hand with:  python3 web/tests/standin.py 8099
The files of the page are those that the server would have, made by tools/page.sh. After a change load the page again.
With DIGITAL=1 before that it is on 20 m, among many digital signals (digital.py).
With CQ_SEEN, a file, all it says and takes goes there as well, for tools/types-seen.py to hold against the types.
"""
import base64, gzip, hashlib, http.server, json, math, mimetypes, os, pathlib, random, socketserver, struct, subprocess, sys, threading, time, urllib.parse, zlib

import digital as digitals

WEB = pathlib.Path(__file__).resolve().parent.parent
RATE, AUDIO_RATE, FRAME = 500_000, 12_000, 480
POLICY = ("default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; connect-src 'self'; "
          "base-uri 'none'; form-action 'self'; frame-ancestors 'none'")

mimetypes.add_type("text/javascript", ".js")
mimetypes.add_type("video/webm", ".webm")


class Broken(Exception):
    """Why there are no files to serve."""


def seen(what, words):
    """A message or answer for tools/types-seen.py. `what` is its type in web/protocol-types.ts. One line in one piece, since the parts run side by side."""
    if path := os.environ.get("CQ_SEEN"):
        with open(path, "ab", buffering=0) as file:
            file.write(f"{what}\t{words.strip()}\n".encode())


def page():
    """The folder with the files of the page, made anew if a source changed. tools/page-check.sh makes it once for all parts and names it in CQ_PAGE."""
    if given := os.environ.get("CQ_PAGE"):
        return pathlib.Path(given)
    made = subprocess.run([str(WEB.parent / "tools/page.sh")], capture_output=True, text=True)
    if made.returncode:
        raise Broken(made.stderr.strip())
    return pathlib.Path(made.stdout.strip())



def strongest(bins):
    """Noise as a column shows it that the strongest of so many bins goes into: the more, the higher and the smoother."""
    chance = lambda: sum(random.expovariate(2) for _ in range(2))
    return bytes(max(1, min(255, int(60 + 17 * math.log10(max(chance() for _ in range(bins)))))) for _ in range(6000))


BANDS = [
    {"id": "80m", "name": "80 m", "low_hz": 3.55e6, "high_hz": 3.95e6, "center_hz": 3.75e6, "rate": RATE,
     "segments": [[3.55e6, "Morse"], [3.57e6, "Data"], [3.6e6, "Voice"]]},
    {"id": "40m", "name": "40 m", "low_hz": 7.0e6, "high_hz": 7.3e6, "center_hz": 7.15e6, "rate": RATE,
     "segments": [[7.0e6, "Morse"], [7.07e6, "Data"], [7.125e6, "Voice"]]},
]
# hertz, passband low and high, mode, decoder, name, dB above the noise
SIGNALS = {
    "80m": [(3.56e6, -50, 50, "cw", None, None, 25), (3.5804e6, -40, 40, "cw", "psk31", None, 28),
            (3.7e6, -2700, -200, "lsb", None, "Test <b>net</b>", 30), (3.82e6, -2700, -200, "lsb", None, None, 26),
            (3.9e6, -2700, -200, "lsb", None, None, 20)],
    "40m": [(7.02e6, -50, 50, "cw", None, None, 25), (7.2e6, -2700, -200, "lsb", None, None, 30),
            (7.28e6, -3500, 3500, "am", None, "Sample broadcaster", 32)],
}
STEADY = set()  # voices that never get louder or softer, like the hum of a power supply
NOISE = bytes(random.randint(40, 52) for _ in range(1 << 17))
STEPS = [7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157,
         173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707,
         1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635,
         13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767]


def adpcm(samples, index):
    """IMA ADPCM, starting fresh, as crates/proto/src/frame.rs describes it."""
    value, out, codes = samples[0], struct.pack("<hBB", samples[0], index, 0), []
    for s in samples:
        step, diff, code = STEPS[index], s - value, 0
        if diff < 0:
            code, diff = 8, -diff
        change = step >> 3
        for bit, part in ((4, step), (2, step >> 1), (1, step >> 2)):
            if diff >= part:
                code |= bit
                diff -= part
                change += part
        value = max(-32768, min(32767, value - change if code & 8 else value + change))
        index = max(0, min(88, index + (-1, -1, -1, -1, 2, 4, 6, 8)[code & 7]))
        codes.append(code)
    return out + bytes(a | b << 4 for a, b in zip(codes[::2], codes[1::2])), index


def map_piece():
    """A road and a town near the middle of FN42, as tools/map-data.py writes them."""
    def number(n):
        return bytes([n & 127 | 128]) + number(n >> 7) if n > 127 else bytes([n])

    town = "<i>Test Town</i>".encode()
    x, y = int((-71 + 180) / 360 * 1024), int((0.5 - math.asinh(math.tan(math.radians(42.5))) / math.tau) * 1024)
    road = [(0, 1000), (2000, 1000), (0, 2000)]  # three points, each from the one before
    body = number(3) + b"".join(number(d * 2) for p in road for d in p)
    place = number(2) + number(0) + number(2000) + number(2000) + number(len(town)) + town
    out = b"CQM1"
    for kind, data in ((5, body), (7, place)):
        out += b"".join(map(number, (10, kind, x, y, len(data)))) + data
    return gzip.compress(out)


def wav(seconds):
    sound = b"".join(struct.pack("<h", int(9000 * math.sin(i / 5))) for i in range(int(seconds * 12000)))
    return b"RIFF" + struct.pack("<I", 36 + len(sound)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 1, 12000, 24000, 2, 16) + b"data" + struct.pack("<I", len(sound)) + sound


def band_of(b, on):
    """A band as the server tells it to everybody: some of what the settings have."""
    return {**{k: b[k] for k in ("id", "name", "low_hz", "high_hz", "center_hz", "rate", "segments")}, "opens_with": b.get("opens_with"), "owner_only": b.get("owner_only", False), "on": on}


def same_one(a, b):
    """Whether two bookmarks are the same, whatever else is written about them."""
    return [a[k] for k in ("name", "freq_hz", "mode")] == [b[k] for k in ("name", "freq_hz", "mode")]


def png(width, height, color):
    """A picture of one color."""
    piece = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = (b"\0" + bytes(color) * width) * height
    return b"\x89PNG\r\n\x1a\n" + piece(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6 if len(color) == 4 else 2, 0, 0, 0)) + piece(b"IDAT", zlib.compress(rows)) + piece(b"IEND", b"")


def made_up_theme(name):
    """A bright one with dark words, whose title stands upright: hard to read unless the page helps."""
    part = lambda **own: {"tlXP": 0, "tlXA": 0, "tlYP": 0, "tlYA": 0, "brXP": 0, "brXA": 0, "brYP": 0, "brYA": 0, "tlOrigin": -1, "brOrigin": -1, "minW": 0, "maxW": 0, "minH": 0, "maxH": 0,
                          "isTitle": False, "vertical": False, "padLeft": 0, "padRight": 0, "padTop": 0, "padBottom": 0, "justification": 512, "keepWhenShaded": True, "button": None, "action": "ACTION_MOVE",
                          "img": {"normal": ["edge.png", 0, 0, 0, 0]}, "tile": {"normal": "down"}, **own}
    look = lambda color: {"normal": {"bg": color, "ink": "#0c1012", "contrast": 15}}
    return {"name": name, "borders": {"left": 22, "right": 4, "top": 6, "bottom": 6}, "widgets": {"dialog": look("#f4f0e0"), "knob": look("#303090")},
            "title": {"color": "#101010", "effect": "shadow", "shade": "#ffffff"},
            "parts": [part(id="SIDE", brXA=21, brYP=1024, brYA=-1, maxW=22, isTitle=True, vertical=True),
                      part(id="TOP", tlXA=22, brXP=1024, brXA=-1, brYA=5), part(id="BOTTOM", tlXA=22, tlYP=1024, tlYA=-6, brXP=1024, brXA=-1, brYP=1024, brYA=-1, action="ACTION_RESIZE_V"),
                      part(id="RIGHT", tlXP=1024, tlXA=-4, tlYA=6, brXP=1024, brXA=-1, brYP=1024, brYA=-7, action="ACTION_RESIZE_H"),
                      part(id="SHUT", tlYA=0, brXA=21, brYA=21, button="close", action="ACTION_KILL", img={"normal": ["shut.png", 2, 2, 2, 2], "pressedActive": ["edge.png", 0, 0, 0, 0]})]}


class Radio:
    """One radio and the band it is on."""
    epochs = 0

    def __init__(self, band, history_s):
        self.history_s = history_s
        self.go(band)

    def go(self, band):
        Radio.epochs += 1
        self.band = next(b for b in BANDS if b["id"] == band)
        self.epoch = {"id": Radio.epochs, "center_hz": self.band["center_hz"], "rate": RATE, "started_ms": int(time.time() * 1000) - self.history_s * 1000}

    def at(self, ms):
        return {"epoch": self.epoch["id"], "sample": max(0, round((ms - self.epoch["started_ms"]) * RATE / 1000))}


class Station:
    """The radio everybody shares, and with `second` another one on that band."""

    def __init__(self, role="visitor", history_s=300, features=(), second=None, band="80m", digital=()):
        self.role, self.history_s, self.features = role, history_s, list(features)
        self.lines = []
        # What the station reads by itself, by name: see digital.py.
        self.senders = {}
        for name in digitals.SENDERS if digital is True else digital:
            decoder, hz, words, more = digitals.SENDERS[name]
            self.send(name, decoder, hz, words, **more)
        self.radio, self.sessions, self.asks = Radio(band, history_s), [], 0
        self.second = Radio(second, history_s) if second else None
        self.frozen = self.playheads_full = False
        # Whether the radio is dead, whether nobody gets in, and how many milliseconds late everything comes.
        self.dead, self.away, self.late, self.rowless = False, False, 0, False
        self.link = {"chosen": None, "steered": 0}
        self.late_link = 0  # seconds the next word about it takes on its way
        self.page, self.revision = "first", 1
        # Two pictures on 80 m, one on 40 m, and something said on 80 m.
        self.gallery = [{"id": n, "kind": kind, "decoder": decoder, "freq_hz": hz, "mode": mode, "at_ms": 1_700_000_000_000 + n * 60_000, "seconds": 65.0, "width": 320, "height": 240, "bytes": 1000}
                        for n, kind, decoder, hz, mode in ((1, "picture", "<b>odd</b>", 3.845e6, None), (2, "picture", "fax", 7.2e6, None), (3, "recording", "recorder", 3.905e6, "lsb"), (4, "picture", "sstv", 3.845e6, None))]
        self.levels = None  # how much people talked, instead of up and down
        self.no_guide = False  # no shortwave stations on now
        self.refuses = None  # why nobody may write to the others
        self.silent = False  # no radio works
        self.new = False  # nobody has set one up yet, which goes with silent
        self.stereo = False  # broadcasts have a second channel, and the line carries it
        self.ft8 = False  # whether its program is installed
        self.topics = None  # those of Help, by file, instead of the ones in web/help
        self.lost = set()  # paths of files that can't be had
        self.odd = set()  # routes whose answers are wrong on purpose, and so aren't held against the types
        self.forgets = False  # nobody is signed in any more, whatever their browser says
        self.fills = 0  # seconds of the past that are sent for every new view, as the real one does
        self.grain = None  # with {}, noise is higher and smoother in wider columns, as real noise is
        self.lift = 0  # raises everything, as a change of gain does
        bands = [{**b, "owner_only": False, "background": []} for b in BANDS]
        self.setup = {"radios": [{"id": "radio", "name": "Test radio", "kind": "sdrplay", "on": True, "ppm": 0, "block_fm": True, "block_dab": True, "bands": bands}]}
        if second:
            twin = {**next(b for b in bands if b["id"] == second), "id": f"{second}-2"}
            self.setup["radios"].append({"id": "stick", "name": "Second radio", "kind": "rtl_sdr", "on": True, "ppm": 0, "block_fm": False, "block_dab": False, "bands": [twin]})

    def send(self, name, decoder, hz, words, **more):
        """Put a digital signal on the air, from now on."""
        self.senders = {**self.senders, name: digitals.Sender(decoder, hz, words, **more)}

    def stop(self, name):
        """It has nothing more to say."""
        self.senders = {n: s for n, s in self.senders.items() if n != name}

    always = [{"decoder": "ft8", "freq_hz": 3_573_000}]  # what is decoded in the background, whatever the band
    # Who was heard in the last day: seconds ago, call sign, band, decoder, hertz, how often, dB, and latitude and longitude or None.
    day = ()
    volume, day_asked, day_away, day_hides = 1, 0, False, ()
    day_on = ((86400, 0, "80m"),)  # when a radio listened: from and until how many seconds ago, and to which band

    def marked(self):
        """What names the markers there are now, or None when there are none."""
        return hashlib.sha256(json.dumps(self.markers).encode()).hexdigest()[:12] if self.markers else None

    def mark(self, markers, **more):
        """Put markers on the map, or in the place of those with the same number."""
        for m in markers:
            if m.get("id"):
                self.markers = [{**m, **more} if o["id"] == m["id"] else o for o in self.markers]
            else:
                self.marker_id += 1
                self.markers = [*self.markers, {**m, "id": self.marker_id, **more}]

    def heard(self):
        """The answer to GET /api/heard, as crates/server/src/heard.rs describes it."""
        now, decoders = int(time.time()), ["ft8", "wspr"]
        bands = [b for b in BANDS if b["id"] not in self.day_hides]
        ids = [b["id"] for b in bands]
        rows = [[86400 - ago, 0, ids.index(band), decoders.index(decoder), hz, call, times, snr, place and [*place, 99.0]] for ago, call, band, decoder, hz, times, snr, place in self.day if band in ids]
        return {"volume": self.volume, "now": now, "since": now - 86400, "bands": [[b["id"], b["name"]] for b in bands], "decoders": decoders, "heard": sorted(rows, key=lambda r: r[0]), "on": [[86400 - first, 86400 - last, 0, ids.index(band)] for first, last, band in self.day_on if band in ids]}

    # Names and lines are full of markup, to see that it stays text.
    bookmarks = [{"name": "<i>Net</i>", "freq_hz": 3_700_000, "mode": "LSB"}, {"name": "Far away", "freq_hz": 7_200_000, "mode": "LSB"}]
    lines = []
    # What the owner put on the map, and how often a page asked for it.
    markers, marker_id, markers_asked = [], 0, 0
    map_asked = 0
    usual = {}  # hertz, by decoder
    unlisted = []  # like SIGNALS, but only to be seen

    told = {}  # passwords, by name
    about = {"usual_name": "A test radio", "usual_about": "Hear what an antenna picks up, from across town to across the world.", "station": {"call": "", "grid": "", "pskreporter": False, "wsprnet": False, "aprs": False, "sondehub": False, "hamdv": False, "mqtt": False,
                         "mqtt_host": "", "mqtt_port": 1883, "mqtt_user": "", "mqtt_prefix": "cqusdr", "mqtt_topics": [], "open_bands": False, "keep_captions": False}, "on_air": True, "region_guess": "americas",
             "aprs": {"sent": 0, "last_ms": None, "trouble": None}, "sondehub": {"sent": 0, "last_ms": None, "trouble": None}, "hamdv": {"sent": 0, "last_ms": None, "trouble": None}, "mqtt": {"sent": 0, "last_ms": None, "trouble": None},
             "secrets": {"aprs_passcode": False, "mqtt_password": False},
             "pskreporter": {"sent": 0, "last_ms": None, "trouble": None}, "wsprnet": {"sent": 0, "last_ms": None, "trouble": None}}

    # What needs the owner, and how often the overview was asked for.
    needs, looked_over, down = [], 0, False

    def overview(self):
        """The answer to GET /api/overview."""
        now = int(time.time() * 1000)
        return {"version": "0.1.0", "commit": "1a2b3c4d5", "built_ms": now - 3 * 86_400_000, "ready_made": False, "now_ms": now, "since_ms": now - 6 * 86_400_000, "needs": self.needs, "visitors": 3, "at_work": ["sstv", "wspr"], "captions": True, "on_air": True,
                "radios": [{"id": "radio", "name": "Test <b>radio</b>", "band": "80 m", "ok": not self.down, "history_s": 1500}],
                "found": {"80m": {"sstv": [412, now - 60_000]}, "40m": {"wspr": [800, now - 7_200_000]}},
                "reports": [{"id": "pskreporter", "sent": 214, "last_ms": now - 240_000}, {"id": "wsprnet", "sent": 0, "last_ms": None}],
                "gallery": {"used": 250_000_000, "limit": 1_000_000_000}, "disk_free": 212e9, "busy": 0.23, "memory": 1.9e9}

    # What a check of the station finds, how often it was asked for, and how long it takes.
    checks, check_takes = 0, 0
    found_out = {"lines": [
        {"state": "ok", "what": "Data folder", "why": "cqusdr can write in /var/lib/cqusdr."},
        {"state": "wrong", "what": "Disk", "why": "1.4 GB of 500.0 GB are free, and it should be at least 2.0 GB.", "todo": "Make room, or keep less: Settings, What is kept."},
        {"state": "skipped", "what": "Radio Test <b>radio</b>", "why": "Not measured, because the server has it. It says: it works on 80 m, set to 500,000 samples a second, and 0 were left out since it began because the computer was too slow."},
        {"state": "missing", "what": "Program jt9", "why": "It isn't in the PATH, so these can't be read: FT8, FT4, JT65, JT9, FST4, FST4W and Q65.", "todo": "On Debian and Ubuntu: `sudo apt install --no-install-recommends wsjtx`."}]}

    # What is new in this version, and the file with all settings, or why there is none.
    changes = {"version": "0.1.0", "parts": [{"entry": False, "text": "What it does is in the README."}, {"entry": True, "text": "Backups: <b>one button</b> saves them."}, {"entry": True, "text": "FT8 is faster."}]}
    copy, copies, left_out = (200, b"cqusdr-backup" + bytes(range(256)) * 40), 0, 0

    # What other programs may do, as the owner's settings have it.
    control = sound = None

    # The settings of config.toml, and what the owner's page is told about them.
    options = {"chat": True, "speech": None, "nets": [], "links": {"control": None, "raw": None, "sound": False}, "trusted_proxies": [], "origins": [], "limits": {"listeners": 40, "receivers": 4}}
    by_hand = {"mistake": None, "restart": False, "through": None, "unlisted": None}

    slow_options = 0  # seconds until a change is answered
    slow_markers = 0

    def optioned(self):
        """The answer to GET /api/options."""
        return {"options": self.options, "captions": True if self.options["speech"] else None, "speech_given": None, **self.by_hand}

    def set_option(self, change):
        """What crates/server/src/options.rs does with a change, without its checks of what makes sense."""
        time.sleep(self.slow_options)
        one, was, now = change["set"], change["was"], change["now"]
        if one == "trusted_proxies" and "my proxy" in now:
            return 422, b"A proxy's address is made of numbers, such as 172.18.0.1."
        options = json.loads(json.dumps(self.options))
        at = options["links"] if one in ("control", "raw", "sound") else options
        if one == "net":
            nets = options["nets"]
            if was and was not in nets:
                return 409, b"These settings were changed somewhere else meanwhile."
            net = now and {"within_hz": 500.0, "mode": None, "starts_min": None, "minutes": 60, "days": [], **now}
            options["nets"] = [net if n == was else n for n in nets if now or n != was]
            if not was:
                options["nets"].insert(change.get("at", len(nets)), net)
        elif at[one] != was:
            return 409, b"These settings were changed somewhere else meanwhile."
        else:
            at[one] = now
        self.options = options
        if one in ("control", "raw"):
            setattr(self, one, now and {"at": now, "used": 0})
        if one == "sound":
            self.sound = {"token": "secret", "used": 0} if now else None
        if one == "trusted_proxies" and self.by_hand["unlisted"] in now:
            self.by_hand = {**self.by_hand, "unlisted": None}
        if one in ("chat", "speech"):
            self.features = [f for f in self.features if f != {"chat": "chat", "speech": "captions"}[one]] + ([{"chat": "chat", "speech": "captions"}[one]] if now else [])
            for s in self.sessions:
                s.text("features", features=self.features)
        return 200, json.dumps(self.optioned()).encode()

    # What is kept, and for how long: which choice counts, and how much there is now.
    keep = {"history": "3gb", "messages": "15m", "heard": "24h", "pictures": "30d", "recordings": "7d"}
    held = {"history": (None, 3_000_000_000), "messages": (214, None), "heard": (1920, None), "pictures": (32, 8_000_000), "recordings": (0, 0)}
    cleared = []

    def keeping(self):
        """The answer to GET /api/kept."""
        choices = {"history": [["1gb", "1 GB"], ["3gb", "3 GB"], ["6gb", "6 GB"]], "messages": [["5m", "5 minutes"], ["15m", "15 minutes"], ["1h", "1 hour"]], "heard": [["off", "Not at all"], ["24h", "24 hours"]],
                   "pictures": [["1d", "1 day"], ["7d", "7 days"], ["30d", "30 days"]], "recordings": [["1d", "1 day"], ["7d", "7 days"], ["30d", "30 days"]]}
        return {"kinds": [{"id": id, "keep": self.keep[id], "choices": [{"value": v, "name": n} for v, n in choices[id]], "items": self.held[id][0], "bytes": self.held[id][1],
                           "reaches_s": 1500 if id == "history" else None, "restart": id == "history"} for id in choices], "disk_free": 212_000_000_000}

    raw = None

    def linked(self):
        """The answer to GET /api/links."""
        return {"control": self.control, "raw": self.raw, "sound": self.sound, "state": self.link}

    def steer(self, **spec):
        """Another program turns the knob."""
        chosen = self.link["chosen"]
        self.link = {"chosen": {**chosen, "spec": {**chosen["spec"], **spec}}, "steered": self.link["steered"] + 1}

    # Who may sign in by name besides the owner, and the rules for visitors.
    people = [{"id": 1, "name": "Hana <b>H</b>", "rank": "helper", "since_ms": 1.7e12, "here": True, "without": []}]
    asked_people = []
    # What helpers did, the latest first, and how often a page asked who listens.
    deeds, asked_guests = [{"at_ms": 1.7e12, "who": "Hana <b>H</b>", "kind": "blocked", "what": "Blocked 198.51.x.x for 24 hours", "times": 1}], 0

    def rights(self):
        """The features of a helper: that they are one, and what the owner hasn't taken away."""
        return ["helper"] + [f"may:{r}" for r in ("band", "chat", "bookmarks", "listeners") if r not in self.people[0]["without"]]
    door = {"rules": {"listen_s": 0, "pause_s": 900, "idle_s": 0, "robots": True, "which": "everyone", "countries": [], "always": []}, "list": None,
            "you": {"network": "203.0.113.5", "near": False, "country": None}, "now_ms": 1.7e12}

    guests = {"here": [{"id": 1, "address": "127.0.0.1", "since_ms": 1e12, "owner": True}, {"id": 2, "address": "10.0.0.9", "since_ms": 1e12, "owner": False}], "blocked": []}

    def listeners(self):
        """The answer to GET /api/listeners. Who is there without a name and rank has none, or is the owner with the key."""
        return {**self.guests, "here": [{"name": None, "rank": "owner" if p["owner"] else "visitor", **p} for p in self.guests["here"]]}

    def offer(self, folder):
        """Themes as the real server gives them, those of an older version from their folders included."""
        self.themes = {}
        for f in sorted(pathlib.Path(folder).glob("*/theme.js")) if folder else []:
            words = f.read_text()
            self.themes[f.parent.name] = {"theme.json": words[words.index("] = {") + 4:].strip().rstrip(";").encode(), **{p.name: p.read_bytes() for p in f.parent.glob("*.png")}}

    def offered(self):
        return [{"slug": slug, "name": json.loads(files["theme.json"])["name"], "version": hashlib.sha1(files["theme.json"]).hexdigest()} for slug, files in sorted(self.themes.items())]

    def at(self, ms):
        return self.radio.at(ms)

    def bands(self):
        on = {r.band["id"] for r in (self.radio, self.second) if r and not self.silent}
        return [band_of(b, b["id"] in on) for b in BANDS]

    def radios(self):
        """The answer to GET /api/radios."""
        report = lambda id, radio, band, trouble: {"id": id, "band": band, "trouble": trouble, "center_hz": radio.band["center_hz"], "rate": RATE, "epoch": radio.epoch["id"], "silent_s": 0, "history_s": self.history_s, "skipped_samples": 0, "crashes": 0, "busy": 0.2}
        running = [report("radio", self.radio, self.radio.band["id"], "its settings don't say how to get at it" if self.silent else None)]
        if self.new:
            running[0] |= {"not_set_up": True, "trouble": "not set up yet. Add one"}
        if self.second:
            running.append(report("stick", self.second, f"{self.second.band['id']}-2", "the plug <b>fell</b> out"))
        return {"revision": self.revision, "radios": self.setup, "running": running, "history_bytes": 1.5e9, "sun": self.sun,
                "installed": {"soapy_connector": True, "rtl_connector": False, "rtl_tcp": True}, "programs": self.programs(),
                "dials": [["ft8", 3573000], ["ft8", 7074000], ["ft4", 7047500], ["wspr", 7038600], ["sstv", 3845000]]}

    # The owner's list of receivers elsewhere, and what the places on it do when they are asked. Names are full of markup here, too.
    places = [{"id": "hill", "name": "<b>Hill</b>", "kind": "openwebrx", "host": "hill.example", "port": 8073}, {"id": "coast", "name": "Coast", "kind": "openwebrx", "host": "coast.example", "port": 80}]
    places_revision, places_asked, listens_elsewhere, places_away = 1, 0, True, False
    most_at_once, late_ms = 3, 2000
    # What is known of what they hear, what will be once the page has asked so many times more, and how often it said that somebody is about to choose.
    places_bands, places_learn, places_wait, places_chosen = {}, None, 1, 0

    def elsewhere(self):
        """The answer to GET /api/elsewhere."""
        return {"revision": self.places_revision, "most": 20, "most_at_once": self.most_at_once, "there": self.listens_elsewhere, "places": self.places,
                "bands": self.places_bands, "asking": bool(self.places_chosen and self.places_learn)}

    # The answer to POST /api/elsewhere/map, how long it takes, what was asked, and the addresses never to use.
    lists, lists_late, lists_away = {"low_hz": 0, "high_hz": 0, "now_ms": 0, "lists": [], "places": []}, 0, False
    never_revision, never_hosts, lists_asked = 1, (), ()
    # What visitors may do: /api/elsewhere/visitors.
    visitors = {"revision": 1, "open": False, "shared": []}

    def set_visitors(self, change):
        if change["revision"] != self.visitors["revision"]:
            return 409, b"These settings were changed somewhere else meanwhile."
        there = {p["id"] for p in self.places}
        self.visitors = {"revision": change["revision"] + 1, "open": change["open"], "shared": [i for i in change["shared"] if i in there]}
        return 200, json.dumps(self.visitors).encode()

    def site_of(self, p):
        return p["kind"], bool(p.get("secure")), p["host"], p["port"]

    def meant(self, id):
        """The place an id of the page means: one of the list, or one of the map, which is on the list by now or isn't."""
        spot = next((p for p in self.lists["places"] if p["id"] == id), None)
        return next((p for p in self.places if p["id"] == id or spot and self.site_of(p) == self.site_of(spot)), spot)

    def set_never(self, change):
        if change["revision"] != self.never_revision:
            return 409, b"These settings were changed somewhere else meanwhile."
        if any("." not in h for h in change["hosts"]):
            return 422, b"Write only the name of the receiver's address, such as receiver.example."
        self.never_hosts, self.never_revision = change["hosts"], self.never_revision + 1
        for s in self.sessions:
            threading.Timer(0.4, s.mind_never).start()
        return 200, json.dumps({"revision": self.never_revision, "hosts": self.never_hosts}).encode()

    def is_never(self, host):
        return any(host == h or host.endswith("." + h) for h in self.never_hosts)

    def set_places(self, change):
        """What crates/server/src/elsewhere/web.rs does with a change, with few of its checks."""
        if change["revision"] != self.places_revision:
            return 409, b"These settings were changed somewhere else meanwhile."
        places = change["places"]
        if any("." not in p["host"] for p in places):
            return 422, b"Write only the name of the receiver's address, such as receiver.example."
        self.places = [{**p, "id": p["id"] or p["name"].lower().replace(" ", "-")} for p in places]
        self.places_revision += 1
        for s in self.sessions:
            threading.Timer(0.4, s.mind_elsewhere).start()
        return 200, json.dumps(self.elsewhere()).encode()

    sun = None
    restarts, looked = 0, []

    def programs(self):
        """What the server's programs for radios say."""
        return {r["id"]: {"program": "soapy_connector", "since_ms": 1_700_000_000_000, "starts": 1 + self.restarts, "trouble": None, "log": [{"at_ms": 1_700_000_000_000, "text": "<b>ready</b>"}]}
                for r in self.setup["radios"] if r["on"] and r.get("runs", {}).get("where") == "here"}

    def finder(self):
        """The answer to GET /api/radios/find: a search takes until it was asked for twice."""
        on, asked = self.setup["radios"][0], self.looked and self.looked[-1]
        done, self.polls = bool(self.looked) and self.polls > 1, self.polls + 1
        bands = [{"id": name.replace(" ", ""), "name": name, "low_hz": hz, "high_hz": hz + 3e5, "center_hz": hz + 1.5e5, "rate": 2e6, "owner_only": False, "segments": [], "background": []} for name, hz in (("40 m", 7e6), ("2 m", 145e6))]
        device = {"id": "radio", "name": "HackRF One", "kind": "hack_rf", "on": False, "ppm": 0, "block_fm": False, "block_dab": False, "runs": {"where": "here", "program": "soapy_connector", "serial": "0077"}, "bands": bands}
        found = [{"kind": "hack_rf", "name": "HackRF <i>One</i>", "serial": "0077", "there": None, "perhaps": None, "device": device}]
        if asked:
            found.append({"kind": "sdrplay", "name": "SDRplay RSP1A", "serial": "ONE", "there": None, "perhaps": on["name"], "device": {**device, "kind": "sdrplay"}})
        return {"running": bool(self.looked) and not done, "at_ms": 1_700_000_000_000 if done else None, "found": found if done else [], "notes": [], "in_use": [{"id": on["id"], "name": on["name"]}], "can_look": {"sticks": True, "others": True}}

    polls = 0

    def kept(self, query, owner):
        """The answer to GET /api/gallery."""
        q = {k: v[0] for k, v in urllib.parse.parse_qs(query).items()}
        fits = lambda i: (owner or i["kind"] == "picture") and q.get("kind", i["kind"]) == i["kind"] and float(q.get("low", 0)) <= i["freq_hz"] <= float(q.get("high", 1e12)) and i["id"] < int(q.get("before", 1e9))
        items = [i for i in reversed(self.gallery) if fits(i)]
        return {"items": items[:2], "more": len(items) > 2, "room": {"used": 250_000_000, "limit": 1_000_000_000, "days": 30} if owner else None}

    def set_up(self, change):
        if change["revision"] != self.revision:
            return 409, b"These settings were changed somewhere else meanwhile."
        if any(b["rate"] < 62500 for r in change["radios"]["radios"] for b in r["bands"]):
            return 422, b"The sample rate is too low."
        for r in change["radios"]["radios"]:
            if (r.get("stick") == "direct" or r.get("bias_tee")) and r.get("runs", {}).get("program", "rtl_tcp") != "rtl_tcp":
                what = "the bias tee" if r.get("bias_tee") else "direct sampling"
                return 422, f"{r['name']}: {what} needs rtl_tcp, and this radio uses {r['runs']['program']}: choose it under “Its program”".encode()
        # As the real one does: a band that doesn't say its parts gets them, and an empty list stays empty.
        for b in (b for r in change["radios"]["radios"] for b in r["bands"]):
            b.setdefault("segments", [[b["low_hz"], "Voice"]])
        self.revision, self.setup = self.revision + 1, change["radios"]
        for s in self.sessions:
            s.text("bands", bands=[band_of(b, b["id"] == self.radio.band["id"] and not self.silent) for b in self.setup["radios"][0]["bands"]])
        return 200, json.dumps(self.radios()).encode()

    def move(self, band, by):
        self.radio.go(band)
        for s in list(self.sessions):
            if s.radio is self.radio:
                s.arrive(by)


class Session:
    def __init__(self, station, sock, signed_in):
        self.role, self.helper = "owner" if signed_in == "yes" else station.role, signed_in == "helper"
        self.station, self.sock, self.lock = station, sock, threading.Lock()
        self.view, self.back, self.paused, self.receivers, self.open, self.log = None, 0, None, {}, True, []
        self.ended, self.signed_in = False, signed_in
        self.others = {}  # receiver -> how it is heard from elsewhere
        self.drop_audio = 0  # frames to lose on purpose
        self.radio = station.radio
        self.traces = None  # the serial and the places of the last question for them

    def arrive(self, by):
        """The radio is on another band, or it is another radio."""
        self.receivers.clear()
        self.others.clear()
        self.view, self.back, self.paused, self.traces = None, 0, None, None
        self.text("bands", bands=self.station.bands())
        self.text("band_changed", band=self.radio.band["id"], epoch=self.radio.epoch, by=by)

    # ---- websocket framing
    def frame(self, kind, data):
        head = bytes([128 | kind]) + (bytes([len(data)]) if len(data) < 126 else b"\x7e" + struct.pack(">H", len(data)) if len(data) < 65536 else b"\x7f" + struct.pack(">Q", len(data)))
        if self.station.frozen:
            return
        try:
            with self.lock:
                if self.ended:
                    return
                self.ended = kind == 8  # nothing may come after that, or the browser loses the last words
                self.sock.sendall(head + data)
        except OSError:
            self.open = False

    def text(self, kind, **fields):
        seen("ServerMsg", json.dumps({"type": kind, **fields}))
        self.odd(kind, **fields)

    def odd(self, kind, **fields):
        """What the real one never says, to see that the page can take it. It isn't held against the types."""
        self.frame(1, json.dumps({"type": kind, **fields}).encode())

    def read(self, reader):
        while self.open:
            head = reader.read(2)
            if len(head) < 2 or head[0] & 15 == 8:
                break
            size = head[1] & 127
            size = struct.unpack(">H", reader.read(2))[0] if size == 126 else struct.unpack(">Q", reader.read(8))[0] if size == 127 else size
            mask = reader.read(4)
            message = json.loads(bytes(b ^ mask[i % 4] for i, b in enumerate(reader.read(size))))
            seen("ClientMsg", json.dumps(message))
            self.log.append(message)
            getattr(self, "on_" + message.pop("type"))(**message)
        self.open = False

    # ---- requests
    def now(self):
        return self.paused or time.time() * 1000 - self.back

    def on_hello(self, protocol):
        s = self.station
        s.sessions.append(self)
        self.text("welcome", protocol=11, page=s.page, role=self.role, station="A test radio", bands=s.bands(), band=self.radio.band["id"], epoch=self.radio.epoch,
                  max_receivers=4, history_s=s.history_s, listeners=len(s.sessions), features=s.features + (s.rights() if self.helper else []),
                  decoders=[{"id": i, "name": i, "about": "", "usual": s.usual.get(i, []), "unavailable": None} for i in ("morse", "psk31", "rtty", "sstv", "fax", "hellfeld")]
                  + [{"id": "ft8", "name": "FT8", "about": "", "usual": [], "unavailable": None if s.ft8 else "the program jt9 is not installed"}])
        for o in s.sessions:
            o.text("listeners", count=len(s.sessions))
        self.text("activity", **{"from": self.radio.at(time.time() * 1000 - s.history_s * 1000)}, step_samples=RATE * 10,
                  levels=s.levels or [int(127 + 120 * math.sin(i / 2)) for i in range(s.history_s // 10)])
        if "chat" in s.features:
            self.text("said", lines=s.lines)
        threading.Thread(target=self.run, daemon=True).start()

    def end(self, reason):
        """Hang up with these last words."""
        self.frame(8, struct.pack(">H", 1000) + reason.encode())

    def on_view(self, low_hz, high_hz, columns):
        self.view = (low_hz, high_hz, columns)
        if self.station.fills:
            threading.Thread(target=self.fill, args=(self.view, self.now()), daemon=True).start()

    def on_traces(self, serial, spots):
        good = len(spots) <= digitals.MOST and all(50 <= s["width_hz"] <= 4000 and s.keys() == {"freq_hz", "width_hz"} for s in spots)
        self.traces = (serial, spots) if good and spots else None
        if not good:
            self.text("error", about=None, message="These traces can't be shown.")

    def fill(self, view, until):
        time.sleep(0.2)
        for ms in range(int(until) // 100 * 100 - self.station.fills * 1000, int(until), 100):
            if self.view != view or not self.open:
                return
            self.row(ms, view, 1, 1)

    def on_open(self, id, spec, decoder):
        if len(self.receivers) >= 4:
            return self.text("error", about=id, message="Four receivers are running already.")
        self.receivers[id] = {"spec": spec, "decoder": decoder, "ms": self.now(), "back": 0, "phase": 0.0, "index": 30, "side": 30, "letters": 0}
        self.text("opened", id=id, audio=1000 + id, audio_rate=AUDIO_RATE)
        if decoder == "captions" and spec["freq_hz"] < 3.75e6:
            words = [{"at": self.radio.at(self.now()), "text": w, "sure": s} for w, s in (("good", 0.9), ("<i>evening</i>", 0.2))]
            self.text("decoded", id=id, item={"decoder": "captions", "at": words[0]["at"], "freq_hz": spec["freq_hz"], "snr_db": None,
                                              "topic": "public_speech", "payload": {"type": "words", "words": words}})
        elif decoder == "captions":
            self.text("no_captions", id=id, why="This may be private.")

    def picture(self, id, width, lines, color):
        for y in range(lines):
            rgb = [v for x in range(width) for v in color(x / width, y)]
            self.text("decoded", id=id, item={"decoder": "sstv", "at": self.radio.at(self.now()), "freq_hz": 3_845_000, "snr_db": None,
                                              "topic": "ham_contact", "payload": {"type": "picture", "id": 1, "width": width, "line": y, "rgb": rgb}})

    def on_change(self, id, spec):
        if id in self.receivers:
            r = self.receivers[id]
            r["spec"], r["back"], r["ms"] = spec, 0, self.now() - self.late(id)

    def late(self, id):
        return self.station.late_ms if id in self.others else 0

    def on_elsewhere(self, id, places, play, only=None, still_here=False):
        if "elsewhere" not in self.station.features:
            return self.text("error", about=id, message="Only the owner can listen from elsewhere.")
        if not places:
            return self.end_elsewhere(id, None) or self.no_elsewhere(id, None)
        if id not in self.receivers:
            return self.text("error", about=id, message="That receiver is not open.")
        if any(self.station.meant(p) is None for p in places):
            picked = any(p.startswith("at:") for p in places if self.station.meant(p) is None)
            return self.text("error", about=id, message="That receiver is no longer on the map. Get the list again." if picked else "That place is not on the list.")
        shut = next((p for p in map(self.station.meant, places) if self.station.is_never(p["host"]) and p["id"] not in self.others.get(id, {"now": {}})["now"]), None)
        if shut:
            return self.text("error", about=id, message=f"{shut['name']}: address is on this station's list “Never use”, not connected.")
        spots = {self.station.meant(p)["id"]: p for p in places if p.startswith("at:")}
        only = only and (only if only == "ours" else self.station.meant(only)["id"])
        places = [self.station.meant(p)["id"] for p in places]
        r, old = self.receivers[id], self.others.get(id, {"now": {}})
        names = {p: self.station.meant(p)["name"] for p in places}
        ours = {"id": "ours", "name": "This station", "state": "ready", "why": None, "clear_db": 9.0, "share": 1.0}
        new = lambda p: {"id": p, "name": names[p], "state": "connecting", "why": None, "clear_db": None, "share": 0.0}
        self.others[id] = {"spots": {**old.get("spots", {}), **spots}, "play": play, "only": only, "why": None, "ends_in_s": None if still_here else old.get("ends_in_s"),
                           "now": {"ours": old["now"].get("ours", ours), **{p: old["now"].get(p) or new(p) for p in places}}}
        if not old["now"]:
            r["ms"] -= self.station.late_ms
        self.tell_elsewhere(id)

    def tell_elsewhere(self, id, places=None, odd=False, **more):
        """Say how it goes, with these changes to what was said last. `odd`: such as the real one never says."""
        o = self.others[id]
        o.update(more)
        for p, change in (places or {}).items():
            o["now"][p].update(change)
        (self.odd if odd else self.text)("elsewhere", id=id, play=o["play"], only=o["only"], why=o["why"], late_ms=self.station.late_ms, ends_in_s=o["ends_in_s"], places=list(o["now"].values()))

    def end_elsewhere(self, id, why):
        if self.others.pop(id, None):
            self.receivers[id]["ms"] = self.now()
            self.no_elsewhere(id, why)
            return True

    def no_elsewhere(self, id, why):
        self.text("elsewhere", id=id, play=None, only=None, why=why, late_ms=0, ends_in_s=None, places=[])

    def mind_never(self):
        """End those that are never to be used. They stay, to say why."""
        for id, o in list(self.others.items()):
            shut = [p for p in o["now"] if p != "ours" and self.station.is_never(self.station.meant(p)["host"])]
            self.tell_elsewhere(id, {p: {"state": "refused", "clear_db": None, "share": 0.0, "why": "Address is on this station's list “Never use” now, disconnected."} for p in shut})

    def mind_elsewhere(self):
        """Leave the places that are no longer on the list. The real one looks once a second."""
        there = {"ours", *(p["id"] for p in self.station.places)}
        for id, o in list(self.others.items()):
            back = {p: at for p, at in o["spots"].items() if p in o["now"] and p not in there and p != at}
            if back:  # picked on the map, kept, and taken off the list again
                o["now"] = {back.get(p, p): {**said, "id": back.get(p, p)} for p, said in o["now"].items()}
                o["only"] = back.get(o["only"], o["only"])
                self.tell_elsewhere(id)
            picked = {p: self.station.meant(p) for p in o["now"] if p.startswith("at:")}
            if picked:  # those stay, and one that is on the list now has its id and name
                there |= {p for p, now in picked.items() if now}
                new = {p: now["id"] for p, now in picked.items() if now}
                o["now"] = {new.get(p, p): {**said, **({"id": new[p], "name": picked[p]["name"]} if p in new else {})} for p, said in o["now"].items()}
                o["only"] = new.get(o["only"], o["only"])
                o["spots"].update({now: p for p, now in new.items()})
                if any(p != now for p, now in new.items()):
                    self.tell_elsewhere(id)
            if o["now"].keys() <= there:
                continue
            o["now"] = {p: said for p, said in o["now"].items() if p in there}
            if len(o["now"]) == 1:
                self.end_elsewhere(id, "None of these places is on the list any more. Disconnected.")
            else:
                o["only"] = o["only"] if o["only"] in there else None
                self.tell_elsewhere(id)

    def on_close(self, id):
        self.others.pop(id, None)
        if self.receivers.pop(id, None):
            self.text("closed", id=id, why="Closed by you.")

    def on_seek(self, seconds_ago):
        for id in list(self.others):
            self.end_elsewhere(id, "Other places can only be heard live, not while paused or back in time.")
        back = min(seconds_ago, self.station.history_s) * 1000
        if self.paused:
            self.paused = time.time() * 1000 - back  # as the real one does, it stays paused
        else:
            self.back = 0 if self.station.playheads_full else back
            if self.station.playheads_full and back:
                self.text("error", about=None, message="Too many people are listening back right now. Here is the live radio.")
        self.restart()

    def on_pause(self, on):
        if on:
            self.paused = self.now()
        else:
            self.back, self.paused = time.time() * 1000 - self.now(), None
        self.restart()

    def restart(self):
        for r in self.receivers.values():
            r["ms"], r["back"] = self.now(), 0
        self.text("playhead", at=self.radio.at(self.now()), live=not self.back and not self.paused, paused=bool(self.paused))

    def on_again(self, id, seconds):
        self.end_elsewhere(id, "Replay has only our own sound. Other places disconnected.")
        if id in self.receivers:
            r = self.receivers[id]
            r["back"], r["ms"] = seconds * 1000, self.now() - seconds * 1000

    def on_ask_band(self, band):
        s = self.station
        there = next((r for r in (s.radio, s.second) if r and r.band["id"] == band), None)
        if there:
            self.radio = there
            return self.arrive("you")
        others = [o for o in s.sessions if o is not self and o.open]
        if self.role == "owner" or not others:
            return s.move(band, "You")
        s.asks += 1
        for o in [self, *others]:
            o.text("band_asked", ask=s.asks, band=band, by="Visitor 1", seconds=20)
        s.pending = band

    def on_vote(self, ask, yes):
        s = self.station
        for o in s.sessions:
            o.text("band_answer", ask=ask, moved=yes, yes=int(yes), no=int(not yes))
        if yes:
            s.move(s.pending, "Visitor 1")

    def on_say(self, name, text):
        s = self.station
        if s.refuses:
            return self.text("error", about=None, message=s.refuses)
        s.lines.append({"id": len(s.lines) + 1, "name": name or "Visitor", "text": text, "at_ms": int(time.time() * 1000), "owner": self.role == "owner"})
        for o in s.sessions:
            o.text("said", lines=s.lines[-1:])

    def on_unsay(self, line):
        for o in self.station.sessions:
            o.text("unsaid", line=line)

    def on_search(self, query):
        item = {"decoder": "ft8", "at": self.radio.at(self.now() - 60_000), "freq_hz": 3.7e6, "snr_db": 3, "topic": "ham_contact",
                "payload": {"type": "message", "text": "CQ <b>K1ABC</b> FN42", "from": "K1ABC", "to": None, "position": {"lat": 42.5, "lon": -71, "radius_km": 80, "altitude_ft": None}}}
        self.text("results", query=query, hits=[item] if query == "k1abc" else [])
        self.text("earlier", items=[item])

    # ---- the generated signal
    def run(self):
        slot = second = fine = beat = trace = 0
        last = self.now()
        while self.open:
            time.sleep(0.02)
            if int(time.time()) != beat:
                beat = int(time.time())
                self.text("history", seconds=self.station.history_s)
            if self.paused or self.station.dead or self.station.silent:
                continue
            now = self.now() - self.station.late
            if self.view and not self.station.rowless and int(now / 100) != slot:
                slot = int(now / 100)
                self.row(slot * 100)
            if self.traces and int(now / 125) != trace:
                trace, (serial, spots) = int(now / 125), self.traces
                levels = digitals.trace(trace * 125, spots, self.radio.band, SIGNALS[self.radio.band["id"]], self.station.senders.values())
                self.frame(2, self.header(4, 0, len(levels), serial, trace * 125) + levels)
            if int(now / 50) != fine:
                fine = int(now / 50)
                for id, r in list(self.receivers.items()):
                    self.close_up(id, r, fine * 50)
            for id, r in list(self.receivers.items()):
                while r["ms"] < now - r["back"] - self.late(id):
                    self.sound(id, r)
                    # A replay runs a little fast until it has caught up.
                    r["ms"] += FRAME * 1000 / AUDIO_RATE * (1.25 if r["back"] else 1)
                r["back"] = max(0, r["back"] - (now - last) * 0.25)
            last = now
            if int(now / 1000) != second:
                second = int(now / 1000)
                self.each_second(now)
        if self in self.station.sessions:
            self.station.sessions.remove(self)

    def each_second(self, now):
        at, signals = self.radio.at(now), SIGNALS[self.radio.band["id"]]
        self.text("signals", at=at, signals=[{"freq_hz": f, "low_hz": a, "high_hz": b, "snr_db": snr + (1.5 * math.sin(now / 700 + f) if mode in ("usb", "lsb") and f not in STEADY else 0), "mode": mode, "decoder": decoder, "name": name, "why": ["speech rhythm"]}
                                            for f, a, b, mode, decoder, name, snr in signals + self.narrow()])
        for s in self.sent():
            if heard := s.heard(int(now / 1000)):
                payload, ago = heard
                self.text("decoded", id=None, item={"decoder": s.decoder, "at": self.radio.at(now - ago * 1000), "freq_hz": s.hz, "snr_db": s.snr - 20, "topic": s.topic, "payload": payload})
        for id, r in list(self.receivers.items()):
            if r["decoder"] not in (None, "sstv", "fax"):  # those send pictures, which letters would push out of the window
                r["letters"] += 1
                item = {"decoder": r["decoder"], "at": at, "freq_hz": r["spec"]["freq_hz"], "snr_db": None, "topic": "ham_contact",
                        "payload": {"type": "stream", "text": ["CQ ", "<img src=x onerror=alert(1)> ", "TEST ", "DE ", "K1ABC "][r["letters"] % 5]}}
                self.text("decoded", id=id, item=item)

    def sent(self):
        """The digital signals on this band."""
        return [s for s in self.station.senders.values() if self.radio.band["low_hz"] <= s.hz <= self.radio.band["high_hz"]]

    def narrow(self):
        """Those that the finder of signals lists, too."""
        found = [(s, *digitals.LISTED[s.decoder]) for s in self.sent() if s.decoder in digitals.LISTED]
        return [(s.hz, a, b, "cw", decoder, None, s.snr) for s, a, b, decoder in found]

    def header(self, kind, codec, count, stream, ms):
        at = self.radio.at(ms)
        return struct.pack("<BBHIIQ", kind, codec, count, stream, at["epoch"], at["sample"])

    def close_up(self, id, r, ms):
        spec = r["spec"]
        middle, half = spec["freq_hz"] + (spec["low_hz"] + spec["high_hz"]) / 2, max(6000, 3.6 * (spec["high_hz"] - spec["low_hz"])) / 2
        self.row(ms, (middle - half, middle + half, 512), 3, 1000 + id)

    def row(self, ms, view=None, kind=1, stream=0):
        low, high, columns = view or self.view
        per, noise = (high - low) / columns, NOISE
        if self.station.grain is not None and kind == 1:
            bins = max(1, round(per / 25))
            noise = self.station.grain.get(bins) or self.station.grain.setdefault(bins, strongest(bins))
        start = random.randrange(len(noise) - columns)
        levels = bytearray(noise[start:start + columns])
        for f, a, b, mode, _, _, snr in SIGNALS[self.radio.band["id"]] + self.station.unlisted:
            if mode in ("usb", "lsb") and math.sin(ms / 2250 + f) < -0.6 or mode == "cw" and int(ms / 200) % 3 == 0:
                continue
            i, j = int((f + a - low) / per), int((f + b - low) / per)
            for x in range(max(0, i), min(columns, max(i + 1, j))):
                levels[x] = min(255, 46 + int(snr * 1.7 * random.uniform(0.6, 1)))
        for s in self.sent():
            for a, b in s.tones(ms):
                for x in range(max(0, int((a - low) / per)), min(columns, int((b - low) / per) + 1)):
                    levels[x] = max(levels[x], min(255, 46 + int(s.snr * 1.7)))
        if s_lift := self.station.lift:
            levels = bytearray(min(255, v + s_lift) for v in levels)
        self.frame(2, self.header(kind, 0, columns, stream, ms) + bytes(levels) + struct.pack("<dd", low, high))

    def sound(self, id, r):
        """A steady 440 Hz tone, so gaps and clicks are easy to measure."""
        samples = []
        for _ in range(FRAME):
            samples.append(int(9000 * math.sin(r["phase"])))
            r["phase"] = (r["phase"] + 2 * math.pi * 440 / AUDIO_RATE) % (2 * math.pi)
        data, r["index"] = adpcm(samples, r["index"])
        codec = 1
        if self.station.stereo and r["spec"].get("stereo") or self.others.get(id, {}).get("play") == "beside":
            # All of it on the left: half the difference is the same as the middle.
            more, r["side"] = adpcm(samples, r["side"])
            data, codec = data + more, 2
        if self.drop_audio > 0:
            self.drop_audio -= 1
            return
        self.frame(2, self.header(2, codec, FRAME, 1000 + id, r["ms"]) + data)


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    sent = b""

    def log_message(self, *args):
        pass

    def end_headers(self):
        # A connection that stays open would go on talking to this station after a new one took its place.
        if self.path != "/ws":
            self.send_header("Connection", "close")
        super().end_headers()

    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        if path == "/ws":
            return self.websocket()
        if path in self.server.station.lost:
            return self.answer(404, b"Not found")
        if path == "/api/radios":
            return self.answer(200, json.dumps(self.server.station.radios()).encode())
        if path == "/api/radios/find":
            return self.answer(200, json.dumps(self.server.station.finder()).encode())
        if path == "/api/radios/program":
            return self.answer(200, json.dumps(self.server.station.programs()).encode())
        if path == "/api/station":
            return self.answer(200, json.dumps(self.server.station.about).encode())
        if path == "/api/options":
            return self.answer(200, json.dumps(self.server.station.optioned()).encode())
        if path == "/api/elsewhere":
            station = self.server.station
            station.places_asked += 1
            if urllib.parse.urlparse(self.path).query == "choosing":
                station.places_chosen += 1
            elif station.places_chosen and station.places_learn:
                station.places_wait -= 1
                if station.places_wait <= 0:
                    station.places_bands, station.places_learn = station.places_learn, None
            return self.answer(503, b"Not now.") if station.places_away else self.answer(200, json.dumps(station.elsewhere()).encode()) if station.role == "owner" or "elsewhere" in station.features else self.answer(401, b"Sign in as the owner first.")
        if path == "/api/elsewhere/visitors":
            station = self.server.station
            return self.answer(200, json.dumps(station.visitors).encode()) if station.role == "owner" else self.answer(401, b"Sign in as the owner first.")
        if path == "/api/elsewhere/never":
            station = self.server.station
            return self.answer(200, json.dumps({"revision": station.never_revision, "hosts": station.never_hosts}).encode()) if station.role == "owner" else self.answer(401, b"Sign in as the owner first.")
        if path == "/api/kept":
            return self.answer(200, json.dumps(self.server.station.keeping()).encode())
        if path == "/api/overview":
            self.server.station.looked_over += 1
            return self.answer(200, json.dumps(self.server.station.overview()).encode()) if self.server.station.role == "owner" else self.answer(401, b"Sign in as the owner first.")
        if path == "/api/changes":
            return self.answer(200, json.dumps(self.server.station.changes).encode()) if self.server.station.role == "owner" else self.answer(401, b"Sign in as the owner first.")
        if path == "/api/deeds":
            return self.answer(200, json.dumps({"deeds": self.server.station.deeds, "days": 30, "most": 1000}).encode())
        if path == "/api/listeners":
            self.server.station.asked_guests += 1
            return self.answer(200, json.dumps(self.server.station.listeners()).encode())
        if path == "/api/people":
            return self.answer(200, json.dumps({"people": self.server.station.people, "made": None}).encode())
        if path == "/api/door":
            return self.answer(200, json.dumps(self.server.station.door).encode())
        if path == "/api/links":
            return self.answer(200, json.dumps(self.server.station.linked()).encode())
        if path == "/api/links/follow":
            return self.follow()
        if path == "/api/heard":
            self.server.station.day_asked += 1
            return self.answer(503, b"Not now.") if self.server.station.day_away else self.answer(200, json.dumps(self.server.station.heard()).encode())
        if path == "/api/always":
            return self.answer(200, json.dumps(self.server.station.always).encode())
        if path == "/api/guide":
            return self.answer(200, b"[]" if self.server.station.no_guide else json.dumps([{"name": "Radio <b>One</b>", "freq_hz": 3_900_000, "mode": "AM", "language": "English", "target": "North America", "from": 0, "to": 1440, "days": 127}]).encode())
        if path == "/api/bookmarks":
            return self.answer(200, json.dumps(self.server.station.bookmarks).encode())
        if path == "/api/map":
            return self.answer(200, json.dumps({"grid": "FN42", "detail": {"7-38-47": "0123456789ab", "../secret": "0123456789ab"}, "markers": self.server.station.marked()}).encode())
        if path == "/api/markers":
            self.server.station.markers_asked += 1
            return self.answer(200, json.dumps(self.server.station.markers).encode())
        if path == "/map/7-38-47.bin":
            self.server.station.map_asked += 1
            return self.answer(200, map_piece())
        if path == "/api/themes":
            return self.answer(200, json.dumps(self.server.station.offered()).encode())
        if path == "/help.json":
            topics = self.server.station.topics or {f.name: f.read_text(encoding="utf-8") for f in sorted((WEB / "help").glob("*.md"))}
            return self.answer(200, json.dumps(topics).encode(), "application/json; charset=utf-8")
        name = path.lstrip("/") or "index.html"
        if name == "index.html":
            try:
                self.server.page = page().resolve()
            except Broken as why:
                print(why, file=sys.stderr, flush=True)
                return self.answer(500, str(why).encode())
        # The topics are not among them: they go out only together, as /help.json, as from the server.
        file = (self.server.page / name).resolve()
        found = file.is_file() and file.is_relative_to(self.server.page)
        if path.startswith("/api/gallery"):
            owner, query = self.server.station.role == "owner", urllib.parse.urlparse(self.path).query
            if path == "/api/gallery":
                return self.answer(200, json.dumps(self.server.station.kept(query, owner)).encode())
            found = next((i for i in self.server.station.gallery if str(i["id"]) == path[13:] and (owner or i["kind"] == "picture")), None)
            if not found:
                return self.answer(404, b"There is nothing here.")
            return self.answer(200, wav(2) if found["kind"] == "recording" else png(320, 240, (200, 80, 20 * found["id"])), "audio/wav" if found["kind"] == "recording" else "image/png")
        body = file.read_bytes() if found else b"Not found"
        if name.startswith("themes/"):
            _, slug, piece = name.split("/")
            body = self.server.station.themes.get(slug, {}).get(piece)
            found, body = body is not None, body or b"Not found"
        self.send_response(200 if found else 404)
        self.send_header("Content-Type", mimetypes.guess_type(name)[0] or "text/plain" if found else "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Content-Security-Policy", POLICY)
        self.end_headers()
        self.wfile.write(body)

    def follow(self):
        """Says which receiver is chosen each time that changes."""
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.close_connection, last = True, None
        while self.server.station.sessions:
            if self.server.station.link != last:
                last = self.server.station.link
                seen("Api['GET /api/links/follow']['answer']", json.dumps(last))
                self.wfile.write(f"data: {json.dumps(last)}\n\n".encode())
            time.sleep(0.02)

    def taken(self):
        """What the page sent with its question."""
        self.sent = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        return self.sent

    def note(self, status, answer):
        """What a route took and gave, if all went well, as crates/server/tests/seen/mod.rs does it."""
        path, slug = self.path.partition("?")[0], "/api/themes/"
        if not path.startswith("/api/") or not 200 <= status < 300:
            return
        route = f"{self.command} {slug + '{slug}' if path.startswith(slug) else path}"
        for which, words in (("body", self.sent), ("answer", b"" if path in self.server.station.odd else answer)):
            try:
                seen(f"Api['{route}']['{which}']", json.dumps(json.loads(words)))
            except ValueError:  # a file, or nothing
                pass

    def answer(self, status, body, kind="text/plain", **more):
        self.note(status, body)
        self.send_response(status)
        for name, value in more.items():
            self.send_header(name.replace("_", "-"), value)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_PATCH(self):
        self.do_PUT()

    def do_PUT(self):
        change = json.loads(self.taken())
        if self.path == "/api/options":
            return self.answer(*self.server.station.set_option(change))
        if self.path == "/api/elsewhere":
            return self.answer(*self.server.station.set_places(change))
        if self.path == "/api/elsewhere/visitors":
            return self.answer(*self.server.station.set_visitors(change))
        if self.path == "/api/elsewhere/never":
            return self.answer(*self.server.station.set_never(change))
        if self.path == "/api/kept":
            station = self.server.station
            if station.keep[change["id"]] != change["was"]:
                return self.answer(409, b"These settings were changed somewhere else meanwhile.")
            station.keep = {**station.keep, change["id"]: change["now"]}
            return self.answer(200, json.dumps(station.keeping()).encode())
        if self.path == "/api/door":
            if self.command == "PATCH":
                rules = self.server.station.door["rules"]
                if any(rules[k] != change["was"].get(k) for k in change["now"]):
                    return self.answer(409, b"These settings were changed somewhere else meanwhile.")
                change = {**rules, **change["now"]}
            if change["which"] == "only" and not change["countries"]:
                return self.answer(422, b"Choose the countries to let in first.")
            self.server.station.door = {**self.server.station.door, "rules": change}
            return self.answer(200, json.dumps(self.server.station.door).encode())
        if self.path == "/api/station/secrets":
            self.server.station.told.update(change)
            self.server.station.about["secrets"].update({key: bool(value) for key, value in change.items()})
            return self.answer(200, json.dumps(self.server.station.about).encode())
        if self.path != "/api/station":
            return self.answer(*self.server.station.set_up(change))
        if self.command == "PATCH":
            station = self.server.station.about["station"]
            if any((station.get(k) or None) != (change["was"].get(k) or None) for k in change["now"]):
                return self.answer(409, b"These settings were changed somewhere else meanwhile.")
            change = {**station, **change["now"]}
        if change["mqtt"] and not change["mqtt_host"]:
            return self.answer(422, b"say where the MQTT broker is first")
        if change["pskreporter"] and not (change["call"] and change["grid"]):
            return self.answer(422, b"reports need a call sign and a grid square")
        self.server.station.about["station"] = change
        self.answer(200, json.dumps(self.server.station.about).encode())

    def do_POST(self):
        """The real server's way of signing in, with the key "letmein", or as Hana with "seven quiet geese"."""
        body = self.taken()
        if self.path == "/api/elsewhere/map":
            station = self.server.station
            station.lists_asked = [*station.lists_asked, json.loads(body)]
            time.sleep(station.lists_late)
            if station.role != "owner" and "elsewhere" not in station.features or station.lists_away:
                return self.answer(502 if station.lists_away else 401, b"Not now.")
            return self.answer(200, json.dumps({**station.lists, **json.loads(body)}).encode())
        if self.path == "/api/listeners":
            change, all = json.loads(body), self.server.station.guests
            if change["do"] == "send_away":
                all["here"] = [p for p in all["here"] if p["id"] != change["id"]]
                all["blocked"] += [["10.0.0.9", {"until_ms": None}]] if change.get("hours") == 0 else []
            else:
                all["blocked"] = []
            return self.answer(200, json.dumps(self.server.station.listeners()).encode())
        if self.path == "/api/people":
            change, station = json.loads(body), self.server.station
            station.asked_people = station.asked_people + [change]
            if change["do"] == "add" and change["key"] and len(change["key"]) < 12:
                return self.answer(422, b"A pass-phrase needs at least 12 letters.")
            people = [p for p in station.people if change["do"] != "remove" or p["id"] != change["id"]]
            if change["do"] == "add":
                people = people + [{"id": len(people) + 1, "name": change["name"], "rank": change["rank"], "since_ms": 1.7e12, "here": False, "without": []}]
            made = {"name": people[-1]["name"], "key": "abcde-fghij-kmnpq"} if change["do"] in ("add", "new_key") and not change["key"] else None
            station.people = [{**p, "rank": change["rank"]} if change["do"] == "set_rank" and p["id"] == change["id"] else p for p in people]
            if change["do"] == "set_right":
                rest = lambda p: [r for r in p["without"] if r != change["right"]] + [change["right"]] * (not change["may"])
                station.people = [{**p, "without": rest(p)} if p["id"] == change["id"] else p for p in station.people]
                for s in [s for s in station.sessions if s.helper]:
                    s.text("features", features=station.features + station.rights())
            return self.answer(200, json.dumps({"people": station.people, "made": made}).encode())
        if self.path == "/api/door/countries":
            station = self.server.station
            if not body.startswith(b"CQC1"):
                return self.answer(422, b"That file was not made by tools/countries.py.")
            station.door = {**station.door, "list": {"day": 20260131, "entries": 5, "codes": ["DE", "FR", "NZ"]}, "you": {**station.door["you"], "country": "FR"}}
            return self.answer(200, json.dumps(station.door).encode())
        if self.path == "/api/links":
            change, station = json.loads(body), self.server.station
            late, station.late_link = station.late_link, 0
            time.sleep(late)
            if change["do"] == "choose":
                old = station.link["chosen"]
                if old and old["id"] == change["id"] and change["seen"] < station.link["steered"]:
                    return self.answer(409, json.dumps(station.linked()).encode())
                station.link = {**station.link, "chosen": {"id": change["id"], "spec": change["spec"]}}
            elif change["do"] == "release":
                station.link = {**station.link, "chosen": None}
            else:
                station.sound = {"token": "fresh", "used": 0}
            return self.answer(200, json.dumps(station.linked()).encode())
        if self.path == "/api/kept":
            station, gone = self.server.station, json.loads(body)["clear"]
            station.cleared = station.cleared + gone
            station.held = {**station.held, **{id: (0, 0) for id in gone}}
            if "heard" in gone:
                station.day, station.volume = (), station.volume + 1
            return self.answer(200, json.dumps(station.keeping()).encode())
        if self.path == "/api/backup":
            station = self.server.station
            if self.headers.get("Origin") != f"http://{self.headers['Host']}":
                return self.answer(403, b"This page may not do that.")
            station.copies += 1
            return self.answer(*station.copy, "application/x-tar", Content_Disposition='attachment; filename="cqusdr-settings-2026-12-27.tar"', X_Left_Out=str(station.left_out))
        if self.path == "/api/heard":
            station = self.server.station
            station.day, station.volume = (), station.volume + (json.loads(body) == {"do": "forget"})
            return self.answer(200, b'{"forgotten": true}')
        if self.path == "/api/gallery":
            gone = json.loads(body)["remove"]
            self.server.station.gallery = [i for i in self.server.station.gallery if i["id"] not in gone]
            return self.answer(200, b"")
        if self.path == "/api/bookmarks":
            change, all = json.loads(body), self.server.station.bookmarks
            for e in change.get("edit", []):
                if e["was"] not in all:
                    return self.answer(409, f"Somebody else changed or removed {e['was']['name']} meanwhile.".encode())
                all[all.index(e["was"])] = e["now"]
            all[:] = [b for b in all if not any(same_one(b, o) for o in change.get("remove", []) + change.get("add", []))] + change.get("add", [])
            return self.answer(200, json.dumps(all).encode())
        if self.path == "/api/markers":
            change, station = json.loads(body), self.server.station
            time.sleep(station.slow_markers)
            if any(m["name"] == "Refused" for m in change.get("put", [])):
                return self.answer(422, b"There is room for 2000 markers. Remove some first.")
            if any(m.get("id") and m["id"] not in [o["id"] for o in station.markers] for m in change.get("put", [])):
                return self.answer(422, b"Someone removed that marker meanwhile.")
            station.markers = [m for m in station.markers if m["id"] not in change.get("remove", []) and not (change.get("remove_from_files") and m.get("from_file_ms"))]
            station.mark(change.get("put", []))
            return self.answer(200, json.dumps(station.markers).encode())
        if self.path == "/api/markers/import":
            rows = [line.split(",") for line in body.decode().splitlines()[1:]]
            self.server.station.mark([{"name": name, "kind": "receiver", "lat": float(lat), "lon": float(lon)} for name, lat, lon in rows], from_file_ms=1)
            return self.answer(200, json.dumps({"new": len(rows), "known": 0, "left_out": 1, "too_many": 0}).encode())
        if self.path.startswith("/api/themes?name="):
            name, station = urllib.parse.unquote(self.path.split("=")[1]).removesuffix(".etheme"), self.server.station
            if not body.startswith(b"\x1f\x8b"):
                return self.answer(422, b"That is not an Enlightenment theme.")
            station.themes["made-up"] = {"theme.json": json.dumps(made_up_theme(name)).encode(), "edge.png": png(8, 8, (230, 220, 190, 255)), "shut.png": png(12, 12, (190, 40, 40, 255))}
            return self.answer(200, json.dumps({"slug": "made-up", "notes": ["1 picture is <b>missing</b>."], "themes": station.offered()}).encode())
        if self.path == "/api/check":
            station = self.server.station
            if station.role != "owner":
                return self.answer(401, b"Sign in as the owner first.")
            station.checks += 1
            time.sleep(station.check_takes)
            return self.answer(200, json.dumps(station.found_out).encode())
        if self.path == "/api/radios/find":
            station = self.server.station
            station.looked, station.polls = station.looked + [json.loads(body)["interrupt"]], 0
            return self.answer(200, json.dumps(station.finder()).encode())
        if self.path == "/api/radios/program":
            self.server.station.restarts += json.loads(body)["restart"] in self.server.station.programs()
            return self.answer(200, json.dumps(self.server.station.programs()).encode())
        if self.path == "/api/bookmarks/repeaters":
            if not body.startswith(b"Call"):
                return self.answer(422, b"That file has no table of repeaters.")
            found = [{"name": f"K1ABC <b>{n}</b>", "freq_hz": 146_000_000 + n * 20_000, "mode": "FM", "km": n * 20} for n in range(1, 6)]
            return self.answer(200, json.dumps({"found": found, "left_out": 2, "known": 0, "too_many": 0, "needs_grid": False}).encode())
        if self.path == "/api/radios/import":
            radios = json.loads(json.dumps(self.server.station.setup))
            for n in range(16):
                mhz = 402 if n == 15 else n + 8
                radios["radios"][0]["bands"].append({"id": f"b{n}", "name": f"Band {n}", "low_hz": mhz * 1e6, "high_hz": (mhz + .4) * 1e6, "center_hz": (mhz + .2) * 1e6,
                                                     "rate": RATE, "owner_only": n == 3, "segments": [], "background": []})
            return self.answer(200, json.dumps({"radios": radios, "notes": ["16 new bands for <b>Test radio</b>."]}).encode())
        who = "" if self.path == "/api/sign-out" else {'{"key": "letmein"}': "yes", '{"key": "seven quiet geese", "name": "Hana"}': "helper"}.get(json.dumps(json.loads(body), sort_keys=True))
        good, answer = who is not None, b"" if who is not None else b"That is not the owner's key."
        self.note(204 if good else 401, answer)
        self.send_response(204 if good else 401)
        if self.path == "/api/sign-out":
            for s in [s for s in self.server.station.sessions if s.signed_in]:
                s.end("You signed out.")
        if good:
            self.send_header("Set-Cookie", f"signed-in-{self.server.server_port}={who}; Path=/; HttpOnly; SameSite=Strict")
        else:
            self.send_header("Content-Length", str(len(answer)))
        self.end_headers()
        self.wfile.write(answer)

    def do_DELETE(self):
        self.server.station.themes.pop(self.path.removeprefix("/api/themes/"), None)
        self.answer(200, json.dumps(self.server.station.offered()).encode())

    def websocket(self):
        if self.server.station.away:
            return self.answer(503, b"Not now.")
        key = self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
        self.send_response(101)
        self.send_header("Upgrade", "websocket")
        self.send_header("Connection", "Upgrade")
        self.send_header("Sec-WebSocket-Accept", base64.b64encode(hashlib.sha1(key.encode()).digest()).decode())
        self.end_headers()
        self.close_connection = True
        signed_in = (self.headers.get("Cookie", "") + ";").partition(f"signed-in-{self.server.server_port}=")[2].partition(";")[0]
        Session(self.server.station, self.connection, "" if self.server.station.forgets else signed_in).read(self.rfile)


class Server(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = allow_reuse_address = True

    def handle_error(self, request, client_address):
        if not isinstance(sys.exc_info()[1], OSError):
            super().handle_error(request, client_address)

    def __init__(self, port, themes=None, **station):
        super().__init__(("127.0.0.1", port), Handler)
        self.station = Station(**station)
        self.station.offer(themes)
        self.page = page().resolve()
        threading.Thread(target=self.serve_forever, daemon=True).start()

    def stop(self):
        """Go away like a crashed server: every connection breaks."""
        for s in list(self.station.sessions):
            s.open = False
            s.sock.close()
            try:
                s.sock.shutdown(2)
            except OSError:
                pass
        self.shutdown()
        self.server_close()


if __name__ == "__main__":
    sys.modules["standin"] = sys.modules[__name__]
    many = {"band": "20m", "digital": True} if os.environ.get("DIGITAL") else {}
    if many:
        digitals.twenty()
    try:
        page()
    except Broken as why:
        sys.exit(str(why))
    Server(int(sys.argv[1]) if len(sys.argv) > 1 else 8099, themes=sys.argv[2] if len(sys.argv) > 2 else None, features=[], **many)
    threading.Event().wait()
