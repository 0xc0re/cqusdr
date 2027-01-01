"""Fine traces of single signals: asking for them, keeping them, and drawing them; and the digital signals of the station that stands in."""
from browser import *
from digital import twenty

twenty()
MODULES = "Promise.all(['traces', 'clock', 'heard', 'tones', 'connection'].map((n) => import(`/${n}.js`))).then(([t, c, h, o, n]) => { Object.assign(window, { t, c, h, o, n }); })"
asked = lambda: sent(server, lambda m: "spots" in m) if server.station.sessions else []
SPOTS = "[{ key: 'psk', f: 14070.42, wide: 200 }, { key: 'cw', f: 14025.1, wide: 400 }, { key: 'ft8', f: 14074.437, wide: 200 }, { key: 'none', f: 14340, wide: 200 }, { key: 'off', f: 14400, wide: 200 }]"
# Where the light is in a trace: how bright its middle and its upper edge are, by the newest three quarters.
LIGHT = """(key, seconds = 4) => { const c = window.cv ??= document.body.appendChild(Object.assign(document.createElement('canvas'), { width: 160, height: 48 }));
    const to = c_.playhead() - 400, there = t.drawTrace(c, key, to - seconds * 1000, to), d = c.getContext('2d').getImageData(0, 0, 160, 48).data;
    const at = (y0, y1) => { let n = 0, sum = 0; for (let y = y0; y < y1; y++) for (let x = 40; x < 150; x++) { const i = (y * 160 + x) * 4; sum += d[i] + d[i + 1] + d[i + 2]; n += 3; } return Math.round(sum / n); };
    return [there, at(21, 27), at(0, 8), at(40, 48)]; }""".replace("c_", "window.c")
light = lambda page, key: page.js(f"({LIGHT})({key!r})")


def start(**more):
    fresh("visitor", band="20m", **more)
    page = Page(store='{"theme":"plain"}')
    page.js("document.querySelector('#hello .go')?.click()")
    page.js(MODULES)
    return page


page = start(digital=True)
check("nothing is asked for by itself", not asked())
page.js("t.wantTraces([])")
check("nor by wanting none", not asked())
page.js(f"t.wantTraces({SPOTS}); t.wantTraces({SPOTS})")
until(asked)
time.sleep(0.3)
check("the same places are asked for once", len(asked()) == 1 and len(asked()[0]["spots"]) == 5, asked())
page.js(f"t.wantTraces({SPOTS}.map((s) => ({{ ...s, f: s.f + .001 }})))")
time.sleep(0.3)
check("a place that moves by a hertz is not asked for again", len(asked()) == 1, len(asked()))
time.sleep(5)
there, middle, high, low = light(page, "psk")
check("a steady signal is a bright line in the middle, over dark noise", there and middle > 90 and max(high, low) < 45, (there, middle, high, low))
there, middle, high, low = light(page, "none")
check("noise alone is dark", there and max(middle, high, low) < 45, (there, middle, high, low))
check("a place outside the radio's band has no trace", light(page, "off")[0] is False)
check("nor has a key nobody asked for", light(page, "what")[0] is False)
page.js("""for (const [i, key] of ['psk', 'cw', 'ft8', 'none'].entries()) { const q = document.body.appendChild(Object.assign(document.createElement('canvas'), { width: 500, height: 60, className: 'seen' }));
    q.style.cssText = `position:fixed;z-index:99999;left:20px;top:${100 + i * 80}px`; const to = c.playhead() - 300; t.drawTrace(q, key, to - 5000, to); }""")
page.shot("traces")
page.js("document.querySelectorAll('.seen').forEach((e) => e.remove())")

# What was scrolled is the same as what is drawn at once.
same = page.js("""new Promise((done) => {
    const make = () => Object.assign(document.createElement('canvas'), { width: 200, height: 40 }), a = make(), began = performance.now(), base = c.playhead() - 2500; let n = 0;
    const step = () => { const to = base + (performance.now() - began); t.drawTrace(a, 'cw', to - 4000, to); n++;
        if (performance.now() - began < 2000) return requestAnimationFrame(step);
        const b = make(); t.drawTrace(b, 'cw', to - 4000, to);
        const [x, y] = [a, b].map((q) => q.getContext('2d').getImageData(0, 0, 200, 40).data); let off = 0;
        for (let i = 0; i < x.length; i += 4) if (Math.abs(x[i] - y[i]) + Math.abs(x[i + 1] - y[i + 1]) + Math.abs(x[i + 2] - y[i + 2]) > 60) off++;
        done([n, off / 8000]); };
    step(); })""")
check("a trace that scrolled looks like one drawn at once", same[1] < .06, same)
cost = page.js("""(() => { const many = Array.from({ length: 32 }, () => Object.assign(document.createElement('canvas'), { width: 360, height: 92 })), base = c.playhead() - 6000;
    for (const q of many) t.drawTrace(q, 'cw', base - 45000, base); const began = performance.now();
    for (let i = 1; i <= 60; i++) for (const q of many) t.drawTrace(q, 'cw', base - 45000 + i * 16, base + i * 16); return (performance.now() - began) / 60; })()""")
timed("32 traces take less than 6 ms of a picture", cost < 6, cost)
print(f"     {cost:.2f} ms")

# Not asked for any more, it is still kept; and after a loss it is asked for again.
page.js("t.wantTraces([{ key: 'psk', f: 14070.42, wide: 200 }])")
until(lambda: len(asked()) == 2)
time.sleep(0.5)
check("what is no longer asked for is still there", light(page, "cw")[0])
page.js("n.reconnect()")
until(lambda: len(asked()) == 1 and page.js("n.isOpen()"))
check("after a new connection it is asked for again", len(asked()) == 1 and len(asked()[0]["spots"]) == 1, asked())
time.sleep(2)
check("and the old part is still there", light(page, "psk")[0] and light(page, "psk")[1] > 90, light(page, "psk"))
page.js("t.wantTraces([])")
check("none ends it", bool(until(lambda: asked()[-1]["spots"] == [] and session(server).traces is None)))
page.js("t.wantTraces([{ key: 'psk', f: 14070.42, wide: 200 }]); t.forgetTraces()")
check("forgotten, nothing is left", light(page, "psk")[0] is False)
page.js("t.wantTraces([{ key: 'psk', f: 14070.42, wide: 200 }])")
check("and it is asked for anew", bool(until(lambda: light(page, "psk")[0])))
page.js("n.send('ask_band', { band: '80m' })")
until(lambda: page.js("import('/state.js').then((s) => s.station.band.id)") == "80m")
check("another band has none of it", light(page, "psk")[0] is False)

# ---------- the stand-in station ----------
page.clean("traces")
page = start(digital=("psk1", "ft8", "rsid"))
words = lambda decoder: page.js(f"h.heard().filter((e) => e.decoder === {decoder!r}).map((e) => e.text).join('')") or ""
check("text of a signal grows by itself", bool(until(lambda: 5 < len(words("pskskim")) < 30, 8)) and bool(until(lambda: len(words("pskskim")) > 30, 12)), words("pskskim"))
server.station.stop("psk1")
time.sleep(1.2)
before = words("pskskim")
server.station.send("new", "cwskim", 14.03e6, "CQ DE K1ABC  ", speed=2)
check("another one can be added", bool(until(lambda: "CQ" in words("cwskim"), 8)))
check("and one that is stopped falls silent", words("pskskim") == before)
check("messages come by their time slots", bool(until(lambda: "K1ABC" in words("ft8"), 40)))
page.clean("digital signals")

# ---------- the demo ----------
page = Page("?demo", store='{"theme":"plain"}')
page.js("document.querySelector('#hello .go')?.click()")
page.js(MODULES)
page.js("t.wantTraces([{ key: 'psk', f: 14070.9, wide: 200 }, { key: 'olivia', f: 14106.5, wide: 700 }, { key: 'voice', f: 14206.45, wide: 3000 }])")
check("the demo sends traces", bool(until(lambda: light(page, "psk")[0] and light(page, "voice")[0])), light(page, "psk"))
check("and reads many modes by itself", bool(until(lambda: {"pskskim", "cwskim", "rttyskim", "olivia8_500", "ft8", "js8", "rsid"} <= set(page.js("h.heard().map((e) => e.decoder)")), 40)), page.js("[...new Set(h.heard().map((e) => e.decoder))]"))
page.js("""for (const [i, key] of ['psk', 'olivia', 'voice'].entries()) { const q = document.body.appendChild(Object.assign(document.createElement('canvas'), { width: 700, height: 70 }));
    q.style.cssText = `position:fixed;z-index:99999;left:20px;top:${100 + i * 90}px`; const to = c.playhead() - 300; t.drawTrace(q, key, to - 44000, to); }""")
page.shot("traces-demo")
# Its bands say which one is on, as those of the server do.
band = lambda name: page.js(f"[...document.querySelectorAll('#bands button')].find((b) => b.textContent.startsWith('{name}')).click()")
before = page.js("c.epoch().id")
band("20 m")
time.sleep(0.6)
check("the band that is on isn't begun anew by a press on it", page.js("c.epoch().id") == before, page.js("c.epoch().id"))
band("40 m")
check("and another one is", bool(until(lambda: page.js("c.epoch().id") == before + 1)) and page.js("import('/state.js').then(({ station: s }) => [s.band.name, s.bands.filter((b) => b.on).map((b) => b.name)])") == ["40 m", ["40 m"]])
page.clean("the demo")
finish()
