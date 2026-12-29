"""The third part of check.py: what the page says about its line and the radio, and the strip along the bottom."""
from browser import *

# Without names on the band, there is a line that says what to do.
plain = '{"theme":"plain","words":false,"layouts":{"80m":[{"shade":false,"mode":"LSB","f":3700}]}}'
said = lambda page: page.text("#live")
# Really in sight: nothing lies over its middle.
shows = lambda page, id: page.js(f"""(() => {{ const e = document.getElementById('{id}'), b = e.getBoundingClientRect(); if (!b.width) return false;
    e.style.pointerEvents = 'auto';
    const top = document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2); e.style.pointerEvents = ''; return !!top && e.contains(top) }})()""")
dot = lambda page: page.js("getComputedStyle(document.getElementById('live'), '::before').backgroundColor")
RED, HOLLOW = "rgb(255, 95, 82)", "rgba(0, 0, 0, 0)"


def watch(page):
    """Note every change of the words beside the strip, and every banner."""
    page.js("""window.seen = []; window.banners = 0;
        new MutationObserver(() => seen.push(document.getElementById('live').textContent)).observe(document.getElementById('live'), { childList: true, characterData: true, subtree: true });
        new MutationObserver(() => { if (!document.getElementById('notice').hidden) banners++; }).observe(document.getElementById('notice'), { attributes: true })""")


fresh("owner")
page = Page(store=plain)
check("all is well at first", bool(until(lambda: said(page) == "Live" and dot(page) == RED)), said(page))
watch(page)

# ---------- hiccups ----------
time.sleep(1.5)
server.station.frozen = True
clock.sleep(2)  # as long for the station, whatever the page is up to
server.station.frozen = False
time.sleep(1.5)
check("a hiccup of two seconds goes without a word", page.js("seen.length") == 0 and not page.js("banners"), page.js("seen"))
server.station.dead = True
check("after a few seconds of nothing it waits for the radio", bool(until(lambda: said(page) == "Waiting for the radio" and dot(page) == HOLLOW and not shows(page, "gone"), 4.5)), page.js("seen"))
server.station.dead = False
check("and is live again by itself", bool(until(lambda: said(page) == "Live" and dot(page) == RED, 2)), said(page))
time.sleep(2)
check("a radio that paused doesn't make the line slow", said(page) == "Live", said(page))

# ---------- a slow line ----------
server.station.late = 4000
check("a line that is behind says by how much", bool(until(lambda: said(page) == "Slow connection, 4 s behind", 6)), said(page))
page.shot("line-slow")
page.js("seen.length = 0")
for late in (4400, 4700, 4300, 4600, 4000):
    server.station.late = late
    time.sleep(0.6)
check("the number doesn't go to and fro", page.js("seen.length") == 0, page.js("seen"))
server.station.late = 0
check("until it has caught up", bool(until(lambda: said(page) == "Live", 3)), said(page))

server.station.rowless = True
time.sleep(7)
check("while sound comes the radio isn't called silent", said(page) == "Slow connection" and not shows(page, "gone"), said(page))
server.station.rowless = False
check("and rows make it live again", bool(until(lambda: said(page) == "Live", 5)), said(page))

# ---------- a radio that dies ----------
wait = lambda name, words: check(name, bool(until(lambda: words in (said(page) or ""), 9)), said(page))
page.js("import('/receivers.js').then((m) => m.clearReceivers())")
server.station.dead = True
time.sleep(8)
check("a dead radio is told from a dead line", (said(page) or "").startswith("No signal since ") and len(said(page)) == 21 and dot(page) == HOLLOW, said(page))
check("with one line over the waterfall", shows(page, "gone") and "still go back in time" in page.text("#gone span") and not shows(page, "empty") and page.js("document.getElementById('notice').hidden"))
check("the connection stays", len(server.station.sessions) == 1 and page.js("import('/connection.js').then((c) => c.isOpen())"))
page.shot("line-silent")
page.press("#gone button")
check("the owner can go and look", bool(until(lambda: page.js("!document.getElementById('set').hidden"))))
page.key("Escape")
page.js("document.getElementById('set').hidden = true")
server.station.silent = True
for s in server.station.sessions:
    s.text("bands", bands=server.station.bands())
time.sleep(0.5)
check("told that no band is on, it still says it once", shows(page, "gone") and page.js("document.getElementById('silent').hidden"))
server.station.silent = False
for s in server.station.sessions:
    s.text("bands", bands=server.station.bands())
server.station.dead = False
check("it goes away by itself", bool(until(lambda: said(page) == "Live" and not shows(page, "gone") and shows(page, "empty"), 2)), said(page))
page.press("#pz")
server.station.dead = True
time.sleep(6)
check("pausing is not silence", said(page) == "Live" and not shows(page, "gone") and page.js("import('/clock.js').then((c) => c.isPaused())"), said(page))
server.station.dead = False
page.press("#live")

# ---------- a lost connection ----------
page.js("seen.length = 0; banners = 0")
session(server).sock.shutdown(2)
check("a closed socket says Reconnecting", bool(until(lambda: "Reconnecting" in page.js("seen"), 2)), page.js("seen"))
check("and is back without a banner", bool(until(lambda: said(page) == "Live", 5)) and not page.js("banners"), (said(page), page.js("banners")))
server.station.away = True
session(server).sock.shutdown(2)
time.sleep(1)
check("nothing invites to click meanwhile", said(page) == "Reconnecting" and dot(page) == HOLLOW and not shows(page, "empty"), said(page))
check("a longer loss is said plainly", bool(until(lambda: page.js("!document.getElementById('notice').hidden"), 4)) and "Lost the connection" in page.text("#notice span"), page.text("#notice span"))
page.shot("line-lost")
time.sleep(6)  # by now it waits longer between two tries
server.station.away = False
page.js("dispatchEvent(new Event('online'))")
check("when the network is back it tries at once", bool(until(lambda: said(page) == "Live", 2)) and page.js("document.getElementById('notice').hidden"), said(page))
old = session(server)
server.station.frozen = True
check("a dead line is no dead radio", bool(until(lambda: said(page) == "Waiting for the radio", 4)), said(page))
check("and is given up after six seconds", bool(until(lambda: said(page) == "Reconnecting", 5)), said(page))
server.station.frozen = False
check("for a new one", bool(until(lambda: said(page) == "Live" and session(server) is not old, 15)), said(page))

# ---------- a loss while listening to the past ----------
place = lambda: page.js("import('/clock.js').then((c) => [c.playhead(), c.isPaused(), c.isLive(), c.secondsAgo()])")
until(lambda: page.js("import('/clock.js').then((c) => c.reach())") > 200)
page.js("import('/clock.js').then((c) => c.seek(100))")
time.sleep(0.6)
page.js("window.lostAt = 0; import('/connection.js').then((c) => { const t = setInterval(async () => { if (!c.isOpen()) { clearInterval(t); lostAt = (await import(document.querySelector('script[type=module]').src.replace(/main.js$/, 'clock.js'))).playhead(); } }, 10); })")
server.station.away = True
session(server).sock.shutdown(2)
time.sleep(2.5)
server.station.away = False
back = until(lambda: page.text("#toast span") == "Back where you were", 8)
now, lost = place(), page.js("lostAt")
check("someone in the past is brought back there", bool(back) and not now[2] and abs(now[0] - lost) < 1500 and session(server).back > 95_000, (page.text("#toast span"), now, lost))
page.press("#pz")
held = place()[0]
session(server).sock.shutdown(2)
page.js("document.querySelector('#toast span').textContent = ''")
until(lambda: page.text("#toast span") == "Back where you were", 8)
now = place()
check("a paused moment stays paused", now[1] and abs(now[0] - held) < 1500 and bool(session(server).paused), (now, held))
page.press("#pz")
until(lambda: not place()[1])
server.station.history_s = 60
session(server).sock.shutdown(2)
check("what is no longer kept gives way to live, and that is said", bool(until(lambda: "no longer kept" in (page.text("#toast span") or ""), 8)) and place()[2] and said(page) == "Live", (page.text("#toast span"), place()))
page.clean("the line")

# ---------- visitors, and other sizes ----------
fresh("visitor")
small = Page(store=plain, width=390, height=844)
small.js("document.querySelector('#hello .go')?.click()")
until(lambda: said(small) == "Live")
fits = lambda: small.js("document.documentElement.scrollWidth <= innerWidth && document.getElementById('live').getBoundingClientRect().right <= innerWidth && document.getElementById('tl').clientWidth > 60")
server.station.late = 4000
check("the longest words fit on a phone", bool(until(lambda: (said(small) or "").startswith("Slow"), 6)) and fits(), said(small))
small.shot("line-slow-phone")
server.station.late = 0
server.station.dead = True
until(lambda: (said(small) or "").startswith("No signal"), 9)
check("so does the silence, and a visitor has nothing to look at in the settings", shows(small, "gone") and fits() and small.js("document.querySelector('#gone button').getClientRects().length") == 0, said(small))
small.shot("line-silent-phone")
small.call("Emulation.setDeviceMetricsOverride", width=1024, height=560, deviceScaleFactor=1, mobile=False)
time.sleep(0.5)
check("nor does a window lie over it on a short screen", shows(small, "gone"))
small.shot("line-silent-short")

# ---------- the strip ----------
bars = """(() => { const c = document.getElementById('tl'), W = c.width, H = c.height, d = c.getContext('2d').getImageData(0, 0, W, H).data, all = [];
    for (let x = 0; x < W; x += 4) { let n = 0; for (let k = 0; k < 4; k++) { let m = 0; for (let y = 0; y < H - 12; y++) if (d[(y * W + x + k) * 4 + 3] > 60) m++; n = Math.max(n, m); } all.push(n); } return all; })()"""
fresh("visitor")
server.station.levels = [140 if i % 6 < 3 else 110 for i in range(30)]
strip = Page(store=plain)
until(lambda: said(strip) == "Live")
time.sleep(1.2)
tall = strip.js(bars)
recent = tall[len(tall) // 2 + 3:-6]
check("the strip stretches between quiet and busy", max(recent) >= 11 and min(recent) <= 5, (min(recent), max(recent)))
fresh("visitor")
server.station.levels = [0] * 30
strip = Page(store=plain)
until(lambda: said(strip) == "Live")
time.sleep(1.2)
check("and lies flat when nobody talked", max(strip.js(bars)[:-6]) <= 5, max(strip.js(bars)[:-6]))
strip.shot("strip-flat")
x, y = strip.middle("#tl")
strip.mouse("mouseMoved", x + 300, y)
tip = strip.text("#tltip") or ""
check("pointing at it gives the time on the clock", tip[2:3] == ":" and tip.endswith(" min ago") and ", " in tip, tip)
strip.clean("the strip")

finish()
