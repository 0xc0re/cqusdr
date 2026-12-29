"""What a receiver reads: time slots, running text and reports, each in its own layout, and what can be done with them."""
from browser import *
import standin

# The stand-in writes a few letters a second into every window that reads. Here only what the check sends is there.
standin.Session.each_second = lambda self, now: self.text("signals", at=self.radio.at(now), signals=[])


def message(decoder, hz, words, ms, snr=None, sender=None, position=None, id=None, kind="message"):
    s = session(server)
    payload = {"type": "stream", "text": words} if kind == "stream" else {"type": "message", "text": words, "from": sender, "to": None, "position": position}
    s.text("decoded", id=id, item={"decoder": decoder, "at": server.station.at(ms), "freq_hz": hz, "snr_db": snr, "topic": "ham_contact", "payload": payload})


def opened(mode, khz, decoder, width=1440, height=900, w=None, h=None, touch=False):
    """A page with one window for this mode, and the number of its receiver."""
    page = Page(store='{"theme":"plain","layouts":{"80m":[]}}', width=width, height=height)
    if touch:
        page.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=True)
        page.call("Emulation.setTouchEmulationEnabled", enabled=True)
        page.go()
    until(lambda: page.js("import('/state.js').then((m) => !!m.station.band)"))
    size = f", w: {w}, h: {h}" if w else ""
    page.js(f"Promise.all([import('/state.js'), import('/receivers.js')]).then(([s, m]) => {{ s.station.decoders.add({decoder!r}); window.r = m.add({{ mode: {mode!r}, f: {khz}, x: 60, y: 200{size} }}); }})")
    until(lambda: page.js("!!window.r?.rid"))
    page.js("import('/welcome.js').then((m) => m.closeWelcome())")
    if w:  # smaller than a window begins
        page.js(f"Object.assign(r, {{ w: {w}, h: {h} }}); import('/windows.js').then((m) => m.place(r))")
    return page, page.js("r.rid")


def away(page):
    page.call("Input.dispatchMouseEvent", type="mouseMoved", x=5, y=5)


def rows(page, what=".rr"):
    return page.js(f"[...r.q('.tx').querySelectorAll({what!r})].map((e) => (e.classList.contains('off') ? 'off ' : '') + (e.querySelector('.ws')?.textContent ?? e.textContent))")


def press(page, selector):
    page.js(f"r.q('.rd').querySelector({selector!r}).click()")


def call(page, name):
    page.js(f"[...r.q('.tx').querySelectorAll('[data-call]')].findLast((b) => b.dataset.call === {name!r}).click()")


def look(page, words):
    page.js(f"(() => {{ const i = r.q('.fi'); i.value = {words!r}; i.dispatchEvent(new Event('input')) }})()")


# ---------- time slots ----------
fresh("visitor", history_s=600)
page, id = opened("FT8", 3573, "ft8")
slot = (int(session(server).now()) // 15000 - 6) * 15000


def ft8(n, words, sender, offset, snr, at=None):
    message("ft8", 3_573_000 + offset, words, slot + n * 15000 + 700 if at is None else at, snr, sender, {"lat": 42.5, "lon": -71, "radius_km": 60, "altitude_ft": None}, id=id)


TALK = [(0, "CQ K1ABC FN42", "K1ABC", 1234, -4), (0, "CQ DX G0XYZ IO91", "G0XYZ", 640, -15), (1, "K1ABC W9XYZ EN52", "W9XYZ", 1235, -9), (1, "G0XYZ N0XYZ EM10", "N0XYZ", 2210, 3),
        (2, "W9XYZ K1ABC -09", "K1ABC", 1234, -5), (2, "CQ G0XYZ IO91", "G0XYZ", 640, -16), (3, "K1ABC W9XYZ R-05", "W9XYZ", 1235, -8), (3, "CQ POTA N0XYZ EM10", "N0XYZ", 2210, 2),
        (4, "W9XYZ K1ABC RR73", "K1ABC", 1234, -5), (4, "CQ G0XYZ IO91", "G0XYZ", 640, -14), (5, "K1ABC W9XYZ 73", "W9XYZ", 1235, -8)]
for one in TALK:
    ft8(*one)
until(lambda: len(rows(page)) == len(TALK))
check("each message has its row", rows(page) == [t[1] for t in TALK], rows(page))
heads = page.js("[...r.q('.tx').querySelectorAll('.slot')].map((e) => [e.querySelector('time').textContent, e.querySelector('small').textContent])")
check("under a line for its time slot, with how many there are", [h[0] for h in heads] == [clock.strftime("%H:%M:%S", clock.gmtime(slot / 1000 + 15 * n)) for n in range(6)] and [h[1] for h in heads] == ["2 messages"] * 5 + ["1 message"], heads)
LINES = "(() => { const all = [...document.querySelectorAll('.tx .slot')]; return all.length > 0 && all.every((e) => { const a = e.getBoundingClientRect(), b = e.parentNode.getBoundingClientRect(); return a.width > b.width * .85 && a.height < 40 }) })()"
check("a line for each slot goes all across, above its messages", page.js(LINES))
check("with its audio frequency and strength", page.js("[r.q('.rr .hz').textContent, r.q('.rr .db').textContent]") == ["1234 Hz", "−4 dB"], page.js("[r.q('.rr .hz').textContent, r.q('.rr .db').textContent]"))
page.shot("slots")
press(page, ".cq")
check("CQ leaves only calls to anyone", all("CQ" in w for w in rows(page)) and len(rows(page)) == 5, rows(page))
press(page, ".cq")
look(page, "n0xy")
check("Find leaves only what has it", rows(page) == ["G0XYZ N0XYZ EM10", "CQ POTA N0XYZ EM10"], rows(page))
look(page, "zzz")
check("and says when nothing does", page.text(".tx .idle") == "Nothing here has “zzz” in it.", page.text(".tx"))
look(page, "")
call(page, "K1ABC")
bright = [w for w in rows(page) if not w.startswith("off ")]
check("a click on a call sign lets its contact stand out", bright == [t[1] for t in TALK if "K1ABC" in t[1]] and len(rows(page)) == len(TALK), rows(page))
check("and says whom it follows", page.text(".fo b") == "K1ABC" and page.text(".fo span").startswith("6 messages"), page.text(".fo"))
page.shot("slots-follow")
press(page, ".on")
check("Only these shows the contact in order", rows(page) == bright, rows(page))
page.shot("slots-only")
press(page, ".mr")
page.js("window.files = []; window.copied = ''; navigator.clipboard.writeText = async (w) => { copied = w; }; const make = URL.createObjectURL; URL.createObjectURL = (b) => { b.text().then((t) => files.push(t)); return make.call(URL, b); }; HTMLAnchorElement.prototype.click = function () { files.push(this.download); }; 0")
press(page, ".cy")
until(lambda: page.js("copied"))
check("Copy takes what is listed", page.js("copied").split("\n")[0].endswith("−4 dB  1234 Hz  CQ K1ABC FN42") and page.js("copied").count("\n") == 5 and page.said() == "Copied 6 messages.", [page.js("copied"), page.said()])
press(page, ".sp")
check("without following all are as before", rows(page) == [t[1] for t in TALK] and page.js("r.q('.fo').hidden"), rows(page))
press(page, ".seg button:last-child")
at = page.js("[...r.q('.tx').querySelectorAll('.rr')].map((e) => [parseInt(e.querySelector('.hz').textContent), e.querySelector('.ws').textContent])")
check("by frequency each signal has one row, from low to high", at == [[640, "CQ G0XYZ IO91"], [1234, "W9XYZ K1ABC RR73"], [1235, "K1ABC W9XYZ 73"], [2210, "CQ POTA N0XYZ EM10"]], at)
page.shot("slots-frequency")
press(page, ".seg button")

# Anybody can send a formula by radio.
ft8(5, "=1+1 <img src=x onerror=alert(1)>", None, 900, -20)
until(lambda: len(rows(page)) == len(TALK) + 1)
check("what somebody sends stays text", page.js("r.q('.tx').querySelectorAll('img').length") == 0 and rows(page)[-1] in ("=1+1 <img src=x onerror=alert(1)>", "K1ABC W9XYZ 73"), rows(page))
press(page, ".sv")
until(lambda: page.js("files.length") == 2)
table = page.js("files.find((f) => f.startsWith('\"'))") or ""
check("Save makes a table, in which nothing is a formula", '"\'=1+1 <img' in table and '"Audio Hz"' in table.split("\r\n")[0] and '"1234","FT8","K1ABC","CQ K1ABC FN42","-4"' in table.split("\r\n")[1], table)
check("named after the mode and the frequency", any(f.startswith("FT8 3.5730") and f.endswith("UTC.csv") for f in page.js("files")), page.js("files.map((f) => f.slice(0, 60))"))
press(page, ".mr")

# ---------- standing still ----------
press(page, ".ho")
before = rows(page)
for n in range(3):
    ft8(5, f"CQ N{n}ABC FN42", f"N{n}ABC", 1500 + 100 * n, -10)
check("held, the list stands still and counts what is new", bool(until(lambda: page.text(".nw") == "3 new")) and rows(page) == before and not page.js("r.q('.nw').hidden"), [page.text(".nw"), rows(page)])
page.shot("slots-held")
press(page, ".nw")
END = "(() => { const b = r.q('.tx'); return b.scrollHeight - b.scrollTop - b.clientHeight < 3 })()"
check("a click on the count shows them, at the end", len(rows(page)) == len(before) + 3 and page.js("r.q('.nw').hidden") and page.js(END), rows(page))
x, y = page.middle(".pan .tx")
page.call("Input.dispatchMouseEvent", type="mouseMoved", x=x, y=y)
WHERE = "[...r.q('.tx').querySelectorAll('.rr')].slice(0, 15).map((e) => Math.round(e.getBoundingClientRect().y))"
until(lambda: page.js("r.reader.busy") == "pointing")
still = page.js(WHERE)
now = slot + 7 * 15000
for n in range(4):
    ft8(0, f"CQ W{n}ABC FN42", f"W{n}ABC", 1500 + 100 * n, -10, now + 700)
check("under the pointer no row moves, and the new ones come below", bool(until(lambda: len(rows(page)) == len(before) + 7)) and page.js(WHERE) == still and page.text(".nw") == "4 new", [still, page.js(WHERE), page.text(".nw")])
page.click(*page.js("""(() => { const list = r.q('.tx').getBoundingClientRect(), b = [...r.q('.tx').querySelectorAll('.rr [data-call]')].map((e) => e.getBoundingClientRect()).find((q) => q.top > list.top + 30 && q.bottom < list.bottom); return [b.x + b.width / 2, b.y + b.height / 2]; })()"""))
time.sleep(0.3)
check("nor does it when a call sign is clicked", page.js("r.reader.follow") != "" and page.js(WHERE) == still, [page.js("r.reader.follow"), still, page.js(WHERE)])
press(page, ".sp")
away(page)
check("without the pointer it goes on at the end", bool(until(lambda: page.js(END) and page.js("r.q('.nw').hidden"))), page.text(".nw"))
page.js("r.q('.tx').scrollTop = 0")
time.sleep(0.3)
ft8(0, "CQ W8ABC FN42", "W8ABC", 2000, -10, now + 700)
check("who reads further up stays there", bool(until(lambda: page.text(".nw") == "1 new")) and page.js("r.q('.tx').scrollTop") == 0, [page.text(".nw"), page.js("r.q('.tx').scrollTop")])
press(page, ".nw")

# ---------- the keyboard ----------
page.js("r.q('.tx').focus()")
page.key("ArrowUp")
check("the arrow keys go from call sign to call sign", page.js("document.activeElement.dataset.call") == "W8ABC", page.js("document.activeElement.outerHTML"))
page.key("ArrowUp")
page.key("Enter")
check("and Enter follows one", page.js("r.reader.follow") == "W3ABC" and page.js("document.activeElement.getAttribute('aria-pressed')") == "true", page.js("r.reader.follow"))
press(page, ".sp")
nameless = page.js("[...r.q('.rd').querySelectorAll('button, input')].filter((b) => !b.hidden && !(b.getAttribute('aria-label') || b.textContent)).length")
check("everything in it has a name", nameless == 0, nameless)

# ---------- a busy band ----------
took = page.js("""Promise.all([import('/heard.js'), import('/reader.js')]).then(([h, m]) => {
    const began = performance.now(), calls = 'ABCDEFGHIJKLMNOPQRSTUVWXY';
    let worst = 0;
    for (let slot = 0; slot < 60; slot++) {
        const t = performance.now();
        for (let n = 0; n < 50; n++) {
            const from = `K${slot % 10}${calls[n % 25]}${calls[Math.floor(n / 25)]}Z`;
            m.addRow(r, h.hear({ decoder: 'ft8', freq_hz: 3573000 + 300 + n * 50, snr_db: -n % 20, topic: 'ham_contact', payload: { type: 'message', text: `CQ ${from} FN42`, from } }, """ + str(now + 15000) + """ + slot * 15000 + 700));
        }
        m.tickReader(r);
        r.q('.tx').getBoundingClientRect();
        if (slot > 20) worst = Math.max(worst, performance.now() - t);
    }
    return [Math.round(worst), r.list.length, r.q('.tx').childElementCount]; })""")
check("a busy band stays within bounds", took[1] == 2000 and took[2] < 640, took)
timed("and 50 messages take less than a tenth of a second", took[0] < 100, took)
check("it says what is left out", "1,400 earlier ones" in page.text(".tx .cut"), page.text(".tx .cut"))
page.js("r.acts.clear()")
check("Clear empties it", rows(page) == [] and page.js("r.list.length") == 0, rows(page))
page.clean("time slots")

# ---------- private words ----------
ft8(6, "CQ K1ABC FN42", "K1ABC", 1234, -4, now + 700)
until(lambda: rows(page))
call(page, "K1ABC")
look(page, "K1ABC")
press(page, ".ho")
page.js("import('/forget.js').then((f) => f.forgetPrivate())")
left = page.js("r.q('.rd').outerHTML + r.q('.fi').value + JSON.stringify([r.list, r.reader.follow, r.reader.name, r.reader.held, r.reader.shown])")
check("nothing of it is left when it has to be forgotten", "K1ABC" not in left, left[-300:])

# ---------- every size ----------
for w, h in ((260, 200), (260, 420), (360, 330), (700, 1000)):
    fresh("visitor", history_s=600)
    page, id = opened("FT8", 3573, "ft8", w=w, h=h, height=1200)
    slot = (int(session(server).now()) // 15000 - 6) * 15000
    for one in TALK:
        ft8(*one)
    until(lambda: len(rows(page)) == len(TALK))
    time.sleep(0.3)
    fit = page.js("(() => { const t = r.q('.tx'), p = r.el.getBoundingClientRect(); return [Math.round(p.width), t.clientHeight, t.scrollWidth <= t.clientWidth, [...r.q('.rd').querySelectorAll('button,input')].filter((b) => b.checkVisibility()).every((b) => { const q = b.getBoundingClientRect(); return q.left >= p.left && q.right <= p.right; })] })()")
    check(f"at {w} by {h} it fits and can be read", fit[1] >= 40 and fit[2] and fit[3], fit)
    page.shot(f"size-{w}x{h}")
    call(page, "K1ABC")
    time.sleep(0.3)
    kept = page.js("(() => { const t = r.q('.tx').getBoundingClientRect(), f = r.q('.fo').getBoundingClientRect(), b = r.q('.tools').getBoundingClientRect(); return [Math.round(t.height), Math.round(f.bottom), Math.round(b.top)] })()")
    check(f"at {w} by {h} following leaves room to read", kept[0] >= 40 and kept[1] <= kept[2], kept)
    page.shot(f"size-{w}x{h}-follow")

# ---------- running text ----------
fresh("visitor", history_s=600)
page, id = opened("PSK31", 3580, "psk31")
start = int(session(server).now()) - 200_000
for n, piece in enumerate(["CQ CQ de K1", "ABC K1ABC ", "pse k\r\n", "\r\n"]):
    message("psk31", 3_580_000 + n, piece, start + n * 700, 12, id=id, kind="stream")
for n, piece in enumerate(["K1ABC de W9XYZ ", "ur 599 in Boston"]):
    message("psk31", 3_580_004, piece, start + 12_000 + n * 700, 11, id=id, kind="stream")
message("psk31", 3_580_004, "CQ de G0XYZ", start + 100_000, 7, id=id, kind="stream")
until(lambda: len(rows(page, ".over")) == 2)
until(lambda: "Boston" in rows(page, ".over")[0])
check("running text is joined to lines, and those of one signal to a paragraph", rows(page, ".over") == ["CQ CQ de K1ABC K1ABC pse k\nK1ABC de W9XYZ ur 599 in Boston", "CQ de G0XYZ"], rows(page, ".over"))
call(page, "W9XYZ")
check("following there lets a whole paragraph stand out", [w.startswith("off ") for w in rows(page, ".over")] == [False, True], rows(page, ".over"))
page.shot("text")
page.clean("running text")

fresh("visitor", history_s=600)
page, id = opened("Morse, all", 3530, "cwskim")
start = int(session(server).now()) - 100_000
for n, (hz, words) in enumerate([(3_524_310, "CQ CQ DE K1ABC "), (3_531_020, "TEST G0XYZ "), (3_524_310, "K1ABC K "), (3_531_020, "TEST G0XYZ "), (3_527_500, "W9XYZ DE N0XYZ "), (3_524_310, "CQ DE K1ABC")]):
    message("cwskim", hz, words, start + n * 2500, 14 + n, id=id, kind="stream")
until(lambda: len(rows(page, ".over")) == 3)
time.sleep(0.4)
check("each signal of many has its own paragraph", [w.split()[-1] for w in rows(page, ".over")] == ["K1ABC", "G0XYZ", "N0XYZ"], rows(page, ".over"))
page.shot("signals")
press(page, ".seg button:last-child")
check("and by frequency they stand from low to high", [w[:4] for w in rows(page, ".over")] == ["CQ C", "W9XY", "TEST"], rows(page, ".over"))

# ---------- reports ----------
fresh("visitor", history_s=600)
page, id = opened("ADS-B", 3700, "adsb")
start = int(session(server).now()) - 60_000
for n in range(12):
    name = ("ABC123", "XYZ45", "N123AB")[n % 3]
    message("adsb", 3_700_000, f"{name}, {30000 + n * 100} ft, 450 knots", start + n * 2000, None, name, {"lat": 42, "lon": -70 - n, "radius_km": 0, "altitude_ft": 30000}, id=id)
until(lambda: len(rows(page, ".who1")) == 3 and "31100" in rows(page, ".who1")[2])
check("who says the same over and over has one row, in the order they came", [w.split(" ")[0] for w in rows(page, ".who1")] == ["30900", "31000", "31100"], rows(page, ".who1"))
check("there is no CQ in reports", page.js("r.q('.cq').hidden"))
page.shot("reports-sender")
press(page, ".seg button:last-child")
check("and in time order every report", len(rows(page, ".rp")) == 12, rows(page, ".rp"))
page.shot("reports-time")
page.clean("reports")

# ---------- a phone ----------
fresh("visitor", history_s=600)
page, id = opened("FT8", 3573, "ft8", 390, 844, touch=True)
slot = (int(session(server).now()) // 15000 - 6) * 15000
for one in TALK:
    ft8(*one)
until(lambda: len(rows(page)) == len(TALK))
page.js("r.acts.whole()")
time.sleep(1)
check("on the whole screen it is all there, at the end", len(rows(page)) == len(TALK) and page.js("!!document.querySelector('#whole>.rd')") and page.js(END), rows(page))
page.js("[...document.querySelectorAll('#whole .rr')].at(-1).querySelector('.hz').click()")
check("a touch anywhere on a row follows who sent it", page.js("r.reader.follow") == "W9XYZ", page.js("r.reader.follow"))
low = page.js("[...document.querySelectorAll('#whole .rd button, #whole .rd input')].filter((b) => b.checkVisibility() && b.getBoundingClientRect().height < 44).map((b) => b.className)")
check("its buttons are large enough for fingers", low == [], low)
page.shot("phone-whole")
press(page, ".mr")
time.sleep(0.3)
page.shot("phone-more")
page.js("history.back()")
until(lambda: page.js("document.getElementById('whole').hidden"))
page.call("Emulation.setDeviceMetricsOverride", width=844, height=390, deviceScaleFactor=1, mobile=True)
time.sleep(1.5)
check("held sideways it can be read beside the band", page.js("(() => { const t = r.q('.tx').getBoundingClientRect(); return t.height > 60 && t.right <= innerWidth && t.bottom <= innerHeight })()"), page.js("JSON.stringify(r.q('.tx').getBoundingClientRect())"))
page.shot("phone-sideways")
page.clean("a phone")

# ---------- a weather chart that isn't there ----------
idle = lambda page: page.js("r.q('.tx .idle')?.textContent") or ""
fresh("visitor")
server.station.usual = {"fax": [3_851_500, 3_780_000, 3_700_000, 9_000_000]}
chart, _ = opened("Weather fax", 3851.5, "fax")
check("where a chart may come it says that none is sent now, and where else to try", bool(until(lambda: idle(chart) == "No chart is being sent here now. Drawing begins by itself when one is. Others on this band are on 3.7800 and 3.7000 MHz.")), idle(chart))
chart.shot("chart-none")
chart.js("import('/receivers.js').then((m) => m.tune(r, 3810))")
check("elsewhere it says where they are sent", bool(until(lambda: idle(chart) == "No chart here. On this band they are sent on 3.8515, 3.7800 and 3.7000 MHz.")), idle(chart))
chart.clean("an empty chart window")
server.station.usual = {}
chart, _ = opened("Weather fax", 3851.5, "fax")
check("on a band without any it names none", bool(until(lambda: idle(chart) == "No chart is being sent here now. Drawing begins by itself when one is.")), idle(chart))
busy = standin.SIGNALS["80m"]
standin.SIGNALS["80m"] = [(3.8515e6, -4000, 4000, "usb", None, None, 28)]
standin.STEADY.add(3.8515e6)
check("a signal that is no chart is called a signal", bool(until(lambda: idle(chart).startswith("There is a signal here, but no chart has come from it yet."), 12)), idle(chart))
standin.SIGNALS["80m"] = busy
chart.clean("a chart window with something else in it")
finish()
