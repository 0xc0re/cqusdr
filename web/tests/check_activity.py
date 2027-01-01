"""Activity: what is known of a station, who is new, call signs that are watched for, the order, and any size of window."""
from browser import *

HOUR = 3600
# Seconds ago, who, band, decoder, hertz, how often, dB and where. The radio listened to 80 m for the whole day.
DAY = [(5 * HOUR, "K1ABC", "80m", "ft8", 3_574_100, 4, -7, (43.5, -74.0)), (3 * HOUR, "K1ABC", "80m", "ft8", 3_574_100, 9, -15, (43.5, -74.0)), (2 * HOUR, "K1ABC", "40m", "ft8", 7_075_000, 2, 1, (43.5, -74.0)),
       (4 * HOUR, "W9XYZ", "40m", "ft8", 7_075_000, 2, -12, (47.5, 8.0)), (1800, "G0XYZ", "80m", "ft8", 3_575_000, 1, -19, (51.5, -1.0)), (6 * HOUR, "VK9XX", "40m", "wspr", 7_040_100, 6, -20, (-10.5, 105.0))]


def start(role="owner", width=1440, height=900, **more):
    fresh(role)
    server.station.features = ["world"]
    server.station.day = DAY
    server.station.day_on = ((86400, 0, "80m"), (7 * HOUR, 0, "40m"))
    store = {"theme": "plain", "layouts": {"80m": []}, **more}
    page = Page(store=json.dumps(store), width=width, height=height, before="""
        window.notes = []; window.Notification = class { static permission = 'granted'; static requestPermission() { return Promise.resolve('granted') } constructor(t, o) { notes.push([t, o.body]) } close() {} };""")
    until(lambda: page.count("#actb"))
    page.js("import('/activity.js').then((a) => a.openActivity())")
    until(lambda: page.js("Promise.all([import('/day.js'), import('/map-data.js')]).then(([d, m]) => [...d.contacts()].length > 5 && !!m.station.grid)"))
    return page


def send(words, call, hz=3_574_500, ago=0, snr=-10, place=None, decoder="ft8", topic="ham_contact"):
    s = session(server)
    s.text("decoded", id=None, item={"decoder": decoder, "at": server.station.at(s.now() - ago), "freq_hz": hz, "snr_db": snr, "topic": topic,
           "payload": {"type": "message", "text": words, "from": call, "to": None, "position": place and {"lat": place[0], "lon": place[1], "radius_km": 60, "altitude_ft": None}}})


rows = lambda page: page.js("[...document.querySelectorAll('#act .log .hr')].map((r) => r.querySelector('.ws').textContent)") or []
people = lambda page, more="": page.js(f"[...document.querySelectorAll('#act .hs{more} > b')].map((b) => b.textContent)") or []
pick = lambda page, label, value: page.js(f"(() => {{ const s = document.querySelector('#act [aria-label=\"{label}\"]'); s.value = '{value}'; s.onchange() }})()")
view = lambda page, n: page.js(f"document.querySelectorAll('#act .seg button')[{n}].click()")
facts = lambda page: page.js("Object.fromEntries([...document.querySelectorAll('#act dt')].map((e) => [e.textContent, e.nextSibling.textContent.replaceAll('\\u00a0', ' ')]))") or {}
find = lambda page, words: page.js(f"(() => {{ const i = document.querySelector('#act .ask input'); i.value = {json.dumps(words)}; i.oninput() }})()")
tell = lambda page, name: page.js(f"[...document.querySelectorAll('#act button')].find((b) => b.checkVisibility() && b.textContent.startsWith({json.dumps(name)}))?.click()")
away = lambda page: page.call("Input.dispatchMouseEvent", type="mouseMoved", x=5, y=5)

# ---------- who is new, and how many ----------
page = start()
send("CQ K1ABC FN33", "K1ABC", ago=30_000, place=(43.5, -74.0))
send("CQ N0CALL EM10", "N0CALL", ago=25_000, place=(30.5, -97.0), snr=3)
send("K1ABC W9XYZ -07", "W9XYZ", ago=20_000)
send("<b>odd</b> <img src=x onerror=trouble.push(1)>", "<i>X1X</i>", ago=15_000, snr=-3)
check("a new station says so, also one new on this band only", bool(until(lambda: rows(page) == ["CQ K1ABC FN33", "CQ N0CALL EM10 new", "K1ABC W9XYZ -07 new on 80 m", "<b>odd</b> <img src=x onerror=trouble.push(1)> new"])), rows(page))
title = page.js("[...document.querySelectorAll('#act .tag.new')].map((t) => t.title)")
check("with since when, and how long nobody heard it", "after 23 hours of listening without N0CALL in the last 24" in title[0] and title[1].startswith("First heard on 80 m at "), title)
check("the last hour is counted", page.text("#act .tally span") == "5 stations, 4 grids on 80 m in the last hour", page.text("#act .tally span"))
page.shot("activity-messages")
pick(page, "What to show", "new")
check("only the new ones can be shown", bool(until(lambda: len(rows(page)) == 3 and not any("FN33" in r for r in rows(page)))), rows(page))
pick(page, "What to show", "far")
check("or only who is far away", bool(until(lambda: rows(page) == ["K1ABC W9XYZ -07 new on 80 m"])), rows(page))
pick(page, "What to show", "")

# ---------- the order ----------
view(page, 1)
check("stations go on with those of earlier", bool(until(lambda: people(page) == ["<i>X1X</i>", "W9XYZ", "N0CALL", "K1ABC", "G0XYZ", "VK9XX"])), people(page))
check("each with its strength", page.js("[...document.querySelectorAll('#act .hs .db')].map((e) => e.textContent)")[1:4] == ["−10 dB", "3 dB", "−10 dB"])
pick(page, "Order", "strong")
check("the strongest can go first", bool(until(lambda: people(page)[:2] == ["N0CALL", "<i>X1X</i>"])), people(page))
pick(page, "Order", "far")
check("or the farthest, and last who didn't say", bool(until(lambda: people(page) == ["W9XYZ", "N0CALL", "K1ABC", "<i>X1X</i>", "VK9XX", "G0XYZ"])), people(page))
time.sleep(0.5)
check("which is remembered", page.js("JSON.parse(localStorage.cqusdr).order") == "far")
page.shot("activity-stations")

# ---------- one station ----------
page.js("[...document.querySelectorAll('#act .hs')].find((r) => r.querySelector('b').textContent === 'K1ABC').click()")
told = facts(page)
check("a click tells about a station", page.text("#act .about .title b") == "K1ABC" and "3.5745 MHz, FT8, −10 dB" in told["Last heard"] and told["Where"].startswith("about 270 km northwest, FN") and told["Heard"].startswith("16 times, since "), told)
check("and where it was strongest", told["Strongest"].startswith("1 dB at") and told["Strongest"].endswith("on 40 m"), told)
quarters = page.js("[...document.querySelectorAll('#act .quarter')].map((e) => [...e.children].slice(1).map((c) => c.textContent))")
check("with every time it was heard", len(quarters) == 4 and quarters[1:] == [["40 m FT8", "7.0750", "2 times", "1 dB"], ["80 m FT8", "3.5741", "9 times", "−15 dB"], ["80 m FT8", "3.5741", "4 times", "−7 dB"]], quarters)
check("its messages, raw", page.js("[...document.querySelectorAll('#act .sent .ws')].map((e) => e.textContent)") == ["CQ K1ABC FN33"])
check("and its strength over time", page.count("#act .dots i") == 4 and "between −15 dB and 1 dB" in page.js("document.querySelector('#act .dots').getAttribute('aria-label')"), page.js("document.querySelector('#act .dots')?.outerHTML"))
page.shot("activity-station")
send("CQ K1ABC FN33", "K1ABC", snr=-2, place=(43.5, -74.0), ago=-400)
check("which goes on while it is open", bool(until(lambda: "−2 dB" in facts(page)["Last heard"] and page.count("#act .sent .hr") >= 1 and facts(page)["Heard"].startswith("17 times"))), facts(page))
page.press("#act .about .title button")
check("back to the list, as it was", page.js("document.querySelector('#act .about').hidden") and people(page)[0] == "W9XYZ", people(page))
page.js("[...document.querySelectorAll('#act .hs')].find((r) => r.querySelector('b').textContent === 'VK9XX').click()")
check("one that was only on another band can't be listened to here", page.js("document.querySelector('#act .about .go').hidden") and "on 40 m" in facts(page)["Last heard"], facts(page))
check("its bearing is told where it means something", "°" in facts(page)["Where"] and page.text("#act .sent") == "None in the last 15 minutes. Older ones aren't kept here.", [facts(page), page.text("#act .sent")])
page.js("document.querySelector('#act .about .title button').focus()")
page.key("Escape")
check("Escape goes back first, and only then closes", page.js("document.querySelector('#act .about').hidden") and page.count("#act") == 1)
page.key("Escape")
check("the second time", bool(until(lambda: page.count("#act") == 0)))
page.js("import('/activity.js').then((a) => a.openActivity())")
until(lambda: people(page))
page.js("[...document.querySelectorAll('#act .hs')].find((r) => r.querySelector('b').textContent === 'K1ABC').click()")
tell(page, "Add to logbook")
entry = until(lambda: page.js("import('/state.js').then((s) => s.store.log[0])"))
check("it goes in the logbook as it was last heard", entry and (entry["f"], entry["m"]) == ("3.5745", "FT8") and entry["n"].startswith("K1ABC FN"), entry)
page.js("document.querySelector('#lg .cl').click()")
tell(page, "Show on map")
check("and shows on the map, with its card", bool(until(lambda: page.text("#about b") == "K1ABC" and page.js("document.documentElement.classList.contains('world')"))), page.text("#about"))
check("which stays on it", bool(until(lambda: page.js("getComputedStyle(document.getElementById('about')).visibility") == "visible")) and page.js("import('/map-view.js').then(({ cam }) => Math.abs(cam.lon + 74) < 8)"), page.js("import('/map-view.js').then(({ cam }) => cam.lon)"))
page.shot("activity-map")
page.js("document.querySelector('#about .cl').click()")
# What the map is told of the last day has its place, time and words at once, not only once it was drawn.
said = page.js("""(async () => { const map = await import('/map-items.js'), { choose } = await import('/map-panel.js'), { live } = await import('/clock.js'), last = live() - 300_000;
  map.remember([[last - 900_000, 45], [last, 44]].map(([at, lat]) => ({ call: 'W9XYZ', decoder: 'js8', f: 3578, band: '80 m', first: at, last: at, place: { lat, lon: -72, radius: 60 } })));
  const one = map.find('js8', 'W9XYZ'); choose(one); await new Promise((done) => setTimeout(done, 900));
  return [one.lat, document.getElementById('say').textContent]; })()""")
check("and is read out with its time and place before it is drawn", said[0] == 44 and "NaN" not in said[1] and "5 min ago" in said[1] and "of this station" in said[1], said)
# Two at one place: the one whose name is there keeps it when another one comes.
labels = page.js("""(async () => { const map = await import('/map-items.js'), { live } = await import('/clock.js'), c = document.createElement('canvas').getContext('2d'), real = c.fillText.bind(c), out = [];
  let now = []; c.fillText = (words, ...at) => { now.push(words); real(words, ...at); };
  const { choose } = await import('/map-panel.js'), { cam } = await import('/map-view.js'); choose(null); map.forget();
  for (const name of ['K1ABC', 'W9XYZ']) { map.heard({ f: 3574, name, text: name, decoder: 'ft8', at_ms: live(), position: { lat: cam.lat, lon: cam.lon, radius_km: 60, altitude_ft: null } }); now = []; map.drawItems(c, performance.now(), null); out.push(now); }
  return out; })()""")
check("a name on the map isn't pushed away by a new one", labels == [["K1ABC"], ["K1ABC"]], labels)
page.js("document.getElementById('vw').click()")
tell(page, "Listen")
check("listening opens a receiver there", bool(until(lambda: page.js("import('/receivers.js').then((m) => m.receivers.map((r) => r.mode))") == ["FT8"])))
page.js("import('/receivers.js').then((m) => m.clearReceivers())")
page.press("#act .about .title button")

# ---------- watching for a call sign ----------
page.js("document.hasFocus = () => false; 0")
view(page, 0)
pick(page, "What to show", "watch")
check("nobody is watched for at first", bool(until(lambda: "You watch for no call sign yet" in page.text("#act .log"))), page.text("#act .log"))
for words, offered in (("hello", False), ("FN42", False), ("73", False), ("N0CALL", True), ("vk9*", True)):
    find(page, words)
    offer = page.js("document.querySelector('#act .waits button')?.textContent") if page.js("document.querySelector('#act .waits').checkVisibility()") else None
    check(f"“{words}” {'can' if offered else 'can not'} be watched for", (offer == f"Watch for {words.upper()}") == offered, offer)
tell(page, "Watch for VK9*")
check("with the offer to be notified", "Watching for VK9*" in page.said() and page.text("#toast button") == "Notify me, too", page.said())
page.js("document.querySelector('#toast button').click()")
check("which the settings know of", bool(until(lambda: page.js("import('/state.js').then((s) => s.store.notify.watch)") is True)))
page.js("notes.length = 0; 0")
send("K1ABC VK9XX R-12", "VK9XX", hz=3_575_100, place=(-10.5, 105.0))
send("CQ G0XYZ IO91", "G0XYZ", hz=3_575_400)
check("a match is marked and shown alone", bool(until(lambda: len(rows(page)) == 1 and rows(page)[0].startswith("K1ABC VK9XX R-12 watched"))) and page.count("#act .hr.mine") == 1, rows(page))
check("and notified, once", bool(until(lambda: page.js("notes"))) and page.js("notes") == [["VK9* was heard", "K1ABC VK9XX R-12 on 3.5751 MHz"]], page.js("notes"))
send("G0XYZ VK9XX RR73", "VK9XX", hz=3_575_100)
check("not again for ten minutes", bool(until(lambda: len(rows(page)) == 2)) and page.js("notes.length") == 1, page.js("notes"))
page.shot("activity-watched")
pick(page, "What to show", "")
page.settings("notify")
page.fill("A call sign I watch for is heard", "k1abc, hello")
check("what is no call sign changes nothing", "“hello” is not a call sign" in page.said() and page.js("import('/watch.js').then((w) => w.watched())") == ["VK9*"], page.said())
page.fill("A call sign I watch for is heard", "vk9*, k1abc")
check("the settings have the same list", bool(until(lambda: page.js("import('/watch.js').then((w) => w.watched())") == ["VK9*", "K1ABC"])), page.js("import('/watch.js').then((w) => w.watched())"))
page.shot("activity-settings")
page.leave()
check("and Activity marks them all", bool(until(lambda: page.count("#act .hr.mine") >= 3)), page.count("#act .hr.mine"))
found = page.js("""import('/watch.js').then(({ findCall: f }) => [f('CQ K1ABCD FN42', ['K1ABC']), f('<K1ABC> W9XYZ', ['K1ABC']), f('K1ABC/P de', ['K1ABC']), f('QRZ G/K1ABC', ['K1ABC/P']), f('5NN JN47 RR73', ['5N*', 'JN*', 'RR*']), f('VK9/K1ABC', ['VK9*']), f('CQ JA1XYZ', ['JA*'])])""")
check("only whole call signs count, with or without a stroke", found == ["", "K1ABC", "K1ABC", "K1ABC/P", "", "VK9*", "JA*"], found)

# ---------- nothing moves under the pointer ----------
page.js("import('/state.js').then((s) => { s.store.order = ''; })")
for n in range(40):
    send(f"CQ K{n % 10}T{chr(65 + n % 26)}{chr(65 + n // 26)} EM10", f"K{n % 10}T{chr(65 + n % 26)}{chr(65 + n // 26)}", hz=3_574_000 + n * 20)
until(lambda: len(rows(page)) > 40)
end = lambda: page.js("(() => { const l = document.querySelector('#act .log'); return l.scrollHeight - l.scrollTop - l.clientHeight })()")
check("the list follows the latest", bool(until(lambda: end() < 3)), end())
for which, name in ((0, "messages"), (1, "stations")):
    view(page, which)
    time.sleep(0.6)
    x, y = page.middle("#act .log")
    page.call("Input.dispatchMouseEvent", type="mouseMoved", x=x, y=y)
    time.sleep(0.2)
    under = lambda: page.js(f"(() => {{ const r = document.elementFromPoint({x}, {y}).closest('button'); return [r.textContent.slice(0, 12), Math.round(r.getBoundingClientRect().top)] }})()") if which == 0 else page.js(f"(() => {{ const r = document.elementFromPoint({x}, {y}).closest('button'); return [r.dataset.key, Math.round(r.getBoundingClientRect().top)] }})()")
    before = under()
    for n in range(3):
        send(f"CQ W{n}{'QR'[which]}AA EM10", f"W{n}{'QR'[which]}AA", hz=3_573_100 + n * 50)
    check(f"{name}: what is new waits while the pointer is there", bool(until(lambda: page.text("#act .beneath button") == "3 new" and not page.js("document.querySelector('#act .beneath button').hidden"))) and under() == before, [before, under(), page.text("#act .beneath button")])
    page.shot(f"activity-waits-{name}")
    away(page)
    check(f"{name}: and comes when it leaves", bool(until(lambda: page.js("document.querySelector('#act .beneath button').hidden") and any("W2" in p for p in (rows(page)[-3:] if which == 0 else people(page)[:3])))) and (which == 1 or end() < 3), [rows(page)[-3:], people(page)[:3], end()])

# ---------- the keyboard ----------
page.js("document.querySelector('#act .log .hs').focus()")
page.call("Input.dispatchKeyEvent", type="keyDown", key="Enter", windowsVirtualKeyCode=13, text="\r")
page.call("Input.dispatchKeyEvent", type="keyUp", key="Enter", windowsVirtualKeyCode=13)
check("with the keyboard a station opens on its way back", bool(until(lambda: page.js("document.activeElement.getAttribute('aria-label')") == "Back to the list")))
page.key("Escape")
check("which leads to where it was", page.js("document.activeElement.matches('#act .hs')"), page.js("document.activeElement.outerHTML.slice(0, 90)"))
page.js("document.activeElement.blur()")

# ---------- any size ----------
view(page, 0)
SIZES = ((260, 1000), (260, 200), (320, 420), (380, 560), (700, 200), (700, 1000))
for wide, high in SIZES:
    page.js(f"import('/windows.js').then((w) => {{ const s = w.sides.find((o) => o.el.id === 'act'); s.el.style.cssText += ';left:300px;top:0;width:{wide}px;height:{high}px;max-height:none;position:fixed;z-index:50'; }})")
    for name in ("messages", "stations", "station"):
        view(page, 0 if name == "messages" else 1)
        if name == "station":
            page.js("[...document.querySelectorAll('#act .hs')].find((r) => r.querySelector('b').textContent === 'K1ABC').click()")
        time.sleep(0.15)
        fits = page.js("""(() => { const win = document.querySelector('#act').getBoundingClientRect(), box = document.querySelector('#act .about:not([hidden]) .all') ?? document.querySelector('#act .log');
            const out = [...document.querySelectorAll('#act button,#act select,#act input,#act .ws,#act .quarter *,#act dd')].filter((e) => e.checkVisibility() && !e.closest('.chips')).filter((e) => { const b = e.getBoundingClientRect(); return b.left < win.left - 1 || b.right > win.right + 1; });
            return [Math.round(box.getBoundingClientRect().height), box.scrollWidth <= box.clientWidth + 1, box.getBoundingClientRect().bottom <= win.bottom + 1, out.map((e) => e.outerHTML.slice(0, 60))] })()""")
        check(f"{wide} by {high}: {name} fit", fits[0] >= 60 and fits[1] and fits[2] and not fits[3], fits)
        page.shot(f"activity-{wide}x{high}-{name}")
        if name == "station":
            page.js("document.querySelector('#act .about .title button').click()")
    if high == 200:
        page.js("document.querySelector('#act .fold').click()")
        check(f"{wide} by {high}: the filters are behind a button", page.js("document.querySelector('#act .sift select').checkVisibility() && !document.querySelector('#act .log').checkVisibility()"))
        page.js("document.querySelector('#act .fold').click()")

# ---------- somebody else looks ----------
page.js("[...document.querySelectorAll('#act .hs')].find((r) => r.querySelector('b').textContent === 'K1ABC').click()")
page.js("document.querySelector('#act .ask input').value = 'K1ABC'; import('/forget.js').then((f) => f.forgetPrivate())")
check("what was read goes, with the station that was open", bool(until(lambda: page.js("document.querySelector('#act .about').hidden") and "CQ" not in page.text("#act .log") and "K1ABC" not in page.text("#act .about") and not page.js("document.querySelector('#act .ask input').value"))), page.text("#act"))
page.clean("activity")

# ---------- too little to compare with ----------
short = start()
server.station.day_on = ((1200, 0, "80m"),)
short.js("import('/day.js').then((m) => { m.forgetDay(); return m.learnDay(); })")
send("CQ N0CALL EM10", "N0CALL")
check("nobody is new after twenty minutes of listening", bool(until(lambda: rows(short) == ["CQ N0CALL EM10"])) and short.count("#act .tag") == 0, rows(short))
short.clean("a short day")

# ---------- a phone ----------
phone = start("owner", 390, 844, watch={"N0CALL": 1}, call="W9XYZ")
phone.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=2, mobile=True)
phone.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
send("CQ K1ABC FN33", "K1ABC", ago=30_000, place=(43.5, -74.0))
send("CQ N0CALL EM10", "N0CALL", ago=20_000, place=(30.5, -97.0))
send("W9XYZ G0XYZ IO91", "G0XYZ", ago=10_000, place=(51.5, -1.0))
check("phone: one's own call sign is marked, too", bool(until(lambda: rows(phone)[1:] == ["CQ N0CALL EM10 watched new", "W9XYZ G0XYZ IO91 my call"])), rows(phone))
time.sleep(0.5)
phone.shot("activity-phone-messages")
view(phone, 1)
time.sleep(0.3)
phone.shot("activity-phone-stations")
tell(phone, "Filter")
check("phone: the filters and the order are behind a button", phone.js("['.chips', '.sift', '.tally select'].every((s) => document.querySelector('#act ' + s).checkVisibility())"))
phone.shot("activity-phone-filter")
tell(phone, "Filter")
phone.js("[...document.querySelectorAll('#act .hs')].find((r) => r.querySelector('b').textContent === 'K1ABC').click()")
time.sleep(0.3)
phone.shot("activity-phone-station")
small = phone.js("[...document.querySelectorAll('#act .about button')].filter((b) => b.checkVisibility() && (b.offsetHeight < 44 || b.offsetWidth < 44)).map((b) => b.textContent)")
check("phone: every button is large enough for a finger", not small, small)
tell(phone, "Show on map")
check("phone: the tray makes room for the map", bool(until(lambda: phone.count("#act") == 0 and phone.text("#about b") == "K1ABC")))
time.sleep(0.8)
phone.shot("activity-phone-map")
phone.clean("activity on a phone")

# ---------- a damaged store ----------
page = start(sift="constructor", order="toString", rollOff=7)
send("CQ K1ABC FN33", "K1ABC", ago=30_000, place=(43.5, -74.0))
check("a choice in the store that there is not shows everything", bool(until(lambda: rows(page) == ["CQ K1ABC FN33"])), rows(page))
view(page, 1)
check("and stations with the latest first", bool(until(lambda: people(page)[:2] == ["K1ABC", "G0XYZ"])), people(page))
page.clean("activity with a damaged store")
finish()
