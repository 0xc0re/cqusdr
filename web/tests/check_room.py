"""Whether a page that stays open for days gives back what it took: three days, each with far more than
a real one brings, in a minute. Clocks are set ahead on both sides, so everything grows old as it would."""
import json, random, time
import standin
from browser import Page, check, finish, fresh, server, session, until

DAY = 24 * 3600
DECODERS = ["ft8", "ft4", "wspr", "js8", "jt65", "jt9", "fst4", "q65", "msk144", "aprs", "packet", "ais", "adsb", "uat", "vdl2", "hfdl", "acars", "rs41", "meshtastic", "lora", "sensors", "psk31", "rtty", "morse", "voice"]


class Clock:
    """The station's clock."""
    ahead = 0
    sleep, monotonic = staticmethod(time.sleep), staticmethod(time.monotonic)

    @classmethod
    def time(cls):
        return time.time() + cls.ahead


standin.time = Clock
AHEAD = """(() => { window.ahead = 0;
    const run = performance.now.bind(performance), day = Date.now.bind(Date), Real = Date;
    performance.now = () => run() + ahead;
    window.Date = class extends Real { constructor(...a) { super(...(a.length ? a : [day() + ahead])); } static now() { return day() + ahead; } };
})();"""


def later(page, seconds):
    """Let time pass for the station and the page."""
    Clock.ahead += seconds
    page.js(f"void (window.ahead += {seconds * 1000})")


def objects(page, kind):
    """How many of these there are, in the page or only held by something, and what canvases of them hold in megabytes."""
    made = page.call("Runtime.evaluate", expression=f"{kind}.prototype")["result"]["objectId"]
    all = page.call("Runtime.queryObjects", prototypeObjectId=made)["objects"]["objectId"]
    count = "function () { return [this.length, this.reduce((sum, c) => sum + (c.width * c.height * 4 || 0), 0) / 1e6]; }"
    told = page.call("Runtime.callFunctionOn", objectId=all, functionDeclaration=count, returnByValue=True)["result"]["value"]
    page.call("Runtime.releaseObject", objectId=all)
    return told


def look(page):
    """What the page holds, after everything that nobody needs was thrown away."""
    page.js("window.gc?.()")
    for again in range(3):
        page.call("HeapProfiler.collectGarbage")
        time.sleep(0.2)
    have = {m["name"]: m["value"] for m in page.call("Performance.getMetrics")["metrics"]}
    canvases, pixels = objects(page, "HTMLCanvasElement")
    return {"heap": round(have["JSHeapUsedSize"] / 1e6, 1), "nodes": int(have["Nodes"]), "listeners": int(have["JSEventListeners"]), "canvases": canvases, "pictures": round(pixels)}


def item(kind, hz, payload, ms, topic="ham_contact"):
    return {"decoder": kind, "at": server_session().radio.at(ms), "freq_hz": hz, "snr_db": -5, "topic": topic, "payload": payload}


def server_session():
    return session(server)


def call():
    return random.choice("KNWG") + str(random.randrange(10)) + "".join(random.choice("ABCDEFGHIJKLMNOPQRSTUVWXYZ") for _ in range(3))


def drained(page, mark):
    """Wait until the page has read everything that was sent to it, of which this is the last."""
    server_session().text("listeners", count=mark)
    return until(lambda: page.js("import('/state.js').then((m) => m.station.listeners)") == mark, 60)


def receivers(page, *wanted):
    before = set(server_session().receivers)
    page.js("import('/receivers.js').then((m) => { " + " ".join(f"m.add({{ mode: '{mode}', f: {f} }});" for mode, f in wanted) + " })")
    # One that is still there from before is none of them.
    until(lambda: len(set(server_session().receivers) - before) >= len(wanted), 20)
    return {r["decoder"]: id for id, r in server_session().receivers.items()}


def close_all(page):
    page.js("import('/receivers.js').then((m) => { for (const r of [...m.receivers]) r.acts.remove(); })")
    page.js("import('/windows.js').then((m) => { for (const s of m.sides) if (s.on) s.close(); })")
    until(lambda: not server_session().receivers)
    time.sleep(0.4)


def a_day(page, n, much):
    """Everything there is, far too much of it, and then a night."""
    ids = receivers(page, ("LSB", 3600), ("SSTV", 3845), ("PSK31", 3580.4))
    s = server_session()
    for i in range(much):
        now = Clock.time() * 1000 - 20_000 + i
        for kind in DECODERS:
            who, hz = call(), 3.55e6 + random.randrange(400_000)
            place = {"lat": random.uniform(-60, 60), "lon": random.uniform(-170, 170), "radius_km": 1, "altitude_ft": None}
            s.text("decoded", id=None, item=item(kind, hz, {"type": "message", "text": f"CQ {who} {i}", "from": who, "to": None, "position": place}, now))
        for k in range(20):
            s.text("decoded", id=None, item=item("cwskim", 3.55e6 + random.randrange(20_000) * 20, {"type": "stream", "text": "TEST"}, now))
    caption = next(id for id, r in s.receivers.items() if r["decoder"] == "captions")
    for i in range(much):
        words = [{"at": s.radio.at(Clock.time() * 1000), "text": f" word{k}", "sure": 0.9} for k in range(12)]
        s.text("decoded", id=caption, item=item("captions", 3.6e6, {"type": "words", "words": words}, Clock.time() * 1000 - 3e6 + i * 13_000, "public_speech"))
    for i in range(30):
        for y in (0, 4000):  # as tall as a satellite's
            s.text("decoded", id=ids["sstv"], item=item("sstv", 3.845e6, {"type": "picture", "id": n * 1000 + i, "width": 1800, "line": y, "rgb": [i * 8 % 256] * 5400}, Clock.time() * 1000))
    check(f"day {n + 1}: everything arrived", drained(page, 1000 + n))
    page.js("for (const id of ['savedb', 'chatb', 'kitb', 'actb', 'memb', 'galb', 'log']) { document.getElementById(id).click(); }")
    time.sleep(1.5)
    most = look(page)
    for i in range(12):
        close_all(page)
        receivers(page, ("LSB", 3700), ("PSK31", 3580.4), ("SSTV", 3845))
    for i in range(20):
        server.station.move("40m" if i % 2 == 0 else "80m", "the owner")
        time.sleep(0.05)
    time.sleep(0.5)
    close_all(page)
    time.sleep(11)  # it tidies up every ten seconds
    left = look(page)
    later(page, DAY + 60)
    time.sleep(11)
    return most, left, look(page)


fresh("owner", features=["captions", "chat", "gallery", "search", "world"])
page = Page(before=AHEAD)
for domain in ("Performance", "HeapProfiler"):
    page.call(f"{domain}.enable")
MUCH = 300
days, closed = [], []
for n in range(3):
    most, left, after = a_day(page, n, MUCH)
    days.append(after)
    closed.append(left)
    print(f"day {n + 1}: at its fullest {json.dumps(most)}, all closed {json.dumps(left)}, the morning after {json.dumps(after)}", flush=True)
first, last = days[0], days[-1]
check("a page open for days holds no more in the end", last["heap"] < first["heap"] * 1.15 + 2, f"{first} {last}")
check("a day later nearly nothing is left", last["heap"] < 8 and last["nodes"] < 6000 and last["canvases"] < 20 and last["pictures"] < 100, f"{last}")
check("closing the windows gives back what was in them, but for the latest pictures and captions", all(c["canvases"] < 25 and c["pictures"] < 260 for c in closed), f"{closed}")
check("nor more elements, listeners and pictures", last["nodes"] < first["nodes"] * 1.1 + 200 and last["listeners"] < first["listeners"] * 1.05 + 20 and last["canvases"] <= first["canvases"] + 2, f"{first} {last}")
kept = page.js("""import('/history.js').then((h) => {
    const row = new Uint8Array(4096).fill(60), from = Date.now() - 864e5;
    for (let i = 0; i < 40000; i++) h.addRow(from + i * h.ROW_MS, 3550, 3950, row, 36000);
    const out = new Float32Array(100);
    return [h.taken() / 1e6, h.sampleRow(h.slotOf(from + 39999 * h.ROW_MS), 3600, 100, out), h.sampleRow(h.slotOf(from), 3600, 100, out)];
})""")
check("the rows of the waterfall have a limit by size, and the first go first", kept[0] <= 96 and kept[1] and not kept[2], f"{kept}")
tape = page.js("""Promise.all([import('/audio.js'), import('/clock.js')]).then(([a, { epoch, rateOf }]) => new Promise((done) => {
    const { id } = epoch(), per = rateOf(id) / 12000;
    a.openStream(999, 5999, 12000);
    a.startTape(999, async (file) => { const all = new Int16Array(await file.slice(44).arrayBuffer()); done([file.size, all.length, all.findIndex((v, i) => Math.abs(v - 100 * Math.floor(i / 12000)) > 1)]); });
    for (let s = 0; s < 150; s++) a.onAudio({ stream: 5999, at: { epoch: id, sample: s * 12000 * per }, samples: new Float32Array(12000).fill(s * 100 / 32767) });
    a.closeStream(999);
}))""")
check("a long recording is in one piece, though it is put away every minute", tape == [44 + 150 * 24000, 150 * 12000, -1], tape)
# Two minutes in mono, one in stereo: all of it becomes pairs, and the wound-up part is not lost.
tape = page.js("""Promise.all([import('/audio.js'), import('/clock.js')]).then(([a, { epoch, rateOf }]) => new Promise((done) => {
    const { id } = epoch(), per = rateOf(id) / 12000;
    a.openStream(998, 5998, 12000);
    a.startTape(998, async (file) => {
        const head = new DataView(await file.slice(0, 44).arrayBuffer()), all = new Int16Array(await file.slice(44).arrayBuffer()), at = (s) => [...all.slice(s * 24000 + 12000, s * 24000 + 12002)];
        done([file.size, head.getUint16(22, true), head.getUint32(40, true), at(0), at(100), at(170)]);
    });
    for (let s = 0; s < 180; s++) a.onAudio({ stream: 5998, at: { epoch: id, sample: s * 12000 * per }, samples: new Float32Array(12000).fill(1000 / 32767), side: s < 120 ? null : new Float32Array(12000).fill(400 / 32767) });
    a.closeStream(998);
}))""")
near = lambda pair, want: all(abs(a - b) <= 2 for a, b in zip(pair, want))
check("one that turns to stereo has both channels all along", tape[:3] == [44 + 180 * 48000, 2, 180 * 48000] and near(tape[3], [1000, 1000]) and near(tape[4], [1000, 1000]) and near(tape[5], [1400, 600]), tape)
page.clean("days")
finish()
