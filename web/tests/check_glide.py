"""Moving along the band: a drag, the wheel and the glide of every jump, and what the pictures show meanwhile."""
from browser import *

fresh("owner", history_s=300)
server.station.fills, server.station.grain = 30, {}
PLAIN = '{"theme":"plain","layouts":{"80m":[]}}'
page = Page(store=PLAIN)
page.js(SHOWN)
page.js("""Promise.all(['/view.js', '/waterfall.js', '/history.js', '/receivers.js'].map((p) => import(document.querySelector('script[type=module]').src.replace('/main.js', p)))).then(([v, w, h, m]) => Object.assign(window, { v, w, h, m }))""")
page.js("""window.pixels = () => { const s = shown(); return s.canvas.getContext('2d').getImageData(s.x, s.y, s.W, s.H).data; };
// With the rows that came since the last frame drawn, as the next one would: how far what is on the screen is from all of it drawn anew: the part of the pixels that differ by more than one level, and rows with something in them.
window.apart = () => { w.drawWaterfall(); const a = pixels(), s = shown(); w.drawWaterfall(true); const b = pixels(); let n = 0, there = 0;
  for (let i = 0; i < a.length; i += 4) { there += b[i] > 3; n += Math.max(...[0, 1, 2].map((k) => Math.abs(a[i + k] - b[i + k]))) > 1; }
  return { off: n / there, there: there / s.W / s.H }; };
// The mean color between two frequencies in some rows.
window.shade = (lo, hi, from, to) => { const s = shown(), x = (f) => Math.round((f - s.lo) / s.step), a = x(lo), d = s.canvas.getContext('2d').getImageData(a, s.y + from, x(hi) - a, to - from).data, sum = [0, 0, 0];
  for (let i = 0; i < d.length; i += 4) for (let k = 0; k < 3; k++) sum[k] += d[i + k]; return sum.map((q) => q / d.length * 4); };
// Where a frequency is on the screen, by the picture and by everything else.
window.places = (f) => { const s = shown(), b = s.canvas.getBoundingClientRect(); return [b.left + (f - s.lo) / s.step * b.width / s.canvas.width, v.at(f) / 100 * v.width()]; };""")
spot = lambda: page.js("[v.view.lo, v.view.w]")
still = lambda: page.js("!v.isGliding()")
wheel = lambda x, y, d: page.call("Input.dispatchMouseEvent", type="mouseWheel", x=x, y=y, deltaX=0, deltaY=d)
# As wide as there is nothing but noise: the mean of a few of its pixels differs by itself.
quiet = lambda *rows: page.js(f"shade(3735, 3775, {rows[0]}, {rows[1]})")


def settle():
    """Until the rows of this view have come and are drawn, so that one picture is left."""
    time.sleep(0.8)
    quiet = lambda: page.js("!h.isWaiting() && !w.isDrawing() && document.querySelectorAll('#fall canvas:not([style*=\"display: none\"])').length === 1")
    return bool(until(lambda: quiet() and not time.sleep(0.5) and quiet()))


differ = lambda a, b: max(abs(p - q) for p, q in zip(a, b))

# ---------- the background stays as it is ----------
time.sleep(3)
fade = lambda on: page.js(f"document.getElementById('calm').ariaPressed === '{str(on).lower()}' || document.getElementById('calm').click()")
for calm in (True, False):
    fade(calm)
    page.js("v.showAll()")
    time.sleep(2)
    full = quiet(0, 300)
    page.js("v.glide(3730, 50)")
    time.sleep(2.5)
    near = quiet(0, 300)
    where = "" if calm else ", also with steady lines left as they are"
    check(f"zooming in leaves the quiet parts as dark as they were{where}", differ(full, near) < 2, (full, near))
    # Now without the past, so that the rows of both views stay beside each other.
    server.station.fills = 0
    time.sleep(4)
    page.js("v.wholeBand()")
    time.sleep(4)
    above, below = quiet(0, 50), quiet(120, 250)
    check(f"and no pale box is left behind after zooming out{where}", differ(above, below) < 2, (above, below))
    server.station.fills = 30
fade(True)
page.shot("glide-out")

# ---------- a hand on the band ----------
# A quiet background is as dark as a place without any rows, and here it counts which of them were drawn.
page.js("import(document.querySelector('script[type=module]').src.replace('/main.js', '/state.js')).then((s) => { s.store.ground = false; w.useRamp(); })")
page.js("v.look(3700, 100)")
time.sleep(2)
page.press("#pz")
# Finer rows that come meanwhile are drawn at once by a full drawing, but fade in on the screen.
server.station.fills = 0
time.sleep(0.5)
page.mouse("mousePressed", 700, 400)
for x in range(680, 100, -29):  # farther than there is room beside the picture
    page.mouse("mouseMoved", x, 400)
time.sleep(0.05)
slid = page.js("[JSON.stringify(places(3780)), v.view.lo, apart()]")
page.mouse("mouseReleased", 129, 400)
server.station.fills = 30
one, other = json.loads(slid[0])
check("what comes into view under a drag is just what a full drawing shows", slid[1] > 3739 and slid[2]["there"] > 0.6 and slid[2]["off"] < 0.001, slid)
check("and it lies where the tags and the numbers are", abs(one - other) < 0.6, slid)
settle()
rested = page.js("apart()")
check("at rest it is, too", rested["off"] < 0.01 and page.js("Math.abs(shown().lo + (shown().x) * shown().step - v.view.lo) < 1e-9"), rested)

f, held = page.js("v.freqAt(500)"), []
for turn in [-120] * 6 + [120] * 9:
    wheel(500, 400, turn)
    held.append(page.js("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r([v.freqAt(500), ...places(v.freqAt(500))]))))"))
check("the wheel zooms around the frequency under the pointer", max(abs(h[0] - f) for h in held) < 1e-6 and max(abs(h[1] - 500) for h in held) < 1, held)
alone = settle()
rested = page.js("apart()")
check("and comes to rest in a sharp picture", alone and rested["off"] < 0.01, (alone, rested))
page.press("#pz")

# ---------- the glide ----------
page.js("v.look(3600, 100)")
time.sleep(0.6)
asked = len(sent(server, lambda m: "columns" in m))
began = page.js("(() => { v.glide(3850, 40); return [v.view.lo, v.view.w, v.isGliding()] })()")
time.sleep(0.04)
early = sent(server, lambda m: "columns" in m)[asked:]
check("a jump is a glide, and the server hears of the end of it at the beginning", began == [3600, 100, True] and early and early[0]["low_hz"] == 3_840_000 and early[0]["high_hz"] == 3_900_000, (began, early))
until(still)
check("it ends exactly there", spot() == [3850, 40], spot())
page.js("v.look(3600, 40)")
# Looked at every ten milliseconds, however few pictures are drawn meanwhile.
way = page.js("""(() => { const all = [], from = performance.now(); v.glide(3850, 40); for (let ms = 0; v.isGliding() && ms < 2000; ms += 10) { v.tickGlide(from + ms); all.push([ms, v.view.lo + v.view.w / 2, v.view.w]); } return all; })()""")
middles, widest = [w[1] for w in way], max(w[2] for w in way)
check("a long way takes less than half a second, only forward, and pulls back a little on it", way[-1][0] < 700 and middles == sorted(middles) and 45 < widest < 80, (way[-1], widest))
page.js("v.look(3600, 200)")
twice = page.js("(() => { v.glideBy(.5); v.glideBy(.5); return v.goal() })()")
until(still)
check("a button pressed twice goes twice as far", twice == {"lo": 3675, "w": 50} and spot() == [3675, 50], (twice, spot()))
for name, stop in (("a press", lambda: page.mouse("mousePressed", 700, 400)), ("the wheel", lambda: wheel(700, 400, -100))):
    for patience in range(10):  # a glide may be over before the hand gets there
        page.js("v.look(3600, 200)")
        page.js("v.glide(3850, 40)")
        clock.sleep(0.05 / (patience + 1))
        stop()
        caught = spot()
        if caught != [3850, 40]:
            break
        page.mouse("mouseReleased", 700, 400)
    time.sleep(0.6)
    check(f"{name} stops it at once", still() and spot() == caught != [3850, 40], (caught, spot()))
    page.mouse("mouseReleased", 700, 400)
    last = sent(server, lambda m: "columns" in m)[-1]
    check("  and the server hears where", last["low_hz"] <= caught[0] * 1000 + 1 and last["high_hz"] >= (caught[0] + caught[1]) * 1000 - 1 and last["high_hz"] - last["low_hz"] < caught[1] * 1501, (caught, last))
# The button zooms in on a receiver that can be seen, and those presses opened some.
while page.count(".pan"):
    page.js("document.querySelector('.pan .cl').click()")
    time.sleep(0.05)
page.js("v.look(3600, 100)")
page.press("#zi")
until(still)
check("the buttons glide, too", spot() == [3625, 50], spot())
page.press("#za")
until(still)
check("and Full band shows all of it", spot() == [3550, 400], spot())

# ---------- how much there is to do ----------
page.call("Emulation.setDeviceMetricsOverride", width=2560, height=1440, deviceScaleFactor=1, mobile=False)
time.sleep(1)
page.js("v.look(3600, 150)")
time.sleep(1.5)
work = page.js("""new Promise((done) => { const all = [], lo = v.view.lo; let i = 0;
  (function next() { const from = performance.now(); v.look(lo + ++i * 12 * v.perPixel(), v.view.w); w.drawWaterfall(false); all.push(performance.now() - from);
    if (i < 40) return requestAnimationFrame(next);
    const start = performance.now(); w.drawWaterfall(true); done([all.sort((a, b) => a - b)[20], performance.now() - start]); })(); })""")
print(f"     {work[0]:.1f} ms of work for a frame of a drag at 2560 x 1440, {work[1]:.1f} ms to draw everything")
timed("a frame of a drag costs a fraction of drawing everything", work[0] < work[1] / 3, work)
page.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)
time.sleep(0.5)

# ---------- windows ----------
page.js("document.querySelectorAll('.pan .cl').forEach((b) => b.click()); v.showAll()")
time.sleep(1.5)
page.js("""window.born = [];
const grows = (p) => { const s = getComputedStyle(p), o = s.transformOrigin.split(' ').map(parseFloat), b = document.getElementById('bench').getBoundingClientRect(); born.push([s.animationName, b.x + p.offsetLeft + o[0], b.y + p.offsetTop + o[1]]); };
document.addEventListener('animationstart', (e) => { if (e.target.matches('.pan')) grows(e.target); });
// One that is over within a picture has left the page before the news of its beginning.
new MutationObserver((all) => { for (const { target } of all) if (target.matches('.pan.leaving')) grows(target); }).observe(document.body, { subtree: true, attributeFilter: ['class'] });""")
x = page.x_of(3818.6)
page.click(x, 330)
until(lambda: page.js("born.length"))
born, line = page.js("born[0]"), page.x_of(3820)
check("a window grows out of the point on its line that was clicked", born[0] == "born" and abs(born[1] - line) < 1.5 and abs(born[2] - 330) < 1.5, (born, line))
time.sleep(0.3)
page.press(".pan .cl")
check("a removed one goes back to its line and is gone", bool(until(lambda: page.count(".pan") == 0, 2)) and page.js("born.at(-1)[0]") == "leave" and abs(page.js("born.at(-1)[1]") - line) < 1.5, page.js("born"))

# ---------- the words at the pointer ----------
told = lambda: page.js("getComputedStyle(document.getElementById('tip')).display") != "none"
page.js("v.look(3700, 100)")
page.call("Input.dispatchMouseEvent", type="mouseMoved", x=500, y=500)
page.call("Input.dispatchMouseEvent", type="mouseMoved", x=520, y=500)
before = until(told)
page.js("v.glide(3800, 50)")
time.sleep(0.1)
check("a frequency told at the pointer goes when a glide takes the band away under it", before and not told(), before)

# ---------- another band ----------
time.sleep(0.5)
seen = page.js("""new Promise((done) => { const all = [], from = performance.now(); [...document.querySelectorAll('#bands button')][1].click();
  (function next() { all.push([performance.now() - from, ...[...document.querySelectorAll('#fall canvas')].map((c) => c.style.display === 'none' ? 0 : +c.style.opacity)]); performance.now() - from < 5000 ? requestAnimationFrame(next) : done(all); })(); })""")
changing = [min(1, sum(s[1:])) for s in seen]
check("on the way to another band the old picture sinks and darkens while the new one rises, and it is never black", min(changing) > 0.25 and min(changing) < 0.6 and changing[-1] == 1 and sum(o > 0 for o in seen[-1][1:]) == 1 and any(sum(0 < o < 1 for o in s[1:]) == 2 for s in seen), (min(changing), seen[-1]))
page.shot("glide-band")

# ---------- near a receiver and back ----------
page.js("import('/state.js').then((m) => { window.band = m.station.band; })")
page.js("m.clearReceivers(); window.one = m.add({ shade: false, mode: 'LSB', f: band.lo + 90 }); window.two = m.add({ shade: false, mode: 'USB', f: band.lo + 200 }); v.look(band.lo + 40, 200)")
time.sleep(0.4)
wide = spot()
named = lambda r: page.js(f"{r}.q('.zm').getAttribute('aria-label')")
near = lambda r: page.js(f"v.view.w < 25 && Math.abs(v.at({r}.f) - 50) < 15")
check("a window's magnifier starts as the way in", [named("one"), named("two")] == ["Zoom in here"] * 2, named("one"))
page.js("one.q('.zm').click()")
until(still)
check("it brings the waterfall close to that receiver, with it in the middle", near("one") and named("one") == "Zoom back out" and named("two") == "Zoom in here", spot())
check("and tunes nothing", page.js("[one.f - band.lo, two.f - band.lo]") == [90, 200])
check("the magnifier stays level with the buttons beside it", page.js("(() => { const top = (s) => one.q(s + ' svg').getBoundingClientRect().top; return Math.abs(top('.zm') - top('.ag')) < 1 })()"))
page.shot("glide-near")
page.js("two.q('.zm').click()")
until(still)
check("another window's goes on to that one", near("two") and named("one") == "Zoom in here" and named("two") == "Zoom back out", spot())
page.js("two.q('.zm').click()")
until(still)
check("and pressed again it goes back to what was in view before both", differ(spot(), wide) < .01, (wide, spot()))
page.js("one.q('.zm').click(); v.stopGlide(); m.clearReceivers()")

# ---------- less movement ----------
page.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}])
page.js("v.glide(7100, 50)")
check("without movement for those who asked for that", still() and spot() == [7100, 50], spot())
time.sleep(0.5)
page.click(page.x_of(7120), 330)
until(lambda: page.count(".pan") == 1)
page.js("document.querySelector('.pan .cl').click()")
check("windows neither", page.count(".pan") == 0)
page.clean("glide")

# ---------- fine screens ----------
phone = Page(store='{"theme":"plain"}', width=390, height=844)
phone.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=3, mobile=True)
time.sleep(1)
size = phone.js("['over', 'spec'].map((id) => { const c = document.getElementById(id); return [c.width / c.clientWidth, Math.round(c.height / c.clientHeight * 100) / 100] })")
check("words and the signal line are drawn at twice the density on fine screens", size == [[2, 2], [2, 2]], size)
check("and the waterfall is asked for one column for each pixel, as before", sent(server, lambda m: "columns" in m)[-1]["columns"] == 390, sent(server, lambda m: "columns" in m)[-1])
phone.shot("glide-phone")
# The title bar has room for everything, with the longest names and frequencies there are.
TIGHT = """(() => { const h = document.querySelector('.pan.sel header'), all = [...h.children].filter((e) => e.checkVisibility() && !e.matches('s,.me')).map((e) => e.getBoundingClientRect()), b = h.getBoundingClientRect();
  return { fits: all.every((q, i) => q.left >= b.left - .5 && q.right <= b.right + .5 && (!i || q.left >= all[i - 1].right - 4.5)), name: (h.querySelector('select') ?? h.querySelector('s')).getBoundingClientRect().width, zoom: h.querySelector('.ex').getBoundingClientRect().width }; })()"""
for width, height, touch in ((320, 640, True), (390, 844, True), (820, 1180, True), (1440, 900, False)):
    tight = Page(store='{"theme":"plain"}', width=width, height=height)
    if touch:
        tight.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=True)
        tight.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
        tight.go("icon.svg")
        tight.go("")
    until(lambda: tight.js("import('/state.js').then((m) => !!m.station.band)"))
    for mode in ("LSB", "RTTY", "PSK31"):
        tight.js(f"Promise.all([import('/receivers.js'), import('/state.js')]).then(([m, s]) => {{ m.clearReceivers(); m.add({{ mode: '{mode}', f: s.station.band.lo + 50.25 }}); }})")
        until(lambda: tight.js("document.querySelector('.pan.sel') && !document.querySelector('.pan.sel').getAnimations().length"))
        time.sleep(0.1)
        room = tight.js(TIGHT)
        check(f"the title bar has room for everything at {width} with {mode}", room["fits"] and room["name"] >= 40 and room["zoom"] >= (44 if touch else 24), room)
    tight.shot(f"near-{width}")
phone.clean("fine screens")
finish()
