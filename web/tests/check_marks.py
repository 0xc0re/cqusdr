"""Chat and bookmarks: frequencies in messages, what is unread, folders, notes, order, strength and scanning one folder."""
import standin
from browser import *

PLAIN = '{"theme":"plain","name":"Ann","layouts":{"80m":[{"mode":"LSB","f":3820,"shade":false,"x":900,"y":200}]},"marks":[%s]}'
OLD = '{"n":"Old <i>one</i>","f":3650,"mode":"LSB"},{"n":"Evening net","f":3900,"mode":"LSB","folder":"Nets","note":"Daily, <b>19:00</b>"},{"n":"Broken","f":3910,"mode":"LSB","folder":7,"note":{"a":1}}'
SHARED = [{"name": "Shared net", "freq_hz": 3_700_000, "mode": "LSB", "folder": "Nets", "note": "Sundays"}, {"name": "Far away", "freq_hz": 7_200_000, "mode": "LSB"},
          {"name": "Digital", "freq_hz": 3_573_000, "mode": "FT8", "folder": "Nets"}]
DAY = 86_400_000
now = lambda: int(time.time() * 1000)


def start(role="visitor", store=PLAIN % OLD, lines=(), again=False, **more):
    if not again:
        fresh(role, features=["chat"])
        server.station.bookmarks, server.station.lines = [dict(b) for b in SHARED], list(lines)
    page = Page(store=store, **more)
    until(lambda: page.count(".pan") >= 1)
    page.js("document.querySelector('#hello .go')?.click()")
    page.js("Promise.all(['receivers', 'state', 'bookmarks', 'frequencies', 'windows'].map((n) => import(`/${n}.js`))).then(([m, s, b, f, w]) => { Object.assign(window, { m, s, b, f, w }); })")
    return page


def hear(name, text, at=None, id=None):
    """Somebody else writes."""
    s = server.station
    s.lines.append({"id": id or max([l["id"] for l in s.lines], default=0) + 1, "name": name, "text": text, "at_ms": at or now(), "owner": False})
    for o in s.sessions:
        o.text("said", lines=s.lines[-1:])


def size(page, window, w, h):
    page.js(f"(() => {{ const s = w.sides.find((o) => o.el.id === {window!r}); Object.assign(s, {{ w: {w}, h: {h}, x: 20, y: 0 }}); w.place(s); }})()")
    time.sleep(0.3)


# What reaches over the window's edge, or lies on something else in the same row.
SPILLS = """(id) => { const box = document.querySelector(`#${id} .in`), b = box.getBoundingClientRect(), bad = box.scrollWidth > box.clientWidth + 1 ? ['sideways'] : [];
    for (const e of box.querySelectorAll('button,input,select,p,span,small')) { if (!e.checkVisibility()) continue; const r = e.getBoundingClientRect(); if (r.width && (r.left < b.left - 1 || r.right > b.right + 1)) bad.push(e.textContent || e.name || e.tagName); }
    for (const row of box.querySelectorAll('.mk button')) { const all = [...row.children].filter((e) => e.tagName !== 'I' && e.textContent).map((e) => e.getBoundingClientRect());
        for (const [i, p] of all.entries()) for (const q of all.slice(i + 1)) if (p.left < q.right - 1 && q.left < p.right - 1 && p.top < q.bottom - 1 && q.top < p.bottom - 1) bad.push(`${row.textContent} overlaps`); }
    return bad; }"""
spills = lambda page, id: page.js(f"({SPILLS})({id!r})")
bell = lambda page: page.js("document.getElementById('chatb').getAttribute('data-new')")
said = lambda page: page.js("[...document.querySelectorAll('#chat .said > p')].map((p) => p.textContent)")
field = lambda page: page.js("document.querySelector('#chat [aria-label=\"Your message\"]').value")
marks = lambda page: page.js("[...document.querySelectorAll('#marks .mk button:first-child span:nth-child(2)')].map((e) => e.textContent)")
focus = lambda page: page.js("document.activeElement.getAttribute('aria-label') || document.activeElement.textContent || document.activeElement.id")
at = lambda page: page.js("m.receivers.map((r) => [r.mode, r.f])")
kept = lambda page: page.js("JSON.parse(localStorage.getItem('cqusdr'))")
choose = lambda page, name, value: page.js(f"(() => {{ const e = document.querySelector('#marks select[aria-label={name}]'); e.value = {value!r}; e.dispatchEvent(new Event('change')); }})()")


def write(page, label, words):
    page.js(f"(() => {{ const i = document.querySelector('.side input[aria-label=\"{label}\"]'); i.value = {words!r}; }})()")


# ---------- what is a frequency ----------
page = start()
found = lambda words: page.js(f"f.mentioned({json.dumps(words)}, [{{ name: '80 m', lo: 3500, hi: 4000 }}, {{ name: '40 m', lo: 7000, hi: 7300 }}, {{ name: '20 m', lo: 14000, hi: 14350 }}, {{ name: 'AM', lo: 520, hi: 1700 }}, {{ name: '160 m', lo: 1800, hi: 2000 }}, {{ name: '31 m', lo: 9400, hi: 10100 }}, {{ name: '10 m', lo: 28000, hi: 29700 }}]).map((m) => [{json.dumps(words)}.substr(m.at, m.length), m.f, m.mode ?? ''])")
for words, wanted in (("14.262", [["14.262", 14262, ""]]), ("anyone on 7200?", [["7200", 7200, ""]]), ("3.909 LSB now", [["3.909 LSB", 3909, "LSB"]]), ("(7,2 MHz)", [["7,2 MHz", 7200, ""]]),
                      ("3909lsb and 14262.5, 7200.", [["3909lsb", 3909, "LSB"], ["14262.5", 14262.5, ""], ["7200", 7200, ""]]), ("3,860.5 is busy", [["3,860.5", 3860.5, ""]]), ("810 AM", [["810 AM", 810, "AM"]]),
                      ("7.2 MHz ssb", [["7.2 MHz ssb", 7200, "LSB"]]), ("7.074 FT8", [["7.074 FT8", 7074, "FT8"]]), ("7200 kHz is fine", [["7200 kHz", 7200, ""]]), ("7200 ships", [["7200", 7200, ""]]),
                      ("at 1900 UTC or 1900z", []), ("10 AM or 7.30 am", []), ("7200 miles, 7.100 W, 7200%", []), ("28.12. at 7.15", []), ("73 and 59, 14 dB", []), ("http://a.example:7200/7200", []),
                      ("K7200 7200X 555-7200 7200-7300 #7200 $7200", []), ("145.500 is not here", []), ("7.200.1 10.0.7200.1", []), ("7200Hz", []), ("+17200", [])):
    check(f"in “{words}” it finds {[w[0] for w in wanted] or 'nothing'}", found(words) == wanted, found(words))
slow = page.js("""(() => { const all = [], bad = ['7', '7.', '.', ',7', '7200 ', '7 M', '7200 L', '1,', '7200\\u0301', '\\u{1F4FB}7'].map((p) => p.repeat(4000)); let most = 0;
    for (const w of bad) { const t = performance.now(); for (let i = 0; i < 20; i++) f.mentioned(w, [{ lo: 0, hi: 1e9 }]); most = Math.max(most, (performance.now() - t) / 20); } return most })()""")
timed("and hostile words cost nothing", slow < 5, f"{slow} ms")
page.clean("frequencies")

# ---------- the chat ----------
old = [{"id": 1, "name": "Ben", "text": "good night", "at_ms": now() - DAY, "owner": False}, {"id": 2, "name": "Ben", "text": "<b>hello</b> on 3.7000 LSB", "at_ms": now(), "owner": False}]
page = start(lines=old)
check("what was there before a first visit isn't unread", bool(until(lambda: kept(page).get("chatRead"))) and bell(page) is None, bell(page))
hear("Ben", "is 7.200 busy?")
hear("Cleo", "morning ann, try 3650")
check("what comes while the chat is closed is counted on its button", bool(until(lambda: bell(page) == "2")) and page.js("document.getElementById('chatb').getAttribute('aria-label')") == "Chat, 2 unread", bell(page))
page.shot("marks-unread")
page.press("#chatb")
until(lambda: len(said(page)) == 7)
lines = said(page)
check("days are divided, and the unread ones begin at a line", len(lines) == 7 and lines[0].endswith(", UTC") and "good night" in lines[1] and lines[2].endswith(", UTC") and lines[4] == "New" and "7.200" in lines[5], lines)
check("opening it reads them", bool(until(lambda: bell(page) is None)), bell(page))
check("a line with one's name stands out, and no other", page.js("[...document.querySelectorAll('#chat [data-you]')].map((p) => p.textContent.includes('morning ann'))") == [True])
check("all of it is text", page.count("#chat .said a, #chat .said p > b > *") == 0 and "<b>hello</b>" in lines[3], lines)
check("the frequencies in it are buttons", page.js("[...document.querySelectorAll('#chat .fq')].map((b) => b.textContent)") == ["3.7000 LSB", "7.200", "3650"])
time.sleep(0.4)
page.shot("marks-chat")
page.press("#chat .fq")
check("one tunes there", bool(until(lambda: at(page) == [["LSB", 3700]])), at(page))
heard = lambda: page.text("#chat .hear")
check("a button has what is heard", bool(until(lambda: heard() == "+ 3.7000 LSB")), heard())
write(page, "Your message", "listen:")
page.js("document.querySelector('#chat [aria-label=\"Your message\"]').setSelectionRange(9, 9)")
page.press("#chat .hear")
check("and puts it into the message, with the name", field(page) == "listen: 3.7000 MHz LSB (Shared net) " and focus(page) == "Your message", [field(page), focus(page)])
write(page, "Your message", "x" * 190)
page.press("#chat .hear")
check("unless it is full", field(page) == "x" * 190 and "at most 200" in page.said(), [len(field(page)), page.said()])
write(page, "Your message", "")
for n in range(30):
    hear("Ben", f"line {n}")
check("while somebody watches, nothing is unread", bool(until(lambda: "line 29" in said(page)[-1])) and bell(page) is None, bell(page))
page.js("document.querySelector('#chat .said').scrollTop = 0")
time.sleep(0.2)
hear("Ben", "while you read above")
check("unless they read further up", bool(until(lambda: bell(page) == "1")) and page.js("document.querySelector('#chat .said').scrollTop") < 50 and said(page)[-2] == "New", [bell(page), said(page)[-2:]])
page.js("(() => { const e = document.querySelector('#chat .said'); e.scrollTop = e.scrollHeight })()")
check("until they come to the end", bool(until(lambda: bell(page) is None)), bell(page))
session(server).text("unsaid", line=server.station.lines.pop()["id"])
check("a line that was taken away is gone", bool(until(lambda: "above" not in "".join(said(page)))))
page.press("#chat .cl")
hear("Ben", "one")
until(lambda: bell(page) == "1")
session(server).text("unsaid", line=server.station.lines.pop()["id"])
check("and no longer counted", bool(until(lambda: bell(page) is None)), bell(page))
time.sleep(0.5)
page.call("Page.navigate", url="about:blank")
hear("Ben", "while you were away")
page.go()
check("who comes back sees how many were written meanwhile", bool(until(lambda: bell(page) == "1")), bell(page))
page.js("Promise.all(['receivers', 'state', 'windows'].map((n) => import(`/${n}.js`))).then(([m, s, w]) => { Object.assign(window, { m, s, w }); })")
page.js("document.querySelector('#hello .go')?.click()")
page.press("#chatb")
until(lambda: said(page))
hear("Ben", "anyone on 7200 LSB?")
until(lambda: "7200" in "".join(said(page)[-1:]))
for w, h in ((260, 200), (260, 700), (380, 400), (700, 330)):
    size(page, "chat", w, h)
    check(f"the chat fits in {w} x {h}", spills(page, "chat") == [] and page.js("document.querySelector('#chat .said').clientHeight") >= 50, spills(page, "chat"))
    page.shot(f"marks-chat-{w}")
page.js("[...document.querySelectorAll('#chat .fq')].at(-1).click()")
check("a frequency on another band asks for that one, and opens there", bool(until(lambda: ["LSB", 7200] in at(page), 10)), [at(page), page.said()])
page.clean("the chat")

# ---------- bookmarks ----------
page = start()
page.press("#savedb")
until(lambda: "Shared net" in marks(page))
check("old bookmarks and damaged ones are listed as text", {"Old <i>one</i>", "Broken", "Evening net"} <= set(marks(page)) and "Daily, <b>19:00</b>" in page.text("#marks .hits"), marks(page))
strength = lambda name: page.js(f"[...document.querySelectorAll('#marks .mk')].find((e) => e.mark?.n === {name!r})?.querySelector('.db').textContent")
check("each says how strong the signal on it is", bool(until(lambda: strength("Shared net") in ("29 dB", "30 dB", "31 dB", "32 dB"))) and strength("Broken") == "" and strength("Far away") == "", [strength("Shared net"), strength("Broken")])
page.shot("marks-list")
choose(page, "Order", "n")
check("they can stand by name", marks(page)[:5] == ["Broken", "Digital", "Evening net", "Old <i>one</i>", "Shared net"], marks(page))
page.js("[...document.querySelectorAll('#marks .mk')].find((e) => e.mark.n === 'Old <i>one</i>').querySelector('button').click()")
until(lambda: ["LSB", 3650] in at(page))
choose(page, "Order", "used")
check("or those used lately first", marks(page)[0] == "Old <i>one</i>" and marks(page)[1] == "Digital", marks(page))
check("which is remembered", bool(until(lambda: kept(page).get("markOrder") == "used" and "3650000 LSB" in kept(page)["used"])), kept(page).get("used"))
choose(page, "Order", "f")
choose(page, "Folder", "Nets")
check("a folder holds one's own and those for everyone", marks(page) == ["Digital", "Shared net", "Evening net"], marks(page))
for w, h in ((260, 200), (260, 900), (400, 340), (700, 330)):
    size(page, "marks", w, h)
    check(f"bookmarks fit in {w} x {h}", spills(page, "marks") == [] and page.js("document.querySelector('#marks .hits').clientHeight") >= 90, spills(page, "marks"))
    page.shot(f"marks-list-{w}")
size(page, "marks", 400, 500)
page.js("window.stops = []; window.seen = setInterval(() => { const f = m.selected?.f; if (f && stops.at(-1) !== f) stops.push(f) }, 50); 0")
page.press("#marks .sorts button")
status = lambda: page.text("#marks .scans")
check("it scans only that folder", bool(until(lambda: len(set(page.js("stops")) & {3700, 3900}) == 2, 25)) and 3820 not in page.js("stops"), page.js("stops"))
check("and says so with the numbers", status() == "Scanning “Nets”: 2 on 80 m, 2 with a signal now." and page.js("document.getElementById('scan').ariaPressed") == "true", status())
page.shot("marks-scan")
page.js("clearInterval(seen); m.tune(m.selected, 3600)")
check("until somebody tunes", bool(until(lambda: page.js("document.querySelector('#marks .sorts button').ariaPressed === 'false' && document.querySelector('#marks .scans').hidden"))), status())
choose(page, "Folder", "")
edit = lambda name: page.press(f"#marks .rn[aria-label=\"Edit {name}\"]")
edit("Broken")
check("editing begins with the name", focus(page) == "Name" and page.count("#marks .ed input") == 3, focus(page))
write(page, "Folder", "nets")
write(page, "Note", "x\ty")
page.shot("marks-edit")
page.key("Enter")
mark = lambda name: next((b for b in kept(page)["marks"] if b["n"] == name), None)
check("a folder is found however it is written, and all is saved", bool(until(lambda: (mark("Broken") or {}).get("folder") == "Nets")) and mark("Broken")["note"] == "x y" and focus(page) == "Edit Broken", [mark("Broken"), focus(page)])
edit("Broken")
write(page, "Folder", "")
write(page, "Note", "")
page.press("#marks .rn[aria-label=\"Edit Evening net\"]")
check("a press on another row saves it, and does what was pressed", bool(until(lambda: mark("Broken") and "folder" not in mark("Broken") and "note" not in mark("Broken"))) and bool(until(lambda: page.count("#marks .ed") == 1)) and page.js("document.activeElement.value") == "Evening net", [mark("Broken"), focus(page)])
page.key("Escape")
page.press("#marks .rm[aria-label=\"Remove Evening net\"]")
check("removing one leaves the keyboard in the list", "Evening net" not in marks(page) and page.js("!!document.activeElement.closest('#marks')"), focus(page))
page.undo()
check("and can be undone, with folder and note", bool(until(lambda: "Evening net" in marks(page))) and bool(until(lambda: (mark("Evening net") or {}).get("note") == "Daily, <b>19:00</b>")), mark("Evening net"))
check("visitors can't edit those for everyone", page.count("#marks .rn") == 3, page.count("#marks .rn"))
page.clean("bookmarks")

# ---------- those for everyone ----------
page = start("owner")
page.press("#savedb")
until(lambda: "Shared net" in marks(page))
edit("Shared net")
write(page, "Note", "Mondays")
page.key("Enter")
there = lambda name: next((b for b in server.station.bookmarks if b["name"] == name), None)
check("the owner edits one for everyone", bool(until(lambda: there("Shared net")["note"] == "Mondays")) and there("Shared net")["folder"] == "Nets" and len(server.station.bookmarks) == 3, server.station.bookmarks)
check("and the keyboard is back at it", bool(until(lambda: focus(page) == "Edit Shared net")), focus(page))
there("Shared net")["note"] = "By somebody else"
edit("Shared net")
write(page, "Name", "Mine")
page.key("Enter")
check("what somebody else changed meanwhile isn't written over", bool(until(lambda: page.said() == "Somebody else changed or removed Shared net meanwhile. Yours isn't saved.")) and there("Shared net")["note"] == "By somebody else" and there("Mine") is None, [page.said(), server.station.bookmarks])
check("and is shown as it is now", bool(until(lambda: "By somebody else" in page.text("#marks .hits"))))
page.js("document.querySelector('#toast button').click()")
check("one's own can be saved beside it", bool(until(lambda: there("Mine"))) and there("Shared net") is not None, server.station.bookmarks)
page.press("#marks .rm[aria-label=\"Remove Shared net\"]")
until(lambda: there("Shared net") is None and "Removed" in page.said())
page.undo()
check("removing one for everyone can be undone", bool(until(lambda: there("Shared net"))) and there("Shared net")["note"] == "By somebody else", server.station.bookmarks)
count = len(server.station.bookmarks)
page.press("#marks .foot button")
check("one's own are shared with folder and note", bool(until(lambda: there("Evening net"))) and there("Evening net")["folder"] == "Nets" and "folder" not in there("Broken") and bool(until(lambda: kept(page)["marks"] == [])), server.station.bookmarks)
page.undo()
check("and that can be undone", bool(until(lambda: len(server.station.bookmarks) == count and len(kept(page)["marks"]) == 3)), [server.station.bookmarks, kept(page)["marks"]])
page.shot("marks-owner")
page.clean("bookmarks for everyone")

page = start(store='{"theme":"plain","layouts":{"80m":[{"mode":"LSB","f":3820}]},"markOrder":"constructor","marks":[{"n":"Mine","f":3650,"mode":"LSB"},{"n":"No mode","f":3660,"mode":"constructor"}]}')
server.station.bookmarks.append({"name": "Nor this", "freq_hz": 3_710_000, "mode": "constructor"})
page.js("b.loadBookmarks()")
page.press("#savedb")
check("a name that every object has is no mode and no order", bool(until(lambda: "Mine" in marks(page))) and marks(page)[:3] == ["Digital", "Mine", "Shared net"] and not {"No mode", "Nor this"} & {*marks(page)}, marks(page))
page.clean("names that every object has")

# ---------- on a phone ----------
for width, height in ((390, 844), (320, 568)):
    fresh("owner", features=["chat"])
    server.station.bookmarks, server.station.lines = [dict(b) for b in SHARED], []
    hand = Page(store="{}", width=width, height=height)
    hand.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=2, mobile=True)
    hand.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
    # The page that is open now would save its own settings over these a moment later.
    hand.call("Page.navigate", url=f"http://127.0.0.1:{PAGE}/icon.svg")
    until(lambda: hand.js("location.pathname") == "/icon.svg")
    hand.js(f"localStorage.setItem('cqusdr', {PLAIN % OLD!r})")
    hand.go("?again")
    until(lambda: hand.count(".pan") >= 1)
    hand.js("document.querySelector('#hello .go')?.click()")
    hear("Ben", "Ann, are you on 3.700 LSB or on 3650? Nobody is on 7200, I think, but 3.900 LSB has a net")
    small = lambda id: hand.js(f"[...document.querySelectorAll('#{id} :is(button,input,select)')].filter((e) => e.checkVisibility()).map((e) => [e.textContent || e.ariaLabel, e.getBoundingClientRect().width, e.getBoundingClientRect().height]).filter(([, w, h]) => Math.min(w, h) < 40)")
    until(lambda: bell(hand) == "1")
    hand.shot(f"marks-unread-{width}")
    hand.press("#chatb")
    until(lambda: hand.count("#chat .fq") == 4)
    time.sleep(0.5)
    check(f"on {width} x {height} the chat fits, for fingers", spills(hand, "chat") == [] and small("chat") == [], [spills(hand, "chat"), small("chat")])
    hand.shot(f"marks-chat-{width}")
    hand.press("#chat .fq")
    check("a frequency tunes the receiver under it, and says so", bool(until(lambda: hand.said() == "Receiver A is on 3.7000 MHz LSB.")), hand.said())
    hand.press("#savedb")
    until(lambda: hand.count("#marks .mk") >= 5)
    time.sleep(0.5)
    check("and so do the bookmarks", spills(hand, "marks") == [] and small("marks") == [], [spills(hand, "marks"), small("marks")])
    hand.shot(f"marks-list-{width}")
    hand.press("#marks .rn")
    time.sleep(0.3)
    check("and the fields to edit one", spills(hand, "marks") == [] and small("marks") == [], [spills(hand, "marks"), small("marks")])
    hand.shot(f"marks-edit-{width}")
    hand.clean(f"{width} x {height}")
finish()
