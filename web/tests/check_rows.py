"""Conversations with every kind of signal: a row for each with its trace and its text, which of them are shown, and following one."""
import standin
from browser import *
from digital import twenty

twenty()
STORE = '{"theme":"plain","talk":true,"layouts":{"20m":[]}}'
MODULES = """Promise.all(['/receivers.js', '/state.js', '/heard.js', '/on-air.js', '/talk-list.js', '/follow-along.js', '/families.js', '/clock.js', '/dock.js'].map((p) => import(document.querySelector('script[type=module]').src.replace('/main.js', p))))
    .then(([m, st, h, air, l, fo, fam, c, d]) => { Object.assign(window, { m, st, h, air, l, fo, fam, c, d }); })"""
ROWS = "[...document.querySelectorAll('#talk .r')]"
row = lambda mhz: f"{ROWS}.find((e) => e.querySelector('.f b').textContent.startsWith('{mhz}'))"
places = lambda page: page.js(f"{ROWS}.map((e) => e.querySelector('.f b').textContent)")
heads = lambda page: page.js("[...document.querySelectorAll('#talk .rows h3')].map((e) => e.firstChild.textContent)")
kinds = lambda page: page.js("Object.fromEntries([...document.querySelectorAll('#talk .kinds > div button')].map((b) => [b.value || 'All', +b.querySelector('b').textContent]))")
said = lambda page, mhz: page.js(f"[...({row(mhz)})?.querySelectorAll('.t span') ?? []].map((e) => e.textContent.trim())") or []
who = lambda page, mhz: page.js(f"{row(mhz)}?.querySelector('.c').innerText.trim()")
opened = lambda page: page.js("m.receivers.map((r) => `${r.mode} ${r.f}`)")
current = lambda page: page.js("document.querySelector('#talk .r[aria-current]')?.querySelector('.f b').textContent")
only = lambda page, name: page.js(f"[...document.querySelectorAll('#talk .kinds > div button')].find((b) => b.value === {name!r}).click()")


def message(decoder, mhz, words, sender=None, snr=-5, position=None):
    """Something the station decoded by itself just now."""
    s = session(server)
    s.text("decoded", id=None, item={"decoder": decoder, "at": s.radio.at(s.now()), "freq_hz": mhz * 1e6, "snr_db": snr, "topic": "ham_contact", "payload":
                                     {"type": "message", "text": words, "from": sender, "to": None, "position": position} if sender else {"type": "stream", "text": words}})


def start(role="visitor", store=STORE, digital=True, band="20m", features=("captions", "world"), rows=1, always=None, **more):
    fresh(role, features=features, band=band, digital=digital)
    if always is not None:
        server.station.always = always
    page = Page(store=store, **more)
    page.js("document.querySelector('#hello .x, #hello [aria-label=Close]')?.click(); document.getElementById('hello').hidden = true")
    page.js(MODULES)
    until(lambda: len(places(page)) >= rows, 20)  # FT8 comes every 15 seconds
    return page


# ---------- the rows ----------
page = start(rows=12)
page.js("(() => { for (const r of [...m.receivers]) r.acts.remove(); })()")
check("each signal has a row, voices first and then going up the band", heads(page) == ["Voice", "Morse", "PSK", "FT8", "JS8", "RTTY", "Olivia"] and places(page) == sorted(places(page)[:2]) + sorted(places(page)[2:]) and len(places(page)) == 12, [heads(page), places(page)])
check("the bar counts each kind, and what is no conversation isn't there", kinds(page) == {"All": 12, "Voice": 2, "Morse": 2, "PSK": 3, "RTTY": 1, "FT8": 2, "JS8": 1, "Olivia": 1}, kinds(page))
check("text stands there without anything being open", bool(until(lambda: "K1ABC" in " ".join(said(page, "14.07042")) and "Q8GHJ" in " ".join(said(page, "14.07570")), 20)) and opened(page) == [], [said(page, "14.07042"), said(page, "14.07570"), opened(page)])
until(lambda: len(said(page, "14.0251")[0]) > 0, 30)
check("a row says who sends, and calls to anyone and call signs stand out", who(page, "14.07091").startswith("Q4PLM") and bool(until(lambda: page.js(f"{row('14.07091')}.querySelector('.t em')?.textContent === 'CQ' && !!{row('14.07091')}.querySelector('.t b')"), 12)), who(page, "14.07091"))
check("a voice asks for a click until a receiver reads it", said(page, "14.20500")[1] == "Click to listen and read captions", said(page, "14.20500"))
check("names are never markup", who(page, "14.20500").startswith("Morning <b>net</b>") and page.count("#talk .rows b b") == 0, who(page, "14.20500"))
INK = "(mhz) => { const c = [...document.querySelectorAll('#talk .r')].find((e) => e.querySelector('.f b').textContent.startsWith(mhz))?.querySelector('canvas'), d = c?.width ? c.getContext('2d').getImageData(c.width - 60, 0, 60, c.height).data : [], seen = new Set(); for (let i = 0; i < d.length; i += 4) seen.add(d[i] << 16 | d[i + 1] << 8 | d[i + 2]); return seen.size; }"
check("traces and bars are drawn", bool(until(lambda: page.js(f"({INK})('14.07042')") > 8 and page.js(f"({INK})('14.20500')") > 1, 8)), [page.js(f"({INK})('14.07042')"), page.js(f"({INK})('14.20500')")])
asked = sent(server, lambda m: "spots" in m)[-1]["spots"]
check("traces are asked for the digital rows in sight only", 0 < len(asked) <= 10 and not any(abs(s["freq_hz"] - 14.205e6) < 5000 for s in asked), asked)
page.js(f"window.was = {ROWS}")
before = places(page)
time.sleep(4)
check("the rows stay as they are while they grow", places(page) == before and page.js(f"{ROWS}.every((e, i) => e === was[i])"), [before, places(page)])

# ---------- lines ----------
LINES = "(() => { const v = %s.querySelector('.t'); return [...v.children].map((e) => e.scrollWidth <= v.clientWidth + 1); })()"
message("pskskim", 14.0725, "CQ CQ de K1ABC ")
until(lambda: "14.07250" in places(page))
for part in ("the wind is east at ", "fifteen and all is well ", "on board today and we ", "have seen three whales ", "since the morning watch began ", "and the coffee is still hot ", "so we go on to the north ", "until the ice stops us there "):
    message("pskskim", 14.0725, part)
time.sleep(0.5)
first = said(page, "14.07250")
check("words wrap and never slide out", page.js(LINES % row("14.07250")) == [True, True] and first[1].endswith("there"), [first, page.js(LINES % row("14.07250"))])
message("pskskim", 14.0725, "K ")
time.sleep(0.5)
check("and more of them leave what is read where it is", said(page, "14.07250")[1].startswith(first[1]) or said(page, "14.07250")[0] == first[1], [first, said(page, "14.07250")])
EVIL = "<img src=x onerror=alert(1)>"
message("pskskim", 14.0728, EVIL + "x" * 5000 + " \u202eabc \u2067abc")
message("ft8", 14.0762, EVIL * 20, sender="Q1EVL\u202e" + "<b>" * 40)
until(lambda: "14.07280" in places(page) and "14.07620" in places(page))
time.sleep(0.5)
size = page.js(f"[document.querySelectorAll('#talk img').length, Math.max(...{ROWS}.map((e) => e.offsetHeight)), document.scrollingElement.scrollWidth - innerWidth, document.getElementById('talk').textContent.length]")
check("whatever is sent is only text, and no row gets larger or wider", size[0] == 0 and size[1] <= 48 and size[2] <= 0 and size[3] < 9000 and page.js(LINES % row("14.07280")) == [True, True], size)
check("and nothing turns the direction of writing", said(page, "14.07280")[-1].endswith("abc abc") and page.js("!/[\\u200e\\u200f\\u202a-\\u202e\\u2066-\\u2069]/.test(document.getElementById('talk').textContent)"), [ascii(said(page, "14.07280")[-1][-30:]), ascii(who(page, "14.07620")[:40])])
message("adsb", 14.09, "Something flies", sender="EXA1")
message("wspr", 14.0956, "K1ABC FN42 37", sender="K1ABC")
message("olivia8_250", 14.1075, "QRZ de Q3BAU k ")
until(lambda: "14.10750" in places(page))
time.sleep(0.8)
check("beacons and aircraft have no row, and Olivia says which one it is", "14.09000" not in places(page) and "14.09560" not in places(page) and who(page, "14.10750").startswith("Q3BAU") and "Olivia 8/250" in page.js(f"{row('14.10750')}.title"), [places(page), page.js(f"{row('14.10750')}?.title")])
check("decoders are put in families by how their names begin", page.js("['pskskim', 'psk63skim', 'psk125', 'contestia8_250', 'mfsk32', 'dominoex11', 'rsid', 'adsb'].map((d) => fam.familyOf(d))") == ["PSK", "PSK", "PSK", "Olivia", "MFSK", "DominoEX", None, None])
check("and called as people call them", page.js("['psk63skim', 'contestia8_250', 'mfsk32', 'dominoex11', 'olivia8_500'].map((d) => fam.modeName(d))") == ["PSK63", "Contestia 8/250", "MFSK32", "DominoEX 11", "Olivia 8/500"], page.js("['psk63skim', 'contestia8_250', 'mfsk32', 'dominoex11', 'olivia8_500'].map((d) => fam.modeName(d))"))
strays = page.js("import('/modes.js').then((mo) => [...new Set(Object.values(mo.MODES).map((x) => x.decoder).filter(Boolean))].filter((d) => !fam.familyOf(d)).sort())")
NONE = "acars adsb ais alerts aprs dfm dsc elektro fanet fax fst4w hfdl ism loraaprs lorawan m10 m20 meshcom meshcore meshtastic meteor mts01 navtex packet rds rs41 rsid sitorb sstv tones uat vdl2 wmbus wspr".split()
check("every other decoder has a family", strays == NONE, sorted({*strays} ^ {*NONE}))
sight = lambda mhz: page.js(f"{row(mhz)}?.scrollIntoView({{ block: 'center' }})")
message("rsid", 14.0718, "PSK31")
message("rsid", 14.1095, "Contestia 16/500")
message("rsid", 14.1125, "Throb 1")
message("rsid", 14.1145, "SSTV")
until(lambda: "14.11250" in places(page) and "14.07180" in places(page))
sight("14.07180")
check("an announced mode has a row before anything is read", bool(until(lambda: said(page, "14.07180")[1:] == ["Announced by RSID. Click to read it"])), said(page, "14.07180"))
sight("14.11250")
check("also one that nobody here can read, but no picture", bool(until(lambda: said(page, "14.11250")[1:] == ["Announced by RSID, but this station can’t read it"])) and "14.11450" not in places(page), [said(page, "14.11250"), places(page)])
message("contestia16_500", 14.10952, "CQ DE Q5RSI Q5RSI K ")
until(lambda: "14.10952" in places(page))
sight("14.10952")
check("and what is read then is in that row", bool(until(lambda: "Q5RSI" in " ".join(said(page, "14.10952")))) and sum(p.startswith("14.109") for p in places(page)) == 1 and "Contestia 16/500" in page.js(f"{row('14.10952')}.title"), places(page))
page.clean("the rows")

# ---------- which are shown ----------
page = start(rows=12)
page.js("(() => { for (const r of [...m.receivers]) r.acts.remove(); })()")
for n in range(7):
    message("ft8", 14.0745 + n * 3e-4, f"CQ Q{n}AAA EN37", sender=f"Q{n}AAA", snr=10 - n, position={"lat": 47.5, "lon": -93, "radius_km": 80, "altitude_ft": None})
check("FT8 shows its strongest four", bool(until(lambda: page.text("#talk .h button:not([hidden])") == "Show all 9")) and sum(p.startswith("14.07") and "14.0744" <= p < "14.077" for p in places(page)) == 4, [page.text("#talk .h button:not([hidden])"), places(page)])
check("grid and distance stand below the call sign", bool(until(lambda: "EN37, 1," in (page.js(f"{ROWS}.map((e) => e.querySelector('.c').innerText).join(' ')") or ""))), page.js(f"{ROWS}.map((e) => e.querySelector('.c').innerText)"))
page.press("#talk .h button:not([hidden])")
check("until all are asked for", bool(until(lambda: sum("14.0744" <= p < "14.077" for p in places(page)) == 9)), places(page))
only(page, "PSK")
check("one kind alone", bool(until(lambda: heads(page) == ["PSK"] and len(places(page)) == 3)) and kinds(page)["All"] > 10, [heads(page), places(page)])
only(page, "Voice")
check("voices alone have their lanes, and the bar stays", bool(until(lambda: page.count("#talk .lane") == 2 and page.js("document.querySelector('#talk .rows').hidden && document.querySelector('#talk .kinds').checkVisibility()"))), page.count("#talk .lane"))
check("traces are no longer asked for then", bool(until(lambda: sent(server, lambda m: "spots" in m)[-1]["spots"] == [])))
page.shot("rows-voice")
until(lambda: page.js("JSON.parse(localStorage.getItem('cqusdr')).only") == "Voice")
only(page, "")
until(lambda: len(heads(page)) == 7)
page.press("#talk .cq")
check("only calls to anyone", bool(until(lambda: 0 < len(places(page)) < 16 and page.js(f"{ROWS}.every((e) => e.view.r.lane === null)"))), places(page))
page.press("#talk .cq")
page.js("document.activeElement.blur()")
page.key("/")
check("a slash leads to the words to find", page.js("document.activeElement === document.querySelector('#talk .kinds input')"))
page.call("Input.insertText", text="q8ghj")
check("a call sign is found", bool(until(lambda: places(page) == ["14.07570"])), places(page))
page.call("Input.insertText", text=" nowhere")
check("nothing that fits is said, with what was asked", bool(until(lambda: "match" in (page.text("#talk .nobody b") or "") and page.js("document.querySelector('#talk .nobody').checkVisibility()"))) and "Find: q8ghj nowhere." in page.text("#talk .nobody p"), page.text("#talk .nobody"))
page.shot("rows-none")
page.press("#talk .nobody button:last-child")
check("and one button brings all back", bool(until(lambda: len(places(page)) > 12)), places(page))
page.clean("which are shown")

# ---------- under a hand ----------
page.call("Input.dispatchMouseEvent", type="mouseMoved", x=600, y=300)
time.sleep(6)  # at first rows come at once
page.call("Input.dispatchMouseEvent", type="mouseMoved", x=602, y=300)
before = places(page)
message("pskskim", 14.0732, "CQ de Q6WAV ")
check("under a pointer a new one waits", bool(until(lambda: page.text("#talk .fresh") == "1 new signal" and page.js("document.querySelector('#talk .fresh').checkVisibility()"))) and places(page) == before, [page.text("#talk .fresh"), places(page)])
page.press("#talk .fresh")
check("and comes when it is asked for", bool(until(lambda: "14.07320" in places(page))) and page.js("document.querySelector('#talk .fresh').hidden"), places(page))
page.call("Input.dispatchMouseEvent", type="mouseMoved", x=700, y=20)
server.station.stop("cw2")
check("one that is quiet steps back and stays", bool(until(lambda: page.js(f"{row('14.04170')}?.classList.contains('q')"), 24)) and "quiet" in who(page, "14.04170"), who(page, "14.04170"))
page.js("(() => { for (const r of air.onAir()) if (Math.abs(r.f - 14041.7) < .1) { r.last -= 180000; } })()")
check("and goes after three minutes", bool(until(lambda: "14.04170" not in places(page))), places(page))

# ---------- following one ----------
page = start(rows=12)
page.js("(() => { for (const r of [...m.receivers]) r.acts.remove(); })()")
until(lambda: opened(page) == [] and "Q4PLM" in " ".join(said(page, "14.07091")), 12)
time.sleep(3)
page.press("#talk .rows section:nth-child(3) li:nth-child(2) .r")
check("a click opens a row at the right", bool(until(lambda: opened(page) == ["PSK31 14070.91"] and page.js("m.receivers[0].el.closest('.pier')?.dataset.side") == "right")) and current(page) == "14.07091", [opened(page), current(page)])
check("with what it had read before", bool(until(lambda: "Q4PLM" in page.js("m.receivers[0].el.querySelector('.tx').textContent"))), page.js("m.receivers[0].el.querySelector('.tx').textContent"))
time.sleep(0.5)
page.shot("rows-open")
page.js(f"{row('14.07136')}.click()")
check("another row takes the same receiver along", bool(until(lambda: opened(page) == ["PSK31 14071.36"] and current(page) == "14.07136")) and page.js("m.receivers.length") == 1, [opened(page), current(page)])
check("whose window has the words of that row only", bool(until(lambda: "homebrew" in page.js("m.receivers[0].el.querySelector('.tx').textContent") or "Q7RDO" in page.js("m.receivers[0].el.querySelector('.tx').textContent"))) and "Q4PLM" not in page.js("m.receivers[0].el.querySelector('.tx').textContent"), page.js("m.receivers[0].el.querySelector('.tx').textContent"))
page.js(f"{row('14.20500')}.click()")
check("also to a voice, which is heard", bool(until(lambda: opened(page) == ["USB 14205"] and not page.js("m.receivers[0].mute"))), opened(page))
page.js(f"{row('14.07136')}.click(); {row('14.07136')}.focus()")
until(lambda: opened(page) == ["PSK31 14071.36"])
page.key("ArrowUp")
check("the arrow keys go from row to row, with the receiver", bool(until(lambda: opened(page) == ["PSK31 14070.91"])) and page.js("document.activeElement.querySelector('.f b').textContent") == "14.07091", opened(page))
page.key("Home")
check("Home is the first", page.js("document.activeElement.querySelector('.f b').textContent") == "14.20500")
check("one row can be reached with Tab", page.count("#talk .r[tabindex='0']") == 1)
until(lambda: opened(page) == ["USB 14205"])
page.key("Escape")
check("Escape closes it, and the keyboard stays in the list", bool(until(lambda: opened(page) == [])) and page.js("document.activeElement.classList.contains('r')"), [opened(page), page.js("document.activeElement.className")])
page.js(f"{row('14.07441')}.click()")
check("what no window can read here can still be heard, and stays its own row", bool(until(lambda: opened(page) == ["USB 14073.412"] and current(page) == "14.07441")) and kinds(page)["Voice"] == 2, [opened(page), current(page), kinds(page)])
time.sleep(1.2)
page.js(f"{row('14.26200')}.click()")
until(lambda: opened(page) == ["USB 14262"])
time.sleep(1.2)
check("from there to a voice that voice still has one row", current(page) == "14.26200" and kinds(page)["Voice"] == 2 and places(page).count("14.26200") == 1, [current(page), kinds(page), places(page)])
page.js(f"{row('14.07441')}.click()")
until(lambda: opened(page) == ["USB 14073.412"])
time.sleep(1.2)
page.js(f"{row('14.07091')}.click()")
until(lambda: opened(page) == ["PSK31 14070.91"])
time.sleep(1.2)
check("and to text it leaves no voice behind", kinds(page)["Voice"] == 2, [kinds(page), places(page)])
page.js(f"{row('14.07441')}.click()")
until(lambda: opened(page) == ["USB 14073.412"])
time.sleep(1.2)
check("for longer than a moment", current(page) == "14.07441" and kinds(page)["Voice"] == 2, [current(page), kinds(page)])
page.js("fo.stopFollowing()")
until(lambda: opened(page) == [])
page.js("m.add({ mode: 'PSK31', f: 14070.42 })")
time.sleep(0.3)
page.js(f"{row('14.07042')}.click()")
until(lambda: current(page) == "14.07042")
page.key("Escape")
time.sleep(0.4)
check("one that somebody had before is left open", opened(page) == ["PSK31 14070.42"] and page.js("!m.receivers[0].el.closest('.pier')"), opened(page))
page.clean("following")

# ---------- wheels, and what is beside a window ----------
page = start(rows=12, width=1024, height=700)
wheel = lambda x, y, by: page.call("Input.dispatchMouseEvent", type="mouseWheel", x=x, y=y, deltaX=0, deltaY=by)
wheel(500, 400, 200)
check("a wheel scrolls the rows", bool(until(lambda: page.js("document.querySelector('#talk .rows').scrollTop") > 100)), page.js("document.querySelector('#talk .rows').scrollTop"))
for decoder, mhz in (("mfsk16", 14.1), ("dominoex11", 14.103), ("thor16", 14.111)):
    message(decoder, mhz, "CQ DE Q1ABC Q1ABC K ")
page.js(f"{row('14.07091')}.click()")
until(lambda: "THOR" in kinds(page) and page.js("!!m.receivers[0]?.el.closest('.pier')"))
inside = "(s) => { const a = document.querySelector(s).getBoundingClientRect(), b = document.getElementById('talk').getBoundingClientRect(); return a.left >= b.left && a.right <= b.right; }"
check("with more kinds than fit, CQ and the words to find stay in sight", page.js(f"({inside})('#talk .cq') && ({inside})('#talk .kinds input')") and page.js("(() => { const k = document.querySelector('#talk .kinds > div'); return k.scrollWidth > k.clientWidth; })()"))
wheel(200, 67, 300)
check("and a wheel leads to the other kinds", bool(until(lambda: page.js("document.querySelector('#talk .kinds > div').scrollLeft") > 100)))
server.station.dead = True
ABOVE = "(() => { const g = document.getElementById('gone'), b = g.getBoundingClientRect(); return !g.hidden && b.top >= document.querySelector('#talk .kinds').getBoundingClientRect().bottom && b.bottom <= document.querySelector('#talk .rows').getBoundingClientRect().top; })()"
check("that the radio is silent stands between the bar and the rows", bool(until(lambda: page.js(ABOVE), 15)), page.js("JSON.stringify([document.getElementById('gone').hidden, document.getElementById('gone').getBoundingClientRect(), document.querySelector('#talk .rows').getBoundingClientRect()])"))
page.shot("rows-dead")
server.station.dead = False
page.clean("wheels")

# ---------- what the station does by itself, and nobody ----------
QUIET = dict(digital=(), rows=0)
real, standin.SIGNALS["20m"] = standin.SIGNALS["20m"], []
page = start(role="owner", always=[], **QUIET)
check("with nobody it says where it listens", bool(until(lambda: page.text("#talk .nobody b") == "Nobody is on 20 m", 12)) and "Listening from 14.000 to 14.350 MHz for voice and Morse." in page.text("#talk .nobody p"), page.text("#talk .nobody"))
check("and that nothing is decoded in the background, with the owner's way to change it", bool(until(lambda: "This station decodes nothing in the background on 20 m." in page.text("#talk .foot"))) and page.js("document.querySelector('#talk .foot button').checkVisibility()"), page.text("#talk .foot"))
page.press("#talk .foot button")
check("which leads there", bool(until(lambda: page.js("!document.getElementById('set').hidden"))))
page.leave()
message("pskskim", 14.0709, "CQ de K1ABC K1ABC ", snr=7)
until(lambda: places(page) == ["14.07090"])
page.js("(() => { for (const r of air.onAir()) r.last -= 240000; for (const e of h.heard()) { e.ms -= 240000; e.last -= 240000; } })()")
check("the last signal is told, and the way back to it", bool(until(lambda: "The last signal was PSK31 on 14.07090 MHz, 4 minutes ago at 7 dB." in page.text("#talk .nobody p"))) and page.text("#talk .nobody button:last-child") == "Go back 4 minutes", page.text("#talk .nobody"))
page.shot("rows-nobody")
page.press("#talk .nobody button:last-child")
check("which goes there", bool(until(lambda: 240 < session(server).back / 1000 < 262)), session(server).back)
page.clean("nobody")
page = start(always=[{"decoder": "pskskim", "freq_hz": 14.0705e6}, {"decoder": "ft8", "freq_hz": 14.074e6}, {"decoder": "wspr", "freq_hz": 14.0956e6}], **QUIET)
check("what is decoded is said, and its buttons are there", bool(until(lambda: "and decoding PSK31 at 14.070 and FT8 at 14.074 MHz." in (page.text("#talk .nobody p") or "") or "and decoding PSK31 at 14.071 and FT8 at 14.074 MHz." in (page.text("#talk .nobody p") or ""), 12)) and kinds(page) == {"All": 0, "Voice": 0, "PSK": 0, "FT8": 0}, [page.text("#talk .nobody p"), kinds(page)])
page = start(always=[{"decoder": "wspr", "freq_hz": 14.0956e6}], **QUIET)
check("a station that decodes only beacons says that", bool(until(lambda: "decodes only WSPR on 20 m, and no conversations" in page.text("#talk .foot"), 12)) and not page.js("document.querySelector('#talk .foot button').checkVisibility()"), page.text("#talk .foot"))
page.clean("a visitor")
standin.SIGNALS["20m"] = real

# ---------- a phone ----------
page = start(rows=0, width=390, height=844)
page.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=2, mobile=True)
page.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
until(lambda: len(places(page)) >= 12, 20)
time.sleep(2)
page.shot("rows-phone")
check("on a phone a voice asks for a tap", bool(until(lambda: said(page, "14.262")[1:] == ["Tap to listen and read captions"])), said(page, "14.262"))
sizes = page.js(f"[document.scrollingElement.scrollWidth - innerWidth, document.querySelector('#talk .rows').scrollWidth - innerWidth, Math.min(...{ROWS}.map((e) => e.offsetHeight)), Math.min(...[...document.querySelectorAll('#talk .kinds button, #talk .kinds input')].map((e) => e.offsetHeight))]")
check("nothing is wider than the screen, and all is large enough for a finger", sizes[0] <= 0 and sizes[1] <= 0 and sizes[2] >= 44 and sizes[3] >= 44, sizes)
message("ft8", 14.0762, "CQ Q1EVL", sender="Q1EVL " + "long " * 9)
check("a long name leaves room for the frequency", bool(until(lambda: page.js(f"(() => {{ const f = {row('14.07620')}?.querySelector('.f'); return !!f && f.scrollWidth <= f.clientWidth; }})()"))))
many = len(opened(page))
page.js(f"{row('14.07091')}.click()")
check("a tap opens it on the whole screen", bool(until(lambda: page.js("!document.getElementById('whole').hidden"))) and "PSK31 14070.91" in opened(page), opened(page))
page.press("#whole .back")
until(lambda: page.js("document.getElementById('whole').hidden"))
page.js(f"{row('14.07136')}.click()")
check("and the next one takes it along", bool(until(lambda: "PSK31 14071.36" in opened(page))) and "PSK31 14070.91" not in opened(page) and len(opened(page)) <= many + 1, opened(page))
page.clean("a phone")

# ---------- what may have been private, and what it costs ----------
page = start(rows=12)
page.js("import('/forget.js').then((f) => f.forgetPrivate())")
check("what was read goes when somebody else could be reading", page.js("document.querySelectorAll('#talk .r').length") == 0 or not any(len(" ".join(said(page, p))) > 60 for p in places(page)), places(page))
for n in range(60):
    message("ft8", 14.0741 + n * 4e-5, f"CQ Q{n % 10}{chr(65 + n // 10)}AA EN37", sender=f"Q{n % 10}{chr(65 + n // 10)}AA")
for n in range(30):
    message("pskskim", 14.0701 + n * 9e-5, "CQ CQ de K1ABC K1ABC and more words than that ")
until(lambda: page.count("#talk .r") > 30)
page.js("document.querySelector('#talk .h button:not([hidden])')?.click()")
check("many rows fit", bool(until(lambda: page.count("#talk .r") > 80)), page.count("#talk .r"))
took = page.js("""new Promise((done) => { const took = [], real = window.requestAnimationFrame; let left = 240;
    window.requestAnimationFrame = (fn) => real.call(window, (now) => { const from = performance.now(); fn(now); if (String(fn).includes('drawTalk')) { took.push(performance.now() - from); if (!--left) { window.requestAnimationFrame = real; took.sort((a, b) => a - b); done([took[120], took[228], took.at(-1)]); } } }); })""")
print("     script time of a frame with 90 rows: middle %.2f ms, 95 of 100 below %.2f ms, longest %.2f ms" % tuple(took))
timed("a frame with 90 rows takes little time", took[0] < 2 and took[1] < 8, took)
check("no more traces are asked for than may be", len(sent(server, lambda m: "spots" in m)[-1]["spots"]) <= 32)
page.press("#vw")
time.sleep(0.4)
check("behind the waterfall nothing of it is left", page.count("#talk .r") == 0 and sent(server, lambda m: "spots" in m)[-1]["spots"] == [], page.count("#talk .r"))
page.clean("many")
finish()
