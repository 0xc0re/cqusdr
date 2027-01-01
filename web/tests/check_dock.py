"""Windows docked at the sides: each way in and out, what the band does beside them, and what is remembered."""
from browser import *

fresh("owner", history_s=300, features=["world", "chat", "captions"])
PLAIN = {"theme": "plain", "captions": False}
TWO = [{"f": 3700, "mode": "LSB", "x": 60, "y": 200, "w": 320, "h": 252}, {"f": 3820, "mode": "LSB", "x": 700, "y": 200, "w": 320, "h": 252}]
MODULES = "Promise.all(['/view.js', '/receivers.js', '/windows.js', '/dock.js', '/state.js', '/waterfall.js'].map((p) => import(document.querySelector('script[type=module]').src.replace('/main.js', p)))).then(([v, m, w, d, s, f]) => { Object.assign(window, { v, m, w, d, s, f }); })"


before_it = []


def opened(width=1440, height=900, before="", path="", **more):
    layouts = more.pop("layouts", {"80m": TWO})
    while before_it:  # all pages share one store, and an older one would still write to it
        before_it.pop().call("Page.navigate", url="about:blank")
    page = Page(path, width, height, json.dumps({**PLAIN, "layouts": layouts, **more}), before)
    before_it.append(page)
    ready(page, len(layouts["80m"]) if isinstance(layouts["80m"], list) else 0)
    return page


def ready(page, windows=2):
    until(lambda: page.count(".pan:not(.side)") >= windows)
    page.js(MODULES)
    time.sleep(0.3)


def size(page, width, height):
    page.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=False)
    time.sleep(0.5)


A, B = ".pan[aria-label='Receiver A']", ".pan[aria-label='Receiver B']"
side = lambda page, selector: page.js(f"document.querySelector({selector!r})?.closest('.pier')?.dataset.side ?? null")
# Windows grow and slide for a moment, so where one is counts only once it is still.
rect = lambda page, selector: page.rest(lambda: page.js(f"(() => {{ const b = document.querySelector({selector!r}).getBoundingClientRect(); return [b.x, b.y, b.width, b.height] }})()"))
band = lambda page: rect(page, "#scope")
places = lambda page: page.js("[...document.querySelectorAll('.pier')].map((e) => [e.dataset.side, [...e.querySelectorAll('.pan')].map((p) => p.id || p.getAttribute('aria-label').at(-1)).sort().join()])")


def title(page, selector):
    """A free spot of a title, to take hold of."""
    return page.js(f"(() => {{ const h = document.querySelector({selector!r} + ' header'), b = h.getBoundingClientRect(); for (let x = b.x + 24; x < b.right; x += 3) {{ const e = document.elementFromPoint(x, b.y + b.height / 2); if (e && h.contains(e) && !e.closest('button,input,select')) return [x, b.y + b.height / 2]; }} return null }})()")


def carry(page, start, end, look=None, release=True):
    page.mouse("mousePressed", *start)
    for n in range(1, 7):
        page.mouse("mouseMoved", start[0] + (end[0] - start[0]) * n / 6, start[1] + (end[1] - start[1]) * n / 6)
    time.sleep(0.2)
    seen = look() if look else None
    if release:
        page.mouse("mouseReleased", *end)
        time.sleep(0.3)
    return seen


def twice(page, x, y):
    for n in (1, 2):
        for kind in ("mousePressed", "mouseReleased"):
            page.call("Input.dispatchMouseEvent", type=kind, x=x, y=y, button="left", clickCount=n)
    time.sleep(0.3)


def choose(page, selector, name):
    page.press(f"{selector} .pn")
    page.js(f"[...document.querySelectorAll('.where button')].find((b) => b.textContent === {name!r}).click()")
    time.sleep(0.3)


lowest = lambda p, k: (lambda b, t: abs(b[1] + b[3] - t[1]) < 8)(rect(p, k), rect(p, "#time"))
covers = lambda p, k, what: p.js(f"(() => {{ const w = document.querySelector({k!r}), b = document.querySelector({what!r}).getBoundingClientRect(), q = w.getBoundingClientRect(); const x = (Math.max(b.x, q.x) + Math.min(b.right, q.right)) / 2, y = (Math.max(b.y, q.y) + Math.min(b.bottom, q.bottom)) / 2; return b.x < q.right && q.x < b.right && b.y < q.bottom && q.y < b.bottom && w.contains(document.elementFromPoint(x, y)) }})()")
landing = lambda page: page.js("document.querySelector('.landing').hidden ? null : (() => { const b = document.querySelector('.landing').getBoundingClientRect(); return [b.x, b.y, b.width, b.height] })()")
near = lambda a, b, by=3: a and b and all(abs(p - q) <= by for p, q in zip(a, b))
sound = lambda page: page.js("""(() => { const b = document.getElementById('scope').getBoundingClientRect(), W = v.width(), out = [];
  if (Math.abs(W - b.width) > 1) out.push(`width ${W} ${b.width}`);
  const spec = document.getElementById('spec'); if (Math.abs(spec.getBoundingClientRect().width - b.width) > 1 || spec.width !== Math.round(b.width)) out.push(`line ${spec.width}`);
  for (const r of m.receivers) { const p = r.probe.getBoundingClientRect(); if (r.probe.style.display !== 'none' && Math.abs(p.x - b.x - v.at(r.f) / 100 * W) > 1) out.push(`tag ${r.id}`); }
  if (!v.land.on && !document.documentElement.matches('.world,.talk')) { const s = f.shown(), c = s.canvas.getBoundingClientRect(); if (s.W !== Math.round(W)) out.push(`waterfall ${s.W} for ${W}`); }
  for (const p of document.querySelectorAll('#bench>.pan')) { const q = p.getBoundingClientRect(); if (p.checkVisibility() && (q.x < b.x - 1 || q.right > b.right + 1)) out.push(`${p.id || p.ariaLabel} is beside the band`); }
  if (document.documentElement.scrollWidth > innerWidth) out.push('scrolls');
  return out; })()""")

# ---------- by hand ----------
page = opened()
wide = band(page)
seen = carry(page, title(page, A), (12, 400), lambda: (page.rest(lambda: landing(page)), page.shot("dock-frame")))
check("a frame shows where a window will land", near(seen[0], [0, 44, 356, wide[3]]), seen[0])
check("dragged to the left edge it docks there", side(page, A) == "left" and near(rect(page, A), seen[0]), (side(page, A), rect(page, A)))
check("and the band gets narrower by as much", near(band(page), [360, 44, wide[2] - 360, wide[3]]) and sound(page) == [], (band(page), sound(page)))
carry(page, title(page, B), (1430, 300))
page.press("#actb")
carry(page, title(page, "#act"), (700, 860))
check("the right edge and the bottom do the same", side(page, B) == "right" and side(page, "#act") == "bottom" and sound(page) == [], (places(page), sound(page)))
check("the bottom lies between the others, above the time line", near(rect(page, "#act"), [360, 604, 680, 266], 6), rect(page, "#act"))
page.shot("dock-three")
seen = carry(page, title(page, "#act"), (1200, 800), lambda: page.rest(lambda: landing(page)))
check("on the lower part of a docked window it gets a place below it", places(page) == [["left", "A"], ["right", "B"], ["right", "act"]] and near(rect(page, "#act"), seen), (places(page), seen))
page.press("#savedb")
carry(page, title(page, "#marks"), title(page, "#act"))
check("on a title it becomes a tab", places(page)[-1] == ["right", "act,marks"] and page.count("[role=tab].berthtab") == 2, places(page))
check("and is in front", not page.js("document.querySelector('#marks').matches('.behind')") and page.js("document.querySelector('#act').matches('.behind')"))
page.shot("dock-tabs")
page.press(".berthtab:first-child")
check("a click on a tab brings that one to the front", page.js("document.querySelector('#marks').matches('.behind') && !document.querySelector('#act').matches('.behind')"))
page.press("#savedb")
check("so does its button below the waterfall, which doesn't close what lies behind", page.js("document.querySelector('#act').matches('.behind')") and side(page, "#marks") == "right")

# ---------- borders ----------
at = lambda name: page.js(f"(() => {{ const b = [...document.querySelectorAll('.border')].find((e) => e.ariaLabel.includes({name!r})).getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2] }})()")
x, y = at("at the left")
page.js("window.moves = []; addEventListener('pointermove', () => moves.push(performance.now()), true); window.full = 0; window.sizes = new Set(); window.look = setInterval(() => sizes.add(f.shown().W), 5)")
asked = len(sent(server, lambda m: "columns" in m))
page.mouse("mousePressed", x, y)
for n in range(1, 13):
    page.mouse("mouseMoved", x + n * 8, y)
held = page.js("[f.shown().W, v.width(), [...sizes].length]")
middle = page.js("(() => { const s = f.shown(), b = s.canvas.getBoundingClientRect(); return [b.x + (3750 - s.lo) / s.step * b.width / s.canvas.width, document.getElementById('scope').getBoundingClientRect().x + v.at(3750) / 100 * v.width()] })()")
page.mouse("mouseReleased", x + 96, y)
time.sleep(0.6)
page.js("clearInterval(look)")
check("while a border is dragged the waterfall is only stretched", held[2] <= 2 and abs(middle[0] - middle[1]) < 1, (held, middle))
check("at rest it is drawn anew, as wide as the band is now", abs(rect(page, A)[2] - 452) <= 1 and sound(page) == [], (rect(page, A), sound(page)))
# A hand that stops for 150 ms counts as resting, and on a busy machine this one does so on the way.
stops, asks = page.js("moves.filter((t, i) => i && t - moves[i - 1] > 120).length"), len(sent(server, lambda m: "columns" in m)) - asked
check("and the server is asked once when it rests, and not all the way", 1 <= asks <= 1 + stops, (asks, stops))
before = rect(page, B)[3]
x, y = at("between two")
carry(page, (x, y), (x, y - 100))
check("the border between two shares their room", abs(rect(page, B)[3] - before + 100) <= 2, (before, rect(page, B)[3]))
page.js("document.querySelector('.border[aria-label*=\"at the left\"]').focus()")
page.key("ArrowRight")
time.sleep(0.4)
check("the arrow keys move a border, too", abs(rect(page, A)[2] - 468) <= 1, rect(page, A))
x, y = at("at the left")
carry(page, (x, y), (1400, y))
check("the band keeps its least width", band(page)[2] == 360 and sound(page) == [], (band(page), sound(page)))
x, y = at("at the left")
carry(page, (x, y), (360, y))
kept = (places(page), rect(page, A), rect(page, B))
carry(page, at("at the left"), (600, 400), lambda: page.key("Escape"))
check("Escape puts a border back", near(rect(page, A), kept[1], 1), (kept[1], rect(page, A)))
page.shot("dock-borders")

# ---------- Escape, and back out ----------
carry(page, title(page, A), (700, 860), lambda: page.key("Escape"))
check("Escape while a window is dragged leaves everything as it was", (places(page), rect(page, A), rect(page, B)) == kept and landing(page) is None and not page.count(".lifted"), (places(page), kept))
steady = band(page)
seen = carry(page, title(page, A), (650, 300), lambda: (band(page), rect(page, A), page.shot("dock-lifted")))
check("dragged out it follows the hand, and the band stays as it is until then", near(seen[0], steady, 0) and 300 <= seen[1][2] <= 330, seen[:2])
check("let go over the band it floats there", side(page, A) is None and near(rect(page, A)[:2], seen[1][:2], 4) and band(page)[0] == 0 and sound(page) == [], (seen[1], rect(page, A), sound(page)))
free = rect(page, A)
carry(page, title(page, A), (12, 400), lambda: page.key("Escape"))
check("Escape also puts back one that floats", near(rect(page, A), free, 1), (free, rect(page, A)))
twice(page, *title(page, A))
check("a double-click on the title docks it where it was last", side(page, A) == "left", side(page, A))
twice(page, *title(page, A))
check("and another lets it float where it was", side(page, A) is None and near(rect(page, A), free, 1), (free, rect(page, A)))

# ---------- the button, by mouse and by keyboard ----------
choose(page, A, "Bottom")
check("the button in the title docks it", side(page, A) == "bottom", places(page))
page.js(f"document.querySelector({(A + ' .pn')!r}).focus()")
page.js("document.activeElement.click()")
menu = page.js("[document.querySelector('.where').getAttribute('role'), [...document.querySelectorAll('.where button')].map((b) => b.textContent + b.getAttribute('aria-checked')), document.activeElement.textContent]")
check("its menu says where the window is, and has the keyboard", menu == ["menu", ["Leftfalse", "Bottomtrue", "Rightfalse", "Floatingfalse"], "Bottom"], menu)
page.shot("dock-menu")
page.key("ArrowRight")
page.key("ArrowRight")
page.js("document.activeElement.click()")
time.sleep(0.3)
check("with the arrow keys another place is chosen, and the button keeps the keyboard", side(page, A) is None and page.js(f"document.activeElement === document.querySelector({(A + ' .pn')!r})"), (places(page), page.js("document.activeElement.className")))
page.js("document.activeElement.click()")
page.key("Escape")
check("Escape closes the menu only", page.js("document.querySelector('.where').hidden") and page.count(A) == 1)
page.press("#marks .cl")
page.press("#savedb")
check("closed and opened again, a window is docked where it was", side(page, "#marks") == "right" and places(page)[-1] == ["right", "act,marks"], places(page))
before = places(page)
page.js("document.getElementById('tidy').click()")
time.sleep(0.3)
check("Tidy leaves the docks alone", places(page) == before and side(page, A) is None, places(page))

# ---------- what is remembered ----------
choose(page, A, "Left")
time.sleep(0.6)
before = (places(page), rect(page, A), rect(page, B), rect(page, "#marks"), page.js("document.querySelector('#act').matches('.behind')"))
page.go()
ready(page)
until(lambda: page.count("#act"))
check("after a reload everything is docked as it was", (places(page), rect(page, A), rect(page, B), rect(page, "#marks"), page.js("document.querySelector('#act').matches('.behind')")) == before, (before, places(page)))
check("what was in the windows is there, too, and none has the keyboard", page.js("document.querySelectorAll('#marks .in *').length > 3 && document.activeElement === document.body"), page.js("document.activeElement.outerHTML.slice(0, 80)"))
page.js("m.pick(m.receivers[0]); d.toFront(m.receivers[0])")

# ---------- another band ----------
other = page.js("import('/state.js').then((s) => s.station.bands.find((b) => b.id !== s.station.band.id).id)")
go = lambda id: (page.js(f"import('/connection.js').then((c) => c.send('ask_band', {{ band: {id!r} }}))"), until(lambda: page.js(f"s.station.band.id === {id!r}")), time.sleep(0.6))
go(other)
check("on another band the side windows stay docked", side(page, "#act") == side(page, "#marks") == "right", (other, places(page)))
check("and what the receivers left is nobody's: no place stays empty", all(tabs for _, tabs in places(page)) and band(page)[0] == 0 and sound(page) == [], (places(page), sound(page)))
go("80m")
check("back again the receivers are docked where they were", places(page) == before[0] and near(rect(page, A), before[1], 1), (before[0], places(page)))

# ---------- small and large again ----------
page.press("#more>summary")
page.press("#helpb")
scrolled = lambda: page.js("document.querySelector('#help .topics').scrollTop")
page.js("import('/help.js').then((h) => h.openHelp('keys.md'))")
until(lambda: page.text("#help .topics h3") == "Keys and gestures")
time.sleep(0.3)
page.js("document.querySelector('#help .topics').scrollTop = 300")
kept = []
for place in ("Left", "Floating", "Bottom"):
    choose(page, "#help", place)
    kept.append(scrolled())
check("what was scrolled in a window stays so when it is docked and floats again", kept == [300] * 3, kept)
before = [places(page), band(page)] + [rect(page, k) for k in (A, B, "#act", "#help")]
for width, height in ((1100, 900), (900, 700), (790, 520), (1440, 420), (3000, 1400)):
    size(page, width, height)
    b = band(page)
    check(f"at {width} x {height} the band has at least 360 x 240, and nothing is broken", b[2] >= 360 and b[3] >= 240 and sound(page) == [], (b, sound(page), places(page)))
    if width == 790:
        check("where there is no room for both sides they become tabs of one", "left" not in {s for s, _ in places(page)} and any("A" in tabs and "," in tabs for _, tabs in places(page)), places(page))
        page.shot("dock-narrow")
    if width == 900:
        page.shot("dock-middling")
size(page, 1440, 900)
after = [places(page), band(page)] + [rect(page, k) for k in (A, B, "#act", "#help")]
check("large again, all is where it was", after == before, (before, after))
page.press("#help .cl")

# ---------- a phone and back ----------
before = (places(page), rect(page, A), rect(page, B))
size(page, 390, 844)
check("a phone has its tray and no docks", page.count(".pier") == 0 and page.js("document.querySelectorAll('#bench>.pan:not(.side)').length") == 2 and rect(page, "#desk")[2] == 390 and page.js("[...document.querySelectorAll('.pn')].every((b) => !b.checkVisibility())"), (page.count(".pier"), rect(page, "#desk")))
check("  with the receivers in their order", page.js("[...document.querySelectorAll('#bench>.pan:not(.side)')].map((p) => p.ariaLabel.at(-1)).join('')") == "AB")
page.shot("dock-phone")
size(page, 1440, 900)
check("and back from it everything is docked again", (places(page), rect(page, A), rect(page, B)) == before, (before, places(page)))

# ---------- the whole screen ----------
page.press(f"{A} .ex")
time.sleep(0.3)
check("“Make it small” would leave a hole, so docked it is “On the whole screen”", page.js("document.documentElement.matches('.wholly')"))
page.key("Escape")
time.sleep(0.3)
check("from which it goes back into its dock", side(page, A) == "left" and near(rect(page, A), before[1], 1), (side(page, A), rect(page, A)))

# ---------- the other views ----------
page.press("#vt")
time.sleep(0.8)
check("in Conversations the docks stay, and the lanes have the rest", places(page) == before[0] and near(rect(page, "#talk"), rect(page, "#desk"), 0) and page.js("v.width() > 0"), places(page))
check("  where a docked receiver is not rolled up", rect(page, A)[3] > 200, rect(page, A))
page.shot("dock-talk")
page.press("#vw")
time.sleep(0.5)
check("back at the waterfall it fits", places(page) == before[0] and sound(page) == [], sound(page))
page.clean("docking")

globe = opened(before=CARD)
globe.press("#vg")
time.sleep(1)
x, y = title(globe, B)
carry(globe, (x, y), (900, 780))
check("in World a hand can put a window over the buttons, too, and it lies above them", lowest(globe, B) and covers(globe, B, "#dock") and rect(globe, A)[0] == 12, (rect(globe, B), rect(globe, "#dock")))
choose(globe, B, "Right")
globe.press("#actb")
choose(globe, "#act", "Left")
time.sleep(0.5)
seen = globe.js("(() => { const c = document.getElementById('world'), b = c.getBoundingClientRect(), d = document.getElementById('desk').getBoundingClientRect(), q = document.querySelector(\".pan[aria-label='Receiver A']\").getBoundingClientRect(); return [c.width === Math.round(b.width), b.x === d.x && b.right === d.right, q.x - d.x] })()")
check("in World the globe has the room between the docks, and the column of windows begins at its left", seen == [True, True, 12] and places(globe) == [["left", "act"], ["right", "B"]], (seen, places(globe)))
globe.shot("dock-world")
globe.press("#vw")
time.sleep(0.5)
check("  and at the waterfall again the other one is where it stood", near(globe.js("(() => { const r = m.receivers[0]; return [r.x, r.y] })()"), [60, 200], 1) and sound(globe) == [], (globe.js("[m.receivers[0].x, m.receivers[0].y]"), sound(globe)))
globe.clean("World with docks")

land = opened(1000, 640, CARD, relief=True)
until(lambda: land.js("v.land.on"), 10)
choose(land, A, "Left")
time.sleep(1)
seen = land.js("(() => { const c = document.getElementById('relief'), b = document.getElementById('scope').getBoundingClientRect(), d = document.getElementById('dial').getBoundingClientRect(); return [v.land.on, c.width === Math.round(b.width), d.width === b.width, d.bottom < b.bottom] })()")
check("in 3D the land is as wide as the band beside a dock", seen == [True] * 4 and side(land, A) == "left", seen)
seen = land.js("(() => { const b = document.getElementById('scope').getBoundingClientRect(), q = v.freqAt(b.x + b.width * .25, b.y + v.land.front + 5); return [q, v.view.lo + v.view.w * .25] })()")
check("  and what a hand points at is there", abs(seen[0] - seen[1]) < 0.01, seen)
land.shot("dock-3d")

# ---------- over the buttons, in 3D ----------
x, y = title(land, B)
carry(land, (x, y), (x, 500))
check("in 3D a window can be put over the buttons as well", lowest(land, B), (rect(land, B), rect(land, "#time")))
there = rect(land, B)
land.js("w.placeAll()")
check("  and stays", near(rect(land, B), there, 1), (there, rect(land, B)))
land.js("document.getElementById('three').click()")  # the window lies over it
until(lambda: not land.js("v.land.on"), 10)
time.sleep(0.3)
high = rect(land, B)
land.js("document.getElementById('three').click()")
until(lambda: land.js("v.land.on"), 10)
time.sleep(1.2)
check("  on the flat waterfall it is as far up as it was down, and in 3D again it is back", high[1] < 60 and near(rect(land, B), there, 1), (high, rect(land, B), there))
land.clean("3D with docks")

# ---------- over the buttons ----------
short = opened(1280, 640, captions=True, captionLines=False)
until(lambda: short.js("!document.getElementById('capt').hidden"))
time.sleep(0.4)
check("by itself a window keeps clear of the buttons and the captions", not covers(short, A, "#dock") and not covers(short, B, "#capt") and rect(short, B)[1] + rect(short, B)[3] < rect(short, "#capt")[1])
x, y = title(short, B)
carry(short, (x, y), (x - 100, 560))
check("by hand it goes down to the time line, at 1280 x 640", lowest(short, B), (rect(short, B), rect(short, "#time")))
check("  over the buttons and the captions line, and it takes the clicks", covers(short, B, "#dock") and covers(short, B, "#capt"))
check("  while its title can be reached", title(short, B) is not None)
short.shot("dock-over-buttons")
there = rect(short, B)
short.press("#actb") if not covers(short, B, "#actb") else short.js("document.getElementById('actb').click()")
short.js("w.placeAll()")
check("  it stays there when all windows are placed", near(rect(short, B), there, 1), (there, rect(short, B)))
check("  and a window that opens by itself keeps clear", rect(short, "#act")[1] + rect(short, "#act")[3] <= rect(short, "#dock")[1], (rect(short, "#act"), rect(short, "#dock")))
time.sleep(0.6)
size(short, 1280, 560)
small_there = rect(short, B)
size(short, 1280, 640)
check("  after the browser window was smaller it is back", lowest(short, B) and near(rect(short, B), there, 1), (small_there, there, rect(short, B)))
time.sleep(0.5)
short.go()
ready(short)
check("  and after a reload, too", bool(until(lambda: near(rect(short, B), there, 1))), (there, rect(short, B)))
x, y = rect(short, A)[0] + rect(short, A)[2] - 5, rect(short, A)[1] + rect(short, A)[3] - 5
carry(short, (x, y), (x, 620))
check("one can be made so tall", lowest(short, A), (rect(short, A), rect(short, "#time")))
short.js("document.getElementById('tidy').click()")
time.sleep(0.3)
check("Tidy keeps clear of the buttons again", not covers(short, A, "#dock") and not covers(short, B, "#dock"))
short.js("import('/captions.js').then((c) => c.applyLines(true))")
time.sleep(0.4)
x, y = title(short, B)
carry(short, (x, y), (x, 560))
strip = rect(short, "#capt")
check("the tall captions have room of their own, which a window doesn't take", rect(short, B)[1] + rect(short, B)[3] <= strip[1] + 1, (rect(short, B), strip))
short.js("import('/captions.js').then((c) => c.applyLines(false))")
choose(short, A, "Bottom")
line, desk = rect(short, "#capt"), rect(short, "#desk")
check("the captions line stays over the band beside docks", desk[0] <= line[0] and line[0] + line[2] <= desk[0] + desk[2] and line[1] + line[3] < rect(short, A)[1], (line, desk))
short.clean("windows over the buttons")

# ---------- themes ----------
if options.themes:
    dressed = opened(theme="e13")
    until(lambda: dressed.count(".framed .part"))
    parts = dressed.count(f"{A} .part")
    choose(dressed, A, "Left")
    check("a docked window has no frame, but the colors of the theme", parts > 3 and dressed.count(f"{A} .part") == 0 and dressed.js(f"getComputedStyle(document.querySelector({A!r})).backgroundColor === getComputedStyle(document.querySelector({(B + ' .in')!r})).backgroundColor"), (parts, dressed.count(f"{A} .part")))
    x, y = dressed.middle(f"{B} .part[data-a=MOVE]")
    carry(dressed, (x, y), (1432, 400))
    dressed.press("#chatb")
    dressed.shot("dock-themed")
    check("a piece of a frame takes a window to a dock as well", side(dressed, B) == "right", places(dressed))
    choose(dressed, B, "Floating")
    check("and floating it has its frame again", dressed.count(f"{B} .part") == parts, dressed.count(f"{B} .part"))
    dressed.clean("docks in a theme")

# ---------- the controls of a docked receiver ----------
page = opened(layouts={"80m": [{**TWO[0], "more": True, "tab": "filter"}, TWO[1]]})
kind = lambda page: page.js(f"[...document.querySelectorAll('{A} [data-pane]')].filter((e) => !e.hidden).map((e) => e.dataset.pane).join()".replace("'Receiver A'", '"Receiver A"'))
was = kind(page)
choose(page, A, "Left")
page.press(f"{A} .mo")
page.press(f"{A} .mo")
check("a docked receiver still shows the kind of controls that was chosen", was == "filter" and kind(page) == "filter", (was, kind(page)))
choose(page, B, "Left")
carry(page, title(page, B), title(page, A))
kept = page.js("(() => { m.receivers[1].acts.tab('tools'); m.receivers[1].acts.tab('sound') })()") or page.press(".berthtab:first-child") or page.js("m.receivers.map((r) => r.dock.tab)")
check("and choosing another kind doesn't change its place among the tabs", kept == [0, 1] and places(page) == [["left", "A,B"]], (kept, places(page)))
page.clean("controls of a docked receiver")

# ---------- a damaged store ----------
bad = [
    ("nothing", None), ("a list", [1, 2]), ("words", {"sizes": "wide", "windows": "all"}),
    ("nonsense", {"sizes": {"left": -5, "right": "x", "bottom": 1e99}, "windows": {"act": {"side": "top", "key": "a", "open": True}, "chat": {"side": "left", "key": "<b>", "open": True}, "marks": 7, "help": {"side": "right", "key": "k", "pos": "x", "share": -3, "tab": None, "on": 1, "open": True}, "nobody": {"side": "left", "key": "k", "open": True}, "__proto__": {"side": "left"}}}),
]
for name, docks in bad:
    odd = opened(docks=docks, layouts={"80m": [{**TWO[0], "dock": {"side": 3}}, {**TWO[1], "dock": docks}]})
    time.sleep(0.3)
    right = [["right", "help"]] if name == "nonsense" else []
    check(f"what is stored may be damaged: {name}", places(odd) == right and odd.count("#bench>.pan") == 2 and band(odd)[2] >= 360 and sound(odd) == [], (places(odd), sound(odd)))
    odd.clean(name)
old = opened()
check("a layout from before there were docks is as it was", places(old) == [] and near(old.js("(() => { const r = m.receivers[1]; return [r.x, r.y, r.w, r.h] })()"), [700, 200, 320, 306], 1), places(old))
finish()
