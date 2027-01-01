"""Receivers of other people on the map: the layer, the line and the card."""
from browser import *

# The answer to POST /api/elsewhere/map, with 60 made-up receivers. The server has a test that it is one of its own.
RECEIVERS = json.loads((HERE / "receivers.json").read_text())
BY_NAME = {p["name"]: p for p in RECEIVERS["places"]}
LAYOUT = '{"theme":"plain","layouts":{"80m":[{"shade":false,"more":true,"mode":"%s","f":3860,"x":40,"y":60}]}}'
MODULES = """Promise.all(['receivers', 'audio', 'elsewhere', 'state', 'map-receivers', 'map-view', 'world', 'map-items', 'markers'].map((p) => import(document.querySelector('script[type=module]').src.replace('/main.js', `/${p}.js`))))
  .then(([m, a, e, s, mr, v, w, items, marks]) => { Object.assign(window, { m, a, e, s, mr, v, w, items, marks }); })"""
# Every ring that is drawn, where it is really drawn, and every name.
DRAWN = CARD + """(() => { const p = CanvasRenderingContext2D.prototype, arc = p.arc, text = p.fillText, clear = p.clearRect; window.arcs = []; window.names = [];
  p.clearRect = function (...a) { if (this.canvas.id === 'world') { window.arcs = []; window.names = []; } return clear.apply(this, a); };
  p.arc = function (x, y, r, ...more) { if (this.canvas.id === 'world' && (r === 3.4 || r === 4.8)) { const t = this.getTransform(); arcs.push([(x * t.a + t.e) / t.a, (y * t.d + t.f) / t.d, r]); } return arc.call(this, x, y, r, ...more); };
  p.fillText = function (words, x, y) { if (this.canvas.id === 'world') names.push([String(words), x, y, this.measureText(words).width]); return text.call(this, words, x, y); }; })();"""


def opened(mode="LSB", hand=False, **more):
    page = Page(store=LAYOUT % mode, before=DRAWN, **more)
    if hand:
        page.call("Emulation.setDeviceMetricsOverride", width=more["width"], height=more["height"], deviceScaleFactor=1, mobile=True)
        page.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
        page.go()
    until(lambda: page.count(".pan") and session(server).receivers)
    page.js(MODULES)
    until(lambda: page.js("!!window.mr && m.receivers[0]?.running"))
    page.press("#vg")
    until(lambda: page.js("document.querySelector('#world').checkVisibility()"))
    time.sleep(0.3)
    return page


def layer(page):
    """Press "Receivers" under "Show"."""
    if page.js("document.getElementById('layers').hidden"):
        page.js("[...document.querySelectorAll('#mapbar>button')].find((b) => b.textContent === 'Show').click()")
    there = page.js("(() => { const b = [...document.querySelectorAll('#layers button')].find((b) => b.textContent.startsWith('Receivers')); b?.click(); return !!b })()")
    page.js("dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))")
    return there


def answer(**more):
    server.station.lists = {**RECEIVERS, **more}


asked = lambda: len(server.station.lists_asked)
line = lambda page: page.js("[...document.querySelectorAll('#rxline b, #rxline span:not([hidden]), #rxline button:not([hidden])')].map((e) => e.textContent.replaceAll('\\u00a0', ' '))")
card = lambda page: page.js("document.getElementById('rx').hidden ? null : [...document.querySelectorAll('#rx :is(b, small, p, .for, button, a)')].filter((e) => e.checkVisibility()).map((e) => e.textContent.replaceAll('\\u00a0', ' '))")
title = lambda page: (card(page) or [""])[0]
buttons = lambda page: page.js("[...document.querySelectorAll('#rx .two button')].filter((b) => b.checkVisibility()).map((b) => (b.disabled ? '-' : '') + b.textContent)")
press = lambda page, words: page.js(f"[...document.querySelectorAll('#rx button, #rxline button')].find((b) => b.checkVisibility() && b.textContent === {words!r}).click()")
rings = lambda page: page.js("mr.ringsNow()")
cam = lambda page: page.js("({ ...v.cam })")
place_of = lambda name: BY_NAME[name]["id"]
asks = lambda: sent(server, lambda m: "places" in m)
last = lambda: {k: v for k, v in (asks() or [{}])[-1].items() if k != "id"}
rx = lambda: next(iter(session(server).receivers))
tell = lambda places=None, **more: session(server).tell_elsewhere(rx(), places, **more)
later = lambda page, ms: page.js(f"(() => {{ const real = performance.now.bind(performance); performance.now = () => real() + {ms}; }})()")
READY = {"state": "ready", "clear_db": 14.2, "share": 1.0, "why": None}


def look(page, lon, lat, scale=None):
    """Go there at once, and draw it."""
    page.js(f"(async () => {{ {f'v.zoomTo({scale});' if scale else ''} v.hold({{ lon: {lon}, lat: {lat} }}, v.cam.x, v.cam.y); {f'v.zoomTo({scale}); v.hold({{ lon: {lon}, lat: {lat} }}, v.cam.x, v.cam.y);' if scale else ''} document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', {{ key: 'ArrowUp' }})); v.hold({{ lon: {lon}, lat: {lat} }}, v.cam.x, v.cam.y); w.drawWorld(performance.now()); }})()")


def choose(page, name):
    """Open the card of a receiver, whatever covers it."""
    p = BY_NAME[name]
    look(page, p["lon"], p["lat"], 1e9)
    # The keyboard opens what is nearest to the middle.
    page.js("document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))")
    return until(lambda: title(page) == name, 3)


# ---------- nobody is asked ----------
fresh("owner")
server.station.features = ["world", "elsewhere"]
answer()
page = opened()
page.js("document.querySelector('#bands details').open = true")
page.js("[...document.querySelectorAll('#bands button')].find((b) => b.textContent.startsWith('40 m')).click()")
until(lambda: page.js("s.station.band.id") == "40m")
time.sleep(0.4)
check("nobody asks for the lists on loading, by opening World or on another band", asked() == 0, asked())
check("and the layer is off", line(page) and not page.js("document.getElementById('rxline').checkVisibility()") and page.js("document.getElementById('dayline').checkVisibility()"))
check("one press on Receivers", layer(page) and bool(until(asked)))
until(lambda: len(rings(page)) > 5)
time.sleep(0.5)
check("is one question, for the band of this page", server.station.lists_asked == [{"low_hz": 7_000_000, "high_hz": 7_300_000}], server.station.lists_asked)
page.press("#vw")
page.press("#vg")
time.sleep(0.4)
check("leaving World and coming back asks nothing", asked() == 1 and len(rings(page)) > 5, asked())
layer(page)
check("switched off, all of it goes", bool(until(lambda: not page.js("arcs.length") and page.js("document.getElementById('dayline').checkVisibility()"))))
page.js("s.save()")
check("and it is never kept", "receivers" not in page.js("localStorage.getItem('cqusdr')").replace("receivers-", ""), page.js("localStorage.getItem('cqusdr')"))
layer(page)
until(lambda: asked() == 2 and rings(page))
page.js("s.store.visitorView = true")
check("a visitor's view has none of it", bool(until(lambda: not page.js("arcs.length") and not page.js("document.getElementById('rxline').checkVisibility()") and page.js("mr.countPlaces()") == 0)) and not layer(page))
page.js("s.store.visitorView = false")
time.sleep(0.3)
check("and afterwards it is off", not page.js("arcs.length") and asked() == 2, asked())
page.clean("the layer")
for role, features in (("visitor", ["world"]), ("owner", ["world"])):
    fresh(role)
    server.station.features = features
    page = opened()
    check(f"{role} with {features[-1]}: the layer isn't offered", not layer(page) and asked() == 0 and not page.js("document.getElementById('rxline').checkVisibility()"))
    page.clean("without the layer")

# ---------- exactly where they are ----------
fresh("owner")
server.station.features = ["world", "elsewhere"]
answer()
page = opened()
layer(page)
until(lambda: rings(page))


def exactly(lon, lat, c):
    """Where a place has to be: a globe from far away that turns into a map after Mercator."""
    a, b, a0, b0 = (math.radians(d) for d in (lon, lat, c["lon"], c["lat"]))
    across = (a - a0 + math.pi) % (2 * math.pi) - math.pi
    ball = c["R"] * math.cos(b) * math.sin(across), c["R"] * (math.sin(b) * math.cos(b0) - math.cos(b) * math.sin(b0) * math.cos(across))
    up = lambda d: math.log(math.tan(math.pi / 4 + d / 2))
    flat = c["R"] * math.cos(b0) * across, c["R"] * math.cos(b0) * (up(b) - up(b0))
    return tuple(c[o] + s * (g + (f - g) * c["flat"]) for o, s, g, f in (("x", 1, ball[0], flat[0]), ("y", -1, ball[1], flat[1])))


KNOWN = ("Pine Shelf", "Stone Barn", "Raven Rock", "Oak Hollow", "East Orchard", "Poplar Row", "Harbor View")
for name, scale in (("the globe", 300), ("a globe that flattens", 1150), ("the flat map", 2500), ("counties", 9000), ("a town", 60_000), ("the closest", 1e9)):
    worst, flats = [], set()
    for known in KNOWN:
        p = BY_NAME[known]
        look(page, p["lon"] + 60 / scale, p["lat"] - 25 / scale, scale)
        c, arcs = cam(page), page.js("arcs")
        flats.add(round(c["flat"], 2))
        for ring in rings(page):
            q = next(q for q in RECEIVERS["places"] if q["id"] == ring["id"])
            x, y = exactly(q["lon"], q["lat"], c)
            worst.append((min((math.hypot(a[0] - x, a[1] - y) for a in arcs), default=99), q["name"]))
        near = [r for r in rings(page) if BY_NAME[known]["id"] == r["id"]]
        if scale > 1e4 and not near and known != "Pine Shelf":
            worst.append((99, f"{known} is missing"))
    check(f"{name}: every ring is within a pixel of its coordinates", len(worst) >= len(KNOWN) and max(worst)[0] < 1, [max(worst), len(worst), flats])
    apart = page.js("arcs.flatMap((a, i) => arcs.slice(i + 1).map((b) => Math.hypot(a[0] - b[0], a[1] - b[1])))")
    if 2000 < scale < 1e5:
        check(f"{name}: and none lies on another", min(apart, default=99) >= 17, min(apart, default=99))
look(page, 10, 50, 2500)
before = rings(page)
page.js("v.drag(40, 25)")
look(page, cam(page)["lon"], cam(page)["lat"])
moved = {r["id"]: r for r in rings(page)}
check("moving the map changes no ring", len(before) > 8 and all(moved[r["id"]]["n"] == r["n"] for r in before if r["id"] in moved) and len({r["id"] for r in before} & set(moved)) >= len(before) - 4, [len(before), len(moved)])

# ---------- none stays hidden ----------
hidden, shown = [], {}
for p in RECEIVERS["places"]:
    look(page, p["lon"], p["lat"], 1e9)
    ring = min(rings(page), key=lambda r: math.hypot(r["x"] - cam(page)["x"], r["y"] - cam(page)["y"]), default=None)
    c = cam(page)
    if not ring or math.hypot(ring["x"] - c["x"], ring["y"] - c["y"]) > 1 or ring["parts"] != 1 or (ring["n"] == 1) != (ring["id"] == p["id"] and p["lat"] != 44.98):
        hidden.append((p["name"], ring))
    shown[p["name"]] = ring and ring["n"]
check("at the closest zoom each of them has a ring in its place, and only those at one spot share it", not hidden and [n for n in shown.values() if n > 1] == [3, 3, 3], hidden)
counts = []
for scale in (300, 700, 2500, 6000, 20_000, 1e9):
    look(page, -93.27, 44.98, scale)
    counts.append(next((r["n"] for r in rings(page) if abs(r["x"] - cam(page)["x"]) < 30 and abs(r["y"] - cam(page)["y"]) < 30 and r["n"] > 1), 0))
check("fewer and fewer share a ring on the way in", counts == sorted(counts, reverse=True) and counts[0] >= 4 and counts[-1] == 3, counts)
numbers = page.js("names.filter(([w]) => /^\\d+$/.test(w)).map(([w]) => w)")
check("and its number says how many", numbers == ["3"], numbers)
look(page, -93.265, 44.98, 2500)
ring = next(r for r in rings(page) if r["n"] > 1 and r["parts"] > 1)
box = page.js("(() => { const b = document.getElementById('world').getBoundingClientRect(); return [b.x, b.y] })()")
page.click(box[0] + ring["x"], box[1] + ring["y"])
check("a press on such a ring opens no card, and goes near until they part", bool(until(lambda: sorted(r["n"] for r in rings(page)) == [1, 3] and cam(page)["flat"] == 1)) and card(page) is None, [rings(page), card(page)])
page.rest(lambda: cam(page)["R"])
trio = next(r for r in rings(page) if r["n"] == 3)
page.shot("map-parted")
page.click(box[0] + trio["x"], box[1] + trio["y"])
check("three at one spot say so on the card", bool(until(lambda: "1 of 3 here. About here: coordinates rounded to 0.01°, 1 km." in (card(page) or []))), card(page))
seen = [title(page)]
for _ in range(3):
    press(page, "Next")
    time.sleep(0.2)
    seen.append(title(page))
check("Next goes through these first", {*seen[:3]} == {"Juniper Rise", "Mill Pond", "Red Barn"} and seen[3] not in seen[:3], seen)
check("and the map goes to each", bool(until(lambda: (lambda c, at: math.hypot(at[0] - c["x"], at[1] - c["y"]) < 1)(cam(page), exactly(BY_NAME[seen[3]]["lon"], BY_NAME[seen[3]]["lat"], cam(page))))), seen[3])
check("exact coordinates need no such words", choose(page, "Pine Shelf") and not any("About here" in w for w in card(page)), card(page))
press(page, "×")

# ---------- names from close by ----------
close = [{**BY_NAME["Stone Barn"], "id": f"at:{n:016x}", "name": f"Hill number {n}", "lat": 42 + (n * 37 % 41) * 0.05, "lon": -72 - (n * 53 % 47) * 0.06, "host": f"n{n}.receiver.example"} for n in range(120)]
answer(places=close)
layer(page), layer(page)
until(lambda: page.js("mr.countPlaces()") == 120)
look(page, -73.4, 43, 6000)
check("from farther away they have no names", len(rings(page)) > 20 and not [w for w, *_ in page.js("names") if w.startswith("Hill")])
look(page, -73.4, 43, 9000 / math.cos(math.radians(43)))
names, c = page.js("names.filter(([w]) => w.startsWith('Hill'))"), cam(page)
at = {p["name"]: exactly(p["lon"], p["lat"], c) for p in close}
check("from county zoom on each says its name, right beside it", len(names) > 10 and all(5 < x - at[w][0] < 40 and abs(y - at[w][1]) < 2 for w, x, y, _ in names), [len(names), [(w, x - at[w][0], y - at[w][1]) for w, x, y, _ in names][:4]])
check("no name lies on another", not [(a[0], b[0]) for i, a in enumerate(names) for b in names[i + 1:] if a[1] < b[1] + b[3] and b[1] < a[1] + a[3] and abs(a[2] - b[2]) < 17])
covers = [(w, p["name"]) for w, x, y, wide in names for p in close if p["id"] in {r["id"] for r in rings(page)} and p["name"] != w and x - 5 - 4 < at[p["name"]][0] < x + wide + 5 + 4 and abs(at[p["name"]][1] - y) < 12]
check("nor on the ring of another", not covers, covers[:4])
far = lambda name: math.hypot(at[name][0] - c["x"], at[name][1] - c["y"])
drawn = [next(p["name"] for p in close if p["id"] == r["id"]) for r in rings(page)]
crowded = lambda name: any(5 < at[o][0] - at[name][0] < 10 + 130 and abs(at[o][1] - at[name][1]) < 14 for o in drawn if o != name)
check("and the nearest to the middle go first, but for those with no room for a name", all(crowded(n) for n in drawn if far(n) < far(names[0][0])) and [n[0] for n in names] == sorted((n[0] for n in names), key=far), [n[0] for n in names][:5])
page.shot("map-names")

# ---------- what is on the map as well ----------
answer()
layer(page), layer(page)
until(lambda: page.js("mr.countPlaces()") == 60)
look(page, -99.96, 46.47, 3000)
stone = lambda: next(r for r in rings(page) if r["id"] == place_of("Stone Barn"))


def contact(name, dx, dy):
    lon, lat = page.js(f"(() => {{ const p = v.placeAt({stone()['x']} + {dx}, {stone()['y']} + {dy}); return [p.lon, p.lat] }})()")
    page.js(f"items.heard({{ f: 3573, name: {name!r}, text: '', decoder: 'ft8', at_ms: Date.now(), position: {{ lat: {lat}, lon: {lon} }} }})")
    look(page, cam(page)["lon"], cam(page)["lat"])


contact("K1ABC", 5, 0)
page.click(box[0] + stone()["x"] + 1, box[1] + stone()["y"])
check("who was heard wins where a press could mean either", bool(until(lambda: "K1ABC" in (page.text("#about b") or "") and not page.js("document.getElementById('about').hidden"))) and card(page) is None, card(page))
page.js("items.forget(); document.querySelector('#about .cl').click()")
contact("K1XYZ", 18, 0)
page.click(box[0] + stone()["x"], box[1] + stone()["y"])
check("but not over a receiver that is clearly meant", bool(until(lambda: title(page) == "Stone Barn")) and page.js("document.getElementById('about').hidden"), card(page))
press(page, "×")
page.js("items.forget()")
spot = BY_NAME["Stone Barn"]
marker = lambda id, kind, lat: {"name": f"M{id}", "kind": kind, "lat": lat, "lon": spot["lon"], "note": "", "link": ""}
server.station.mark([marker(1, "receiver", spot["lat"] + 0.004), marker(2, "repeater", spot["lat"] - 0.004), marker(3, "receiver", spot["lat"] + 0.012)])
page.js("marks.refreshMarkers()")
until(lambda: page.js("marks.allMarkers().length") == 3)
marked = lambda: page.js("marks.drawMarkers(document.createElement('canvas').getContext('2d'), null, 1).map((s) => s.item.id).sort()")
look(page, spot["lon"], spot["lat"], 900_000)
check("a marker of the same receiver isn't there twice, and others stay", marked() == [2, 3], marked())
layer(page)
time.sleep(0.2)
check("without the layer it is back", marked() == [1, 2, 3], marked())
page.clean("the rings")

# ---------- the line ----------
fresh("owner")
server.station.features = ["world", "elsewhere"]
NOW, MINUTES, DAYS = RECEIVERS["now_ms"], 60_000, 86_400_000
BOOK, LINK = RECEIVERS["lists"]
answer()
server.station.lists_late = 0.8
page = opened()
layer(page)
check("it says that it waits", bool(until(lambda: line(page) == ["Getting the lists of receivers…"], 0.7)), line(page))
GOOD = "60 receivers for 80 m, 23 within 3,000 km"
check("then how many, how near and from where", bool(until(lambda: line(page) == [GOOD, "From Receiverbook, 5 hours old, and linkfanel.net, 12 minutes old", "Nearest"])), line(page))
check("the sources are links that tell nothing", page.js("[...document.querySelectorAll('#rxline a')].map((a) => [a.href, a.target, a.rel])") == [["https://www.receiverbook.de/map", "_blank", "noopener noreferrer"], ["http://rx.linkfanel.net/", "_blank", "noopener noreferrer"]])
check("no card opens by itself", card(page) is None)
server.station.lists_late = 0


def told(places=RECEIVERS["places"], *lists):
    count = asked()
    answer(places=places, lists=list(lists))
    layer(page), layer(page)
    until(lambda: asked() == count + 1)
    until(lambda: not line(page)[0].startswith("Getting"))
    return line(page)


gone = lambda l, state, **more: {**l, "at_ms": None, "state": state, **more}
old = {**BOOK, "at_ms": NOW - 3 * DAYS, "state": "old"}
QUARTER, DAY = {"again_ms": NOW + 15 * MINUTES}, {"again_ms": NOW + DAYS}
for name, lists, words in (
        ("one that is old", ({**old, **DAY, "why": "HTTP 403"}, LINK), "Receiverbook: HTTP 403, so that list is 3 days old. Next attempt possible in 24 h. linkfanel.net, 12 minutes old"),
        ("one that is old and was asked for another band", ({**old, **QUARTER}, LINK), "Receiverbook can't be asked for a new list yet, so that list is 3 days old. Next attempt possible in 15 min. linkfanel.net, 12 minutes old"),
        ("one that didn't come", (gone(BOOK, "missing", why="No TCP answer within 10 s", **QUARTER), LINK), "From linkfanel.net, 12 minutes old. The list from Receiverbook didn't come: No TCP answer within 10 s. Next attempt possible in 15 min."),
        ("one that can't be asked for", (gone(BOOK, "later", **QUARTER), LINK), "From linkfanel.net, 12 minutes old. The list from Receiverbook can't be asked for yet. Next attempt possible in 15 min."),
        ("and why, if it failed", (gone(BOOK, "later", why="HTTP 429", **DAY), LINK), "From linkfanel.net, 12 minutes old. The list from Receiverbook can't be asked for yet. Last time: HTTP 429. Next attempt possible in 24 h."),
        ("one that is never used", (gone(BOOK, "never"), LINK), "From linkfanel.net, 12 minutes old. Receiverbook is on your list “Never use”, so it isn't asked."),
        ("one that is never used, with a list from before", ({**old, "state": "never"}, LINK), "From linkfanel.net, 12 minutes old. Receiverbook is on your list “Never use”, so it isn't asked. That list is 3 days old."),
        ("above 30 MHz, only one", ({**BOOK, "at_ms": NOW - 61_000},), "From Receiverbook, 1 minute old")):
    now = told(RECEIVERS["places"], *lists)
    check(f"{name} is told", now == [GOOD, words, "Nearest"], now)
now = told([], BOOK, LINK)
check("none for this band", now == ["No receivers for 80 m are on the lists.", "From Receiverbook, 5 hours old, and linkfanel.net, 12 minutes old"], now)
layer(page)
page.js("location.reload()")
until(lambda: not page.js("!!window.mr"))
until(lambda: page.count(".pan") and page.js(MODULES) is None and page.js("!!window.mr"))
answer(places=[], lists=[gone(BOOK, "missing"), gone(LINK, "later")])
layer(page)
NONE = ["The lists of receivers didn't come.", "Those you kept are under Elsewhere in a receiver's window.", "Try again"]
none = lambda why: [NONE[0], f"{why} {NONE[1]}", NONE[2]]
check("when both are missing it says so of each, and where the kept ones are", bool(until(lambda: line(page) == none("The list from Receiverbook didn't come. The list from linkfanel.net can't be asked for yet."))), line(page))
server.station.lists_away = True
count = asked()
press(page, "Try again")
check("Try again asks once more, and trouble is told with its cause", bool(until(lambda: asked() == count + 1 and line(page) == none("This station answered HTTP 502."))), [asked() - count, line(page)])
page.js("window.fetched = fetch")
for reply, why in (("Promise.reject(new TypeError('Failed to fetch'))", "No connection to this station."), ("Promise.reject(new DOMException('', 'TimeoutError'))", "This station didn't answer within 120 s."),
                   ("Promise.resolve(new Response('<p>'))", "This station's answer can't be read."), ("Promise.resolve(new Response('{}'))", "This station's answer can't be read.")):
    page.js(f"window.fetch = (...a) => String(a[0]).endsWith('/elsewhere/map') ? {reply} : fetched(...a)")
    press(page, "Try again")
    check(f"so is {reply[16:40]}", bool(until(lambda: line(page) == none(why))), line(page))
page.js("window.fetch = fetched")
server.station.lists_away = False
answer()
press(page, "Try again")
until(lambda: line(page)[0] == GOOD)
server.station.lists_away = True
layer(page), layer(page)
until(lambda: asked() == count + 3)
time.sleep(0.3)
check("what there is stays when the next question fails", line(page)[0] == GOOD and len(rings(page)) > 5, line(page))
server.station.lists_away = False
choose(page, "Birch Lane")
page.js("document.querySelector('#bands details').open = true")
page.js("[...document.querySelectorAll('#bands button')].find((b) => b.textContent.startsWith('40 m')).click()")
check("on another band the rings stay, and the line says so", bool(until(lambda: line(page) == ["These receivers are for 80 m", "Your radio is on 40 m now.", "Get 40 m"])) and rings(page) and asked() == count + 3, line(page))
until(lambda: page.js("s.station.band.id") == "40m")
page.js("m.add({ mode: 'LSB', f: 7185 })")
check("and the buttons of the card are off", bool(until(lambda: "Get the receivers for 40 m first." in (card(page) or []))) and buttons(page) == ["-With ours", "-Instead of ours"], card(page))
press(page, "Get 40 m")
check("one press gets those", bool(until(lambda: line(page)[0] == GOOD.replace("80", "40"))) and server.station.lists_asked[-1]["low_hz"] == 7e6 and buttons(page), [line(page), buttons(page)])
page.clean("the line")

# ---------- hostile answers ----------
fresh("owner")
server.station.features = ["world", "elsewhere"]
page = opened()
good = BY_NAME["Stone Barn"]
BAD = [None, 7, [], {}, *({**good, "id": f"at:{n:016x}", **bad} for n, bad in enumerate((
    {"id": "hill"}, {"id": 7}, {"kind": "constructor"}, {"kind": None}, {"lat": None}, {"lat": 91}, {"lon": "1"}, {"lon": 1e300}, {"host": "a/b"}, {"host": "javascript:alert(1)//"}, {"host": ""}, {"host": None}, {"host": "x" * 300}, {"port": 0}, {"port": 1.5}, {"port": "80"})))]
odd = [{**good, "id": "at:" + "e" * 16, "name": "<img src=x onerror=trouble.push(2)>" + "x" * 9000, "host": "odd.receiver.example", "note": "y" * 9000, "free": -1, "link": "javascript:trouble.push(3)", "lat": 10, "lon": 10}]
server.station.odd = {"/api/elsewhere/map"}
answer(places=BAD + [good] + odd, lists=[None, 7, {**BOOK, "link": "javascript:trouble.push(4)"}, {**LINK, "name": "<b>L</b>"}])
layer(page)
check("what makes no sense is left out", bool(until(lambda: page.js("mr.countPlaces()") == 2)) and "<b>L</b>" in line(page)[1] and "Receiverbook" not in line(page)[1], [page.js("mr.countPlaces()"), line(page)])
look(page, 10, 10, 1e9)
page.js("document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))")
until(lambda: card(page))
check("names are text and no longer than they may be", len(title(page)) == 60 and page.count("#rx img") == 0 and page.js("document.querySelector('#rx a').href") == "http://odd.receiver.example:8073/", [title(page), page.js("document.querySelector('#rx a').href")])
answer(places="many", lists={})
layer(page), layer(page)
time.sleep(0.4)
answer(places=[{**good, "id": f"at:{n:016x}", "lat": (n % 160) - 80 + 0.123, "lon": n % 350 - 175 + 0.123} for n in range(3500)])
layer(page), layer(page)
check("and no more than 3,000 are taken", bool(until(lambda: page.js("mr.countPlaces()") == 3000)), page.js("mr.countPlaces()"))
page.clean("hostile answers")

# ---------- the card before a press ----------
fresh("owner")
server.station.features = ["world", "elsewhere"]
server.station.places = [{"id": "mine", "name": "My <i>meadow</i>", "kind": "openwebrx", "host": "meadow-hill.receiver.example", "port": 443, "secure": True}]
answer()
page = opened()
layer(page)
until(lambda: rings(page))
choose(page, "Canyon Pond")
check("a KiwiSDR says what is known of it", card(page) == ["Canyon Pond", "×", "KiwiSDR, about 890 km west of this station", "canyon-pond.receiver.example:8073", "About here: coordinates rounded to 0.1°, 10 km.", "2 of 8 places free 12 minutes ago. Inverted V, 12 m high.", "AFor 3.8600 MHz LSB", "With ours", "Instead of ours", "Open its page", "Next"], card(page))
check("its page is a link that tells nothing", page.js("(() => { const a = document.querySelector('#rx a'); return [a.href, a.target, a.rel] })()") == ["http://canyon-pond.receiver.example:8073/", "_blank", "noopener noreferrer"])
p = BY_NAME["Meadow Hill"]
look(page, p["lon"], p["lat"], 1e9)
page.js("document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))")
until(lambda: title(page) == "My <i>meadow</i>")
check("an OpenWebRX may be elsewhere, and one on the list has the owner's name", card(page)[0] == "My <i>meadow</i>" and "https://meadow-hill.receiver.example" in card(page) and "Has 80 m, but may be on another band now." in card(page) and page.count("#rx b i") == 0, card(page))
choose(page, "Birch Lane")
check("a full one says so, and its buttons are off", "All 4 places were taken 12 minutes ago." in card(page) and buttons(page) == ["-With ours", "-Instead of ours"], card(page))
page.shot("map-full")
page.js("m.receivers[0].acts.mode('FM')")
choose(page, "Canyon Pond")
check("it needs a receiver on a voice mode", bool(until(lambda: "Open a receiver on USB, LSB, AM or SAM first." in card(page))) and buttons(page) == ["-With ours", "-Instead of ours"], card(page))
page.js("m.receivers[0].acts.mode('LSB')")
until(lambda: buttons(page) == ["With ours", "Instead of ours"])
page.js("m.receivers[0].running = false; mr.fillCard()")
check("and our radio", "This station's radio isn't running right now." in card(page) and buttons(page)[0] == "-With ours", card(page))
page.js("m.receivers[0].running = true")
page.js("m.receivers[0].elsewhere = { wish: { play: 'best', only: null, places: ['a', 'b', 'c'] } }; mr.fillCard()")
check("and room in the window", "This receiver has three other places already. Leave one first." in card(page) and buttons(page)[0] == "-With ours", card(page))
page.js("m.receivers[0].elsewhere = null; mr.fillCard()")
for ago, words in ((90 * MINUTES * 2, "0 of 4 places free 3 hours ago. Dipole, 8 m high."), (2 * DAYS, "Dipole, 8 m high.")):
    told(RECEIVERS["places"], BOOK, {**LINK, "at_ms": NOW - ago})
    choose(page, "Birch Lane")
    check(f"numbers {ago // 3_600_000} hours old count less", bool(until(lambda: words in (card(page) or []))) and buttons(page) == ["With ours", "Instead of ours"], card(page))
page.js("document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', { key: '0' }))")
press(page, "Nearest")
order = [title(page)]
for _ in range(59):
    press(page, "Next")
    order.append(title(page))
far = lambda name: math.acos(max(-1, min(1, math.sin(math.radians(42.5)) * math.sin(math.radians(q["lat"])) + math.cos(math.radians(42.5)) * math.cos(math.radians(q["lat"])) * math.cos(math.radians(q["lon"] + 71))))) if (q := next(p for p in RECEIVERS["places"] if p["name"].startswith(name[:12]) or name.startswith("My") and p["name"] == "Meadow Hill")) else 0
check("Nearest and then Next go outward, and around at the end", len({*order}) == 60 and [round(far(n), 4) for n in order] == sorted(round(far(n), 4) for n in order), order)
press(page, "Next")
check("the last leads to the first", title(page) == order[0], title(page))
check("until now nobody was connected to", not asks(), asks())

# ---------- pressing ----------
goes = lambda page: page.js("[...document.querySelectorAll('#rx p')].filter((e) => e.checkVisibility()).map((e) => e.textContent.replaceAll('\\u00a0', ' '))")
hears = lambda page: page.js("[...document.querySelectorAll('.pan .places li')].map((l) => l.querySelector('b').textContent)")
told(RECEIVERS["places"], BOOK, LINK)
choose(page, "Canyon Pond")
page.js("(() => { const b = document.querySelector('#rx .go'); b.click(); b.click(); })()")
CANYON, STONE = place_of("Canyon Pond"), place_of("Stone Barn")
check("one press connects once, however often it is pressed", bool(until(asks)) and not time.sleep(0.4) and len(asks()) == 1 and last() == {"places": [CANYON], "play": "best", "only": None}, asks())
check("the card says that it connects", bool(until(lambda: goes(page) == ["Connecting", "You hear ours until it plays."])) and buttons(page) == ["Turn off", "Keep"], [goes(page), buttons(page)])
check("and so does the window", bool(until(lambda: hears(page) == ["Ours", "Canyon Pond"])), hears(page))
tell({CANYON: {"state": "lining_up", "clear_db": 12.1}})
check("lining up", bool(until(lambda: goes(page) == ["12 dB, syncing", "You hear ours until somebody is heard at both places."])), goes(page))
tell({CANYON: {"why": "Syncing: waiting for speech that both receivers hear."}})
check("in the station's exact words", bool(until(lambda: goes(page) == ["12 dB, syncing", "Syncing: waiting for speech that both receivers hear. You hear ours until then."])), goes(page))
tell({CANYON: READY, "ours": {"share": 0.0}})
check("ready", bool(until(lambda: goes(page) == ["14 dB, heard now", "With ours: whichever is clearer now."])), goes(page))
filled = lambda: page.js("arcs.filter((a) => a[2] === 4.8).length")
check("and its ring is filled", bool(until(lambda: filled() == 1)), page.js("arcs"))
page.shot("map-with")
for name, words in (("Blend", "With ours: made into one."), ("Beside", "Ours on the left, this one on the right.")):
    page.js(f"[...document.querySelectorAll('.pan .ew .seg button')].find((b) => b.textContent === {name!r}).click()")
    check(f"{name} is told", bool(until(lambda: goes(page)[1:] == [words])), goes(page))
page.js("[...document.querySelectorAll('.pan .places .one')].at(-1).click()")
check("alone, too", bool(until(lambda: last()["only"] == CANYON and goes(page)[1:] == ["Instead of ours. The waterfall is still ours."])), goes(page))
page.js("[...document.querySelectorAll('.pan .places .one')].at(-1).click()")
until(lambda: last()["only"] is None)
press(page, "×")
time.sleep(0.2)
check("closing the card changes nothing", card(page) is None and len(session(server).others) == 1 and filled() == 1)
choose(page, "Canyon Pond")
check("and opening it again shows how it goes", goes(page) == ["14 dB, heard now", "Ours on the left, this one on the right."], goes(page))

# ---------- trying another ----------
choose(page, "Stone Barn")
press(page, "With ours")
check("the old one stays while another is tried", bool(until(lambda: last() == {"places": [CANYON, STONE], "play": "beside", "only": None})), last())
check("which the card says", bool(until(lambda: goes(page) == ["Connecting", "You go on hearing Canyon Pond until it plays."])), goes(page))
page.shot("map-another")
tell({STONE: {"state": "lining_up", "clear_db": 8.0}})
until(lambda: goes(page)[0] == "8 dB, syncing")
time.sleep(0.3)
check("also while it lines up", len(last()["places"]) == 2 and buttons(page) == ["Turn off", "Keep"], [last(), buttons(page)])
later(page, 61_000)
check("after a minute the old one can be left by hand", bool(until(lambda: buttons(page)[-1] == "Leave Canyon Pond")) and len(last()["places"]) == 2, buttons(page))
page.shot("map-leave")
tell({STONE: READY, CANYON: {"share": 0.0}})
check("once it is ready the old one goes", bool(until(lambda: last() == {"places": [STONE], "play": "beside", "only": None})), last())
for state in ("other_band", "busy", "refused", "gone", "waiting"):
    choose(page, "Canyon Pond")
    if "Try again" not in buttons(page) and "With ours" not in buttons(page):
        later(page, 121_000)
        press(page, "×")
        choose(page, "Canyon Pond")
    press(page, "Instead of ours")
    until(lambda: last()["places"] == [STONE, CANYON])
    first = last()
    tell({CANYON: {"state": state, "why": "Now on 14 to 14.35 MHz (20 m)."}})
    left = until(lambda: last() == {"places": [STONE], "play": "beside", "only": None})
    check(f"{state}: the new one goes, the old one stays", first["only"] is None and bool(left) and bool(until(lambda: goes(page) == ["Now on 14 to 14.35 MHz (20 m).", "We left it. You still hear Stone Barn."])) and buttons(page) == [], [first, last(), goes(page), buttons(page)])
page.shot("map-over")
later(page, 121_000)
check("after two minutes it can be tried again", bool(until(lambda: buttons(page) == ["Try again"])) and last()["places"] == [STONE], buttons(page))
press(page, "Try again")
until(lambda: last()["places"] == [STONE, CANYON])
tell({CANYON: {"state": "lining_up", "clear_db": 9}})
check("which is the same press again: alone it takes over as soon as it sounds", bool(until(lambda: last() == {"places": [CANYON], "play": "beside", "only": CANYON})), last())
choose(page, "Stone Barn")
press(page, "With ours")
until(lambda: last()["places"] == [CANYON, STONE])
press(page, "Turn off")
check("Turn off on one that is tried leaves only that one", bool(until(lambda: last() == {"places": [CANYON], "play": "beside", "only": CANYON})) and buttons(page) == ["With ours", "Instead of ours"], [last(), buttons(page)])
press(page, "With ours")
until(lambda: last()["places"] == [CANYON, STONE])
choose(page, "Dry Creek")
press(page, "With ours")
check("a third takes the place of the one that is only tried", bool(until(lambda: last()["places"] == [CANYON, place_of("Dry Creek")])) and last()["only"] == CANYON, last())
press(page, "Keep")
until(lambda: last()["places"] == [CANYON, place_of("Dry Creek")] and [p["name"] for p in server.station.places][1:] == ["Dry Creek"])
until(lambda: page.js("m.receivers[0].elsewhere.wish.places") == [CANYON, "dry-creek"])
choose(page, "Stone Barn")
press(page, "With ours")
check("but not once that one is on the list", bool(until(lambda: last()["places"] == [CANYON, "dry-creek", STONE])), last())
press(page, "Turn off")
until(lambda: last()["places"] == [CANYON, "dry-creek"])
page.js("e.leavePlace(m.receivers[0], 'dry-creek')")
until(lambda: last()["places"] == [CANYON])
page.js("e.changePlaces((all) => all.filter((p) => p.id === 'mine'), 'x')")
until(lambda: len(server.station.places) == 1)
time.sleep(0.5)
page.clean("pressing")

# ---------- keeping ----------
choose(page, "Canyon Pond")
tell({CANYON: READY})
count = len(asks())
press(page, "Keep")
kept = lambda: [(p["name"], p["kind"], p["host"], p["port"]) for p in server.station.places]
check("Keep puts it on the list", bool(until(lambda: kept()[1:] == [("Canyon Pond", "kiwisdr", "canyon-pond.receiver.example", 8073)])) and bool(until(lambda: page.said() == "Canyon Pond is on your list now.")), [kept(), page.said()])
check("the button says so", bool(until(lambda: buttons(page) == ["Turn off", "-On your list"])), buttons(page))
time.sleep(0.8)
check("it goes on under its new id", goes(page)[0] == "14 dB, heard now" and page.js("m.receivers[0].elsewhere.wish.places") == ["canyon-pond"] and page.js("m.receivers[0].elsewhere.wish.only") == "canyon-pond" and len(asks()) == count, [goes(page), page.js("m.receivers[0].elsewhere.wish"), len(asks()) - count])
choose(page, "Stone Barn")
press(page, "With ours")
until(lambda: last()["places"] == ["canyon-pond", STONE])
tell({STONE: READY})
time.sleep(0.4)
check("one from the list is never replaced", len(last()["places"]) == 2 and [*session(server).others[rx()]["now"]] == ["ours", "canyon-pond", STONE], last())
press(page, "Turn off")
until(lambda: last()["places"] == ["canyon-pond"])
choose(page, "Canyon Pond")
count = len(asks())
page.js("e.changePlaces((all) => all.filter((p) => p.id === 'mine'), 'x')")
until(lambda: len(kept()) == 1)
wish = lambda: page.js("m.receivers[0].elsewhere?.wish")
check("taken off the list it goes on as one from the map", bool(until(lambda: wish() == {"places": [CANYON], "play": "beside", "only": None})) and len(asks()) == count and goes(page)[0] == "14 dB, heard now" and buttons(page) == ["Turn off", "Keep"], [wish(), goes(page), buttons(page)])
press(page, "Turn off")
check("and can be left", bool(until(lambda: last()["places"] == [] and not session(server).others)), last())
later(page, 121_000)
choose(page, "Dry Creek")
press(page, "With ours")
until(lambda: last()["places"] == [place_of("Dry Creek")])
press(page, "Keep")
until(lambda: len(kept()) == 2 and "Dry Creek" in page.said())
page.undo()
check("Undo takes it off the list again", bool(until(lambda: len(kept()) == 1)), kept())
DRY, shown = place_of("Dry Creek"), []
for _ in range(20):
    shown.append(tuple(buttons(page)))
    clock.sleep(0.05)
check("and nobody hangs up", all(b[:1] == ("Turn off",) for b in shown) and shown[-1] == ("Turn off", "Keep") and wish()["places"] == [DRY] and DRY in session(server).others[rx()]["now"], [{*shown}, wish()])

# ---------- never use ----------
tell({DRY: READY})
until(lambda: goes(page)[0] == "14 dB, heard now")
page.settings("elsewhere")
until(lambda: "Never use" in (page.text("#set main") or "") and page.count("[aria-label='Address never to use']"))
page.js("document.querySelector('[aria-label=\"Address never to use\"]').value = 'dry-creek.receiver.example'")
page.js("document.querySelector('[aria-label=\"Address never to use\"]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))")
check("an address that is never to be used is left, and the card says why", bool(until(lambda: goes(page) == ["Address is on this station's list “Never use” now, disconnected.", "We left it, and you hear ours."])) and last()["places"] == [], [goes(page), last()])
page.leave()
choose(page, "Stone Barn")
later(page, 121_000)
choose(page, "Dry Creek")
check("and can't be asked again", bool(until(lambda: "Its address is on this station's list “Never use”." in (card(page) or []))) and buttons(page) == ["-With ours", "-Instead of ours"], card(page))
server.station.never_hosts = ()
page.js("e.neverUsed([])")
check("until it is off that list", bool(until(lambda: buttons(page) == ["With ours", "Instead of ours"])), card(page))
until(lambda: not session(server).others)
server.station.places = [{"id": f"p{n}", "name": f"Place {n}", "kind": "openwebrx", "host": f"p{n}.example", "port": 80} for n in range(20)]
server.station.places_revision += 1
page.js("e.loadPlaces()")
until(lambda: page.js("e.allPlaces().length") == 20)
choose(page, "Lantern Hill")
if "Turn off" not in buttons(page):
    press(page, "With ours")
until(lambda: "Keep" in buttons(page))
press(page, "Keep")
check("a full list says so", bool(until(lambda: page.said() == "There is room for 20. Remove one first.")) and len(kept()) == 20, page.said())

# ---------- the last one, and a connection that breaks ----------
press(page, "Turn off")
check("Turn off ends it", bool(until(lambda: last()["places"] == [] and not session(server).others)) and buttons(page) == ["With ours", "Instead of ours"], [last(), buttons(page)])
press(page, "Instead of ours")
LANTERN = place_of("Lantern Hill")
check("alone from the start it is asked for as that", bool(until(lambda: last() == {"places": [LANTERN], "play": "beside", "only": LANTERN})), last())
press(page, "×")
tell({LANTERN: {"state": "refused", "why": "Password required, or only channels with a password are free. We never send one."}})
check("with the card closed a refusal is told", bool(until(lambda: page.said() == "Lantern Hill: Password required, or only channels with a password are free. We never send one. You hear ours.")) and bool(until(lambda: last()["places"] == [])), page.said())
choose(page, "Lantern Hill")
check("and still stands on the card", goes(page) == ["Password required, or only channels with a password are free. We never send one.", "We left it, and you hear ours."], goes(page))
later(page, 121_000)
page.js("document.querySelector('#toast').style.display = 'none'")
press(page, "×")
choose(page, "Lantern Hill")
check("later it begins anew", buttons(page) == ["With ours", "Instead of ours"], buttons(page))
press(page, "With ours")
until(lambda: session(server).others)
tell({LANTERN: READY})
before = session(server)
before.sock.shutdown(2)
until(lambda: server.station.sessions and session(server) is not before and session(server).receivers, 10)
until(lambda: "Other places disconnected" in page.said())
check("after a broken connection nothing comes back by itself, nor is it offered so soon", not asks() and not page.js("document.querySelector('#toast button').checkVisibility()") and bool(until(lambda: goes(page) == ["Connection to this station lost.", "We left it, and you hear ours."])), [asks(), goes(page)])
page.clean("the end")

# ---------- by the keyboard alone ----------
fresh("owner")
server.station.features = ["world", "elsewhere"]
answer()
page = opened()
page.js("document.activeElement.blur()")


def tab_to(test, most=80):
    for _ in range(most):
        page.key("Tab")
        if page.js(f"(() => {{ const e = document.activeElement; return {test} }})()"):
            return True
    return False


def enter():
    for kind in ("keyDown", "keyUp"):
        page.call("Input.dispatchKeyEvent", type=kind, key="Enter", code="Enter", windowsVirtualKeyCode=13, **({"text": "\r"} if kind == "keyDown" else {}))


steps = [tab_to("e.textContent === 'Show'")]
enter()
steps.append(page.js("(() => { const b = [...document.querySelectorAll('#layers button')].find((b) => b.textContent.startsWith('Receivers')); b.focus(); return !!b })()"))
enter()
until(lambda: line(page)[-1] == "Nearest")
steps += [tab_to("e.textContent === 'Nearest'")]
enter()
until(lambda: card(page))
steps += [tab_to("e.textContent === 'With ours'", 4)]
enter()
steps += [bool(until(asks)), bool(until(lambda: page.js("document.activeElement.textContent") == "Turn off"))]
enter()
steps += [bool(until(lambda: last()["places"] == [])), bool(until(lambda: page.js("document.activeElement.textContent") == "With ours"))]
check("the keyboard is enough, and stays in the card", all(steps), steps)
page.key("Escape")
check("Escape closes it, and the map has the keyboard", bool(until(lambda: card(page) is None)) and page.js("document.activeElement.id") == "world", page.js("document.activeElement.id"))
choose(page, "Red Barn")
look(page, BY_NAME["Red Barn"]["lon"], BY_NAME["Red Barn"]["lat"], 9000)
page.js("document.querySelector('#rx footer button').focus()")
seen = [title(page)]
for _ in range(4):
    enter()
    seen.append(title(page))
    page.rest(lambda: [cam(page)["lon"], cam(page)["lat"]])
    seen.append(page.js("document.activeElement.textContent"))
check("Next keeps the keyboard, also on the way to one far outside of the map", seen[2::2] == ["Next"] * 4 and len({seen[0], *seen[1::2]}) == 5, seen)
check("and there the card is seen again", bool(until(lambda: page.js("getComputedStyle(document.getElementById('rx')).opacity") == "1")))
page.key("Escape")
check("and it is said aloud", choose(page, "Canyon Pond") and bool(until(lambda: "2 of 8 places free" in page.text("#say"))), page.text("#say"))
page.clean("the keyboard")

# ---------- how long a picture takes ----------
answer(places=[{**good, "id": f"at:{n:016x}", "name": f"R{n}", "host": f"r{n}.receiver.example", "lat": 36 + (n * 7919 % 1000) * 0.013, "lon": -78 + (n * 104729 % 997) * 0.014} for n in range(1000)])
layer(page), layer(page)
until(lambda: page.js("mr.countPlaces()") == 1000)
took = page.js("""(async () => {
  const { playhead } = await import('/clock.js'), took = [];
  v.zoomTo(9000); v.hold({ lon: -71, lat: 42.5 }, v.cam.x, v.cam.y);
  for (let i = 0; i < 500; i++) items.heard({ f: 3700, name: `SKY${i}`, text: 'x', decoder: 'adsb', at_ms: playhead(), position: { lat: 38 + (i % 25) * .4, lon: -80 + Math.floor(i / 25) * .9, radius_km: 0, altitude_ft: 9000 } });
  for (let n = 0; n < 90; n++) {
    document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', { key: n % 2 ? 'ArrowLeft' : 'ArrowRight' }));
    if (n % 9 === 0) v.zoomTo(v.cam.R * (n % 18 ? 1.5 : 1 / 1.5)); else v.drag(3, 1);
    const from = performance.now();
    w.drawWorld(from + n);
    took.push(performance.now() - from);
    await new Promise(requestAnimationFrame);
  }
  const rings = mr.ringsNow().length;
  took.sort((a, b) => a - b);
  return { middle: took[45], most: took[85], rings };
})()""")
print("     500 aircraft and 1,000 receivers on a moving map:", took)
timed("500 aircraft and 1,000 receivers leave time for 60 pictures a second", took["middle"] < 12, took)
page.clean("very many")

# ---------- while the globe turns, and at the edge of the map ----------
page.js("items.forget()")
answer()
layer(page), layer(page)
until(lambda: page.js("mr.countPlaces()") == 60)
corner = page.js("(() => { const b = document.getElementById('world').getBoundingClientRect(); return [b.x, b.y] })()")
got = []
for k in range(4):
    page.key("Escape")
    look(page, -20 - k * 3, 40, 480)
    page.js("[...document.querySelectorAll('#mapbar>button')].find((b) => b.textContent === 'Globe').click()")
    clock.sleep(0.15)
    # The page itself says what lies under the pointer when it is pressed.
    page.js("document.getElementById('world').addEventListener('pointerdown', (e) => { const b = e.target.getBoundingClientRect(); window.under = mr.ringsNow().map((r) => [Math.hypot(r.x - e.clientX + b.x, r.y - e.clientY + b.y), r.id, r.parts]).sort((a, b) => a[0] - b[0])[0]; }, { capture: true, once: true })")
    c = cam(page)
    r = min((r for r in rings(page) if r["parts"] == 1), key=lambda r: math.hypot(r["x"] - c["x"], r["y"] - c["y"]))
    page.mouse("mousePressed", corner[0] + r["x"], corner[1] + r["y"])
    clock.sleep(0.12)
    page.mouse("mouseReleased", corner[0] + r["x"], corner[1] + r["y"])
    clock.sleep(0.2)
    off, id, parts = page.js("under")
    if off < 14 and parts == 1:
        got.append((next(p["name"] for p in RECEIVERS["places"] if p["id"] == id), title(page) or page.text('#about')))
check("a press on a globe that turns opens what was under it when it began", got and all(a == b for a, b in got), got)
page.key("Escape")
answer(places=[{**good, "id": f"at:{n:016x}", "name": name, "lat": lat, "lon": lon, "host": f"n{n}.receiver.example"} for n, name, lat, lon in ((1, "West Isle", 57.1, -170.3), (2, "East Isle", 56.0, -168.0), (3, "Barn", 42, -72))])
layer(page), layer(page)
until(lambda: page.js("mr.countPlaces()") == 3)
look(page, -169, 57, 200)
ring = next(r for r in rings(page) if r["parts"] == 2)
page.click(corner[0] + ring["x"], corner[1] + ring["y"])
parted = until(lambda: {r["id"][-1] for r in rings(page) if r["n"] == 1} >= {"1", "2"})
page.rest(lambda: [cam(page)["lon"], cam(page)["R"]])
check("two on both sides of the map's edge part as well", bool(parted) and abs(cam(page)["lon"] + 169.15) < 1, [cam(page), rings(page)])
page.clean("the globe")

# ---------- kept while it is tried, and on again ----------
def tried():
    """Canyon Pond is heard alone, and Stone Barn is tried instead."""
    fresh("owner")
    server.station.features = ["world", "elsewhere"]
    server.station.places = []
    answer()
    page = opened()
    layer(page)
    until(lambda: rings(page))
    choose(page, "Canyon Pond")
    press(page, "Instead of ours")
    until(lambda: asks() and last()["places"] == [CANYON])
    tell({CANYON: READY, "ours": {"share": 0.0}})
    until(lambda: goes(page)[0] == "14 dB, heard now")
    choose(page, "Stone Barn")
    press(page, "Instead of ours")
    until(lambda: last()["places"] == [CANYON, STONE])
    return page


def comes_late():
    real = server.station.set_places
    def late(change):
        answer = real(change)
        clock.sleep(0.9)
        return answer
    server.station.set_places = late
    press(page, "Keep")


def on_another_page():
    p = BY_NAME["Stone Barn"]
    server.station.places = [{"id": "stone-barn", **{k: p[k] for k in ("name", "kind", "host", "port", "secure")}}]
    server.station.places_revision += 1
    session(server).mind_elsewhere()


for name, keeps in (("here", lambda: press(page, "Keep")), ("here, and the answer is late", comes_late), ("on another page", on_another_page)):
    page = tried()
    keeps()
    until(lambda: wish()["places"] == [CANYON, "stone-barn"])
    check(f"kept {name}: the card knows it", bool(until(lambda: buttons(page) == ["Turn off", "-On your list"])), buttons(page))
    tell({"stone-barn": READY})
    check(f"kept {name}: once it sounds, the old one goes", bool(until(lambda: last() == {"places": ["stone-barn"], "play": "best", "only": "stone-barn"})), [last(), page.js("m.receivers[0].trying")])
    page.clean(f"kept {name}")
way = lambda name: page.js(f"[...document.querySelectorAll('.pan .ew .seg button')].find((b) => b.textContent === {name!r}).click()")
page = tried()
server.station.places = [{"id": n.lower(), "name": n, "kind": "openwebrx", "host": f"{n.lower()}.receiver.example", "port": 8073} for n in ("Alder", "Beech", "Cedar")]
server.station.places_revision += 1
page.js("e.loadPlaces()")
until(lambda: page.js("e.allPlaces().length") == 3)
press(page, "Turn off")
until(lambda: last()["places"] == [CANYON])
choose(page, "Canyon Pond")
press(page, "Keep")
until(lambda: wish()["places"] == ["canyon-pond"])
way("Off")
until(lambda: last()["places"] == [])
way("Best")
check("kept, turned off and on again it is the one heard last, and none that nobody chose", bool(until(lambda: last()["places"])) and last()["places"] == ["canyon-pond"], last())
page.clean("on again")

# ---------- sizes ----------
FITS = """(() => { const box = (e) => e.getBoundingClientRect(), all = [...document.querySelectorAll('#rx, #rx *, #rxline, #rxline *')].filter((e) => e.checkVisibility({ visibilityProperty: true })), out = [];
  const globe = box(document.getElementById('globe')), tray = document.getElementById('bench'), low = innerWidth <= 760 && innerHeight > innerWidth ? box(tray).top : globe.bottom, side = innerHeight < 500 ? box(tray).left : globe.right;
  for (const e of all) { const b = box(e), name = e.id || e.textContent.slice(0, 24);
    const facts = e.closest('.facts, .now+.soft'); if (facts && facts.scrollHeight > facts.clientHeight + 1) { if (e === facts && b.height < (e === facts && e.className === 'soft' ? 17 : 28)) out.push([name, 'no room to read', b.height]); continue; }
    if (b.left < globe.left - .5 || b.right > side + .5 || b.top < globe.top - .5 || b.bottom > low + .5) out.push([name, 'outside', Math.round(b.left), Math.round(b.top), Math.round(b.right), Math.round(b.bottom)]);
    if (e.scrollWidth > e.clientWidth + 1 && e.clientWidth && getComputedStyle(e).display !== 'inline') out.push([name, 'cut off']);
    if (matchMedia('(pointer:coarse)').matches && e.matches('button, footer a') && (b.height < 44 || b.width < 44)) out.push([name, 'small', b.width, b.height]); }
  const card = document.getElementById('rx'), over = (a, b) => a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1;
  if (!card.hidden) for (const id of ['mapbar', 'rxline', 'dock']) { const e = document.getElementById(id); if (e.checkVisibility({ visibilityProperty: true }) && over(box(card), box(e))) out.push(['card', 'over', id]); }
  const line = document.getElementById('rxline');
  if (line.checkVisibility({ visibilityProperty: true })) for (const e of [document.querySelector('#daybar .seg'), document.getElementById('mapbar'), document.getElementById('dock'), ...(matchMedia('(pointer:coarse)').matches ? [] : document.querySelectorAll('.pan'))]) if (over(box(line), box(e))) out.push(['line', 'over', e.id || e.className]);
  return out })()"""
LONG = {**BY_NAME["Canyon Pond"], "name": "Fern Hollow, up to 40 letters in its nam", "note": "Loop, 30 m around, and a preamplifier that hums a bit in rain", "host": "a-rather-long-name-of-a-receiver.receiver.example"}
for name, width, height, hand in (("wide", 1440, 900, False), ("small", 1024, 600, False), ("phone", 390, 844, True), ("narrow", 360, 640, True), ("long", 360, 740, True), ("slim", 320, 720, True), ("tall", 360, 780, True), ("sideways", 844, 390, True), ("short", 667, 375, True)):
    fresh("owner")
    server.station.features = ["world", "elsewhere"]
    answer(places=[LONG if p["name"] == "Canyon Pond" else p for p in RECEIVERS["places"]])
    page = opened(width=width, height=height, hand=hand)
    layer(page)
    until(lambda: line(page)[-1] == "Nearest")
    time.sleep(0.6)
    trouble = {"line": page.js(FITS)}
    page.shot(f"{name}-map")
    seen = page.js("document.getElementById('rxline').checkVisibility({ visibilityProperty: true })")
    page.js(f"[...document.querySelectorAll('#rxline button')][0].click()")
    until(lambda: card(page))
    while title(page) != LONG["name"]:
        press(page, "Next")
    page.rest(lambda: [cam(page)["lon"], cam(page)["lat"]])
    time.sleep(0.4)
    trouble["before"] = page.js(FITS)
    page.shot(f"{name}-before")
    c, at = cam(page), exactly(LONG["lon"], LONG["lat"], cam(page))
    under = page.js(f"(() => {{ const b = document.getElementById('world').getBoundingClientRect(), e = document.elementFromPoint(b.x + {at[0]}, b.y + {at[1]}); return e?.id }})()")
    trouble["ring under the buttons"] = [] if name == "short" or at[1] > page.js("(() => { const b = document.getElementById('mapbar'); return b.checkVisibility({ visibilityProperty: true }) ? b.offsetTop + b.offsetHeight : 0 })()") or name in ("wide", "small") else [at]
    trouble["ring"] = [] if under == "world" or name == "short" else [under, at]  # there the card takes all of the map
    press(page, "With ours")
    until(asks)
    tell({CANYON: {"state": "lining_up", "clear_db": 12.1, "why": "Syncing: one match found, waiting for a second to confirm it."}})
    until(lambda: "syncing" in goes(page)[0])
    trouble["lining up"] = page.js(FITS)
    page.shot(f"{name}-lining")
    tell({CANYON: READY, "ours": {"share": 0.0}})
    until(lambda: "heard now" in goes(page)[0])
    trouble["with"] = page.js(FITS)
    page.shot(f"{name}-with")
    press(page, "Next")
    page.rest(lambda: [cam(page)["lon"], cam(page)["lat"]])
    press(page, "With ours")
    until(lambda: len(last()["places"]) == 2)
    new = last()["places"][1]
    tell({new: {"state": "lining_up", "clear_db": 8}})
    time.sleep(0.2)
    later(page, 61_000)
    until(lambda: len(buttons(page)) == 3)
    page.rest(lambda: [cam(page)["lon"], cam(page)["lat"]])  # the card grew, and the map makes room for its ring
    trouble["leave"] = page.js(FITS)
    top, at = page.js("document.getElementById('rx').offsetTop"), [r for r in rings(page) if r["id"] == new]
    trouble["ring under a card that grew"] = [] if name not in ("phone", "narrow") or at[0]["y"] < top else [top, at]
    page.shot(f"{name}-another")
    tell({new: {"state": "other_band", "why": "Now on 14 to 14.35 MHz (20 m), so 3.86 MHz isn't covered. Disconnected."}})
    until(lambda: buttons(page) == [])
    trouble["over"] = page.js(FITS)
    page.shot(f"{name}-band")
    check(f"{name}: nothing is cut off, covered or too small for a finger", seen and not any(trouble.values()), {k: v for k, v in trouble.items() if v} or "no line")
    if name == "phone":
        press(page, "×")
        page.js("document.getElementById('actb').click()")
        raised = until(lambda: page.js("document.getElementById('desk').classList.contains('raised')"))
        page.js("(() => { const r = mr.ringsNow().sort((a, b) => a.n - b.n)[0], b = document.getElementById('world').getBoundingClientRect(); const e = (type) => document.getElementById('world').dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 1, isPrimary: true, clientX: b.x + r.x, clientY: b.y + r.y })); document.getElementById('world').setPointerCapture = () => {}; e('pointerdown'); e('pointerup'); })()")
        check("a raised tray goes down for the card", bool(raised) and bool(until(lambda: card(page) and not page.js("document.getElementById('desk').classList.contains('raised')"))), [raised, card(page)])
    page.clean(name)

WIDEST = {**LONG, "name": "W" * 40, "note": "W" * 60, "host": "a-rather-long-name-of-a-receiver." * 3 + "receiver.example"}
for width, height, hand in ((320, 720, True), (1024, 600, False)):
    fresh("owner")
    server.station.features = ["world", "elsewhere"]
    answer(places=[WIDEST, BY_NAME["Harbor View"]])
    page = opened(width=width, height=height, hand=hand)
    layer(page)
    until(lambda: line(page)[-1] == "Nearest")
    press(page, "Nearest")
    page.rest(lambda: [cam(page)["lon"], cam(page)["lat"]])
    free = page.js("['#rx .cl', '#rx footer button', '#rx .two button'].map((s) => { const e = document.querySelector(s), b = e.getBoundingClientRect(); return document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2) === e; })")
    check(f"{width}x{height}: with the widest letters all buttons of the card can be pressed", title(page) == WIDEST["name"] and free == [True] * 3, free)
fresh("owner")
server.station.features = ["world", "elsewhere"]
answer()
page = opened(width=320, height=568, hand=True)
layer(page)
until(lambda: rings(page) and line(page)[-1] == "Nearest")
page.rest(lambda: page.js("document.getElementById('rxline').offsetHeight"))
hit = page.js("(() => { const b = document.getElementById('world').getBoundingClientRect(), all = mr.ringsNow(); return [all.filter((r) => document.elementFromPoint(b.x + r.x, b.y + r.y)?.id === 'world').length, all.length] })()")
check("on the lowest phone most rings can be pressed", hit[0] * 2 > hit[1], hit)
answer(lists=[gone(BOOK, "missing"), LINK])
layer(page), layer(page)
check("and what didn't come is still told", bool(until(lambda: page.js("document.querySelector('#rxline span').checkVisibility()"))), line(page))
for width, height in ((320, 568), (360, 640), (360, 700)):
    fresh("owner")
    server.station.features = ["world", "elsewhere"]
    answer(places=[], lists=[gone(BOOK, "missing", why="TLS certificate is from an unknown issuer, not connected", **QUARTER), gone(LINK, "later", why="Connection closed before the whole list was here", **QUARTER)])
    page = opened(width=width, height=height, hand=True)
    layer(page)
    until(lambda: line(page)[-1] == "Try again")
    top, bar = page.rest(lambda: page.js("[Math.min(...['#rxline', '#daybar .seg'].map((s) => document.querySelector(s)).filter((e) => e.checkVisibility()).map((e) => e.getBoundingClientRect().top)), document.getElementById('mapbar').getBoundingClientRect().bottom]"))
    check(f"{width}x{height}: however much there is to say of the lists, it stays below the map's buttons", bar <= top, [bar, top])
fresh("owner")
server.station.features = ["world", "elsewhere"]
answer()
page = opened(width=1024, height=600)
layer(page)
until(lambda: line(page)[-1] == "Nearest")
page.js("m.add({ mode: 'LSB', f: 3700 })")
until(lambda: page.count(".pan") == 2)
edges = lambda: page.js("[...document.querySelectorAll('.pan')].map((e) => e.getBoundingClientRect()).sort((a, b) => a.top - b.top).map((b) => [b.top, b.bottom])")
[(_, upper), (lower, _)] = page.rest(edges)
check("the line leaves no window on the title of another", upper <= lower, [upper, lower])
page.clean("low screens")
# ---------- only those that are on the band for sure ----------
fresh("owner")
server.station.features = ["world", "elsewhere"]
SURE = [p for p in RECEIVERS["places"] if p["kind"] == "kiwisdr"]
SEEN, AWAY = [p for p in RECEIVERS["places"] if p["kind"] == "openwebrx"][:2]
answer(places=[{**p, **({"on_band": p is SEEN} if p in (SEEN, AWAY) else {})} for p in RECEIVERS["places"]])
page = opened()
layer(page)
until(lambda: page.js("mr.countPlaces()") == 60)
ONLY = "document.querySelector('#layers .only')"
sure = lambda: page.js(f"[{ONLY}.textContent, {ONLY}.getAttribute('aria-pressed'), {ONLY}.hidden]")
only = lambda: page.js(f"{ONLY}.click()")
check("it can be asked for those that are on this band now", sure() == [f"Only those on {page.js('s.station.band.name')} now", "false", False], sure())
choose(page, AWAY["name"])
check("a card says that one was on another band", "Was on another band when this station last looked." in card(page), card(page))
before = asked()
only()
page.js("[...document.querySelectorAll('#mapbar>button')].find((b) => b.textContent === 'Show').click()")
page.shot('map-only')
page.js("dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))")
check("then an OpenWebRX that may be elsewhere is left out", bool(until(lambda: page.js("mr.countPlaces()") == len(SURE) + 1)) and sure()[1] == "true" and line(page)[0].startswith(f"{len(SURE) + 1} of 60 are on "), [line(page), sure()])
check("with its card, and nobody is asked", card(page) is None and asked() == before, [card(page), asked()])
choose(page, SEEN["name"])
check("one that is known to be there stays", title(page) == SEEN["name"] and any(w.startswith("Is on ") for w in card(page)), card(page))
only()
check("and once more all are there", bool(until(lambda: page.js("mr.countPlaces()") == 60)))
page.clean("the filter")

# ---------- visitors, if the owner lets them ----------
fresh("visitor")
server.station.features, server.station.most_at_once = ["world", "elsewhere"], 1
server.station.places = []
answer()
page = opened()
check("a visitor is offered the layer", layer(page) and bool(until(lambda: page.js("mr.countPlaces()") == 60)))
choose(page, "Stone Barn")
press(page, "With ours")
check("one press asks for it", bool(until(lambda: session(server).others)), [card(page), page.said(), page.js("m.receivers.map((r) => [r.mode, r.running])")])
tell({place_of("Stone Barn"): READY})
check("and hears one, but can't keep it", bool(until(lambda: goes(page)[0] == "14 dB, heard now")) and buttons(page) == ["Turn off"], [goes(page), buttons(page)])
choose(page, "Dry Creek")
check("another one isn't in the way of that", buttons(page) == ["With ours", "Instead of ours"], card(page))
press(page, "Instead of ours")
check("but takes its place", bool(until(lambda: last()["places"] == [place_of("Dry Creek")])), last())
server.station.features = ["world"]
session(server).text("features", features=["world"])
check("until the owner closes it", bool(until(lambda: not page.js("arcs.length") and card(page) is None)))
page.clean("a visitor")
server.station.most_at_once = 3
finish()
