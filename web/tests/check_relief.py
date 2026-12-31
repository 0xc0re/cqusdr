"""The waterfall in 3D: it folds and opens, agrees with the numbers, and takes taps, drags and leaning."""
from browser import *

# Chrome's stand-in for a graphics card draws a few pictures a second, so everything here waits for a state.
COUNT = """
    window.made = { contexts: 0, textures: 0, buffers: 0, drawn: 0, uploads: 0, seen: new Set() };
    (() => {
        const real = HTMLCanvasElement.prototype.getContext, gl = WebGL2RenderingContext.prototype;
        HTMLCanvasElement.prototype.getContext = function (kind, more) { if (/webgl/.test(kind)) made.contexts++; return real.call(this, kind, more); };
        for (const [name, key] of [['createTexture', 'textures'], ['createBuffer', 'buffers'], ['texSubImage2D', 'uploads']]) { const act = gl[name]; gl[name] = function (...all) { made[key]++; return act.apply(this, all); }; }
        const draw = gl.drawElements;
        gl.drawElements = function (...all) {
            draw.apply(this, all);
            made.drawn++;
            if (!window.wanted) return;
            const { drawingBufferWidth: W, drawingBufferHeight: H } = this, d = new Uint8Array(W * H * 4);
            this.readPixels(0, 0, W, H, this.RGBA, this.UNSIGNED_BYTE, d);
            window.picture = { W, H, d };
            window.wanted = false;
        };
        document.addEventListener('DOMContentLoaded', () => new MutationObserver(() => made.seen.add(document.documentElement.className)).observe(document.documentElement, { attributes: true, attributeFilter: ['class'] }));
    })();
"""
HOLD = """Promise.all(['view', 'waterfall', 'history', 'receivers', 'relief', 'clock', 'state'].map((p) => import(document.querySelector('script[type=module]').src.replace('/main.js', `/${p}.js`)))).then(([v, w, h, m, r, c, s]) => { Object.assign(window, { v, w, h, m, r, c, s }); })"""
WIDE, TALL = 1200, 760
PLAIN = '{"theme":"plain","captions":false,"layouts":{"80m":[]}%s}'
A_VOICE = '{"theme":"plain","captions":false,"layouts":{"80m":[{"mode":"LSB","f":3860,"x":40,"y":120}]}%s}'


def opened(more="", store=PLAIN, before="", card=CARD, width=WIDE, height=TALL, touch=False):
    page = Page(store=store % more, width=width, height=height, before="")
    if touch:
        page.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=True)
        page.call("Emulation.setTouchEmulationEnabled", enabled=True)
    page.call("Page.addScriptToEvaluateOnNewDocument", source=card + COUNT + before)
    page.go()
    page.js(HOLD)
    return page


looks = lambda page: page.js("document.documentElement.className")
is_open = lambda page: page.js("document.documentElement.matches('.relief:not(.folding)') && made.drawn > 0")
is_flat = lambda page: page.js("!document.documentElement.matches('.relief') && document.getElementById('fall').checkVisibility() && w.shown().W > 0")
ago = lambda page: page.js("c.secondsAgo()")
tilt = lambda page: page.js("s.store.tilt")
top = lambda page: page.js("document.getElementById('scope').getBoundingClientRect().top")
front = lambda page: page.js("v.land.front") + top(page)


def filled(page):
    """Until all rows of this view are on the chip."""
    count = lambda: page.js("made.uploads")

    def rests():
        before, began = count(), clock.time()
        time.sleep(0.6)
        # New rows go on coming, and on a slow machine this sleep lasts for seconds.
        return count() - before < 100 * (clock.time() - began)
    return until(rests, 15)


def point(page, f, near, far):
    """A point of the screen where a hand meets a frequency as it was so many seconds ago."""
    return page.js(f"""(() => {{ const b = document.getElementById('scope').getBoundingClientRect();
        for (let y = v.land.front + b.top - 3; y > b.top + 4; y -= 2) for (let x = 4; x < b.width; x += 2) {{ const p = r.pick(x, y); if (p && Math.abs(p.f - {f}) < .4 && p.ago > {near * 1000} && p.ago < {far * 1000}) return [x, y, p.f, p.ago / 1000]; }}
        return null; }})()""")


def missing(page):
    """Where a steady carrier in the middle of the view doesn't stand above the ground for two seconds of the last 24 or
    more. A single one may be hidden by what is higher in front of it."""
    return page.js("""(() => { const b = document.getElementById('scope').getBoundingClientRect(), there = new Set();
        for (let y = v.land.front + b.top - 1; y > b.top; y--) for (const k of [-1, 0, 1]) { const p = r.pick(b.left + b.width / 2 + k, y); if (p && r.agoAt(y) - p.ago > 600) there.add(Math.floor(p.ago / 1000)); }
        return [...Array(24).keys()].map((n) => n + 1).filter((n) => !there.has(n) && !there.has(n + 1) && n < 23); })()""")


# ---------- nothing before it is asked for ----------
fresh("owner")
server.station.fills = 30
server.station.unlisted = [(3.65e6, -20, 20, "am", None, None, 40)]
page = opened(store=A_VOICE)
until(lambda: page.count(".pan") == 1 and page.js("w.shown().W > 0"))
time.sleep(1)
check("while flat nothing of 3D exists", page.js("[made.contexts, made.textures, made.buffers, !!document.getElementById('relief')]") == [0, 0, 0, False], page.js("made"))
check("its button is there, though the whole band is shown", page.js("document.getElementById('three').checkVisibility() && !document.getElementById('zi').checkVisibility()"))
home = page.js("[m.receivers[0].x, m.receivers[0].y, m.receivers[0].el.offsetHeight]")

# ---------- folding ----------
page.press("#three")
check("pressed, it folds and opens", bool(until(lambda: is_open(page), 15)) and page.js("[...made.seen].some((s) => /folding/.test(s))"), looks(page))
filled(page)
page.shot("relief")
check("the numbers stand at the front edge, near the bottom", page.js("""(() => { const d = document.getElementById('dial').getBoundingClientRect(), s = document.getElementById('spec').getBoundingClientRect(), k = document.getElementById('dock').getBoundingClientRect();
    return Math.abs(d.top - v.land.front - document.getElementById('scope').getBoundingClientRect().top) < 1 && Math.abs(s.bottom - d.top) < 1 && d.bottom + 40 < k.top + 1 })()"""))
place = page.js("[m.receivers[0].y, m.receivers[0].el.offsetHeight]")
check("the window hangs at the other end, out of the way", place[0] != home[1] and page.js("m.receivers[0].el.getBoundingClientRect().bottom") < front(page) - 100, (home, place))
check("and its leader ends on the front edge at its frequency", page.js("""(() => { const c = document.querySelector('#wires circle').getBoundingClientRect(), x = c.x + c.width / 2, y = c.y + c.height / 2;
    return [x - v.at(3860) / 100 * v.width(), y - v.land.front - document.getElementById('scope').getBoundingClientRect().top].every((d) => Math.abs(d) < 1) })()"""))
check("its tag and the marks are under the numbers", page.js("[...document.querySelectorAll('.probe .hd, .mark')].every((e) => e.getBoundingClientRect().top > document.getElementById('dial').getBoundingClientRect().bottom - 1)"))
page.js("s.save()")
time.sleep(0.6)
kept = page.js("JSON.parse(localStorage.getItem('cqusdr')).layouts['80m'][0].y")
check("what is kept is its place on the flat waterfall", abs(kept - home[1]) < 1, (kept, home))
page.press("#three")
check("pressed again, it folds back into the flat one", bool(until(lambda: is_flat(page), 15)), looks(page))
check("the window is back where it was", page.js("[m.receivers[0].x, m.receivers[0].y, m.receivers[0].el.offsetHeight]") == home, home)
before = page.js("[made.drawn, made.uploads]")
time.sleep(1)
check("flat again, nothing more goes to the graphics chip", page.js("[made.drawn, made.uploads]") == before, before)
page.clean("folding")

# ---------- where things are ----------
fresh("owner")
server.station.fills = 30
server.station.unlisted = [(3.65e6, -20, 20, "am", None, None, 40)]
page = opened(', "relief": true')
check("whoever left it in 3D comes back to it, without the folding", bool(until(lambda: is_open(page), 15)) and not page.js("[...made.seen].some((s) => /folding/.test(s))"), looks(page))
page.js("v.look(3630, 40)")
time.sleep(1)
filled(page)
# In each column the lowest pixel that isn't sky is the front edge; the carrier is the bright one.
BRIGHT = """(() => { if (!window.picture) return null; const { W, H, d } = picture, lum = (x, y) => { const i = ((H - 1 - y) * W + x) * 4; return d[i] + d[i + 1] + d[i + 2]; };
    let sum = 0, all = 0;
    for (let x = 0; x < W; x++) for (let y = v.land.front - 1; y > v.land.front - 160; y--) { const l = lum(x, y); if (l > 330) { sum += x + .5; all++; break; } }
    return [sum / all, all, W] })()"""


def carrier():
    """Where it is, in a picture taken now."""
    page.js("window.picture = null, window.wanted = true")
    until(lambda: page.js("!!window.picture"))
    return page.js(BRIGHT) or [None, 0, 0]


edge = [None, 0, 0]


def is_drawn():
    edge[:] = carrier()
    return edge[1] > 0


until(is_drawn, 15)
scale = page.js("[...document.querySelectorAll('#dial span')].filter((e) => e.textContent === '3.65').map((e) => { const b = e.getBoundingClientRect(); return b.x + b.width / 2 })[0]")
check("a carrier on 3.65 stands over 3.65 on the scale, to a pixel", edge[1] and edge[1] < 16 and scale and abs(edge[0] - scale) <= 1, (edge, scale))
exact = page.js("[100, 600, 1100].map((x) => r.pick(x, v.land.front + document.getElementById('scope').getBoundingClientRect().top + 5).f - v.freqAt(x))")
check("a hand on the scale is on just that frequency", max(map(abs, exact)) < 1e-9, exact)
f, held = page.js("v.freqAt(900, 330)"), []
for turn in (-120, -120, 120):
    page.call("Input.dispatchMouseEvent", type="mouseWheel", x=900, y=330, deltaX=0, deltaY=turn)
    held.append(page.js("v.freqAt(900, 330)"))
check("the wheel zooms around what is under the pointer, also far back", max(abs(h - f) for h in held) < 1e-6, (f, held))

# ---------- a tap ----------
page.js("v.showAll()")
time.sleep(1)
filled(page)
spot = until(lambda: point(page, 3698.5, 6, 14), 12)
server.station.sessions[-1].log.clear()
page.click(*spot[:2]) if spot else None
check("a tap on a voice from some seconds ago opens it", bool(until(lambda: page.js("m.receivers[0]?.f") == 3700, 6)) and page.js("m.receivers[0].mode") == "LSB", (spot, page.js("m.receivers.map((r) => [r.f, r.mode])")))
gone = sent(server, lambda m: "seconds_ago" in m)
check("and goes back to that moment", spot and len(gone) == 1 and abs(gone[0]["seconds_ago"] - spot[3]) < 2 and abs(ago(page) - spot[3]) < 3, (spot, gone, ago(page)))
page.js("c.seek(0)")
time.sleep(1)
filled(page)
spot = until(lambda: point(page, 3818.5, 0.2, 2), 12)
page.click(*spot[:2]) if spot else None
check("a tap on what is heard now stays there", bool(until(lambda: page.js("m.receivers.some((r) => r.f === 3820)"), 6)) and ago(page) == 0, (spot, ago(page)))
many = page.count(".pan")
page.click(20, top(page) + 60)
time.sleep(0.5)
check("a tap into the sky does nothing", page.count(".pan") == many and ago(page) == 0 and page.js("m.selected.f") == 3820)

# ---------- drags ----------
page.js("for (const q of [...m.receivers]) q.acts?.remove?.()")
page.js("document.querySelectorAll('.pan .cl').forEach((b) => b.click())")
page.js("c.seek(0)")
time.sleep(0.5)
x, y = 640, front(page) - 200
page.mouse("mousePressed", x, y)
for step in (20, 60, 100, 140):
    page.mouse("mouseMoved", x, y + step)
back, ground = ago(page), page.js(f"(r.agoAt({y}) - r.agoAt({y + 140})) / 1000")
page.mouse("mouseReleased", x, y + 140)
check("pulling the land towards you goes back in time", back > 4, back)
check("and the ground stays under the hand", abs(back - ground) < 0.1, (back, ground))
page.js("c.seek(0)")
page.js("v.look(3700, 100)")
time.sleep(0.5)
y = front(page) - 150
f = page.js(f"v.freqAt(700, {y})")
page.drag(700, y, 500, y + 3)
check("sideways it moves the band, the ground under the hand", abs(page.js(f"v.freqAt(500, {y})") - f) < 0.01 and ago(page) == 0, (f, page.js(f"v.freqAt(500, {y})"), ago(page)))
page.js("v.showAll()")

lean = tilt(page)
page.js("document.getElementById('scope').focus()")
page.key("ArrowUp")
less = tilt(page)
for _ in range(20):
    page.key("ArrowDown")
most = tilt(page)
for _ in range(20):
    page.key("ArrowUp")
check("Up and Down lean it, within limits", less == lean - 4 and most == 56 and tilt(page) == 12, (lean, less, most, tilt(page)))
right = lambda kind, y: page.call("Input.dispatchMouseEvent", type=kind, x=700, y=y, button="right", buttons=int(kind != "mouseReleased") * 2, clickCount=1)
right("mousePressed", 300)
right("mouseMoved", 350)
right("mouseMoved", 400)
right("mouseReleased", 400)
check("so does the right button, and it moves nothing else", abs(tilt(page) - 26) < 0.1 and ago(page) == 0 and page.count(".pan") == 0, (tilt(page), ago(page)))
time.sleep(0.6)
check("how it leans is remembered", abs(page.js("JSON.parse(localStorage.getItem('cqusdr')).tilt") - 26) < 0.1)
page.js("r.lean(19)")

# ---------- grabbing ----------
time.sleep(0.5)
a, b = point(page, 3690, 3, 5), point(page, 3712, 12, 14)
page.call("Input.dispatchMouseEvent", type="mousePressed", x=a[0], y=a[1], button="left", buttons=1, clickCount=1, modifiers=8)
page.mouse("mouseMoved", b[0], b[1])
page.shot("relief-grab")
page.mouse("mouseReleased", b[0], b[1])
check("shift and drag grabs a piece of the ground", bool(until(lambda: page.count(".clip") == 1)) and " s long" in page.text(".clip p"), page.text(".clip p"))
page.js("document.querySelector('.clip .cl').click()")

# ---------- rows ----------
page.js("v.look(3770, 40)")
time.sleep(1)
server.station.rowless = True
time.sleep(1)
filled(page)
page.press("#pz")
time.sleep(0.5)
drawn = page.js("made.drawn")
time.sleep(1)
check("paused, nothing is drawn", page.js("made.drawn") == drawn, page.js("made.drawn") - drawn)
seek = page.js("c.playhead()")
over = page.js("[600, v.land.front + document.getElementById('scope').getBoundingClientRect().top - 150]")
find = lambda: page.js(f"r.pick({over[0]}, {over[1]})?.ago")
ground = find()
page.js(f"""(() => {{ const levels = new Uint8Array(1200).fill(46); levels.fill(130, 500, 700); for (let ms = {seek} - {ground} + 2500; ms < {seek} - {ground} + 3500; ms += 50) h.addRow(ms, 3770, 3810, levels, 300); }})()""")
check("rows that come late rise at their place, and hide what lies behind", bool(until(lambda: 2000 < ground - find() < 4000)), (ground, find()))
check("and are drawn, though the time stands still", page.js("made.drawn") > drawn)
server.station.rowless = False
page.clean("hands")

# ---------- where it steps back ----------
fresh("owner", features=["world"])
page = opened(', "relief": true', store=A_VOICE)
until(lambda: is_open(page), 15)
home = page.js("m.receivers[0].y")
page.press("#vg")
check("World has the flat waterfall, and no button for 3D", bool(until(lambda: is_flat(page))) and not page.js("document.getElementById('three').checkVisibility()"), looks(page))
page.press("#vw")
check("and leaves the land as it was", bool(until(lambda: is_open(page), 10)) and abs(page.js("m.receivers[0].y") - home) < 1, (looks(page), home, page.js("m.receivers[0].y")))
page.js("window.lose = document.getElementById('relief').getContext('webgl2').getExtension('WEBGL_lose_context'); lose.loseContext()")
check("when the graphics chip is taken away, the flat one comes back and says why", bool(until(lambda: is_flat(page))) and "WebGL context lost" in page.said() and not page.js("document.getElementById('three').checkVisibility()"), page.said())
page.js("lose.restoreContext()")
check("and 3D returns with it", bool(until(lambda: is_open(page), 10)), looks(page))
server.station.move("40m", "Somebody")
until(lambda: page.js("s.station.band.id") == "40m")
time.sleep(1)
check("another band is shown in 3D, too", bool(until(lambda: is_open(page) and point(page, 7198, 0.1, 9), 12)), looks(page))
page.settings("look")
page.turn("Waterfall in 3D")
check("the settings switch it as well", bool(until(lambda: is_flat(page), 10)), looks(page))
page.clean("stepping back")

page = opened(card="(() => { const real = HTMLCanvasElement.prototype.getContext; HTMLCanvasElement.prototype.getContext = function (kind, more) { return kind === 'webgl2' ? null : real.call(this, kind, more); }; })();")
until(lambda: page.js("!document.getElementById('three').hidden"))
page.press("#three")
check("without a graphics chip the press says why, and all stays flat", "WebGL 2" in page.said() and is_flat(page) and bool(until(lambda: page.js("document.getElementById('three').hidden"))) and page.js("s.store.relief") is False, page.said())
page.clean("no chip")
page = opened(', "relief": true', card="", before="delete window.WebGL2RenderingContext;")
time.sleep(1)
check("a browser without WebGL 2 has no button for it, whatever is remembered", is_flat(page) and page.js("document.getElementById('three').hidden"))
page.clean("no WebGL 2")

page = opened()
page.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}])
page.press("#three")
until(lambda: is_open(page), 15)
page.press("#three")
until(lambda: is_flat(page), 15)
check("with less motion it only switches", not page.js("[...made.seen].some((s) => /folding/.test(s))") and page.js("[...made.seen].some((s) => /relief/.test(s))"), page.js("[...made.seen]"))
page.clean("less motion")

# ---------- Conversations between ----------
fresh("owner")
server.station.fills = 30
server.station.unlisted = [(3.65e6, -20, 20, "am", None, None, 40)]
page = opened(', "relief": true')
until(lambda: is_open(page), 15)
page.js("v.look(3600, 100)")
filled(page)
check("a steady carrier is a ridge without a gap", bool(until(lambda: missing(page) == [], 15)), missing(page))
page.js("document.getElementById('vt').click()")
check("Conversations folds the land away", bool(until(lambda: "talk" in looks(page).split() and "relief" not in looks(page).split(), 10)) and not page.js("document.getElementById('three').checkVisibility()"), looks(page))
drawn = page.js("made.drawn")
time.sleep(6)
check("and nothing of it is drawn meanwhile", page.js("made.drawn") == drawn, (drawn, page.js("made.drawn")))
page.js("document.getElementById('vw').click()")
check("the waterfall comes back in 3D, as it was left", bool(until(lambda: is_open(page), 15)), looks(page))
check("with everything that was received meanwhile", bool(until(lambda: missing(page) == [], 15)), missing(page))
filled(page)  # or the rows that still come would close it. Those of the hole are finer and wider than any, so they take their place.
gap = page.js("c.playhead()")
page.js(f"(() => {{ const levels = new Uint8Array(8000).fill(46); for (let ms = {gap} - 12000; ms < {gap} - 8000; ms += 50) h.addRow(ms, 3500, 4000, levels, 300); }})()")
check("and a hole made on purpose would be noticed", bool(until(lambda: len(missing(page)) >= 1, 15)), missing(page))
page.clean("Conversations between")

# ---------- a phone ----------
fresh("owner")
server.station.fills = 30
page = opened(', "relief": true', store=A_VOICE, width=390, height=844, touch=True)
check("a phone has it, too", bool(until(lambda: is_open(page), 15)), looks(page))
filled(page)
page.shot("relief-phone")
touch = lambda kind, *points: page.call("Input.dispatchTouchEvent", type=kind, touchPoints=[{"x": x, "y": y, "id": i} for i, (x, y) in enumerate(points)])
lean, wide = tilt(page), page.js("v.view.w")
touch("touchStart", (120, 300))
touch("touchStart", (120, 300), (240, 300))
for step in range(10, 81, 10):
    touch("touchMove", (120, 300 - step), (240, 300 - step))
touch("touchEnd")
check("two fingers that go up together lean it", tilt(page) < lean - 5 and page.js("v.view.w") == wide and ago(page) == 0, (lean, tilt(page), page.js("v.view.w")))
lean = tilt(page)
touch("touchStart", (160, 300))
touch("touchStart", (160, 300), (220, 300))
for step in range(10, 61, 10):
    touch("touchMove", (160 - step, 300), (220 + step, 300))
touch("touchEnd")
check("two that part zoom", page.js("v.view.w") < wide / 1.5 and tilt(page) == lean, (wide, page.js("v.view.w"), tilt(page)))
page.js("document.querySelector('.pan .nm').click()")
check("a receiver on the whole screen has nothing in 3D behind it", bool(until(lambda: is_flat(page) and page.js("!document.getElementById('whole').hidden"))), looks(page))
page.js("document.querySelector('#whole .back').click()")
check("and gives it back", bool(until(lambda: is_open(page), 10)), looks(page))
page.clean("a phone")
finish()
