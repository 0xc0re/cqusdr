"""Conversations: a lane for each voice and each Morse signal, the words in them where they were said, and what it costs."""
import standin
from browser import *

HUM = 3.86e6
VOICES = (3.62e6, 3.65e6, 3.7e6, 3.76e6, 3.82e6, 3.9e6)
KEYS = (3.56e6, 3.566e6)
voice = lambda f, name=None, snr=28: (f, -2700, -200, "lsb", None, name, snr)
keyed = lambda f: (f, -50, 50, "cw", None, None, 25)
standin.SIGNALS["80m"] = [*map(keyed, KEYS), voice(HUM, "Power supply"), *(voice(f, "Evening <b>net</b>" if f == 3.7e6 else None) for f in VOICES)]
standin.STEADY.add(HUM)
PLAIN = '{"theme":"plain","layouts":{"80m":[{"mode":"LSB","f":3700,"shade":false,"x":300,"y":300},{"mode":"LSB","f":3820,"shade":false,"x":700,"y":200}]}}'
MODULES = """Promise.all(['/talk.js', '/clock.js', '/receivers.js', '/view.js', '/lanes.js', '/said.js', '/state.js'].map((p) => import(document.querySelector('script[type=module]').src.replace('/main.js', p))))
    .then(([t, c, m, v, l, s, st]) => { Object.assign(window, { t, c, m, v, l, s, st }); })"""
LANES = "[...document.querySelectorAll('#talk .lane')]"
lane = lambda khz: f"{LANES}.find((e) => e.querySelector('.who b').textContent.startsWith('{khz / 1000:.4f}'))"
names = lambda page: page.js(f"{LANES}.map((e) => +e.querySelector('.who b').textContent)")
view = lambda page: page.js("['vw', 'vt', 'vg'].map((id) => document.getElementById(id).ariaPressed).join()")
views = lambda: sent(server, lambda m: "columns" in m)
kept = lambda page: page.js("(({ talk, world }) => [talk, world])(JSON.parse(localStorage.getItem('cqusdr')))")
overs = lambda page, khz: page.js(f"[...({lane(khz)})?.querySelectorAll('.over') ?? []].map((e) => e.textContent.trim())") or []


def opened(page, f):
    """The number of the receiver on a frequency, at the station."""
    return page.js(f"m.receivers.find((r) => r.f === {f})?.rid")


def say(page, khz, ago, words, draft=False, each=300, decoder="captions", pauses={}):
    """Words that were said so many seconds before now."""
    now = session(server).now() - ago * 1000
    at = lambda i: server.station.at(now + i * each)
    session(server).text("decoded", id=opened(page, khz), item={"decoder": decoder, "at": at(0), "freq_hz": khz * 1000, "snr_db": None, "topic": "public_speech", "payload":
                         {"type": "words", "draft": draft, "words": [{"at": at(i), "text": w, "sure": .9, "pause": pauses.get(i, 0)} for i, w in enumerate(words)]}})
    return now


def silently(self, id, spec, decoder, real=standin.Session.on_open):
    """Without the words that the station has ready for whoever opens a receiver: here each check has its own."""
    text = self.text
    self.text = lambda kind, **fields: None if kind == "decoded" else text(kind, **fields)
    real(self, id, spec, decoder)
    self.text = text


standin.Session.on_open = silently


def start(role="visitor", store=PLAIN, features=("captions", "world"), many=2, **more):
    fresh(role, features=features)
    page = Page(store=store, **more)
    until(lambda: page.count(".pan") == many)
    page.js("document.querySelector('#hello .go')?.click()")
    page.js(MODULES)
    return page


# ---------- back to a waterfall that shows another part of the band ----------
LINE = """(f) => { const r = m.receivers.find((r) => Math.abs(r.f - f) < .1), l = r?.probe.querySelector('.ln'), b = l?.getBoundingClientRect(), W = document.getElementById('scope').getBoundingClientRect();
    return !!l && l.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && b.height > 0 && b.x > W.left && b.right < W.right; }"""
for relief in (False, True):
    where = " in 3D" if relief else ""
    near = start(store=PLAIN.replace('"theme"', f'"relief":{str(relief).lower()},"theme"'))
    near.js("v.look(3800, 40)")
    near.press("#vt")
    check(f"the lanes to click are there{where}", bool(until(lambda: {3.62, 3.65, 3.7} <= set(names(near)))), names(near))
    near.js(f"{lane(3650)}.querySelector('.who').click()")
    until(lambda: opened(near, 3650))
    near.press("#vw")
    check(f"back at the waterfall there is the line of the conversation one clicked{where}", bool(until(lambda: near.js(f"({LINE})(3650) && !v.isGliding()"))) and near.js("v.view.w") == 40, near.js("[v.view.lo, v.view.w]"))
    near.shot(f"talk-back{'-3d' if relief else ''}")
    near.press("#vt")
    until(lambda: {3.62, 3.65, 3.7} <= set(names(near)))
    # Quickly one after the other: the last one counts. The one of 3700 has a receiver already.
    near.js(f"{lane(3620)}.querySelector('.who').click(); {lane(3700)}.querySelector('.who').click()")
    near.press("#vw")
    check(f"also of one that had a receiver before{where}", bool(until(lambda: near.js(f"({LINE})(3700)") and not near.js("v.isGliding()"))), near.js("[v.view.lo, v.view.w]"))
    near.js("v.look(3690, 40)")
    near.press("#vt")
    until(lambda: 3.7 in names(near))
    near.js(f"{lane(3700)}.querySelector('.who').click()")
    near.press("#vw")
    time.sleep(0.6)
    check(f"and a waterfall that shows it already stays where it is{where}", near.js("[v.view.lo, v.view.w]") == [3690, 40], near.js("[v.view.lo, v.view.w]"))
    near.clean(f"back at the waterfall{where}")

# ---------- the switch ----------
page = start()
time.sleep(0.6)
before = page.rest(lambda: page.js("m.receivers.map((r) => { const b = r.el.getBoundingClientRect(); return [b.x, b.y, b.width, b.height] })"))
until(views)
fall = views()[-1]
check("there are three views to choose from, and the waterfall is on", view(page) == "true,false,false", view(page))
check("while it is, Conversations has nothing on the page", page.count("#talk .lane, #talk canvas") == 0)
page.press("#vt")
check("Conversations opens", bool(until(lambda: len(names(page)) >= 7)) and view(page) == "false,true,false", [names(page), view(page)])
check("and is remembered", bool(until(lambda: kept(page) == [True, False])), kept(page))
check("the whole band is asked for, a column for each quarter of a kilohertz", views()[-1] == {"low_hz": 3.55e6, "high_hz": 3.95e6, "columns": 1600}, views()[-1])
check("the captions and their button are away, as the lanes have the words", page.js("document.getElementById('capt').hidden && !document.getElementById('cc').checkVisibility()"))
shelf = "m.receivers.map((r) => { const b = r.el.getBoundingClientRect(); return [b.x, b.y, b.width, b.height] })"
lines, dock = page.js(shelf), page.js("document.getElementById('dock').getBoundingClientRect().top")
check("receivers are titles in a row above the buttons, below the lanes", len({y for _, y, _, _ in lines}) == 1 and all(h < 40 and y + h <= dock for _, y, _, h in lines)
      and page.js("document.querySelector('#talk .lanes').getBoundingClientRect().bottom") <= lines[0][1], [lines, dock])
page.press(".pan .ex")
time.sleep(0.4)
tall = page.js(shelf)
check("one can be opened up there, and stands on the same line", tall[0][3] > 200 and abs(tall[0][1] + tall[0][3] - lines[0][1] - lines[0][3]) < 2 and tall[1][3] < 40, tall)
page.press(".pan .ex")
page.press("#vg")
check("World opens from there", bool(until(lambda: page.count(".world:not(.talk) #globe"))) and view(page) == "false,false,true" and until(lambda: kept(page) == [False, True]) is not None, [view(page), kept(page)])
page.press("#vt")
page.press("#vw")
time.sleep(0.4)
check("back at the waterfall the receivers stand where they stood", page.rest(lambda: page.js(shelf)) == before, [before, page.js(shelf)])
check("and the waterfall gets its own columns again", bool(until(lambda: views()[-1] == fall)), [fall, views()[-1]])
check("nothing of the lanes is left", page.count("#talk .lane, #talk canvas") == 0 and page.js("!document.querySelector('#talk').checkVisibility()"))
page.press("#vt")
until(lambda: kept(page) == [True, False])
page.go()
page.js(MODULES)
check("after a reload it is there again", bool(until(lambda: len(names(page)) >= 7)) and view(page) == "false,true,false", view(page))
page.clean("the switch")
old = Page(store=PLAIN.replace("{", '{"world":true,', 1))
check("who had World before still has it", bool(until(lambda: old.count(".world"))) and view(old) == "false,false,true", view(old))
old.clean("an older store")

# ---------- lanes ----------
page = start(store=PLAIN.replace("{", '{"talk":true,', 1), features=("captions",))
check("a station without World offers the other two", page.js("[...document.querySelectorAll('#views button')].map((b) => b.checkVisibility()).join()") == "true,true,false")
until(lambda: len(names(page)) == 8)
WHO = sorted(f / 1e6 for f in (*VOICES, *KEYS))
check("each voice and each Morse signal has a lane, going up the band", names(page) == WHO, names(page))
page.js(f"window.was = {LANES}")
seen = []
for _ in range(24):
    time.sleep(0.5)
    seen.append(names(page))
check("they stay as they are through 12 seconds with pauses", all(n == WHO for n in seen) and page.js(f"{LANES}.every((e, i) => e === was[i])"), [n for n in seen if n != WHO][:2])
check("hum has none", HUM / 1e6 not in names(page), names(page))
check("a lane says what it is, and names are never markup", page.js(f"{lane(3700)}.querySelector('.who').innerText").replace("\n", " ").startswith("3.7000 LSB A Evening <b>net</b>") and page.count("#talk .who b b") == 0, page.js(f"{lane(3700)}.querySelector('.who').innerText"))
states = set(page.js(f"{LANES}.map((e) => e.querySelector('.who').lastChild.textContent)"))
check("and whether somebody talks", all(s.split(",")[0] in ("Talking", "Sending") or s.startswith("Quiet for ") for s in states) and "Sending" in states, states)

# The bars against what the station sent: it speaks while this is true.
BARS = """(async () => { const { sampleRow } = await import('/history.js'); const e = %s, now = c.playhead(), edge = document.querySelector('#talk .line').getBoundingClientRect().x, out = [];
    const pace = (edge - e.querySelector('.track').getBoundingClientRect().x) / 27;
    for (let ago = 2; ago < 12; ago += .1) { const x = edge - ago * pace; let high = 0;
        for (const k of e.querySelectorAll('canvas')) { const b = k.getBoundingClientRect(); if (x < b.x || x >= b.right) continue;
            // Two pixels, as there is a gap of one between two bars.
            const d = k.getContext('2d').getImageData(Math.floor((x - b.x) / b.width * k.width), 0, 2, k.height).data; for (let y = 0; y < d.length; y += 4) high += d[y + 3] > 100; }
        out.push([now - ago * 1000, high]); }
    return out; })()""" % lane(3760)
time.sleep(4)
right = [(h > 5) == (math.sin(ms / 2250 + 3.76e6) >= -0.6) for ms, h in page.js(BARS)]
check("the bars show when somebody talked and when not", sum(right) / len(right) > 0.9, sum(right) / len(right))

# ---------- words ----------
WHERE = """(() => { const e = [...%s.querySelectorAll('.over')].find((o) => o.textContent.includes(%s)); if (!e) return null;
    const line = document.querySelector('#talk .line').getBoundingClientRect().x, first = document.querySelector('#talk .track').getBoundingClientRect().x;
    return { off: line - e.getBoundingClientRect().x, pace: (line - first) / 27, now: c.playhead() } })()"""
said_at = say(page, 3700, 10, "we have two reports from the south tonight".split())
where = until(lambda: page.js(WHERE % (lane(3700), "'two reports'")))
check("words stand where they were said", bool(where) and abs(where["off"] - (where["now"] - said_at) / 1000 * where["pace"]) < 8, [where, said_at])
time.sleep(1.5)
again = page.js(WHERE % (lane(3700), "'two reports'"))
check("and go along with the time", abs((again["off"] - where["off"]) - (again["now"] - where["now"]) / 1000 * where["pace"]) < 8, [where, again])
say(page, 3700, 6, "go ahead please thank you all".split(), pauses={0: 2.5, 3: 2.4})
check("a long pause begins a new over", bool(until(lambda: overs(page, 3700)[-2:] == ["go ahead please", "thank you all"])), overs(page, 3700))
say(page, 3700, 2, ["this", "is"], draft=True, pauses={0: 3})
until(lambda: overs(page, 3700)[-1:] == ["this is"])
draft = overs(page, 3700)[-1]
say(page, 3700, 2, ["this", "is", "final"], pauses={0: 3})
check("what is understood so far is replaced by the final words", bool(until(lambda: overs(page, 3700)[-1] == "this is final")) and draft == "this is" and page.count("#talk .over em") == 0, [draft, overs(page, 3700)])
page.js(f"m.add({{ mode: 'CW', f: 3560, shade: false }})")
until(lambda: opened(page, 3560))
until(lambda: "DE" in " ".join(overs(page, 3560)), 9)
check("Morse that a receiver reads stands in its lane, as text", "TEST" in " ".join(overs(page, 3560)) and page.count("#talk img") == 0, overs(page, 3560))
page.shot("talk")

# ---------- hostile words ----------
EVIL = "<img src=x onerror=alert(1)>"
say(page, 3700, 1, [EVIL, "x" * 5000, "‮", *["many"] * 3000], each=0, pauses={0: 5})
until(lambda: any(EVIL in o for o in overs(page, 3700)))
time.sleep(0.4)
size = page.js(f"[document.querySelectorAll('#talk img').length, document.getElementById('talk').textContent.length, {lane(3700)}.getBoundingClientRect().height, document.scrollingElement.scrollWidth - innerWidth]")
check("words are never markup, however many there are, and a lane stays as high as it is", size[0] == 0 and size[1] < 9000 and size[2] < 120 and size[3] <= 0, size)
page.clean("lanes and words")

# ---------- hearing it again ----------
page = start(store=PLAIN.replace("{", '{"talk":true,', 1), role="owner")
until(lambda: opened(page, 3700) and len(names(page)) >= 8)
time.sleep(1)
said_at = say(page, 3700, 12, "the first over is here".split(), pauses={0: 3})
say(page, 3700, 6, "and this one came later".split(), pauses={0: 3})
until(lambda: "and this one came later" in overs(page, 3700))
page.js(f"[...{lane(3700)}.querySelectorAll('.over')].find((e) => e.textContent.includes('first over')).click()")
until(lambda: session(server).back)
check("a click on words goes back to their start", 11 < session(server).back / 1000 < 14.5, session(server).back)
check("what comes later isn't there yet", bool(until(lambda: overs(page, 3700) and not any("later" in o for o in overs(page, 3700)), 3)), overs(page, 3700))
check("the axis says that this isn't now", bool(until(lambda: page.text("#talk .axis .now") == "You hear")) and "before" in page.text("#talk .axis"), page.text("#talk .axis"))
session(server).text("decoded", id=opened(page, 3700), item={"decoder": "captions", "at": server.station.at(said_at), "freq_hz": 3.7e6, "snr_db": None, "topic": "public_speech", "payload":
                     {"type": "words", "words": [{"at": server.station.at(said_at + i * 300 + 40), "text": w, "sure": .9} for i, w in enumerate("the first over his ear".split())]}})
check("heard again it isn't written twice", bool(until(lambda: any("the first over is here" in o for o in overs(page, 3700)), 8)) and "his ear" not in " ".join(overs(page, 3700)), overs(page, 3700))
time.sleep(2)
page.shot("talk-behind")
page.press("#live")
check("Live leads back to now", bool(until(lambda: page.text("#talk .axis .now") == "Now")) and session(server).back == 0, session(server).back)
check("and the lanes were the same all along", names(page) == WHO, names(page))
page.js(f"{lane(3650)}.querySelector('.who').click()")
rid = until(lambda: opened(page, 3650))
check("one click listens to another lane, with a receiver as anywhere", bool(rid) and session(server).receivers[rid]["decoder"] == "captions" and bool(until(lambda: page.js(f"{lane(3650)}.classList.contains('on')"))), session(server).receivers.get(rid))

# ---------- keys ----------
page.js(f"{lane(3700)}.querySelector('.who').focus()")
page.key("ArrowDown")
down = page.js("document.activeElement.querySelector('b')?.textContent")
page.key("ArrowUp")
page.key("ArrowRight")
on = page.js("[document.activeElement.className, document.activeElement.ariaLabel]")
check("the arrow keys go from lane to lane and along the words", down == "3.7600" and on[0].startswith("over") and on[1].startswith("Hear again from "), [down, on])
wide = page.js("t && document.querySelector('#talk .over').getBoundingClientRect().height && document.querySelector('#talk .axis').textContent")
page.key("-")
check("minus shows more time", bool(until(lambda: "40 s ago" in page.text("#talk .axis"))), [wide, page.text("#talk .axis")])
page.key("+")
check("and plus less", bool(until(lambda: "40 s ago" not in page.text("#talk .axis"))), page.text("#talk .axis"))
x, y = page.middle("#talk .axis")
page.call("Input.dispatchMouseEvent", type="mouseWheel", x=x, y=y, deltaX=0, deltaY=600)
check("so does the wheel on the time", bool(until(lambda: "40 s ago" in page.text("#talk .axis"))), page.text("#talk .axis"))
page.clean("hearing it again")

# ---------- under a hand, and quiet ones ----------
standin.SIGNALS["80m"].append(voice(3.68e6))
x, y = page.middle(f"#talk .lane:nth-child(4) .track")
for n in range(30):  # the finder names it at once, and it takes three seconds to be sure of it
    page.call("Input.dispatchMouseEvent", type="mouseMoved", x=x + n % 7, y=y)
    time.sleep(0.2)
check("under a moving hand no lane comes", names(page) == WHO, names(page))
check("but once it rests", bool(until(lambda: names(page) == sorted([*WHO, 3.68]), 9)), names(page))
gone = standin.SIGNALS["80m"].pop()
page.js("document.activeElement.blur()")
for _ in range(4):
    page.press("#tless")
check("one that isn't heard for as long as there is time on the screen gets small, and stays", bool(until(lambda: page.js(f"{lane(3680)}?.classList.contains('quiet') && {lane(3680)}.getBoundingClientRect().height < 40"), 16)) and page.js("document.getElementById('tless').disabled"), page.js(f"{lane(3680)}?.className"))
page.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}])
time.sleep(1.2)
steps = page.js("""new Promise((done) => { let n = 0; const o = new MutationObserver((l) => { n += l.length; }); o.observe(document.querySelector('#talk .loud .run'), { attributes: true, attributeFilter: ['style'] }); setTimeout(() => { o.disconnect(); done(n); }, 3100); })""")
check("with less motion the lanes move once a second", 2 <= steps <= 4, steps)
page.clean("under a hand")

# ---------- who may read ----------
page = start(store=PLAIN.replace("{", '{"talk":true,', 1), features=("captions", "chat"))
until(lambda: opened(page, 3820) and len(names(page)) == 8 and page.count("#talk canvas") >= 16)
none = f"{lane(3820)}?.querySelector('.none')"
check("a refusal says why in its lane, with the way in", bool(until(lambda: page.js(f"{none}?.textContent") == "This may be private.Sign in")), page.js(f"{none}?.textContent"))
session(server).text("features", features=["chat"])
check("without captions it is said once, and the bars go on", bool(until(lambda: "This station has no captions now" in page.text("#talk .foot"))) and page.js(f"!({none})") and page.count("#talk canvas") >= 8, page.text("#talk .foot"))
page.shot("talk-without-captions")
session(server).text("features", features=["chat", "captions"])
check("with them again the words come back", bool(until(lambda: page.text("#talk .foot") == "" and page.js(f"!!({none})"))), page.text("#talk .foot"))
page.js("m.receivers[0].acts.captions()")
off = f"{lane(3700)}.querySelector('.none')"
check("a receiver without captions says so and has a way to change it", bool(until(lambda: "Captions are off for receiver A." in (page.js(f"{off}?.textContent") or ""), 6)) or page.js(f"{lane(3700)}.querySelectorAll('.over').length") > 0, page.js(f"{off}?.textContent"))

# ---------- the line, another band, and nobody ----------
server.station.dead = True
check("when nothing comes from the radio no lane is called quiet, and none goes", bool(until(lambda: page.js(f"{LANES}.every((e) => e.querySelector('.who').lastChild.textContent.startsWith('No signal'))"), 9)) and names(page) == WHO, page.js(f"{LANES}.map((e) => e.querySelector('.who').lastChild.textContent)"))
server.station.dead = False
until(lambda: page.js(f"{LANES}.some((e) => /Talking|Sending/.test(e.textContent))"))
session(server).on_ask_band("40m")
check("another band has its own lanes and none of the old words", bool(until(lambda: names(page) == [7.02, 7.2], 9)) and page.count("#talk .over") == 0, names(page))
check("and all of it is asked for", views()[-1] == {"low_hz": 7e6, "high_hz": 7.3e6, "columns": 1200}, views()[-1])
page.clean("refusals and bands")
real, standin.SIGNALS["40m"] = standin.SIGNALS["40m"], []
page = start(store='{"theme":"plain","talk":true,"layouts":{"80m":[],"40m":[]}}', many=0)
session(server).on_ask_band("40m")
check("with nobody on the air it says so, and what to do", bool(until(lambda: page.text("#talk .nobody b") == "Nobody is talking on 40 m right now.", 9)) and page.js("document.querySelector('#talk .nobody').checkVisibility()"), page.text("#talk .nobody"))
page.shot("talk-nobody")
page.press("#talk .nobody button")
check("the way to the waterfall is there", view(page) == "true,false,false" and page.js("document.getElementById('scope').checkVisibility({ visibilityProperty: true })"), view(page))
page.clean("nobody")
standin.SIGNALS["40m"] = real

# ---------- what only the owner may read ----------
HELD = "s.saidNear('voice', 3700, 1).flatMap((o) => o.words.map((w) => w.text)).join(' ')"
SECRET = "private words"
shown = lambda page: page.js(f"document.getElementById('talk').textContent.replace(/\s+/g, ' ').includes('{SECRET}')")
for view_too in (True, False):
    where = "" if view_too else ", also behind the waterfall"
    page = start(features=("captions", "chat"))
    page.js("fetch('/api/sign-in', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ key: 'letmein' }) }).then((r) => r.status)")
    page.go()
    page.js(MODULES)

    def heard():
        until(lambda: page.js("st.isOwner()") and opened(page, 3700) in session(server).receivers)
        page.press("#vt")
        until(lambda: len(names(page)) == 8)
        say(page, 3700, 4, SECRET.split())
        there = until(lambda: SECRET in page.js(HELD) and shown(page))
        if not view_too:
            page.press("#vw")
        return bool(there) and SECRET in page.js(HELD)

    ready = heard()
    page.settings()
    page.nav("See it as a visitor")
    check(f"private words go when the owner looks as a visitor does{where}", ready and bool(until(lambda: page.js("st.store.visitorView"))) and page.js(HELD) == "" and not shown(page), [ready, page.js("st.store.visitorView"), page.js(HELD), shown(page)])
    page.js("(() => { st.store.visitorView = false; st.save(); })()")
    time.sleep(0.6)
    page.go()
    page.js(MODULES)
    ready = heard()
    page.settings()
    page.nav("Sign out")
    gone = until(lambda: page.js("st.station.role") == "visitor")
    check(f"and when the owner signs out{where}", ready and bool(gone) and page.js(HELD) == "" and not shown(page), [ready, gone, page.js(HELD), shown(page)])
    page.clean(f"private words{where}")

# ---------- a phone ----------
page = start(width=390, height=844)
page.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=2, mobile=True)
page.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
until(lambda: page.js("document.querySelector('#views summary').checkVisibility()"))
check("on a phone one button says which view it is", page.text("#views summary") == "Waterfall" and not page.js("document.getElementById('views').open"), page.text("#views summary"))
page.press("#views summary")
time.sleep(0.2)
page.shot("talk-phone-choice")
page.press("#vt")
check("and opens the choice", bool(until(lambda: page.text("#views summary") == "Conversations" and len(names(page)) >= 8)) and not page.js("document.getElementById('views').open"), page.text("#views summary"))
time.sleep(1)
say(page, 3700, 5, "wind is east at fifteen and all is well on board".split(), pauses={0: 3})
latest = f"{lane(3700)}.querySelector('.latest')"
check("the latest words stand below the bars", bool(until(lambda: "all is well" in (page.js(f"{latest}.textContent") or ""))) and page.js(f"{latest}.getBoundingClientRect().top >= {lane(3700)}.querySelector('.track').getBoundingClientRect().bottom"), page.js(f"{latest}.textContent"))
time.sleep(6)
page.shot("talk-phone")
over = page.js("[document.scrollingElement.scrollWidth - innerWidth, document.querySelector('.bar').scrollWidth - innerWidth, ...[...document.querySelectorAll('.bar summary, .bar > .end > button, #talk .who, #talk .latest:not([hidden])')].map((b) => Math.round(b.getBoundingClientRect().height))]")
check("nothing is wider than the screen, and all is large enough for a finger", over[0] <= 0 and over[1] <= 0 and min(over[2:]) >= 28 and page.js("[...document.querySelectorAll('.bar summary, #talk .who')].every((b) => b.getBoundingClientRect().height >= 44)"), over)
page.js(f"{latest}.click()")
check("a tap on them goes back there", bool(until(lambda: session(server).back > 4000)), session(server).back)
page.clean("a phone")

# ---------- many, and what it costs ----------
standin.SIGNALS["80m"] = [*map(keyed, (3.553e6, 3.558e6, 3.563e6)), *(voice(3.6e6 + 20e3 * i, snr=20 + i % 5 * 3) for i in range(14))]
page = start(store=PLAIN.replace("{", '{"talk":true,', 1))
until(lambda: "4 more" in (page.text("#talk .foot") or ""), 12)
check("with too many the most active have lanes, and it says how many more there are", len(names(page)) == 12 and "4 more are on the air. These are the 12 most active." == page.text("#talk .foot"), [names(page), page.text("#talk .foot")])
check("those with a receiver are among them", {3.7, 3.82} <= set(names(page)), names(page))
time.sleep(4)
for n in range(8):
    say(page, 3700, 24 - n * 3, f"words of the over number {n} which goes on for a while".split(), each=180, pauses={0: 2.2})
    say(page, 3820, 24 - n * 3, f"and the answer to number {n} from the other side".split(), each=180, pauses={0: 2.2})
time.sleep(1)
took = page.js("""new Promise((done) => { const took = [], real = window.requestAnimationFrame; let left = 240;
    window.requestAnimationFrame = (fn) => real.call(window, (now) => { const from = performance.now(); fn(now); if (String(fn).includes('drawTalk')) { took.push(performance.now() - from); if (!--left) { window.requestAnimationFrame = real; took.sort((a, b) => a - b); done([took[120], took[228], took.at(-1)]); } } }); })""")
print("     script time of a frame with 12 lanes: middle %.2f ms, 95 of 100 below %.2f ms, longest %.2f ms" % tuple(took))
timed("a frame with 12 lanes takes little time", took[0] < 2 and took[1] < 8, took)
page.shot("talk-many")
page.press("#vw")
changed = page.js("""new Promise((done) => { let n = 0; const o = new MutationObserver((l) => { n += l.length; }); o.observe(document.getElementById('talk'), { subtree: true, childList: true, attributes: true, characterData: true });
    setTimeout(() => { o.disconnect(); done(n); }, 1500); })""")
check("behind another view nothing of it is drawn", changed == 0, changed)
page.clean("many")
page.js("0")
finish()
