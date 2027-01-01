"""The second half of check.py: captions, search, the world, recording, bookmarks, scanning, chat and the demo."""
import standin
from browser import *

plain = '{"theme":"plain"}'

# ---------- how the captions divide what is said ----------
fresh("visitor")
server.station.features = ["captions"]
talk = Page(store='{"theme":"plain","captionLines":true,"layouts":{"80m":[{"shade":true,"mode":"LSB","f":3710},{"shade":true,"mode":"LSB","f":3650}]}}')
until(lambda: talk.count(".turn") == 2 and len(session(server).receivers) == 2)
talk.js("document.querySelector('#hello .go')?.click()")
one, two = sorted(session(server).receivers)
start = session(server).now() - 200_000
# Each entry as it is seen: its time, the name above it or None, its lines, and whether a gap is before it. Without the two that the station always begins with.
SEEN = """[...document.querySelectorAll('.turn')].slice(2).map((t) => { const at = (q) => { const e = t.querySelector(q); return e?.checkVisibility() ? e.textContent : null };
    return [at('.when'), at('.hd b'), [...t.querySelectorAll('.over p')].map((p) => p.innerText.trim()), t.classList.contains('later')] })"""
seen = lambda: talk.js(SEEN)
lines = lambda: [entry[2] for entry in seen()]
places = lambda: talk.js("[...document.querySelectorAll('.turn')].slice(2).flatMap((t) => [...t.querySelectorAll('.when,.over p')]).map((e) => { const b = e.getBoundingClientRect(); return [b.x, b.y, b.width, b.height].map(Math.round) })")


def said(text, at_s, draft=False, who=None, sure=0.9, **more):
    """`text` with pauses in it, as in "one two [0.8] three". A word takes a third of a second. Returns when it ended."""
    words, pause = [], None
    for word in text.split():
        if word[0] == "[":
            pause = json.loads(word[1:-1])
            at_s += pause if isinstance(pause, (int, float)) and 0 < pause < 100 else 0
            continue
        words.append({"at": server.station.at(start + at_s * 1000), "text": word, "sure": sure, **({} if pause is None else {"pause": pause}), **more})
        at_s, pause = at_s + 0.33, None
    s, id = session(server), who or one
    tell = s.text if all(type(w.get("pause", 0)) in (int, float) for w in words) else s.odd
    tell("decoded", id=id, item={"decoder": "captions", "at": words[0]["at"], "freq_hz": s.receivers[id]["spec"]["freq_hz"], "snr_db": None, "topic": "public_speech", "payload": {"type": "words", "draft": draft, "words": words}})
    return at_s


def anew():
    """Everything that was said before is taken away."""
    global one, two
    talk.go()
    until(lambda: talk.count(".turn") == 2 and len(session(server).receivers) == 2)
    talk.js("document.querySelector('#hello .go')?.click()")
    one, two = sorted(session(server).receivers)


end = said("The mast is up. [0.9] It took all day [0.3] and two friends. [2.5] How tall is it?", 0)
check("a middling pause begins a line and a long one an entry", bool(until(lambda: lines() == [["The mast is up.", "It took all day and two friends."], ["How tall is it?"]])), lines())
end = said("[0.8] And of what?", end)
end = said("[2.1] Twelve meters. [0.4] Aluminum.", end)
check("also between two pieces, and a short pause is enough after a sentence", bool(until(lambda: lines()[1:] == [["How tall is it?", "And of what?"], ["Twelve meters.", "Aluminum."]])), lines())
check("the frequency is named once, and each entry has its time", [e[1] is not None for e in seen()] == [True, False, False] and len({e[0] for e in seen()}) == 3 and all(len(e[0]) == 8 for e in seen()), seen())
check("the times stand below each other", len({p[0] for p in places() if p[2] < 90}) == 1, places())
names = talk.js("[...document.querySelectorAll('.turn .when')].slice(2).map((b) => [b.ariaLabel, b.textContent])")
check("the button of each says its time and what it does", all(label.startswith(clock_) and "go back and hear this" in label for label, clock_ in names), names)
said("[60] Is anybody there?", end)
check("a long silence leaves a gap", bool(until(lambda: [e[3] for e in seen()] == [True, False, False, True])), seen())
talk.js("window.kept = null; navigator.clipboard.writeText = async (t) => { kept = t; }; document.getElementById('capcopy').click()")
copied = until(lambda: talk.js("kept"))
times = [e[0] for e in seen()]
check("copying gives the same as plain text", copied.split("\n\n", 2)[2] == "\n".join([seen()[0][1], f"{times[0]}  The mast is up.", "          It took all day and two friends.", f"{times[1]}  How tall is it?", "          And of what?",
      f"{times[2]}  Twelve meters.", "          Aluminum.", "", f"{times[3]}  Is anybody there?"]), copied)
talk.press(".turn:last-child .when")
until(lambda: sent(server, lambda m: "seconds_ago" in m))
back = [m for m in sent(server, lambda m: "seconds_ago" in m)]
check("a time goes back to that moment", len(back) == 1, back)
said("The mast is up again.", 0)
check("and what is heard there again is an entry of its own", bool(until(lambda: lines()[-1] == ["The mast is up again."])) and len(lines()) == 5, lines())

anew()
said("Nobody measured [0.0] any pause here. But it is a sentence.", 0)
said("And so is this.", 9)
said("Now somebody else.", 30)
check("without pauses it is as before: a new entry after 12 seconds", bool(until(lambda: lines() == [["Nobody measured any pause here. But it is a sentence. And so is this."], ["Now somebody else."]])), lines())
anew()
sentence = "The noise is a little lower on this antenna than on the old one. "
for i in range(12):
    said(sentence, i * 5)
every = until(lambda: " ".join(line for entry in lines() for line in entry).count("The noise") == 12 and lines())
check("long talk without pauses is divided where sentences end", every and all(line.startswith("The noise") and line.endswith("old one.") for entry in every for line in entry) and sum(len(" ".join(e)) for e in every) > 700 and all(len(" ".join(e)) < 640 for e in every), every)
anew()
said(" ".join("and so on" for _ in range(50)) + " [0.5] then " + " ".join("on it went" for _ in range(30)), 0)
check("and without sentences, at the longest pause", bool(until(lambda: len(lines()) == 2)) and lines()[1][0].startswith("then on it"), lines())

anew()
end = said("It was cold [0.9] today. We stayed inside. So [0.8] we built an antenna and then [0.9] we tried it. Then [2.5] it rained.", 0)
check("a middling pause a word or two beside the end of a sentence belongs to that end", bool(until(lambda: lines() == [["It was cold today.", "We stayed inside.", "So we built an antenna and then", "we tried it. Then"], ["it rained."]])), lines())
said("And [0.9] so it went on.", end)
check("also where a new piece begins", bool(until(lambda: lines()[1:] == [["it rained.", "And so it went on."]])), lines())
anew()
text = "I have a new antenna. [0.8] It is a loop [2.6] Good evening. [0.9] Where is it?"
said("I have a", 0, True)
until(lambda: lines() == [["I have a"]])
said(text, 0, True)
until(lambda: len(lines()) == 2)
drafted, stood = lines(), places()
talk.js("window.were = [...document.querySelectorAll('.turn .over p')]")
check("a draft is divided as well", drafted == [["I have a new antenna.", "It is a loop"], ["Good evening.", "Where is it?"]] and talk.count(".turn i") == 4, drafted)
said(text, 0)
check("when it becomes final nothing moves", bool(until(lambda: talk.count(".turn i") == 0)) and (lines(), places()) == (drafted, stood), places())
check("nor is anything made anew", talk.js("[...document.querySelectorAll('.turn .over p')].every((p, i) => p === were[i])"))
said("[1] In the garden. [2.5] I see", 10, True)
until(lambda: len(lines()) == 3)
said("[1] In the garden.", 10)
check("an entry that the final words don't have goes away", bool(until(lambda: lines() == [drafted[0], drafted[1] + ["In the garden."]])), lines())
said("[2.2] This one is", 14, True)
until(lambda: len(lines()) == 3)
talk.js("(() => { const now = performance.now.bind(performance); performance.now = () => now() + 13000 })()")
check("and so does a draft that nothing follows", bool(until(lambda: len(lines()) == 2)), lines())

anew()
for n, bad in enumerate(('"5"', "-7", "null", "[3]", "true", "{}")):
    said(f"[{bad}] word{n}", n)
check("a pause that is no number of seconds counts as none", bool(until(lambda: lines() == [[" ".join(f"word{n}" for n in range(6))]])), lines())
said("[1e300] after", 8)
check("and an endless one only begins an entry", bool(until(lambda: lines()[1:] == [["after"]])), lines())
s = session(server)
for bad in (None, {}, 7, [None, 3, {"text": 5}, {"text": "odd"}, {"text": "at", "at": {"epoch": 1e9, "sample": "x"}, "sure": "no"}, {"text": "x" * 5000, "at": server.station.at(start + 9000)}]):
    s.odd("decoded", id=one, item={"decoder": "captions", "at": server.station.at(start + 9000), "freq_hz": 3.71e6, "snr_db": None, "topic": "public_speech", "payload": {"type": "words", "draft": True, "words": bad}})
check("nor do odd words do harm", bool(until(lambda: lines()[-1][0].startswith("after odd at xxx"))) and len(lines()[-1][0]) < 300, lines()[-1])
talk.errors.clear()  # words.js reads these before the captions do

anew()
said("Here is one station", 0, True)
said("And another.", 1, True, two)
until(lambda: len(lines()) == 2)
said("Here is one station. [0.9] It goes on.", 0)
said("And another. [2.4] With an answer.", 1, False, two)
check("two receivers at once each go on with their own", bool(until(lambda: lines() == [["Here is one station.", "It goes on."], ["And another."], ["With an answer."]])) and [e[1] is not None for e in seen()] == [True, True, False], seen())
said("[0.8] The first again.", 5)
said("[2.2] And a new one.", 8)
check("and are named where they change", bool(until(lambda: len(lines()) == 4)) and lines()[0][-1] == "The first again." and [e[1] is not None for e in seen()] == [True, True, False, True], seen())
talk.press("#capless")
said("[2.3] " + "This is said without end so that it has no room in the line at all " * 6 + "[0.8] and these are the newest words", 12)
SHOWN_END = "(() => { const r = document.createRange(), p = document.querySelector('.turn:last-child .over p:last-child').getBoundingClientRect(), c = document.getElementById('capt').getBoundingClientRect(); return [p.right <= c.right && p.right > c.right - 30, p.left > c.left, p.height, c.height < 44, document.querySelector('.turn:last-child .who').checkVisibility()] })()"
check("one line shows the newest words, and whose they are", bool(until(lambda: talk.js(SHOWN_END) == [True, True, 24, True, True])), talk.js(SHOWN_END))
check("and its words are not cut off above or below", talk.js("(() => { const a = document.querySelector('#capt .turns').getBoundingClientRect(), b = document.querySelector('#capt .turn:last-child .over p:last-child').getBoundingClientRect(); return b.top >= a.top - 1 && b.bottom <= a.bottom + 1 })()"))
talk.shot("captions-line-long")
talk.press("#capline")
talk.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=1, mobile=True)
talk.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
time.sleep(0.4)
touch = talk.js("(() => { const c = document.getElementById('capt').getBoundingClientRect(), all = [...document.querySelectorAll('.when')].map((b) => b.getBoundingClientRect()); return [c.left >= 0 && c.right <= innerWidth, all.every((b) => b.height >= 44 && b.width >= 44), all.every((b, i) => !i || b.top >= all[i - 1].bottom - 1)] })()")
check("on a phone the times can be touched", touch == [True, True, True], touch)
talk.shot("captions-phone")
grouped = talk.js("""import('/overs.js').then(({ grouper, linesOf, NEW_LINE, NEW_OVER }) => {
    const g = grouper((at) => at), word = (text, at, pause) => ({ text, at, sure: .9, pause }), item = (draft, ...words) => ({ at: words[0].at, freq_hz: 3.7e6, payload: { type: 'words', words, draft } });
    const draft = g.take(item(true, word('One.', 1000), word('Two.', 2500, NEW_LINE), word('Three.', 5000, NEW_OVER)));
    const final = g.take(item(false, word('One.', 1000), word('Two.', 2500, NEW_LINE)));
    const [over] = final.changed;
    return [draft.made.length, draft.made[0] === over, final.gone[0] === draft.made[1], over.ms, over.last, over.f, linesOf(over.words).map((l) => l.map((w) => w.text)), over.draft];
})""")
check("whatever else shows talk can group it the same way", grouped == [2, True, True, 1000, 2500, 3700, [["One."], ["Two."]], None], grouped)
talk.clean("the captions")

# What only the owner may read is not there for whoever comes after them.
fresh("visitor")
server.station.features = ["captions"]
home = Page(store='{"theme":"plain","captionLines":true,"layouts":{"80m":[{"shade":true,"mode":"LSB","f":3700}]}}',
            before="window.drawn = []; const real = CanvasRenderingContext2D.prototype.fillText; CanvasRenderingContext2D.prototype.fillText = function (t, ...more) { drawn.push(t); if (drawn.length > 5000) drawn.splice(0, 2500); return real.call(this, t, ...more); };")
home.js("window.kept = null; navigator.clipboard.writeText = async (t) => { kept = t; }")
role = lambda: home.js("import('/state.js').then((s) => `${s.station.role} ${s.isOwner()}`)")


def enter():
    home.settings()
    home.nav("Sign in")
    home.js("document.querySelector('#own [type=password]').value = 'letmein'; document.querySelector('#own form button').click()")
    return until(lambda: role() == "owner true")


def joined(but=None):
    """The connection that is there now, once it has receivers."""
    return next((s for s in reversed(server.station.sessions) if s is not but and s.receivers), None)


def confide(secret):
    """Somebody says it, and a draft follows. Whether the page shows both. Said again if other words lie over it on the waterfall."""
    s = until(joined)
    for patience in range(8):
        for text, draft in ((secret, False), (secret + "draft", True)):
            at = server.station.at(s.now() - 1500)
            s.text("decoded", id=min(s.receivers), item={"decoder": "captions", "at": at, "freq_hz": 3.7e6, "snr_db": None, "topic": "private_speech",
                   "payload": {"type": "words", "draft": draft, "words": [{"at": at, "text": text, "sure": 0.9, "pause": 3}]}})
        if until(lambda: secret + "draft" in home.js("document.body.textContent"), 2) and falls(secret):
            return True
        time.sleep(0.7)
    return False


def falls(secret):
    """Whether it is drawn on the waterfall now."""
    home.js("drawn.length = 0")
    time.sleep(0.3)
    return home.js(f"drawn.some((t) => t.includes({secret!r}))")


def copied_now():
    home.js("kept = ''; document.getElementById('capcopy').click()")
    time.sleep(0.1)
    return home.js("kept")


enter()
check("the owner reads what is private", confide("sekret1") and "sekret1" in copied_now())
before = joined()
before.sock.shutdown(2)
until(lambda: joined(before))
time.sleep(0.5)
check("and still does after the line was cut", role() == "owner true" and "sekret1" in home.js("document.body.textContent") and "sekret1" in copied_now(), role())
home.settings()
home.nav("See it as a visitor")
until(lambda: role() == "owner false")
check("looking as a visitor does, it is gone", "sekret1" not in home.js("document.documentElement.outerHTML") + copied_now() and not falls("sekret1"))
home.js("document.querySelector('#hello .go')?.click()")
home.settings()
home.nav("Back to the owner view")
until(lambda: role() == "owner true")
check("nor does it come back", "sekret1" not in home.js("document.documentElement.outerHTML") + copied_now())
check("what is said from then on is there", confide("sekret2"))
home.settings()
home.nav("Sign out")
until(lambda: role() == "visitor false")
check("signed out, nothing private is left", "sekret" not in home.js("document.documentElement.outerHTML") + copied_now() and not falls("sekret"))
home.clean("private captions")

# ---------- captions, search and world ----------
fresh("visitor")
server.station.features = ["search", "world", "captions", "digital", "without:tetra"]
# With a layout of its own, so that the page doesn't open something by itself first.
full = Page(store='{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3700},{"shade":false,"mode":"LSB","f":3900}]}}')
full.js("document.querySelector('#hello .go').click()")
until(lambda: full.count(".pan") == 2)
turns = lambda: full.text("#capt .turns") or ""
check("captions show by themselves with a voice open, as text", bool(until(lambda: "good <i>evening</i>" in turns())) and not full.js("document.getElementById('capt').hidden") and full.count(".turn i") == 0, turns())
check("unsure words are marked", full.count(".turn u") == 1, full.count(".turn u"))
check("a private frequency says why it has none", bool(until(lambda: "private" in (full.text(".turn.note") or ""))), full.text(".turn.note"))
frame = session(server)
def words(said, draft, later=0):
    at = server.station.at(frame.now() + later)
    frame.text("decoded", id=min(frame.receivers), item={"decoder": "captions", "at": at, "freq_hz": 3.7e6, "snr_db": None, "topic": "public_speech",
               "payload": {"type": "words", "draft": draft, "words": [{"at": at, "text": said, "sure": 0.9}]}})
words("still talking", True)
check("with the words of a sentence that is still going on", bool(until(lambda: full.text(".turn i") == "still talking")), full.text(".turn i"))
words("still talking now", False)
check("which its final words replace, in the same turn", bool(until(lambda: "still talking now" in turns())) and full.count(".turn i") == 0 and full.count(".turn:not(.note)") == 1, turns())
check("each turn says who speaks", "net" in (full.text(".turn .hd b") or "") and full.count(".turn .hd b b") == 0, full.text(".turn .hd b"))
words("a new speaker", False, 20_000)
check("after a pause someone starts a new turn", bool(until(lambda: full.count(".turn:not(.note)") == 2)), full.count(".turn"))
line = full.js("(() => { const c = document.getElementById('capt'), b = c.getBoundingClientRect(), last = c.querySelector('.turn:last-child').getBoundingClientRect(); return [c.classList.contains('line'), b.height < 44, last.height, b.bottom <= document.getElementById('dock').getBoundingClientRect().top, [...document.querySelectorAll('.pan')].every((p) => p.getBoundingClientRect().bottom <= b.top + 1), [...c.querySelectorAll('.turn')].filter((t) => t.checkVisibility()).length] })()")
check("they are one line above the actions, which no window lies under", line == [True, True, 24, True, True, 1], line)
full.shot("captions-line")
full.press("#capline")
time.sleep(0.3)
bottom = full.js("(() => { const strip = document.getElementById('capt').getBoundingClientRect(), dock = document.getElementById('dock').getBoundingClientRect(); return [dock.bottom, strip.top, strip.bottom, document.getElementById('time').getBoundingClientRect().top] })()")
check("pressed, all of them have a place of their own", bottom[0] <= bottom[1] and abs(bottom[2] - bottom[3]) < 1, bottom)
tall = full.js("document.getElementById('capt').clientHeight")
x, y = full.middle("#capgrip")
full.drag(x, y, x, y - 60)
check("which can be made taller", abs(full.js("document.getElementById('capt').clientHeight") - tall - 60) < 6, full.js("document.getElementById('capt').clientHeight"))
full.shot("captions")
full.press("#capless")
check("or one line again", full.js("document.getElementById('capt').classList.contains('line')"))
full.press("#capline")
full.press("#capx")
check("and closed, which is remembered", full.js("document.getElementById('capt').hidden") and until(lambda: full.js("JSON.parse(localStorage.getItem('cqusdr')).captions === false")))
check("the button for captions is the last in the bar, and says that they are off", full.js("document.querySelector('#dock').lastElementChild.id") == "cc" and full.js("document.getElementById('cc').ariaPressed") == "false")
full.press("#cc")
check("and opened again with what was said", not full.js("document.getElementById('capt').hidden") and "still talking now" in turns())
full.js("import('/receivers.js').then((m) => { window.dv = m.add({ shade: false, mode: 'DMR', f: 3710 }); })")
dv = until(lambda: full.js("window.dv?.rid"))
spec = until(lambda: session(server).receivers.get(dv))["spec"]
check("kinds of it whose program isn't here are not offered", full.js("import('/modes.js').then((m) => [m.missing('DMR') ?? null, m.missing('TETRA'), m.available().includes('DMR'), m.available().includes('TETRA')])") == [None, "its program is not installed", True, False])
check("digital voice is asked for in its own mode", spec["mode"] == "dmr" and spec["low_hz"] == -6250 and full.js("dv.q('.cl4').hidden && !dv.reads"), spec)
session(server).text("decoded", id=dv, item={"decoder": "voice", "at": server.station.at(session(server).now()), "freq_hz": 3.71e6, "snr_db": None, "topic": "ham_contact",
                     "payload": {"type": "message", "text": "K1ABC <b>to</b> 91", "from": "K1ABC", "to": "91", "position": None}})
check("and shows who talks", bool(until(lambda: full.js("dv.q('.st').textContent") == "K1ABC <b>to</b> 91")), full.js("dv.q('.st').textContent"))
full.press("#memb")
full.js("(() => { const b = document.querySelector('#mem input'); b.value = 'k1abc'; b.dispatchEvent(new Event('input')) })()")
check("search finds a call sign", bool(until(lambda: full.count("#mem .hits button") == 1)) and full.count("#mem .hits b") == 0, full.text("#mem .hits"))
full.press("#mem .hits button")
check("and a click goes back to it", bool(until(lambda: "min ago" in (full.text("#when") or "") or "s ago" in (full.text("#when") or ""), 3)), full.text("#when"))
full.js("(() => { const b = document.querySelector('#mem input'); b.value = 'nobody'; b.dispatchEvent(new Event('input')) })()")
check("or says that nobody said it", bool(until(lambda: "Nobody" in (full.text("#mem .hits") or ""))), full.text("#mem .hits"))
full.press("#vg")
check("the globe opens", bool(until(lambda: full.js("document.getElementById('world').clientHeight") > 300)))

# ---------- the map ----------
until(lambda: full.js("import('/map-data.js').then((m) => m.haveWorld() && m.station.grid)") == "FN42")
where = lambda page=full: page.js("import('/map-view.js').then(({ cam }) => [cam.lon, cam.lat, cam.R, cam.flat, cam.x])")  # it moves over, too, to be beside the windows
check("the globe turns to the station", bool(until(lambda: abs(where()[0] + 71) < 1 and abs(where()[1] - 42.5) < 1)), where())


def tell(decoder, name, lat, lon, words="", height=None, f=3.7e6, page_session=None):
    s = page_session or session(server)
    (s.odd if lat is None else s.text)("decoded", id=None, item={"decoder": decoder, "at": server.station.at(s.now()), "freq_hz": f, "snr_db": None, "topic": "aircraft",
                                     "payload": {"type": "message", "text": words or name, "from": name, "to": None, "position": {"lat": lat, "lon": lon, "radius_km": 0, "altitude_ft": height}}})


def spot(lat, lon, page=full):
    """Where a place is on the screen."""
    return page.js(f"import('/map-view.js').then((m) => {{ const p = m.project({lon}, {lat}), b = document.getElementById('world').getBoundingClientRect(); return [p.x + b.x, p.y + b.y] }})")


full.js("import('/receivers.js').then((m) => m.clearReceivers()); document.querySelectorAll('.pan .cl').forEach((b) => b.click())")
tell("adsb", "<b>EXA1</b>", 45.1, -75.9, "<b>EXA1</b>, 12000 ft", 12000)
time.sleep(0.3)
tell("adsb", "<b>EXA1</b>", 45.2, -75.8, "<b>EXA1</b>, 12500 ft", 12500)
time.sleep(1.2)
full.shot("globe")
full.click(*spot(45.2, -75.8))
about = lambda: full.text("#about") or ""
check("a click on an aircraft tells about it, as text", bool(until(lambda: "<b>EXA1</b>" in about())) and full.count("#about b b") == 0, about())
check("how high, which way and how far from here", "12,500 ft high, going northeast" in about() and "km northwest of this station" in about(), about())
check("but there is nothing to listen to", full.count("#about .go:not([hidden])") == 0)
time.sleep(1)
tell("ft8", "K1ABC", 43.5, -74.0, "CQ K1ABC FN33")
until(lambda: full.js("import('/map-items.js').then((m) => !!m.find('ft8', 'K1ABC'))"))
full.rest(where)  # until the globe has turned to what was clicked, a click goes past the next
there = spot(43.5, -74.0)
full.mouse("mouseMoved", *there)
until(lambda: full.js("document.getElementById('world').style.cursor") == "pointer")  # what is known can be clicked once it is drawn
full.click(*there)
check("a contact can be listened to", bool(until(lambda: "CQ K1ABC FN33" in about() and full.count("#about .go:not([hidden])") == 1)), about())
full.press("#about .go")
check("which opens a receiver there", bool(until(lambda: full.js("import('/receivers.js').then((m) => m.receivers.some((r) => r.f === 3700))"))))
full.js("import('/receivers.js').then((m) => m.clearReceivers())")
full.press("#about .cl")
check("and the card closes", full.js("document.getElementById('about').hidden"))
tell("rs41", "Nowhere", 1e9, 5)
tell("rs41", "", 10, 5)
tell("rs41", "Lost", None, 5)
tell("rs41", "Balloon", 20, -45)
time.sleep(1.5)

wheel = lambda turns, page=full, x=None, y=None: [(page.call("Input.dispatchMouseEvent", type="mouseWheel", x=x or 720, y=y or 500, deltaX=0, deltaY=t), time.sleep(0.03)) for t in turns]
full.rest(where)  # it turns to what was clicked
spots = [round(v) for v in spot(43.0, -72.0)]  # whole pixels, as a wheel tells them
place = "import('/map-view.js').then((m) => { const b = document.getElementById('world').getBoundingClientRect(), p = m.placeAt(%f - b.x, %f - b.y); return [p.lon, p.lat] })"
under = full.js(place % tuple(spots))
seen = []
for _ in range(14):
    wheel([-150], x=spots[0], y=spots[1])
    seen.append(full.rest(where)[3])  # one turn is most of the way, so look only when it is done
check("zooming in flattens the globe step by step", where()[3] == 1 and any(0 < s < 1 for s in seen) and seen == sorted(seen), seen)
now = full.js(place % tuple(spots))
check("around the place under the pointer", math.hypot(now[0] - under[0], now[1] - under[1]) < 0.05, [under, now])
full.shot("map")
pixels = "(() => { const c = document.getElementById('world'), d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data, seen = new Set(); for (let i = 0; i < d.length; i += 4 * 97) seen.add(d[i] >> 4 << 8 | d[i + 1] >> 4 << 4 | d[i + 2] >> 4); return seen.size })()"
check("and there is a map on it", full.js(pixels) > 20, full.js(pixels))
wheel([-300] * 8, x=spots[0], y=spots[1])
check("close to the station there is more to load, once", bool(until(lambda: server.station.map_asked == 1)), server.station.map_asked)
time.sleep(0.5)
check("and only from squares of the map", full.js("performance.getEntriesByType('resource').filter((e) => e.name.includes('secret')).length") == 0)
full.js("document.getElementById('world').focus()")
before = full.rest(where)
for key in ("ArrowRight", "ArrowUp"):
    full.key(key)
time.sleep(0.3)
after = where()
check("arrow keys move the map", after[0] > before[0] and after[1] > before[1] and after[3] == 1, [before, after])
full.key("-")
check("and minus zooms out", bool(until(lambda: where()[2] < after[2] * 0.7)), where())
full.key("0")
check("0 shows the whole globe again", bool(until(lambda: where()[3] == 0)), where())
full.key("Enter")
check("Enter tells about something near the middle", bool(until(lambda: not full.js("document.getElementById('about').hidden"))))
full.key("Escape")
full.press("#mapbar [aria-controls=layers]")
check("one can choose what is shown", full.count("#layers button") == 8, full.count("#layers button"))
full.shot("layers")
balloons = "[...document.querySelectorAll('#layers button')].find((b) => b.textContent.startsWith('Weather balloons'))"
full.js(f"{balloons}.click()")
time.sleep(1.5)
check("and that is remembered", full.js("JSON.parse(localStorage.getItem('cqusdr')).layers.balloons") is False)
full.click(*spot(20, -45))
time.sleep(0.2)
check("what is switched off can't be clicked", full.js("document.getElementById('about').hidden"), about())
full.js(f"{balloons}.click()")
time.sleep(0.7)
full.click(*spot(20, -45))
check("until it is back", "Balloon" in about(), about())
full.key("Escape")

# The card keeps its buttons while it counts the seconds.
tell("ft8", "K1ABC", 43.5, -74.0, "CQ K1ABC FN33")
full.js("import('/map-view.js').then((m) => { m.zoomTo(300); m.turnTo(-74, 43.5) })")
full.rest(where)
full.click(*spot(43.5, -74.0))
until(lambda: "K1ABC" in about())
full.js("window.go = document.querySelector('#about .go'); window.rebuilt = 0; new MutationObserver((all) => { rebuilt += all.some((m) => m.target.id === 'about') }).observe(document.getElementById('about'), { childList: true })")
words = about()
check("the card counts on without being built anew", bool(until(lambda: about() != words, 8)) and full.js("[rebuilt, go.isConnected, document.getElementById('about').ariaLive]") == [0, True, None], full.js("rebuilt"))
check("and is said once", full.js("document.getElementById('say').textContent").startswith("K1ABC. Amateur radio"), full.text("#say"))
full.key("Escape")

past = full.js("""(async () => {
  const map = await import('/map-items.js'), clock = await import('/clock.js'), c = document.createElement('canvas').getContext('2d'), at = clock.live();
  clock.goLive();
  map.forget();
  const tell = (name, ago, lat, decoder = 'adsb') => map.heard({ f: 3700, name, text: `${ago}`, decoder, at_ms: at - ago * 1000, position: { lat, lon: -71, radius_km: 0, altitude_ft: 9000 } });
  const seen = () => Object.fromEntries(map.drawItems(c, performance.now(), null).spots.map((s) => [s.item.name, [+s.item.lat.toFixed(2), s.item.text]]));
  for (let ago = 120; ago >= 0; ago -= 5) tell('SKY1', ago, 42 - ago / 100);
  tell('K1ABC', 50, 43, 'ft8'); tell('W9XYZ', 5, 44, 'ft8');
  const now = seen();
  clock.seek(60);
  const then = seen();
  const again = tell('SKY1', 61, 42 - 61 / 100), late = seen();
  clock.goLive();
  for (let n = 0; n < 4; n++) { tell('A1B2C3', 4 - n, 40); tell('D4E5F6', 4 - n, 40.01); }
  const neighbors = map.count('aircraft');
  tell('SKY2', 0, 40);
  for (const [name, lat] of [['Ship 001234567', 41], ['TEST SHIP 001234567', 41.01], ['TEST SHIP 007654321', 41.3]]) map.heard({ f: 3700, name, text: name, decoder: 'ais', at_ms: at, position: { lat, lon: -70, radius_km: 0, altitude_ft: null } });
  const ships = map.drawItems(c, performance.now(), null).spots.filter((s) => s.item.layer === 'ships').map((s) => s.item.name);
  return { now, then, again, late, neighbors, ships, named: map.count('aircraft') };
})()""")
check("going back in time shows where things were", past["now"]["SKY1"][0] == 42 and abs(past["then"]["SKY1"][0] - 41.42) < 0.08 and "W9XYZ" in past["now"] and "W9XYZ" not in past["then"], past)
check("and hearing it all again changes nothing", past["again"] is None and "SKY1" in past["late"], past)
check("two aircraft without a name stay two, until one says its name", past["neighbors"] == 3 and past["named"] == 3, past)
check("a ship that tells its name stays one ship, and two of one name stay two", past["ships"] == ["TEST SHIP", "TEST SHIP"], past["ships"])
pulled = full.js("""import('/map-view.js').then((m) => {
  m.zoomTo(1e5); m.hold({ lon: -71, lat: 42 }, m.cam.W / 2, m.cam.H / 2);
  const x = m.cam.x + 100, y = m.cam.y + 50, there = m.placeAt(x, y), far = () => { const p = m.project(there.lon, there.lat); return Math.hypot(p.x - x + 80, p.y - y - 30); };
  m.zoomBy(1.5, x, y); m.step(20); m.drag(-80, 30); const at = far();
  while (m.step(20)); return [at, far()];
})""")
check("a hand that moves the map while it still zooms isn't pulled back", max(pulled) < 1, pulled)
zoomed = full.js("""import('/map-view.js').then(async (m) => {
  const until = async () => { while (m.step(50)); };
  m.zoomTo(1e9); m.hold({ lon: 0, lat: 0 }, m.cam.W / 2, m.cam.H / 2); m.zoomTo(1e9);
  for (let n = 0; n < 4000 && m.cam.lat < 60; n++) m.drag(0, m.cam.M * .001);
  const M = m.cam.M; m.zoomBy(1.5); await until();
  return [M, m.cam.M, m.cam.lat];
})""")
check("zooming in never zooms out, however far north", zoomed[1] >= zoomed[0] * 0.99, zoomed)

# Hundreds of aircraft, and how long a picture of them takes.
fly = """(async () => {
  const { heard, drawItems } = await import('/map-items.js'), { drawWorld } = await import('/world.js'), { drag, hold, zoomTo, cam } = await import('/map-view.js'), { playhead } = await import('/clock.js');
  zoomTo(4000); hold({ lon: -71, lat: 42.5 }, cam.W / 2, cam.H / 2);
  const tell = (n) => { for (let i = 0; i < 500; i++) heard({ f: 3700, name: `SKY${i}`, text: 'x', decoder: 'adsb', at_ms: playhead(), position: { lat: 38 + (i % 25) * .4 + n * .02, lon: -80 + Math.floor(i / 25) * .9 + n * .02, radius_km: 0, altitude_ft: 9000 } }); };
  for (let n = 0; n < 20; n++) { tell(n); await new Promise((r) => setTimeout(r, 5)); }
  // One that was silent for five minutes is not kept.
  heard({ f: 3700, name: 'GONE', text: 'x', decoder: 'adsb', at_ms: playhead() - 300_000, position: { lat: 42, lon: -72, radius_km: 0, altitude_ft: 9000 } });
  const took = [], began = performance.now();
  for (let n = 0; n < 90; n++) {
    if (n % 30 === 0) tell(20 + n / 30);
    // As a hand does it: without a touch nothing has changed, and then nothing is drawn.
    document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', { key: n % 2 ? 'ArrowLeft' : 'ArrowRight' }));
    drag(3, 1);
    const from = performance.now();
    drawWorld(from + n);
    took.push(performance.now() - from);
    await new Promise(requestAnimationFrame);
  }
  const rate = 90_000 / (performance.now() - began), { spots } = drawItems(document.createElement('canvas').getContext('2d'), performance.now(), null);
  took.sort((a, b) => a - b);
  return { rate, gone: !spots.some((s) => s.item.name === 'GONE'), middle: took[45], most: took[85], seen: spots.length };
})()"""
took = full.js(fly)
print("     500 aircraft on a moving map:", took)
check("500 moving aircraft leave time for 60 pictures a second", took["middle"] < 12 and took["seen"] >= 500, took)
check("and one that has been silent goes away", took["gone"], took)
full.shot("busy-map")
full.clean("captions, search and world")

phone = Page(store='{"theme":"plain","world":true}', width=390, height=844)
phone.js("document.querySelector('#hello .go').click()")
until(lambda: phone.js("import('/map-data.js').then((m) => m.haveWorld() && m.station.grid)") == "FN42")
time.sleep(1.5)
phone.js("document.getElementById('world').scrollIntoView({ block: 'center' })")
time.sleep(0.2)
x, y = phone.middle("#world")
fingers = lambda kind, far: phone.call("Input.dispatchTouchEvent", type=kind, touchPoints=[] if far is None else [{"x": x - far, "y": y, "id": 0}, {"x": x + far, "y": y, "id": 1}])
start = where(phone)
for _ in range(3):
    fingers("touchStart", 20)
    for far in range(20, 160, 10):
        fingers("touchMove", far)
    fingers("touchEnd", None)
end = where(phone)
check("two fingers zoom on a phone", end[2] > start[2] * 20 and end[3] == 1 and abs(end[0] - start[0]) < 2, [start, end])
time.sleep(1)
phone.shot("phone-map")
phone.clean("the map on a phone")
# ---------- where others listen ----------
crowd = [{"freq_hz": 3_861_000, "mode": "lsb", "decoder": None, "count": 3}, {"freq_hz": 3_580_400, "mode": "cw", "decoder": "psk31", "count": 1}, {"freq_hz": 3_700_100, "mode": "lsb", "decoder": None, "count": 2}]
full.press("#vw")
full.js("import('/view.js').then((v) => v.showAll())")
full.js("import('/receivers.js').then((m) => { m.clearReceivers(); window.ours = m.add({ shade: false, mode: 'LSB', f: 3700 }) })")
frame.text("tuned", spots=crowd)
marks = lambda: full.js("[...document.querySelectorAll('#others button')].map((b) => b.title)")
check("one sees where others listen", bool(until(lambda: marks() == ["3 people listening here, 3.8610 LSB", "Someone listening here, 3.5804 PSK31"])), marks())
check("and on one's own tag, that they are there, too", full.js("ours.probe.querySelector('.hd').dataset.with") == "+2")
full.shot("others")
hit = full.js("(([x, y]) => { const e = document.elementFromPoint(x, y); return e.outerHTML.slice(0, 90) })(%s)" % json.dumps(full.middle("#others button")))
full.press("#others button")
check("a click joins them", bool(until(lambda: full.js("import('/receivers.js').then((m) => m.receivers.some((r) => r.f === 3861 && r.mode === 'LSB'))") and len(marks()) == 1)), (marks(), hit, full.text("#toast span"), full.js("import('/receivers.js').then((m) => m.receivers.map((r) => [r.f, r.mode]))")))
full.settings("look")
full.turn("Where others listen")
check("they can be hidden", marks() == [] and full.js("ours.probe.querySelector('.hd').dataset.with") is None)
full.turn("Where others listen")
full.leave()
full.clean("where others listen")

# ---------- activity ----------
fresh("owner")
log = Page(store=plain)
until(lambda: log.count(".pan") == 2)
def message(said, sender, hz=3_574_200, decoder="ft8", ago=0, id=None):
    session(server).text("decoded", id=id, item={"decoder": decoder, "at": server.station.at(session(server).now() - ago), "freq_hz": hz, "snr_db": -12.4, "topic": "ham_contact",
                         "payload": {"type": "message", "text": said, "from": sender, "to": None, "position": None}})
log.press("#actb")
check("activity names what is always decoded", bool(until(lambda: "Always decoding FT8" in (log.text(".afoot") or ""))) and log.count(".chips [data-on]") == 1, log.text(".afoot"))
message("CQ K1ABC FN42", "K1ABC", ago=4000)
message("K1ABC <b>W9XYZ</b> -07", "W9XYZ", hz=3_574_900)
message("=1+1 test", "=1+1", decoder="aprs", hz=3_600_000)
rows = lambda: log.js("[...document.querySelectorAll('#act .hr')].map((r) => r.textContent)") or []
check("messages are listed as they were sent", bool(until(lambda: any("CQ K1ABC FN42" in r and "calls" not in r and "−12 dB" in r for r in rows()))), rows())
check("as text", any("<b>W9XYZ</b>" in r and "-07" in r and "hears" not in r for r in rows()), rows())
check("letters from a receiver gather in one line", bool(until(lambda: any("PSK31" in r and r.count("TEST") > 1 for r in rows()), 14)), rows())
log.shot("activity")
pick = lambda label, value: log.js(f"(() => {{ const s = document.querySelector('#act [aria-label=\"{label}\"]'); s.value = '{value}'; s.onchange() }})()")
for ago in (90_000, 60_000, 30_000):
    message("CQ W1AW FN31", "W1AW", ago=ago)
check("the same said again is one row", bool(until(lambda: sum("W1AW" in r and "3 times" in r for r in rows()) == 1)) and sum("W1AW" in r for r in rows()) == 1, rows())
message("CQ N0CALL EM10", "N0CALL", ago=2 * 60_000)
message("CQ K9OLD EN50", "K9OLD", ago=4 * 60_000)  # the made-up radio has been on for five minutes
message("W1AW K1ABC RR73", "K1ABC")
check("messages stay for a quarter of an hour", bool(until(lambda: any("RR73" in r for r in rows()) and any("K9OLD" in r for r in rows()))) and log.js("document.querySelector('#act [aria-label=\"How long messages stay\"]').value") == "15", rows())
log.js("import('/state.js').then((m) => { m.store.rollOff = 3 })")
check("and roll off by themselves when they are older", bool(until(lambda: not any("K9OLD" in r for r in rows()), 9)) and any("N0CALL" in r for r in rows()), rows())
pick("How long messages stay", 5)
pick("What to show", "cq")
check("only those who call can be shown", bool(until(lambda: rows() and all("CQ" in r for r in rows() if "PSK31" not in r))) and not any("RR73" in r for r in rows()) and any("W1AW" in r for r in rows()), rows())
check("and the modes count what is shown", log.text(".chips [value=ft8] small") == str(sum("FT8" in r for r in rows())), (log.text(".chips [value=ft8] small"), rows()))
log.shot("activity-calling")
time.sleep(0.5)
check("both are remembered", [log.js(f"JSON.parse(localStorage.cqusdr).{k}") for k in ("rollOff", "sift")] == [5, "cq"])
pick("What to show", "strong")
check("nothing left says so", bool(until(lambda: "Nothing like that" in log.text("#act .log"))), log.text("#act .log"))
pick("What to show", "")
chip = lambda id: log.js(f"document.querySelector('.chips [value={id}]').click()")
chip("ft8"); chip("aprs")
check("several modes can be shown together", bool(until(lambda: any("FT8" in r for r in rows()) and any("+1 test" in r for r in rows()) and not any("PSK31" in r for r in rows()))), rows())
chip("aprs"); chip("ft8")
log.js("[...document.querySelectorAll('.chips button')].find((b) => b.value === 'ft8').click()")
check("one mode can be shown alone", bool(until(lambda: len(rows()) == 5 and all("FT8" in r for r in rows()))), rows())
log.js("[...document.querySelectorAll('#act .seg button')][1].click()")
people = lambda: log.js("[...document.querySelectorAll('#act .hs b')].map((b) => b.textContent)")
check("or one line for each station, the latest first, with those whose messages are gone", bool(until(lambda: people() == ["K1ABC", "W9XYZ", "W1AW", "N0CALL", "K9OLD"])), people())
log.js("window.files = []; URL.createObjectURL = (b) => { files.push(b); return 'about:blank#' }; HTMLAnchorElement.prototype.click = function () { files.push(this.download) }; 0")
log.press(".afoot button:last-child")
table = until(lambda: log.js("files[0].text()"))
check("the table can be saved, and never as a formula", "\"'=1+1 test\"" in table and "K1ABC FN42" in table and '"-12"' in table, table)
log.js("import('/receivers.js').then((m) => m.clearReceivers())")
log.press("#act .hs")
log.press("#act .about .go")
opened = until(lambda: log.js("document.querySelector('.pan:not(.side) select')?.value"))
check("a click tells about a station, and from there a receiver opens", bool(opened), opened)
log.clean("activity")

# ---------- recording, bookmarks, scanning and chat ----------
fresh("owner")
server.station.features = ["chat"]
desk = Page(store=plain)
until(lambda: desk.count(".pan") == 2)
desk.js("window.files = []; URL.createObjectURL = (b) => { files.push(b); return 'about:blank#' }; HTMLAnchorElement.prototype.click = function () { files.push(this.download) }; 0")
desk.js("import('/receivers.js').then((m) => { m.clearReceivers(); window.one = m.add({ shade: false, mode: 'LSB', f: 3820 }); one.q('.mo').click(); one.q('.rc').click(); window.taping = performance.now(); })")
time.sleep(2.2)
check("recording shows how long it has been going", "Stop 0:0" in (desk.text(".rc") or "") and desk.count(".pan.taping") == 1, desk.text(".rc"))
length = desk.js("(() => { one.q('.rc').click(); return (performance.now() - taping) / 1000 })()")
tape = until(lambda: desk.js("files.length == 2 && files[0].arrayBuffer().then((b) => { const v = new DataView(b), s = new Int16Array(b.slice(44)); return { size: b.byteLength, said: v.getUint32(40, true), rate: v.getUint32(24, true), loud: Math.max(...s.slice(4000, 8000)), name: files[1] } })"))
check("and gives a WAV file with the sound in it", bool(tape) and tape["size"] == tape["said"] + 44 and tape["rate"] == 12000 and 2 < length and -0.5 < tape["said"] / 24000 - length < 0.8 and tape["loud"] > 1000 and tape["name"].startswith("3.8200 LSB 20"), (length, tape))

desk.js("one.q('.kp').click()")
check("a bookmark is made from a receiver, ready to be named", bool(until(lambda: desk.js("document.activeElement.ariaLabel") == "Name" and desk.count("#marks .mk form") == 1)))
desk.js("(() => { const i = document.querySelector('#marks .mk input'); i.value = 'My friends'; i.blur(); })()")
names = desk.js("[...document.querySelectorAll('#marks .mk button:first-child span:nth-child(2)')].map((e) => e.textContent)")
check("it stands among the shared ones, as text", [n for n in names if "One" not in n] == ["<i>Net</i>", "My friends", "Far away"], names)
check("shortwave stations on now are listed, as text", bool(until(lambda: "Radio <b>One</b>" in (desk.text("#marks .hits") or ""))) and "On shortwave now" in desk.text("#marks .hits"), desk.text("#marks .hits"))
check("a bookmark with a signal on it is lit", bool(until(lambda: desk.count("#marks [data-on]") >= 1)))
desk.shot("bookmarks")
desk.js("document.getElementById('toast').style.display = 'none'")
desk.press("#marks .foot button")
check("the owner shares their own with everyone", bool(until(lambda: len(server.station.bookmarks) == 3)) and server.station.bookmarks[-1] == {"name": "My friends", "freq_hz": 3_820_000, "mode": "LSB"}, server.station.bookmarks)
before = list(server.station.bookmarks)
desk.js("[...document.querySelectorAll('#marks .foot button')].find((b) => b.textContent === 'Bring some in from a file').click()")
check("files are brought in on a page of the settings", bool(until(lambda: desk.text("#set h3") == "Bookmarks for everyone")))
bring = lambda content: desk.give("List of repeaters", content.encode(), "list.csv")
bring("Call,Frequency")
check("repeaters from a file are shown before they are added, as text", bool(until(lambda: desk.count("#set .offer") == 1)) and "K1ABC <b>1</b>" in desk.text("#set .offer") and "2 lines have no frequency" in desk.text("#set .offer") and server.station.bookmarks == before, desk.text("#set main"))
check("those close by at first", desk.count("#set .offer div:last-child p") == 2 and "Add these 2" in desk.text("#set .offer .go"), desk.text("#set .offer"))
desk.shot("repeaters")
desk.js("(() => { const s = document.querySelector('#set .offer select'); s.value = 25; s.dispatchEvent(new Event('change')) })()")
desk.press("#set .offer .go")
check("and the owner adds what is wanted, with how far it is", bool(until(lambda: server.station.bookmarks[-1] == {"name": "K1ABC <b>1</b>", "freq_hz": 146_020_000, "mode": "FM", "km": 20})) and len(server.station.bookmarks) == len(before) + 1, server.station.bookmarks)
check("which the list shows", bool(until(lambda: desk.count("#set .offer") == 0 and "FM, 20 km" in (desk.text("#marks .hits") or ""))), desk.text("#marks .hits"))
until(lambda: "Added 1" in desk.said())
desk.undo()
check("and Undo takes away again", bool(until(lambda: server.station.bookmarks == before)), server.station.bookmarks)
bring("nonsense")
check("a file that is something else changes nothing", bool(until(lambda: "no table" in (desk.text("#toast span") or ""))) and desk.count("#set .offer") == 0)
desk.leave()
until(lambda: desk.count("#marks .mk") >= len(before))
desk.js("[...document.querySelectorAll('#marks .mk')].at(-1).querySelector('button').click()")
check("one on another band moves the radio and opens there", bool(until(lambda: desk.js("import('/receivers.js').then((m) => m.receivers.some((r) => r.f === 7200))"))), desk.text("#toast"))
desk.press("#marks .cl")

desk.js("import('/bands.js').then(async (b) => { const { station } = await import('/state.js'); b.ask(station.bands[0]) })")
until(lambda: desk.js("import('/state.js').then((s) => s.station.band.lo < 3600)"))
time.sleep(1.5)
desk.js("import('/receivers.js').then((m) => { m.clearReceivers(); window.stops = []; window.seen = setInterval(() => { const f = m.selected?.f; if (f && stops.at(-1) !== f) stops.push(f) }, 50); })")
desk.press("#scan")
stops = until(lambda: len(desk.js("stops")) >= 2 and desk.js("stops"), 20)
check("scanning goes from voice to voice", bool(stops) and len(set(stops[:2])) == 2, desk.js("stops"))
desk.js("import('/receivers.js').then((m) => m.tune(m.selected, 3650))")
check("and stops when someone tunes", bool(until(lambda: desk.js("document.getElementById('scan').getAttribute('aria-pressed')") == "false", 3)))
desk.js("clearInterval(seen)")

alert = lambda words: session(server).text("decoded", id=None, item={"decoder": "alerts", "at": server.station.at(session(server).now()), "freq_hz": 3.7e6, "snr_db": None, "topic": "public_service",
                                             "payload": {"type": "message", "text": words, "from": None, "to": None, "position": None}})
alert("Weekly test, not an alert, 1 county")
alert("Tornado <b>warning</b>, 2 counties")
check("a storm warning stays on the screen, a test does not", bool(until(lambda: desk.text("#alert span") == "Tornado <b>warning</b>, 2 counties")) and not desk.js("document.getElementById('alert').hidden"), desk.text("#alert span"))
desk.press("#alert button")
check("until it was read", desk.js("document.getElementById('alert').hidden"))
desk.press("#chatb")
desk.js("(() => { const f = document.querySelector('#chat form'); f.querySelector('input:last-of-type').value = '<b>hi</b> all'; f.requestSubmit(); })()")
check("a line of chat arrives as text", bool(until(lambda: "<b>hi</b> all" in (desk.text("#chat .said") or ""))), desk.text("#chat .said"))
desk.shot("chat")
desk.js("""(() => { document.querySelector('#chat .said button').focus(); window.fresh = [];
    new MutationObserver((all) => { for (const { addedNodes } of all) for (const n of addedNodes) fresh.push(n.textContent); }).observe(document.querySelector('#chat .said'), { childList: true });
    const f = document.querySelector('#chat form'); f.querySelector('input:last-of-type').value = 'and good night'; f.requestSubmit(); })()""")
until(lambda: "good night" in (desk.text("#chat .said") or ""))
check("another line comes by itself, and leaves the keyboard where it was", desk.js("fresh.length") == 1 and desk.js("document.activeElement === document.querySelector('#chat .said button')"), desk.js("fresh"))
desk.js("document.querySelector('#chat .said button').click()")
check("the owner can take it away", bool(until(lambda: "<b>" not in (desk.text("#chat .said") or "<b>"))), desk.text("#chat .said"))
desk.js("import('/receivers.js').then((m) => { m.clearReceivers(); window.sstv = m.add({ shade: false, mode: 'SSTV', f: 3845 }); window.fax = m.add({ shade: false, mode: 'Weather fax', f: 3850 }); })")
one, two = desk.js("[sstv.rid, fax.rid]")
until(lambda: {one, two} <= set(session(server).receivers))
session(server).picture(one, 320, 90, lambda x, y: (255, 0, 0) if x < .5 else (0, 0, 255))
session(server).picture(two, 1200, 100, lambda x, y: (255,) * 3 if .25 < x < .3 else (0,) * 3)
pixel = "((c, x, y) => [...c.getContext('2d').getImageData(x, y, 1, 1).data].slice(0, 3))"
until(lambda: desk.js("fax.pic?.lines") == 100, 20)  # slow when the computer is busy
seen = desk.js(f"[{pixel}(sstv.q('.tx canvas'), 100, 80), {pixel}(sstv.q('.tx canvas'), 200, 5)]")
check("a picture appears line by line in its window", seen == [[255, 0, 0], [0, 0, 255]], seen)
desk.js("sstv.q('.tx canvas').click()")
check("and in full with the others", desk.count("#pics figure") == 2)
desk.js("(() => { const c = fax.pic.canvas; c.scrollIntoView(); const b = c.getBoundingClientRect(); c.dispatchEvent(new MouseEvent('click', { clientX: b.x + b.width * .25, clientY: b.y + 5, bubbles: true })); })()")
edge = desk.js(f"{pixel}(fax.pic.canvas, 20, 50)")
check("a chart's left edge can be put right with a click", edge == [255, 255, 255], edge)
desk.shot("pictures")
desk.js("files.length = 0; document.querySelector('#pics figure button').click()")
check("and saved", bool(until(lambda: desk.js("files.length == 2 && files[0].type == 'image/png' && files[0].size > 100 && files[1].endsWith('.png')"))), desk.js("String(files)"))
desk.js("import('/receivers.js').then((m) => { m.clearReceivers(); window.hell = m.add({ shade: false, mode: 'Feld Hell', f: 3850 }); })")
strip = desk.js("hell.rid")
until(lambda: strip in session(server).receivers)
# Columns of 28 dots: the first three black, then white, and one in the second row black in its upper half.
session(server).picture(strip, 28, 230, lambda x, y: (0,) * 3 if y < 3 or y == 210 and x < .5 else (255,) * 3)
until(lambda: desk.js(f"hell.pic && {pixel}(hell.q('.tx canvas'), 101, 67)[0]") == 0, 20)
seen = desk.js(f"[[4, 55], [10, 5], [101, 67], [101, 112], [300, 70]].map(([x, y]) => {pixel}(hell.q('.tx canvas'), x, y)[0])")
check("Hellschreiber is written in rows like text", seen == [0, 255, 0, 255, 255], (seen, desk.js("[hell.pic?.lines, hell.pic?.canvas.width, hell.pic?.canvas.height]")))
shape = desk.js("(({ clientWidth: w, clientHeight: h, width, height }) => w / h / (width / height))(hell.q('.tx canvas'))")
check("and its letters are not stretched", .97 < shape < 1.03, shape)
desk.shot("hell")
desk.clean("recording, bookmarks, scanning and chat")

# ---------- themes ----------
fresh("owner")
shelf = Page(store=plain)
guest = Page(store=plain)
until(lambda: shelf.count(".pan") == 2 and guest.count(".pan") == 2)
guest.widen()
shelf.widen()
before = len(server.station.themes)
shelf.settings("look")
samples = lambda page: page.count("#set .looks .sample")
check("the themes are shown as they look", bool(until(lambda: samples(shelf) == before)), shelf.text("#set main"))
check("and the owner looks after them one page further", shelf.follow("Themes for everyone") == "Themes for everyone" and shelf.count("#set .opt") == before + 1, shelf.names())
time.sleep(0.5)
shelf.shot("theme-settings")
shelf.give("Theme file", [1, 2, 3], "cat.png")
check("a file that is no theme is refused in plain words", bool(until(lambda: "not an Enlightenment theme" in shelf.said())), shelf.said())
shelf.give("Theme file", [0x1f, 0x8b, 0], "Made <i>up</i>.etheme")
check("a theme is uploaded and listed, its name as text", bool(until(lambda: "Made <i>up</i>" in shelf.names())) and shelf.count("#set .opt i") == 0, shelf.names())
check("with what was left out", shelf.text("#set .keep p") == "1 picture is <b>missing</b>.", shelf.text("#set .keep"))
names = "[...document.querySelectorAll('#set [data-theme]')].map((b) => b.lastChild.textContent)"
shelf.settings("look")
check("it can be chosen without a reload", bool(until(lambda: samples(shelf) == before + 1)) and "Made <i>up</i>" in shelf.js(names), shelf.js(names))
guest.settings("look")
check("and by everyone else when they open theirs", bool(until(lambda: "Made <i>up</i>" in guest.js(names))), guest.js(names))
guest.press("#set [data-theme=made-up]")
check("choosing it dresses the windows at once", bool(until(lambda: guest.count(".pan.framed .part") == 10)) and guest.js("document.querySelector('[data-theme=made-up]').ariaPressed") == "true", guest.js("[location.href, document.querySelector('#set h3')?.textContent, document.getElementById('toast').textContent, JSON.parse(localStorage.cqusdr).theme, [...document.querySelectorAll('.pan')].map((p) => p.className), document.querySelectorAll('.part').length]"))
for patience in range(5):  # getting dressed the first time can take longer than Undo is offered
    if guest.undo():
        break
    guest.js("for (const slug of ['plain', 'made-up']) document.querySelector(`[data-theme=${slug}]`).click()")
check("and Undo takes it off again", bool(until(lambda: guest.count(".pan.framed") == 0 and guest.js("document.querySelector('[data-theme=made-up]').ariaPressed") == "false")))
guest.press("#set [data-theme=made-up]")
until(lambda: guest.count(".pan.framed .part") == 10)
time.sleep(0.5)
guest.shot("theme-settings-worn")
guest.leave()
strip = guest.js("(() => { const p = document.querySelector('.pan.sel'), h = p.querySelector('header').getBoundingClientRect(), i = p.querySelector('.in').getBoundingClientRect(); return [h.height, h.width > 200, h.bottom <= i.top + 1, p.querySelector('.fr').getBoundingClientRect().right < h.right] })()")
check("a title that stands upright gives its words a line of their own", strip == [24, True, True, True], strip)
seen = guest.js("(() => { const m = (e) => getComputedStyle(e).backgroundColor.match(/\\d+/g).slice(0, 3).map(Number); return [m(document.querySelector('.framed .in')), m(document.getElementById('sound'))].map((c) => Math.max(...c)); })()")
check("a bright theme leaves the words readable", seen[0] < 110 and seen[1] > 160, seen)
closers = "[...document.querySelectorAll('.pan.framed:first-of-type button')].filter((b) => b.checkVisibility() && /^(Close|Remove)/.test(b.getAttribute('aria-label') ?? '')).map((b) => b.classList.contains('part'))"
check("a window has one button to close it, the theme's own", guest.js(closers) == [True], guest.js(closers))
guest.shot("theme-made-up")
guest.press(".pan.sel .part[aria-label^=Remove]")
check("and its own button closes a window", bool(until(lambda: guest.count(".pan") == 1)))
shelf.shot("theme-uploaded")
shelf.press("#set [data-theme=made-up]")
check("the owner wears it too", bool(until(lambda: shelf.count(".pan.framed") == 2)))
shelf.settings("themes")
shelf.turn("Made <i>up</i>")
check("removing it can be undone for a moment", "Removing Made" in shelf.said() and "made-up" in server.station.themes, shelf.said())
shelf.undo()
time.sleep(0.3)
shelf.turn("Made <i>up</i>")
shelf.turn("Made <i>up</i>")  # pressed twice, it is still one removal
check("then it is gone, back to the plain look", bool(until(lambda: "made-up" not in server.station.themes and shelf.count(".pan.framed") == 0 and "Made <i>up</i>" not in shelf.names(), 9)), shelf.names())
guest.settings("look")
guest.js("import('/themes.js').then((t) => t.refreshThemes())")
check("for everyone", bool(until(lambda: guest.count(".pan.framed") == 0 and "Made <i>up</i>" not in guest.js(names))), guest.js(names))
shelf.clean("theme settings")
guest.clean("a theme that came and went")

# ---------- the gallery ----------
fresh("owner")
server.station.features = ["gallery", "search", "chat", "captions"]
server.station.bookmarks = [{"name": "<i>Net</i>", "freq_hz": 3_700_000, "mode": "LSB"}, {"name": "Far away", "freq_hz": 7_200_000, "mode": "LSB"}]
hall = Page(store=plain)
until(lambda: hall.count(".pan") == 2)
hall.press("#more summary")
hall.press("#galb")
shown = lambda: hall.js("[...document.querySelectorAll('#gallery figcaption>span:first-child')].map((e) => e.textContent)")
check("the gallery shows the newest first", bool(until(lambda: len(shown()) == 2)) and "SSTV" in shown()[0] and "LSB  1:05" in shown()[1], shown())
check("its pictures load", bool(until(lambda: hall.js("document.querySelector('#gallery img')?.naturalWidth") == 320)))
check("the owner sees how full it is", "0.25 of 1 GB" in hall.text("#gallery .full"), hall.text("#gallery .full"))
hall.shot("gallery")
hall.js("[...document.querySelectorAll('#gallery button')].find((b) => b.textContent === 'Listen').click()")
check("a recording plays", bool(until(lambda: hall.js("document.querySelector('#gallery audio')?.currentTime > .2"))), hall.js("document.querySelector('#gallery audio')?.error?.message"))
hall.js("[...document.querySelectorAll('#gallery button')].find((b) => b.textContent === 'Show more').click()")
check("older ones come when asked for, as text", bool(until(lambda: len(shown()) == 4)) and "<b>odd</b>" in shown()[3] and hall.count("#gallery figure b") == 0, shown())
choose = lambda n, value: hall.js(f"(() => {{ const s = document.querySelectorAll('#gallery select')[{n}]; s.value = '{value}'; s.dispatchEvent(new Event('change')) }})()")
choose(0, "40m")
check("one band can be picked", bool(until(lambda: len(shown()) == 1 and "Weather fax" in shown()[0])), shown())
choose(0, "")
choose(1, "recording")
check("and only recordings", bool(until(lambda: len(shown()) == 1 and "LSB" in shown()[0])), shown())
away = "[...document.querySelectorAll('#gallery button')].find((b) => b.textContent.startsWith('Remove')).click()"
hall.js(away)
check("nothing is removed by one slip", len(server.station.gallery) == 4 and "for good" in hall.text("#gallery figcaption"), hall.text("#gallery figcaption"))
hall.js(away)
check("the owner removes a recording", bool(until(lambda: len(server.station.gallery) == 3 and not shown())), shown())
choose(1, "")
until(lambda: len(shown()) == 2)
server.station.gallery.append({**server.station.gallery[0], "id": 9, "decoder": "sstv"})
def news():
    time.sleep(0.4)  # the page takes the same words within a fifth of a second for a repeat
    session(server).text("decoded", id=None, item={"decoder": "gallery", "at": server.station.at(session(server).now()), "freq_hz": 3.845e6, "snr_db": None, "topic": "ham_contact",
                                                   "payload": {"type": "message", "text": "New picture", "from": None, "to": None, "position": None}})
news()
check("a new picture shows up by itself", bool(until(lambda: hall.js("document.querySelector('#gallery img')?.src.endsWith('/9')"))), shown())
hall.js("import('/receivers.js').then((m) => { m.clearReceivers(); window.sstv = m.add({ shade: false, mode: 'SSTV', f: 3845 }); })")
until(lambda: hall.js("sstv.rid") in session(server).receivers)
session(server).picture(hall.js("sstv.rid"), 320, 40, lambda x, y: (255, 0, 0))
until(lambda: hall.js("sstv.pic?.lines") == 40)
news()
until(lambda: hall.js("[...document.querySelectorAll('#gallery .ask button')].some((b) => !b.hidden)"))
hall.press("#gallery .ask button")
check("the gallery leads to pictures that are still arriving", hall.count("#pics figure") == 1)
hall.press("#gallery .cl")
hall.press("#pics .in>button")
check("and they lead back to it", hall.count("#gallery") == 1)
check("the owner sees how long things stay", until(lambda: "after 30 days" in (hall.text("#gallery .full") or "")), hall.text("#gallery .full"))
hall.press("#pics .cl")
hall.press("#gallery .cl")

# ---------- music is left alone ----------
hall.js("import('/receivers.js').then((m) => { m.clearReceivers(); window.music = [m.add({ shade: false, mode: 'WFM', f: 3700 }), m.add({ shade: false, mode: 'LSB', f: 3820 }), m.add({ shade: false, mode: 'WFM', f: 3750, fx: { clarity: 60, noise: 60 } })]; })")
until(lambda: hall.js("window.music?.length") == 3)
steps = hall.js("music.map((r) => r.q('.cl4 [aria-pressed=true]')?.textContent)")
treated = [m["spec"]["clarity"] for m in sent(server, lambda m: "spec" in m) if m["spec"]["mode"] == "wfm" and m["spec"]["freq_hz"] == 3.7e6]
check("broadcast FM opens at Raw, a voice at Gentle, and a kept layout stays as it was", steps == ["Raw", "Gentle", "Clear"] and treated and treated[-1] == {"noise": 0, "tone": 0, "level": 0, "whistle": False}, (steps, treated))

# ---------- go to ----------
hall.js("import('/receivers.js').then((m) => { m.clearReceivers(); m.add({ shade: false, mode: 'LSB', f: 3820 }); document.activeElement.blur(); })")
tuned = lambda: hall.js("import('/receivers.js').then((m) => m.receivers.map((r) => [r.mode, r.f]))")
def go_to(words, enter=True):
    hall.key("g")
    until(lambda: not hall.js("document.getElementById('goto').hidden"))
    hall.js("document.querySelector('#goto input').value = ''")
    hall.call("Input.insertText", text=words)
    if enter:
        hall.key("Enter")
hall.press("#gob")
check("its button opens it with nothing typed yet", hall.js("document.querySelector('#goto input').value") == "" and "For example 7200" in hall.text("#goto"), (hall.js("document.querySelector('#goto input').value"), hall.text("#goto")))
hall.key("Escape")
for words, khz in (("3700", 3700), ("3.75", 3750), ("3,8125 MHz", 3812.5), ("3915.5 khz", 3915.5)):
    go_to(words)
    check(f"typing {words} tunes there", bool(until(lambda: tuned() == [["LSB", khz]])) and hall.js("document.getElementById('goto').hidden"), tuned())
go_to("14.2", enter=False)
check("a frequency no band covers is said to be so", "No band of this station covers 14.2000 MHz" in hall.text("#goto"), hall.text("#goto"))
hall.shot("go-to")
hall.key("Escape")
check("Escape closes it", hall.js("document.getElementById('goto').hidden") and tuned() == [["LSB", 3915.5]])
go_to("<i>n")
check("a bookmark's name opens it", bool(until(lambda: ["LSB", 3700] in tuned())) and hall.count("#goto i") == 0, tuned())
go_to("7.15")
check("a frequency on another band asks for that band and goes there", bool(until(lambda: hall.text("#bands [aria-pressed=true]") == "40 m" and any(f == 7150 for _, f in tuned()))), tuned())
go_to("80")
check("a band's name does too", bool(until(lambda: hall.text("#bands [aria-pressed=true]") == "80 m")))

# An answer that was overtaken, and one that never came.
shelf_words = hall.js("""(async () => {
  const real = window.fetch, wait = (ms) => new Promise((r) => setTimeout(r, ms)), slow = [500, 20], { openGallery } = await import('/gallery.js');
  window.fetch = async (url, o) => { if (!String(url).startsWith('/api/gallery')) return real(url, o); await wait(slow.shift() ?? 0); if (slow.fail) throw new Error('gone'); return new Response(JSON.stringify({ items: [], more: false, room: null })); };
  openGallery();
  document.querySelector('#gallery select').dispatchEvent(new Event('change'));
  await wait(900);
  const words = document.querySelector('#gallery .shots').textContent;
  slow.fail = true;
  document.querySelector('#gallery select').dispatchEvent(new Event('change'));
  await wait(200);
  const failed = document.querySelector('#gallery .shots').textContent;
  window.fetch = real;
  document.querySelector('#gallery .cl').click();
  return [words, failed];
})()""")
check("an overtaken answer is no trouble, and trouble is said", "Nothing here yet" in shelf_words[0] and "reached" in shelf_words[1], shelf_words)

# ---------- colors in the signal line ----------
inks = "(() => { const c = document.getElementById('spec'), d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data, n = new Set(); for (let i = 0; i < d.length; i += 4) if (d[i + 3] > 200) n.add((d[i] >> 5) << 6 | (d[i + 1] >> 5) << 3 | d[i + 2] >> 5); return n.size })()"
time.sleep(1.5)
one_color = hall.js(inks)
hall.settings("look")
hall.turn("Signal line in color")
time.sleep(0.6)
hall.shot("tint")
check("the signal line takes the waterfall's colors", hall.js(inks) >= one_color + 4 and hall.js(hall.row("Signal line in color", "button") + ".ariaChecked") == "true", (one_color, hall.js(inks)))

# ---------- notifications ----------
hall.js("""window.notes = []; window.asked = 0; document.hasFocus = () => false;
    window.Notification = class { static permission = 'default'; static requestPermission() { asked++; return Promise.resolve(this.permission = window.answer); } constructor(title, o) { notes.push([title, o.body]); } close() {} }; 0""")
alert = lambda words: session(server).text("decoded", id=None, item={"decoder": "alerts", "at": server.station.at(session(server).now()), "freq_hz": 3.7e6, "snr_db": None, "topic": "public_service",
                                             "payload": {"type": "message", "text": words, "from": None, "to": None, "position": None}})
alert("Flood warning, 1 county")
news()
until(lambda: not hall.js("document.getElementById('alert').hidden"))
hall.press("#alert button")
hall.settings("notify")
check("notifications are off, and nobody was asked", hall.js("[asked, notes.length]") == [0, 0] and hall.count("#set [aria-checked=false]") == 5)
hall.shot("notifications")
hall.js("window.answer = 'denied'; document.querySelector('#set [aria-label=\"Weather and emergency alerts\"]').click()")
check("a browser that says no leaves them off", bool(until(lambda: "doesn't allow" in (hall.text("#toast span") or ""))) and hall.js("asked") == 1 and hall.count("#set [aria-checked=true]") == 0, hall.text("#toast span"))
hall.js("window.good = Notification; window.Notification = class { static permission = 'granted'; constructor() { throw new TypeError('Illegal constructor') } }; document.querySelector('#set [aria-label=\"Weather and emergency alerts\"]').click()")
check("nor one that allows them and shows none", bool(until(lambda: "from a page" in (hall.text("#toast span") or ""))) and hall.count("#set [aria-checked=true]") == 0, hall.text("#toast span"))
hall.js("window.Notification = good; Notification.permission = 'default'; window.answer = 'granted'; document.querySelector('#set [aria-label=\"Weather and emergency alerts\"]').click()")
until(lambda: hall.count("#set [aria-checked=true]") == 1)
check("the first one shows that they work", hall.js("notes.splice(0).map((n) => n[0])") == ["Notifications are on"])
alert("Weekly test, not an alert, 1 county")
news()
alert("Tornado warning, 2 counties")
check("a storm warning is notified, a test and a picture nobody asked about are not", bool(until(lambda: hall.js("notes.length"))) and hall.js("notes") == [["Storm alert", "Tornado warning, 2 counties"]], hall.js("notes"))
hall.js("notes.length = 0; for (const n of ['A new picture', 'A bookmark is on the air']) document.querySelector(`#set [aria-label=\"${n}\"]`).click()")
until(lambda: hall.count("#set [aria-checked=true]") == 3)
news()
check("so is a finished picture once wanted", bool(until(lambda: hall.js("notes")[:1] == [["New picture", "Received on 3.8450 MHz by A test radio"]])), hall.js("notes"))
check("a bookmark that is on already is no news", hall.js("notes.length") == 1, hall.js("notes"))
# The bookmarked net falls silent for more than a minute, by the page's clock, and comes back.
from standin import SIGNALS
net = SIGNALS["80m"].pop(2)
time.sleep(2.5)
hall.js("window.real = Date.now; Date.now = () => real() + 90000; 0")
time.sleep(1.5)
SIGNALS["80m"].insert(2, net)
check("one that begins is", bool(until(lambda: ["<i>Net</i> is on", "3.7000 MHz, LSB"] in hall.js("notes"), 10)), hall.js("notes"))
hall.js("Date.now = real; document.hasFocus = () => true; notes.length = 0")
news()
time.sleep(0.4)
check("nothing is notified to someone who is looking", hall.js("notes.length") == 0)
check("the choice is remembered", bool(until(lambda: hall.js("JSON.parse(localStorage.getItem('cqusdr')).notify") == {"storm": True, "picture": True, "mark": True})))
hall.js("document.hasFocus = () => false; notes.length = 0")
# Not one that the letters in the open receiver spell every few seconds.
hall.fill("My call sign is heard", "n0call")
hall.js("document.querySelector('#set [role=switch][aria-label=\"My call sign is heard\"]').click()")
until(lambda: hall.count("#set [aria-checked=true]") == 4)
spoken_to = lambda words: session(server).text("decoded", id=None, item={"decoder": "ft8", "at": server.station.at(session(server).now()), "freq_hz": 3.573e6, "snr_db": 1, "topic": "ham_contact", "payload": {"type": "message", "text": words, "from": None, "to": None, "position": None}})
spoken_to("CQ N0CALLD FN42")
spoken_to("N0CALL W9XYZ -04")
check("my own call sign is told, and nobody else's", bool(until(lambda: hall.js("notes.length"))) and hall.js("notes") == [["N0CALL was heard", "N0CALL W9XYZ -04 on 3.5730 MHz"]], hall.js("notes"))
hall.js("document.hasFocus = () => true")
hall.leave()
hall.press("#alert button")

# ---------- screen readers and the keyboard ----------
hall.call("Accessibility.enable")
CONTROLS = {"button", "textbox", "searchbox", "combobox", "slider", "spinbutton", "switch", "checkbox", "link", "listbox", "menuitem", "dialog", "application", "separator", "image", "img", "tab", "DisclosureTriangle"}
def nameless():
    """Controls a screen reader could not name, as the browser itself works it out."""
    nodes = hall.call("Accessibility.getFullAXTree")["nodes"]
    bad = [n for n in nodes if not n.get("ignored") and n.get("role", {}).get("value") in CONTROLS and not n.get("name", {}).get("value", "").strip()
           and any(p["name"] == "focusable" for p in n.get("properties", [])) | (n["role"]["value"] in ("image", "img", "dialog"))]
    found = []
    for n in bad:
        node = hall.call("DOM.describeNode", backendNodeId=n["backendDOMNodeId"]).get("node", {})
        found.append((n["role"]["value"], node.get("nodeName"), node.get("attributes")))
    return found, sum(1 for n in nodes if n.get("role", {}).get("value") in CONTROLS)
hall.js("import('/receivers.js').then((m) => { m.clearReceivers(); window.a = m.add({ shade: false, mode: 'LSB', f: 3820 }); window.b = m.add({ shade: false, mode: 'PSK31', f: 3580.4 }); a.q('.mo').click(); b.q('.mo').click(); })")
found, count = nameless()
check("every control on the page has a name", not found and count > 55, (count, found))
for kind in ("filter", "tools"):
    hall.js(f"a.q('[data-tab={kind}]').click()")
    found, count = nameless()
    check(f"those under {kind}, too", not found and count > 50, (count, found))
hall.js("a.q('[data-tab=sound]').click()")
for opener in ("savedb", "memb", "kitb", "chatb", "galb", "helpb", "log", "actb"):
    hall.js(f"document.getElementById('{opener}').click()")
time.sleep(0.6)
hall.js("document.getElementById('more').open = true")
found, more = nameless()
check("and every one in the other windows and the menu", not found and more > count + 40, (more, found))
hall.shot("everything")
fits = hall.js("(() => { const m = document.querySelector('#more>div'); return [m.getBoundingClientRect().bottom <= innerHeight, m.scrollHeight <= m.clientHeight] })()")
check("the whole menu can be reached", fits == [True, True], fits)
hall.js("document.getElementById('more').open = false; for (const b of document.querySelectorAll('.side .cl')) b.click()")
check("nothing jumps the queue of the Tab key", hall.count("[tabindex]:not([tabindex='0']):not([tabindex='-1'])") == 0)
hall.js("document.activeElement.blur(); getSelection().removeAllRanges(); document.querySelector('#bands summary').focus()")
def tab(key="Tab", code=9):
    for kind in ("rawKeyDown", "keyUp"):
        hall.call("Input.dispatchKeyEvent", type=kind, key=key, code=key, windowsVirtualKeyCode=code)
areas = ["bar", "scope", "dock", "zoom", "bench", "time"]
walk = []
for _ in range(90):
    area = hall.js("(() => { const e = document.activeElement; return ['.bar', '#scope', '#dock', '#zoom', '#bench', '#time'].find((s) => e.closest(s))?.slice(1) })()")
    if area and walk[-1:] != [area]:
        walk.append(area)
    if area == "time":
        break
    tab()
check("the Tab key goes from the bands to the waterfall, the actions, the receivers and the time", [a for a in areas if a in walk] == walk and {"bar", "scope", "dock", "bench", "time"} <= set(walk), walk)
hall.js("document.getElementById('findm').open = true; document.querySelector('#kitb').focus()")
for kind in ("rawKeyDown", "char", "keyUp"):
    hall.call("Input.dispatchKeyEvent", type=kind, key="Enter", code="Enter", windowsVirtualKeyCode=13, text="\r")
check("a window opened with the keyboard takes the keyboard along", bool(until(lambda: hall.js("document.activeElement.id") == "kit")), hall.js("document.activeElement.id"))
hall.key("Escape")
check("and Escape gives it back", hall.count("#kit") == 0 and hall.js("document.activeElement.closest('#findm') !== null && document.activeElement.tagName") == "SUMMARY", hall.js("document.activeElement.outerHTML.slice(0, 80)"))
hall.js("a.q('.cl').focus(); a.q('.cl').click()")
check("closing a receiver moves on to the next", hall.js("document.activeElement.closest('.pan') === b.el"), hall.js("document.activeElement.outerHTML.slice(0, 80)"))

hall.js("""window.spoken = []; new MutationObserver(() => spoken.push(document.getElementById('say').textContent)).observe(document.getElementById('say'), { childList: true, characterData: true, subtree: true });
    import('/receivers.js').then((m) => { m.clearReceivers(); window.a = m.add({ shade: false, mode: 'LSB', f: 3820 }); })""")
check("a receiver says where it is", bool(until(lambda: hall.js("spoken") == ["Receiver A, 3.82 megahertz, LSB"], 3)), hall.js("spoken"))
hall.js("import('/receivers.js').then(async (m) => { for (let f = 3700; f < 3710; f++) { m.tune(a, f); await new Promise((r) => setTimeout(r, 60)); } })")
time.sleep(1.8)
check("while tuning only the last place is said", hall.js("spoken.slice(1)") == ["Receiver A, 3.709 megahertz, LSB"], hall.js("spoken"))
hall.js("(() => { const s = a.q('select'); s.value = 'AM'; s.dispatchEvent(new Event('change')); a.q('.mu').click(); a.q('.mu').click(); })()")
time.sleep(1.2)
check("a new mode is said once, and other changes are not", hall.js("spoken.slice(2)") == ["Receiver A, 3.709 megahertz, AM"], hall.js("spoken"))
# What a screen reader is told by itself, while the station is busy decoding, talking and drawing.
hall.js("""import('/receivers.js').then((m) => { m.add({ shade: false, mode: 'PSK31', f: 3580.4 }); });
    window.chatter = []; const polite = 'output,[role=status],[role=log],[role=alert],[aria-live]';
    new MutationObserver((all) => { for (const { target } of all) { const e = (target.nodeType === 1 ? target : target.parentElement)?.closest(polite); if (e && e.getAttribute('aria-live') !== 'off' && !e.closest('[aria-hidden=true]')) chatter.push(e.id || e.className || e.tagName); } })
      .observe(document.body, { childList: true, characterData: true, subtree: true }); 0""")
time.sleep(6)
check("six seconds of sound, text and signals say nothing more than the new receiver", hall.js("chatter.length") <= 1, hall.js("chatter"))
hall.settings("band", "80m")
found, count = nameless()
check("every setting has a name", not found and count > 15, (count, found))
all_there = hall.js("[...document.querySelectorAll('#set button, #set input, #set select')].filter((e) => e.checkVisibility() && !e.disabled).length")
hall.js("document.querySelector('#set .find').focus()")
inside = 1
for _ in range(all_there - 1):
    tab()
    inside += hall.js("!!document.activeElement.closest('#set')")
check("and the keyboard gets to all of them, one after the other", inside == all_there > 20, (inside, all_there))
tab()
check("and out again behind the last", not hall.js("!!document.activeElement.closest('#set')"))
hall.leave()
hall.clean("the gallery and its helpers")

fresh("visitor")
server.station.features = ["gallery"]
guest = Page(store=plain)
until(lambda: guest.count("#hello .go"))
guest.press("#hello .go")
guest.press("#more summary")
guest.press("#galb")
check("visitors see pictures and no trace of recordings", bool(until(lambda: guest.count("#gallery figure") == 2)) and guest.count("#gallery .heard") == 0 and "GB" not in guest.js("document.getElementById('gallery').innerText") and "Recordings" not in guest.js("document.getElementById('gallery').innerText"), guest.text("#gallery"))
guest.clean("a visitor's gallery")

# ---------- short screens ----------
fresh("owner")
short = Page(store=plain, width=1024, height=560)
until(lambda: short.count(".pan") >= 1)
short.js("import('/receivers.js').then((m) => { m.clearReceivers(); window.r = m.add({ shade: false, mode: 'LSB', f: 3820 }); window.from = r.y; r.q('.mo').click(); })")
time.sleep(0.4)
fits = short.js("(() => { const w = r.el.getBoundingClientRect(); return [w.top >= 52, w.bottom <= document.getElementById('dock').getBoundingClientRect().top] })()")
check("a window with all its controls stays on a short screen", fits == [True, True], fits)
reach = short.js("[...r.el.querySelectorAll('.act button')].filter((b) => b.offsetParent).every((b) => { b.scrollIntoView({ block: 'nearest' }); const q = b.getBoundingClientRect(); return b.contains(document.elementFromPoint(q.x + q.width / 2, q.y + q.height / 2)); })")
check("and every control in it can be reached", reach)
short.shot("short")
check("and so are those of the other kinds, without a longer window", short.js("""(() => { const h = r.el.offsetHeight; return ['filter', 'tools', 'sound'].map((t) => { r.q(`[data-tab=${t}]`).click(); const w = r.el.getBoundingClientRect(), all = [...r.el.querySelectorAll('.dw button,.dw .lv')].filter((b) => b.checkVisibility());
  return r.el.offsetHeight === h && all.length > 3 && all.every((b) => { const q = b.getBoundingClientRect(); return q.left >= w.left && q.right <= w.right && q.bottom <= w.bottom }) }) })()""") == [True, True, True])
check("one kind shows at a time, and says so", short.js("[[...r.el.querySelectorAll('[role=tabpanel]')].filter((e) => e.checkVisibility()).length, r.el.querySelector('[aria-selected=true]').dataset.tab]") == [1, "sound"])
short.js("r.q('[data-tab=sound]').focus()")
short.key("ArrowRight")
check("the arrow keys go from kind to kind", short.js("[document.activeElement.dataset.tab, r.tab]") == ["filter", "filter"], short.js("[document.activeElement.dataset.tab, r.tab]"))
check("a window from when all controls stood below each other is not longer than now", short.js("import('/receivers.js').then((m) => { const q = m.add({ shade: false, mode: 'LSB', f: 3700, more: true, w: 320, h: 494 }), h = q.h; q.q('.cl').click(); m.pick(r); return h })") < 424 + 54)
short.js("r.q('.mo').click()")
check("closing them puts it back where it was", short.js("r.y === from"), short.js("[r.y, from]"))
head = short.js("(() => { const b = r.el.querySelector('header s').getBoundingClientRect(); return [b.x + b.width / 2, b.y + 8] })()")
short.drag(*head, head[0], 70)
check("a window can be put over the signal line", short.js("r.y") < 0, short.js("r.y"))
line = short.js("(() => { const b = document.getElementById('split').getBoundingClientRect(); return [200, b.y + b.height / 2] })()")
short.drag(*line, 200, line[1] + 60)
tall = short.js("[document.getElementById('spec').clientHeight, JSON.stringify(document.getElementById('fall').getBoundingClientRect().top)]")
check("the signal line can be made taller", tall[0] == 94, tall)
time.sleep(0.5)
check("and that is remembered", short.js("JSON.parse(localStorage.getItem('cqusdr')).spectrum") == 94)
short.js("document.getElementById('split').dispatchEvent(new MouseEvent('dblclick'))")
check("a double-click makes it suit the screen again", short.js("document.getElementById('spec').clientHeight") == 34)
short.clean("short screens")

# ---------- no radio ----------
fresh("visitor")
server.station.silent = True
early = Page(store=plain)
check("without a radio the front door says so and shows the owner in", bool(until(lambda: early.count("#hello .own") == 1)) and early.count("#hello .go") == 0 and "No radio is working" in early.text("#hello p"), early.text("#hello"))
early.shot("no-radio-visitor")
early.press("#hello .own")
check("which is the sign-in", early.js("!document.getElementById('own').hidden && document.activeElement.autocomplete") == "username" and early.js("!document.getElementById('silent').hidden"), early.js("document.activeElement.outerHTML"))
server.station.silent = False
for s in server.station.sessions:
    s.text("bands", bands=server.station.bands())
check("the word goes away when a radio works", bool(until(lambda: early.js("document.getElementById('silent').hidden"))))
early.clean("a station without a radio")
fresh("owner")
server.station.silent = True
early = Page(store=plain)
check("the owner is led to the radio's page", bool(until(lambda: early.text("#silent button") == "Set up a radio" and early.js("!document.getElementById('silent').hidden"))))
early.shot("no-radio-owner")
early.press("#silent button")
check("where it says what is wrong", bool(until(lambda: "how to get at it" in (early.text("#set main .lead") or ""))) and early.text("#set h3") == "Test radio", early.text("#set main"))
check("and nothing covers it", early.js("getComputedStyle(document.getElementById('silent')).display") == "none")
early.shot("no-radio-settings")
early.clean("the owner without a radio")
fresh("owner")
server.station.silent = server.station.new = True
early = Page(store=plain)
until(lambda: early.text("#silent button") == "Set up a radio")
early.press("#silent button")
check("while nothing is set up it leads to finding one", bool(until(lambda: early.text("#set h3") == "Radios and bands")) and early.js("[...document.querySelectorAll('#set main .way')].map((b) => b.dataset.name)")[0] == "Find radios", early.text("#set main"))
check("which is there once", early.js("[...document.querySelectorAll('#set main .way')].filter((b) => b.dataset.name === 'Find radios').length") == 1)
early.shot("no-radio-new")
early.leave()
time.sleep(6)
words = early.js("[...document.querySelectorAll('[role=status],[aria-live]')].map((e) => e.textContent).join('|')")
check("and nobody hears that a radio comes back that never was", "comes back" not in words, words)
early.clean("a new station")
fresh("visitor")
server.station.silent = True
early = Page(store=plain)
until(lambda: early.count("#hello .own"))
early.press("#hello .own")
early.js("(() => { const [name, key] = document.querySelectorAll('#own input'); name.value = 'Hana'; key.value = 'seven quiet geese' })()")
early.press("#own form button")
check("a helper is told so too, and offered nothing they can't do", bool(until(lambda: early.js("import('/state.js').then((s) => s.isHelper())") and early.js("!document.getElementById('silent').hidden && document.querySelector('#silent button').hidden"))), early.text("#silent"))
early.call("Emulation.setDeviceMetricsOverride", width=390, height=800, deviceScaleFactor=1, mobile=False)
check("the words use the width of a phone", early.js("document.getElementById('silent').getBoundingClientRect().width") > 340, early.js("document.getElementById('silent').getBoundingClientRect().width"))
check("and nobody is asked to click signals that aren't there", early.js("getComputedStyle(document.getElementById('empty')).display") == "none")
early.shot("no-radio-helper")
early.settings()
early.nav("Sign out")  # or the next page here is a helper's too
until(lambda: early.js("import('/state.js').then((s) => !s.isHelper())"))
early.clean("a helper without a radio")

# ---------- two radios ----------
fresh("visitor", second="40m")
hopper, sitter = Page(store=plain), Page(store=plain)
for p in (hopper, sitter):
    p.press("#hello .go")
pressed = lambda p: p.text("#bands [aria-pressed=true]")
labels = hopper.js("[...document.querySelectorAll('#bands button')].map((b) => [b.textContent, b.ariaLabel, b.title.startsWith('On now')])")
check("the bands that are on say so quietly", labels == [["80 m", "80 m, on now", True], ["40 m", "40 m, on now", True]], labels)
hopper.shot("two-radios")
hopper.press("#bands button:nth-child(2)")
check("one that is on opens at once", bool(until(lambda: pressed(hopper) == "40 m")) and "Asking" not in (hopper.text("#toast span") or ""), hopper.text("#toast span"))
time.sleep(0.5)
check("and nobody else hears of it", pressed(sitter) == "80 m" and sitter.js("document.getElementById('vote').hidden && !document.querySelector('#toast span').textContent.includes('40 m')"), sitter.text("#toast span"))
hopper.js("location.reload()")
time.sleep(1)
check("after a reload it is still there", bool(until(lambda: pressed(hopper) == "40 m")), hopper.text("#bands"))
ours, theirs = [next(s for s in server.station.sessions[::-1] if s.open and s.radio.band["id"] == band) for band in ("40m", "80m")]
marks = lambda p: p.js("[...document.querySelectorAll('#others button')].map((b) => b.title)")
for p in (hopper, sitter):
    p.js("import('/view.js').then((v) => v.showAll())")
ours.text("tuned", spots=[{"freq_hz": 7_161_000, "mode": "lsb", "decoder": None, "count": 2}])
theirs.text("tuned", spots=[{"freq_hz": 3_861_000, "mode": "lsb", "decoder": None, "count": 1}])
check("each sees the others on their own band", bool(until(lambda: marks(hopper) == ["2 people listening here, 7.1610 LSB"] and marks(sitter) == ["Someone listening here, 3.8610 LSB"])), (marks(hopper), marks(sitter)))
hopper.press("#bands button:nth-child(1)")
check("whose marks go with the band", bool(until(lambda: pressed(hopper) == "80 m" and marks(hopper) == [])), marks(hopper))
asked = lambda: sum("band" in m for m in ours.log)
before = asked()
hopper.press("#bands button:nth-child(1)")
time.sleep(0.3)
check("the band one is on is not asked for again", asked() == before, ours.log[-3:])
ours.text("bands", bands=[{**b, "on": b["id"] == "40m"} for b in server.station.bands()])
time.sleep(0.3)
hopper.press("#bands button:nth-child(1)")
check("unless its radio is in trouble, since another may have it", bool(until(lambda: asked() == before + 1)), ours.log[-3:])
hopper.clean("two radios")
fresh("owner", second="40m")
boss = Page(store=plain)
until(lambda: boss.count(".pan"))
boss.settings("radios")
heads = boss.js("[...document.querySelectorAll('#set main h4')].map((e) => [e.textContent, e.nextSibling.textContent])")
check("the settings list both radios, one in trouble with its reason", ["Test radio", "Receiving 80 m"] in heads and ["Second radio", "Trouble: the plug <b>fell</b> out."] in heads and boss.count("#set main .why b") == 0, heads)
check("and each one's band", boss.count("#set .way .now") == 2)
boss.shot("settings-second-radio")
boss.turn("In use", 1)
check("either can be turned off, at once", bool(until(lambda: [r["on"] for r in server.station.setup["radios"]] == [True, False])), server.station.setup["radios"][1]["on"])
until(lambda: boss.said() == "Second radio is off")
boss.turn("In use", 0)
check("but not both", bool(until(lambda: "One radio is always on" in boss.said())) and server.station.setup["radios"][0]["on"], boss.said())
boss.clean("two radios in the settings")

# ---------- other programs ----------
fresh("owner")
layout = '{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3700,"more":true,"tab":"tools","x":20,"y":60},{"shade":false,"mode":"LSB","f":3850,"more":true,"tab":"tools","x":420,"y":60}]}}'
plainly = Page(store=layout)
until(lambda: plainly.count(".pan") == 2)
time.sleep(0.5)
check("a receiver can't be given to other programs while that is off", plainly.count(".pan .co:not([hidden])") == 0)
server.station.control, server.station.sound = {"at": "127.0.0.1:4532", "used": 1}, {"token": "secret", "used": 0}
linked = Page(store=layout)
until(lambda: linked.count(".pan") == 2)
first, second = ".pan[aria-label='Receiver A']", ".pan[aria-label='Receiver B']"
check("but it can once it is on", bool(until(lambda: linked.count(".pan .co:not([hidden])") == 2)))
linked.press(f"{first} .co")
chosen = lambda: (server.station.link["chosen"] or {}).get("spec", {})
check("the owner gives it one receiver", bool(until(lambda: chosen().get("freq_hz") == 3.7e6)) and bool(until(lambda: linked.count(".pan .co[aria-pressed=true]") == 1)), server.station.link)
linked.shot("control")
at = lambda which=first: linked.js(f"document.querySelector({f'{which} .fr'!r}).value")
server.station.steer(freq_hz=3.7125e6)
check("what a program tunes shows at once", bool(until(lambda: at() == "3.7125", 1)), at())
heard = until(lambda: sent(server, lambda m: m.get("spec", {}).get("freq_hz") == 3.7125e6))
check("and is what the owner hears", bool(heard))
server.station.steer(mode="usb", low_hz=100, high_hz=2500)
check("so does its mode and filter", bool(until(lambda: linked.js(f"document.querySelector({f'{first} select'!r}).value") == "USB" and chosen()["high_hz"] == 2500, 1)), chosen())
kind = lambda name: linked.js(f"document.querySelectorAll('.pan [data-tab={name}]').forEach((b) => b.click())")
kind("filter")
linked.press(f"{first} .up")
check("tuning by hand goes on, and programs hear of it", bool(until(lambda: chosen()["freq_hz"] == 3.7126e6)), chosen())
linked.press(f"{second} .up")
time.sleep(0.4)
check("other receivers are none of their business", chosen()["freq_hz"] == 3.7126e6 and at(second) == "3.8501", chosen())
server.station.late_link = 0.6
linked.press(f"{first} .up")
time.sleep(0.2)
linked.press(f"{first} .up")
time.sleep(1)
check("on a slow line the last of it counts, too", bool(until(lambda: chosen()["freq_hz"] == 3.7128e6, 2)) and at() == "3.7128", (chosen(), at()))
server.station.steer(freq_hz=14.074e6)
server.station.steer(freq_hz=float(3.72e6))
check("nothing off the band is taken over", bool(until(lambda: at() == "3.7200")), at())
server.stop()
kept = server.station.link
time.sleep(0.3)
Current.now = Server(PAGE, themes=options.themes, role="owner")
server.station.control = {"at": "127.0.0.1:4532", "used": 0}
check("a restarted server is told again", bool(until(lambda: chosen().get("freq_hz") == 3.72e6, 12)) and server.station.link["chosen"]["id"] == kept["chosen"]["id"], server.station.link)
kind("tools")
linked.press(f"{first} .co")
check("and the owner can take it back", bool(until(lambda: server.station.link["chosen"] is None)) and bool(until(lambda: linked.count(".pan .co[aria-pressed=true]") == 0)))
linked.press(f"{second} .co")
until(lambda: chosen().get("freq_hz") == 3.8501e6)
linked.press(f"{second} .cl")
check("removing its window does the same", bool(until(lambda: server.station.link["chosen"] is None)))
server.station.sound = {"token": "secret", "used": 0}
linked.settings("programs")
address = lambda: linked.js("document.querySelector('#set [aria-label=\"Address of the live sound\"]')?.value")
check("the settings say where programs find the station", bool(until(lambda: address() and address().endswith("/api/sound.wav?token=secret"))) and "At 127.0.0.1:4532" in linked.text("#set main"), address())
linked.js("document.querySelector('#set [aria-label=\"New address\"]').click()")
check("and give the sound another address", bool(until(lambda: address().endswith("token=fresh"), 9)), address())
linked.shot("settings-links")
linked.clean("other programs")

fresh("owner", second="40m")
server.station.control = {"at": "127.0.0.1:4532", "used": 1}
roamer = Page(store='{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3700,"more":true,"tab":"tools","x":20,"y":60}]}}')
until(lambda: roamer.count(".pan .co:not([hidden])") == 1)
roamer.press(".pan .co")
until(lambda: chosen().get("freq_hz") == 3.7e6)
roamer.press("#bands button:nth-child(2)")
until(lambda: pressed(roamer) == "40 m")
time.sleep(0.5)
check("looking at another band leaves it to the program", chosen().get("freq_hz") == 3.7e6, server.station.link)
server.station.steer(freq_hz=3.7125e6)
time.sleep(1)
roamer.press("#bands button:nth-child(1)")
where = lambda: roamer.js("document.querySelector('.pan .fr')?.value")
check("and what it did meanwhile shows on coming back", bool(until(lambda: where() == "3.7125")), where())
time.sleep(0.5)
check("without being undone", chosen().get("freq_hz") == 3.7125e6, server.station.link)
roamer.clean("other programs and two radios")

# ---------- buttons, fingers and windows ----------
fresh("owner")
server.station.features = ["world", "captions", "chat", "search"]
hand = Page(store='{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3750,"x":20,"y":20}]}}')
until(lambda: hand.count(".pan") == 1)
hand.js("import('/receivers.js').then((m) => { window.m = m; }).then(() => import('/view.js')).then((v) => { window.v = v; })")
# How many pixels across a button belong to something else, with the receiver's line put behind it.
covered = """(b, r) => { const q = b.getBoundingClientRect(), wide = document.getElementById('scope').clientWidth; let lost = 0;
    m.tune(r, v.view.lo + (q.x + q.width / 2) / wide * v.view.w);
    for (let x = Math.ceil(q.left) + 1; x < q.right - 1; x += 2) for (const y of [.2, .5, .8]) if (!b.contains(document.elementFromPoint(x, q.top + q.height * y))) lost++;
    return lost; }"""
buttons = lambda where: hand.js(f"(() => {{ const r = m.receivers[0]; m.pick(r); return [...document.querySelectorAll('{where}')].filter((b) => b.checkVisibility()).map((b) => [b.id, ({covered})(b, r)]) }})()")
hand.js("v.zoom(.9)")
until(lambda: hand.js("!document.getElementById('za').hidden"))
lost = buttons("#dock>button, #dock summary, #zoom button")
check("a selected receiver behind any button of the bar takes nothing from it", len(lost) >= 7 and not any(n for _, n in lost), lost)
hand.js("m.receivers[0].probe.classList.add('moving')")
lost = buttons("#dock>button, #dock summary, #zoom button")
check("nor while it is being moved", not any(n for _, n in lost), lost)
hand.js("m.receivers[0].probe.classList.remove('moving')")
state = lambda id, page=hand: page.js(f"[document.getElementById('{id}').getAttribute('aria-pressed'), document.getElementById({{ actb: 'act', kitb: 'kit', savedb: 'marks', memb: 'mem', chatb: 'chat' }}['{id}']) !== null]")
def reach(id):
    """Where a button is, after opening the menu it lies in."""
    if hand.js(f"!!document.getElementById('{id}').closest('#findm:not([open])')"):
        hand.click(*hand.middle("#findm summary"))
        time.sleep(0.05)
    return hand.middle(f"#{id}")


clicked = {}
for id in ("actb", "kitb", "savedb", "memb", "chatb"):
    was = state(id)
    hand.click(*reach(id))
    opened = state(id)
    hand.click(*reach(id))
    clicked[id] = [was, opened, state(id)]
check("a click on its middle opens the window and says so, another closes it", all(v == [["false", False], ["true", True], ["false", False]] for v in clicked.values()), clicked)
hand.js("m.receivers[0].probe.classList.add('moving'); v.showAll(); m.tune(m.receivers[0], 3750)")
order = hand.js("""(() => { const z = (s) => +getComputedStyle(document.querySelector(s)).zIndex || 0;
    return z('.probe.moving') < z('#lasso') && z('.probe.moving') < z('#tip') && z('.probe.moving') < z('#aim') && getComputedStyle(document.getElementById('scope')).isolation === 'isolate' && document.elementFromPoint(...(() => { const q = m.receivers[0].probe.querySelector('.hd').getBoundingClientRect(); return [q.x + 8, q.y + 8] })()).closest('.hd') !== null })()""")
check("its tag, the box and the tip still lie on the waterfall in their order", order)
hand.js("m.receivers[0].probe.classList.remove('moving')")
hand.press("#vg")
time.sleep(0.6)
lost = buttons("#mapbar > button, #dock>button, #dock summary")
check("nor from the map's buttons", len(lost) >= 8 and not any(n for _, n in lost), lost)
hand.press("#vw")
hand.js("m.receivers[0].x = 100; import('/windows.js').then((w) => { window.w = w; w.place(m.receivers[0]); })")
hand.js("m.tune(m.receivers[0], 3900)")
had = hand.count("#wires *")
hand.press(".pan .cl")
check("removing the last receiver takes its connecting line along", had == 3 and hand.count("#wires *") == 0, [had, hand.count("#wires *")])

# Windows that find no free place.
hand.js("m.clearReceivers(); m.add({ shade: false, mode: 'LSB', f: 3700 }); m.add({ shade: false, mode: 'FT8', f: 3573 }); 0")
for id in ("actb", "kitb", "savedb"):
    hand.click(*reach(id))
time.sleep(0.4)
corners = "[...document.querySelectorAll('.pan')].map((e) => [e.id || e.getAttribute('aria-label'), e.offsetLeft, e.offsetTop, e.offsetWidth, e.offsetHeight])"
titles = """[...document.querySelectorAll('.pan header')].map((h) => { const q = h.getBoundingClientRect(); let n = 0, all = 0;
    for (let x = q.left + 4; x < q.right - 4; x += 6) { all++; if (h.contains(document.elementFromPoint(x, q.top + 18))) n++; } return [h.parentNode.id || h.parentNode.getAttribute('aria-label'), n / all]; })"""
places, shown = hand.js(corners), hand.js(titles)
check("three windows opened one after another have three places", len({(x, y) for _, x, y, *_ in places}) == 5, places)
check("and no title bar is hidden", len(shown) == 5 and all(part > 0.5 for _, part in shown) and all(part > 0.95 for name, part in shown if not name.startswith("Receiver")), [shown, places])
hand.shot("three-windows")
hand.js("w.tidy((r) => 0)")
first = hand.js(corners)
hand.js("w.tidy((r) => 0)")
check("tidying twice changes nothing", first == hand.js(corners), [first, hand.js(corners)])
hand.js("(() => { const [a, b] = ['act', 'kit'].map((id) => w.sides.find((s) => s.el.id === id)); w.raise(a); b.x = a.x; b.y = a.y; w.place(b); w.raise(b); })()")
top = lambda: hand.js("+document.getElementById('act').style.zIndex > +document.getElementById('kit').style.zIndex")
under = top()
hand.click(*reach("actb"))
raised = [under, top(), hand.count("#act")]
hand.click(*reach("actb"))
check("the button of a window that lies underneath raises it, and closes it only from the top", raised == [False, True, 1] and hand.count("#act") == 0, [raised, hand.count("#act")])
for id in ("kitb", "savedb"):
    hand.click(*reach(id))
hand.call("Emulation.setDeviceMetricsOverride", width=1024, height=560, deviceScaleFactor=1, mobile=False)
time.sleep(0.4)
for id in ("actb", "kitb", "savedb"):
    hand.js(f"document.getElementById('{id}').click()")
time.sleep(0.4)
places = [p for p in hand.js(corners) if not p[0].startswith("Receiver")]
check("on a short screen, too, no window opens exactly on another", len(places) == 3 and all(abs(p[1] - q[1]) >= 28 or abs(p[2] - q[2]) >= 28 for i, p in enumerate(places) for q in places[:i]), places)
hand.clean("buttons and windows")
hand.call("Page.navigate", url="about:blank")  # or it would go on saving its own layout

def touch(page, kind, *points):
    page.call("Input.dispatchTouchEvent", type=kind, touchPoints=[{"x": x, "y": y, "id": i} for i, x, y in points])
def tap(page, x, y):
    touch(page, "touchStart", (0, x, y))
    touch(page, "touchEnd")
def swipe(page, x, y, dx, dy, steps=12):
    touch(page, "touchStart", (0, x, y))
    for n in range(1, steps + 1):
        touch(page, "touchMove", (0, x + dx * n / steps, y + dy * n / steps))
        time.sleep(0.016)
    touch(page, "touchEnd")
def handheld(width, height, layout, more=""):
    page = Page("icon.svg", width=width, height=height, store=f'{{"theme":"plain",{more}"layouts":{{"80m":{layout}}}}}')
    page.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=True)
    page.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
    page.go()
    until(lambda: page.count(".pan") == layout.count("mode"))
    page.js("Promise.all(['/receivers.js', '/view.js', '/clock.js'].map((p) => import(document.querySelector('script[type=module]').src.replace('/main.js', p)))).then(([m, v, c]) => { Object.assign(window, { m, v, c }); })")
    time.sleep(0.5)
    return page
# Lowest frequency, width, seconds back, receivers and where the page is.
state_of = lambda page: page.js("[v.view.lo, v.view.w, c.secondsAgo(), m.receivers.map((r) => +r.f.toFixed(4)), scrollY, m.receivers.map((r) => r.vol)]")
freq = lambda page, x: page.js(f"v.freqAt({x})")

for name, width, height in (("a phone", 390, 844), ("a tablet", 820, 1180)):
    held = handheld(width, height, '[{"shade":false,"mode":"LSB","f":3700}]')
    y = held.middle("#fall")[1]
    before = state_of(held)
    a, b = width * .3, width * .6
    under = [freq(held, a), freq(held, b)]
    touch(held, "touchStart", (0, a, y))
    touch(held, "touchMove", (0, a + 3, y + 2))
    touch(held, "touchStart", (0, a, y), (1, b, y))
    for n in range(1, 11):
        touch(held, "touchMove", (0, a - 6 * n, y - n), (1, b + 9 * n, y + n))
    time.sleep(0.15)
    per = held.js("v.perPixel()")
    off = [abs(freq(held, a - 60) - under[0]) / per, abs(freq(held, b + 90) - under[1]) / per]
    after = state_of(held)
    check(f"on {name} two fingers zoom, and each stays on its own frequency", abs(after[1] / before[1] - (b - a) / (b - a + 150)) < .01 and max(off) < 1.5, [before, after, off])
    touch(held, "touchEnd", (0, a - 60, y - 10))
    time.sleep(0.15)
    stays = state_of(held)
    touch(held, "touchMove", (1, b + 80, y + 10))
    time.sleep(0.15)
    slid = held.js("v.view.lo") - stays[0]
    touch(held, "touchEnd")
    time.sleep(0.5)
    done = state_of(held)
    check(f"lifting one finger on {name} makes nothing jump, and the other goes on sliding", stays[:2] == after[:2] and abs(slid / per - 10) < 1.5 and done[1] == after[1], [after, stays, slid / per, done])
    check(f"and on {name} nothing was opened, tuned or taken back in time", done[2:] == before[2:], [before, done])
    held.shot(f"zoomed-{width}")
    if width < 760:
        q = held.js("(() => { const q = document.getElementById('za').getBoundingClientRect(), s = document.getElementById('scope').getBoundingClientRect(); return [q.width, q.height, q.top > s.top && q.bottom < s.bottom] })()")
        check("a zoomed phone shows the way back to the full band, big enough for a thumb", q[0] >= 44 and q[1] >= 44 and q[2], q)
        tap(held, *held.middle("#za"))
        time.sleep(0.4)
        check("which works, and then goes away", state_of(held)[:2] == before[:2] and held.js("document.getElementById('za').offsetHeight") == 0, state_of(held))
    # Starting on a receiver's own strip, whose drag has to let go.
    held.js("m.tune(m.receivers[0], 3700.3); v.look(3680, 40)")
    time.sleep(0.2)
    before, x = state_of(held), held.x_of(3700.3 - 1)
    on_strip = held.js(f"document.elementFromPoint({x}, {y}).className")
    touch(held, "touchStart", (0, x, y))
    for n in (4, 8, 12):
        touch(held, "touchMove", (0, x + n, y))
    tuned_away = state_of(held)[3] != before[3]
    touch(held, "touchStart", (0, x + 12, y), (1, x + 92, y))
    for n in range(1, 9):
        touch(held, "touchMove", (0, x + 12 - 5 * n, y), (1, x + 92 + 5 * n, y))
    touch(held, "touchEnd")
    time.sleep(0.5)
    after = state_of(held)
    check(f"on {name} a pinch may start on a receiver's strip, and leaves it where it was", on_strip == "gb" and tuned_away and abs(after[1] - 20) < 1 and after[2:] == before[2:] and held.count(".probe.moving") == 0, [on_strip, tuned_away, before, after])
    # One tap opens, two zoom.
    held.js("v.showAll()")
    time.sleep(0.3)
    before, x = state_of(held), held.x_of(3820 - 1.4)
    spot = freq(held, x)
    tap(held, x, y)
    tap(held, x, y)
    time.sleep(0.6)
    after = state_of(held)
    check(f"on {name} a double tap zooms in on that spot and opens nothing", abs(after[1] / before[1] - .4) < .01 and abs(freq(held, x) - spot) < held.js("v.perPixel()") * 2 and after[2:] == before[2:], [before, after, spot, freq(held, x)])
    held.js("v.showAll()")
    time.sleep(0.3)
    held.js("window.pressed = []; addEventListener('click', (k) => pressed.push(k.target.id || k.target.className || k.target.tagName), true)")
    x = held.x_of(3820 - 1.4)
    tap(held, x, y)
    until(lambda: held.count(".pan") == 2, 2)
    time.sleep(0.3)
    after = state_of(held)
    check(f"on {name} one tap opens the signal and presses nothing else", after[3] == [3700.3, 3820] and after[4] == before[4] and set(held.js("pressed")) <= {"scope", "fall"} and held.count(".side") == 0, [after, held.js("pressed")])
    held.clean(f"fingers on {name}")
    held.call("Page.navigate", url="about:blank")

# ---------- the tray of a phone ----------
server.station.features = ["search", "world", "captions", "digital", "chat", "gallery"]
THREE = '[{"shade":false,"mode":"LSB","f":3700,"x":700,"y":300,"w":300,"h":280},{"shade":false,"mode":"LSB","f":3820,"x":100,"y":200,"w":310,"h":290,"shade":true},{"mode":"PSK31","f":3580,"shade":true}]'
SMALLEST = """(() => { const bad = [], gone = (e, x, y) => { for (let p = e.parentElement; p; p = p.parentElement) { const s = getComputedStyle(p); if (!/auto|scroll|hidden/.test(s.overflow)) continue; const b = p.getBoundingClientRect(); if (x < b.left || x > b.right || y < b.top || y > b.bottom) return true; } };
    for (const e of document.querySelectorAll('button,summary,select,input,[role=slider]')) {
        if (e.id === 'tl' && !document.documentElement.classList.contains('timed')) continue; // a line that opens when a finger comes near
        const at = e.closest('.lv') ?? e, b = at.getBoundingClientRect(), x = b.x + b.width / 2, y = b.y + b.height / 2;
        if (!e.checkVisibility({ visibilityProperty: true }) || !b.width || gone(at, x, y)) continue;
        const top = document.elementFromPoint(x, y), who = e.id || e.getAttribute('aria-label') || e.textContent || e.className;
        if (b.width < 40 || b.height < 40) bad.push(`${who} is ${Math.round(b.width)} x ${Math.round(b.height)}`);
        else if (!at.contains(top)) bad.push(`${who} lies under ${top?.id || top?.className || top?.tagName}`);
        if (!(e.getAttribute('aria-label') || e.textContent || e.labels?.[0]?.textContent || '').trim()) bad.push(`${who} has no name`);
    }
    return bad; })()"""
# The same for what lies in one part of the page.
within = lambda id: SMALLEST.replace("document.querySelectorAll('", f"document.getElementById('{id}').querySelectorAll('")
SCROLLS = "(() => { scrollTo(0, 50); const e = document.scrollingElement, n = [scrollY, e.scrollHeight - innerHeight, e.scrollWidth - innerWidth]; scrollTo(0, 0); return n })()"
# How much of the band can be seen, from under the top bar to whatever lies over it.
SEEN = """(() => { const s = document.getElementById('scope').getBoundingClientRect(), x = s.left + s.width / 2; let y = s.top; while (y < s.bottom && document.elementFromPoint(x, y)?.closest('#scope,#empty')) y += 4; return (y - s.top) / s.height })()"""
letter = "document.querySelector('.pan.sel .nm').textContent"
tray = lambda page: page.js("document.getElementById('bench').getBoundingClientRect().top")
def press(page, selector):
    tap(page, *page.middle(selector))
    time.sleep(0.45)
WINDOWS = {"savedb": "marks", "actb": "act", "kitb": "kit", "chatb": "chat", "memb": "mem", "galb": "gallery"}
def open_window(page, button):
    for menu in ("more", "findm"):
        if page.js(f"!!document.getElementById('{button}').closest('#{menu}')"):
            press(page, f"#{menu} summary")
    page.js(f"document.getElementById('{button}').scrollIntoView({{ block: 'nearest' }})")
    press(page, f"#{button}")

for width, height in ((320, 568), (390, 844), (844, 390), (820, 1180)):
    size = f"{width} x {height}"
    held = handheld(width, height, THREE)
    held.js("document.querySelector('#hello .go')?.click()")
    time.sleep(0.6)
    held.shot(f"tray-{width}")
    check(f"at {size} the page never scrolls", held.js(SCROLLS) == [0, 0, 0], held.js(SCROLLS))
    check(f"at {size} every control is big enough for a finger, has a name and nothing over it", held.js(SMALLEST) == [], held.js(SMALLEST))
    if width == 820:
        check("on a tablet the windows float where they were", held.js("[...document.querySelectorAll('.pan')].map((p) => getComputedStyle(p).position)") == ["absolute"] * 3 and held.count(".framed") == 0)
    else:
        words = held.js("[...document.querySelectorAll('#dock>button, #dock summary')].filter((b) => b.offsetWidth).map((b) => { const q = b.getBoundingClientRect(); return [b.textContent, q.left >= 0 && q.right <= innerWidth && b.scrollWidth <= b.clientWidth + 1] })")
        check(f"at {size} the five actions are in sight with their words", len(words) == 5 and words[-1][0] == "Captions" and all(fits for _, fits in words), words)
        if width < 500:
            press(held, "#findm summary")
            check(f"at {size} so is all under Find", held.js(within("findm")) == [], held.js(within("findm")))
            press(held, "#findm summary")
            press(held, "#bands summary")
            check(f"at {size} and every band", held.js(within("bands")) == [], held.js(within("bands")))
            press(held, "#bands summary")
        for button, window in WINDOWS.items():
            open_window(held, button)
            until(lambda: held.count(".side") == 1)
            time.sleep(0.3)
            seen = held.js(SEEN)
            check(f"at {size} {window} opens in the tray, alone, and leaves the band in sight", held.js("[...document.querySelectorAll('.side')].map((s) => s.id)") == [window] and seen >= .4, [held.js("[...document.querySelectorAll('.side')].map((s) => s.id)"), seen])
            if window in ("marks", "act", "kit"):
                check(f"at {size} all in {window} is big enough", held.js(SMALLEST) == [], held.js(SMALLEST))
            held.shot(f"tray-{width}-{window}")
        press(held, ".side .cl")
        check(f"at {size} closing it brings the receiver back", held.count(".side") == 0 and held.js(f"(() => {{ const b = document.querySelector('.pan.sel .fr').getBoundingClientRect(); return !!document.elementFromPoint(b.x + 9, b.y + 9)?.closest('.pan.sel') }})()"))
    check(f"at {size} the page still doesn't scroll", held.js(SCROLLS) == [0, 0, 0], held.js(SCROLLS))
    held.clean(f"a screen of {size}")
    held.call("Page.navigate", url="about:blank")

for width, height in ((820, 1180), (768, 1024), (667, 375), (568, 320)):
    size = f"{width} x {height}"
    held = handheld(width, height, THREE)
    held.js("document.querySelector('#hello .go')?.click()")
    held.js("v.look(3780, 40)")
    until(lambda: held.js("document.getElementById('za').checkVisibility()"))
    time.sleep(0.4)
    check(f"at {size} zoomed in nothing lies over another control", held.js(SMALLEST) == [], held.js(SMALLEST))
    held.shot(f"zoomed-{width}")
    held.press("#vg")
    until(lambda: held.count(".world #daybar .seg button"))
    if width < 600:
        held.js("document.getElementById('capx').click()")
    time.sleep(0.4)
    check(f"at {size} nor in World", held.js(SMALLEST) == [], held.js(SMALLEST))
    if width > 760:
        gap = held.js("document.getElementById('mapbar').getBoundingClientRect().left - document.getElementById('dock').getBoundingClientRect().right")
        check(f"at {size} the map's buttons leave the actions room", gap >= 4, gap)
    held.shot(f"world-{width}")
    held.call("Page.navigate", url="about:blank")

held = handheld(390, 844, THREE)
held.js("document.querySelector('#hello .go')?.click()")
time.sleep(0.6)
y = held.middle(".pan.sel header")[1]
check("the tray begins low, with the receiver that is selected", held.js(letter) == "C" and 844 - tray(held) < 200 and held.js("document.querySelectorAll('#dots i').length") == 3, [held.js(letter), tray(held)])
swipe(held, 60, y, 280, 3)
check("swiping it goes to the receiver beside it", bool(until(lambda: held.js(letter) == "B", 3)) and held.js("document.querySelector('.probe.sel .hd b').textContent") == "B", held.js(letter))
time.sleep(0.3)
press(held, ".probe:not(.sel) .hd")
check("and touching a tag brings its receiver up", bool(until(lambda: held.js(letter) == "A" and held.js("document.getElementById('bench').scrollLeft") == 0, 3)), held.js(letter))
low = tray(held)
check("what the low tray hides is hidden from the keyboard, too", held.js("(() => { const b = document.querySelector('.pan.sel .so'); b.focus(); return document.activeElement !== b })()"))

# ---------- a receiver on the whole screen ----------
whole = lambda page=None: (page or held).js("!document.getElementById('whole').hidden")
quiet = lambda: held.js("document.getElementById('whole').classList.contains('quiet')")
look = lambda: held.js("m.receivers[0].look")
band_now = state_of(held)[:2]
touch(held, "touchStart", (0, 195, y - 14))
for n in range(1, 13):
    touch(held, "touchMove", (0, 195, y - 14 - 10 * n))
    time.sleep(0.016)
half = tray(held)
touch(held, "touchEnd")
time.sleep(0.6)
check("the tray follows a finger up, and then the receiver has the whole screen", 60 < low - half < 100 and whole() and held.js("(() => { const b = document.querySelector('#whole>.pic canvas').getBoundingClientRect(); return [b.x, b.y, b.width, b.height] })()") == [0, 0, 390, 844], [low, half])
check("with nothing too small or hidden on it", held.js(within("whole")) == [], held.js(within("whole")))
held.shot("whole-phone")
closed_of = lambda page: page.js("['.bar', '#desk', '#time', '#capt', '#whole'].map((s) => document.querySelector(s).inert)")
closed = lambda: closed_of(held)
check("nor can the keyboard get to what lies behind it, but to the captions", closed() == [True, True, True, False, False], closed())
f = state_of(held)[3][0]
swipe(held, 300, 400, -160, 4)
time.sleep(0.4)
check("swiping sideways changes the picture and tunes nothing", look() == "landscape" and state_of(held)[3][0] == f, [look(), state_of(held)])
swipe(held, 100, 400, 160, 4)
time.sleep(0.4)
check("and back", look() == "waterfall", look())
x, y = held.middle("#tune")
swipe(held, x, y + 20, -100, 2)
time.sleep(0.3)
there = state_of(held)[3][0]
check("sliding the strip tunes, and ends on a round number", abs(there - f - 3) < 1.1 and there == round(there), [f, there])
press(held, "#tune button:last-child")
check("the buttons beside it go a small step", abs(state_of(held)[3][0] - there - .1) < 1e-6, state_of(held)[3])
press(held, "#tune button")
check("both ways", abs(state_of(held)[3][0] - there) < 1e-6, state_of(held)[3])
x, y = held.middle("#tune")
swipe(held, x, y, 3, -90)
time.sleep(0.4)
check("pulling the strip up shows the controls", held.js("['.face .lv', '.tools', '.mo', '.fr', 'select'].every((s) => document.querySelector('#whole .pan ' + s).checkVisibility({ visibilityProperty: true }))"))
press(held, "#whole .mo")
check("all of them, each big enough", held.js(within("whole")) == [], held.js(within("whole")))
held.shot("whole-controls")
press(held, "#whole .mo")
x, y = held.middle("#whole .face .lv")
swipe(held, x, y, 40, 3)
b = held.js("(() => { const q = document.querySelector('#whole .face .lv').getBoundingClientRect(); return [q.left, q.width] })()")
check("the volume goes to where the finger is", abs(state_of(held)[5][0] - (x + 40 - b[0]) / b[1] * 100) < 2, [state_of(held), b, x])
tap(held, 195, 250)
time.sleep(0.3)
check("a touch on the picture puts them away", not held.js("document.querySelector('#whole .sheet').classList.contains('up')") and not quiet())
check("after a few seconds only the frequency stays", bool(until(quiet, 6)) and held.js("getComputedStyle(document.querySelector('#whole .who')).pointerEvents") == "none")
time.sleep(0.5)
held.shot("whole-quiet")
tap(held, 195, 250)
check("and a touch brings the rest back", bool(until(lambda: not quiet(), 1)))
press(held, "#whole .lk")
check("the picture can be chosen from all of them, which move, and all colors", held.count("#looks .thumbs canvas") == 6 and held.count("#looks .ramps button") == 12 and held.js("[...document.querySelectorAll('#looks canvas')].every((c) => c.width > 100)"))
held.shot("whole-looks")
press(held, "#looks [data-look=orbit]")
check("and it changes at once", look() == "orbit" and held.count("#looks:not([hidden])") == 1, look())
tap(held, 195, 250)
time.sleep(0.3)
check("a touch beside them only closes them", held.count("#looks:not([hidden])") == 0 and whole() and not quiet())
held.js("m.receivers[0].acts.look('waterfall')")
swipe(held, 195, 250, 6, 200)
time.sleep(0.5)
check("pulling it down leads back to the band, as it was", not whole() and held.count("#bench .pan") == 3 and held.js(letter) == "A" and state_of(held)[:2] == band_now and held.js("!!document.querySelector('.pan.sel .in>.pic canvas')"), [state_of(held), band_now, whole(), held.count("#bench .pan"), held.js(letter), held.js("!!document.querySelector('.pan.sel .in>.pic canvas')")])
check("which can be reached again", closed() == [False] * 5, closed())
check("in the receiver's own place", held.js("[...document.querySelectorAll('#bench .pan .nm')].map((b) => b.textContent)") == ["A", "B", "C"])
press(held, ".pan.sel .ex")
here = held.js("location.href.split('#')[0]")
held.js("history.back()")
check("and so does the way back of the phone, without leaving the page", bool(until(lambda: not whole(), 2)) and held.js("location.href.split('#')[0]") == here and held.count(".pan") == 3)
# Taken away from there, on a page of its own, since the others go on with all three.
thumb = handheld(390, 844, THREE)
thumb.js("document.querySelector('#hello .go')?.click()")
time.sleep(0.6)
thumb.js("m.receivers[0].acts.whole()")
time.sleep(0.5)
check("a receiver can be removed there without looking for it", thumb.js("(() => { const b = document.querySelector('#whole .rm'); return [b.textContent, b.ariaLabel] })()") == ["Remove", "Remove receiver A"])
thumb.shot("whole-remove")
press(thumb, "#whole .rm")
time.sleep(0.4)
check("which leads back to the band and the others", not whole(thumb) and thumb.count("#bench .pan") == 2, thumb.count("#bench .pan"))
press(thumb, "#toast button")
check("and can be undone", bool(until(lambda: thumb.count("#bench .pan") == 3, 2)), thumb.count("#bench .pan"))
thumb.clean("removing a receiver on a phone")

# What a receiver on the whole screen says or opens. Everything is touched where it is seen, so whatever is covered fails.
def on_top(page, selector):
    """True, or what is in the way of a finger."""
    return page.js(f"""(() => {{ const e = document.querySelector({selector!r}); if (!e) return 'not there';
        if (e.closest('[inert]')) return 'out of reach'; const b = e.getBoundingClientRect(), top = document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2);
        return b.width > 0 && (e.contains(top) || `under ${{top?.id || top?.className || top?.tagName}}`) }})()""")
def enlarge(page, n=0, up=False):
    page.js(f"m.receivers[{n}].acts.whole()")
    time.sleep(0.5)
    if up:
        x, y = page.middle("#tune")
        swipe(page, x, y, 3, -90)
        time.sleep(0.4)
def type_key(page, key, code):
    page.call("Input.dispatchKeyEvent", type="keyDown", key=key, windowsVirtualKeyCode=code, **({"text": "\r"} if key == "Enter" else {}))
    page.call("Input.dispatchKeyEvent", type="keyUp", key=key, windowsVirtualKeyCode=code)
    time.sleep(0.3)
def write(page, words):
    page.call("Input.insertText", text=words)
    time.sleep(0.3)
MARKS = '"marks":[{"n":"My friends","f":3820,"mode":"LSB","id":"a"},{"n":"Over there","f":7150,"mode":"LSB","id":"b"}],'
focus = lambda page: page.js("(() => { const e = document.activeElement; return e.closest('#whole') ? 'whole' : e.closest('#goto') ? 'goto' : e.getAttribute('aria-label') || e.id || e.tagName })()")
LOCKED = THREE.replace('"f":3700,', '"f":3700,"lock":true,')
server.station.features = ["chat", "search"]
big = handheld(390, 844, LOCKED, MARKS)
big.js("document.querySelector('#hello .go')?.click()")
time.sleep(0.6)
enlarge(big)
press(big, "#tune button:last-child")
check("a locked receiver says so over the whole screen, and offers to unlock it", big.said().startswith("Receiver A is locked to 3.7000") and on_top(big, "#toast button") is True and big.text("#toast button") == "Unlock" and state_of(big)[3][0] == 3700, [big.said(), on_top(big, "#toast button"), big.text("#toast button"), state_of(big)[3]])
check("which the key for Undo doesn't do", big.js("import('/util.js').then((u) => u.canUndo())") is False)
big.shot("whole-locked")
press(big, "#toast button")
check("one touch unlocks it, and tunes nothing", big.js("m.receivers[0].lock") is False and big.said() == "Receiver A is unlocked" and state_of(big)[3][0] == 3700 and whole(big), [big.said(), state_of(big)[3]])
press(big, "#tune button:last-child")
check("and then it can be tuned", abs(state_of(big)[3][0] - 3700.1) < 1e-6, state_of(big)[3])
big.js("import('/util.js').then((u) => u.toast('Something was removed', () => { window.undone = true; }))")
time.sleep(0.3)
check("Undo lies above it, too", on_top(big, "#toast button") is True and big.text("#toast button") == "Undo", on_top(big, "#toast button"))
session(server).text("error", about=None, message="Your time here ends in 5 minutes, so that others get a turn. You can come back 15 minutes later.")
until(lambda: big.js("!document.getElementById('notice').hidden"))
time.sleep(0.3)
apart = big.js("document.getElementById('toast').getBoundingClientRect().top - document.getElementById('notice').getBoundingClientRect().bottom")
check("and so does what stays until it was read, beside it", [on_top(big, s) for s in ("#notice span", "#notice button", "#toast button")] == [True] * 3 and apart >= 0, [[on_top(big, s) for s in ("#notice span", "#notice button", "#toast button")], apart])
check("neither on the buttons of the receiver", [on_top(big, s) for s in ("#whole .rm", "#whole .back")] == [True] * 2, [on_top(big, s) for s in ("#whole .rm", "#whole .back")])
big.shot("whole-messages")
press(big, "#toast button")
press(big, "#notice button")
check("both can be pressed", big.js("window.undone") is True and big.js("document.getElementById('notice').hidden") and whole(big))
type_key(big, "g", 71)
check("Go to opens above it, with the keyboard in it", on_top(big, "#goto input") is True and focus(big) == "goto", [on_top(big, "#goto input"), focus(big)])
write(big, "3750")
check("what it finds can be touched", on_top(big, "#goto .hits button") is True, on_top(big, "#goto .hits button"))
big.shot("whole-go-to")
type_key(big, "Escape", 27)
check("Escape closes only that, and the keyboard is back in the receiver", big.js("document.getElementById('goto').hidden") and whole(big) and focus(big) == "whole", [whole(big), focus(big)])
type_key(big, "g", 71)
write(big, "3750")
press(big, "#goto .hits button")
check("a frequency goes to the receiver that is seen", whole(big) and state_of(big)[3][0] == 3750 and focus(big) == "whole", [whole(big), state_of(big)[3], focus(big)])
type_key(big, "g", 71)
write(big, "My friends")
press(big, "#goto .hits button")
time.sleep(0.4)
check("a bookmark that another receiver is on shows that one", not whole(big) and big.js(letter) == "B" and on_top(big, ".pan.sel .fr") is True, [whole(big), big.js(letter), on_top(big, ".pan.sel .fr")])
for button, window, field in ((".kp", "marks", "#marks .mk [aria-label=Name]"), (".lo", "lg", "#lg .lr input")):
    enlarge(big, 0, up=True)
    if button == ".kp":
        press(big, "#whole .mo")
        press(big, "#whole [data-tab=tools]")
    big.js(f"document.querySelector('#whole {button}').scrollIntoView({{ block: 'nearest' }})")
    press(big, f"#whole {button}")
    time.sleep(0.4)
    check(f"what {window} opens is seen, and not behind the receiver", not whole(big) and on_top(big, f"#{window} .cl") is True and on_top(big, field) is True and closed_of(big) == [False] * 5, [whole(big), on_top(big, f"#{window} .cl"), on_top(big, field)])
    if window == "marks":
        check("with the name ready to be written", focus(big) == "Name", focus(big))
        type_key(big, "Escape", 27)
    big.shot(f"whole-then-{window}")
    press(big, f"#{window} .cl")
big.clean("what a receiver on the whole screen opens")

# ---------- renaming a bookmark, by touch and with the keyboard ----------
name_of = lambda f: big.js(f"import('/state.js').then((s) => s.store.marks.find((m) => m.f === {f}).n)")
rename = lambda f: f"#marks .mk .rn[aria-label=\"Edit {name_of(f)}\"]"
def reveal(f):
    big.js(f"document.querySelector('{rename(f)}')?.scrollIntoView({{ block: 'center' }})")
    time.sleep(0.3)
def start_renaming(f):
    reveal(f)
    press(big, rename(f))
asked = lambda: len(sent(server, lambda m: "band" in m or "ask" in m))
press(big, "#savedb")
was = [state_of(big)[3], asked(), big.text("#bands [aria-pressed=true]")]
reveal(7150)
check("a bookmark of one's own has a button to rename it", on_top(big, rename(7150)) is True and big.js(f"(() => {{ const b = document.querySelector('{rename(7150)}').getBoundingClientRect(); return Math.min(b.width, b.height) }})()") >= 44, on_top(big, rename(7150)))
check("and the owner's page has one for those for everyone, too", big.js("[...document.querySelectorAll('#marks .mk')].filter((e) => e.textContent.includes('Net')).every((e) => e.querySelector('.rn'))"))
big.shot("bookmarks-phone")
start_renaming(7150)
check("it takes the keyboard to the name", focus(big) == "Name" and big.js("document.activeElement.value") == "Over there", focus(big))
big.shot("bookmarks-rename")
write(big, "Far friends")
type_key(big, "Enter", 13)
check("Enter saves it, once", name_of(7150) == "Far friends" and big.count("#marks .mk input") == 0 and focus(big) == "Edit Far friends", [name_of(7150), focus(big)])
type_key(big, "Enter", 13)
write(big, "Nonsense")
type_key(big, "Escape", 27)
check("Escape leaves it as it was, and the window open", name_of(7150) == "Far friends" and big.count("#marks .mk input") == 0 and big.count("#marks") == 1 and focus(big) == "Edit Far friends", [name_of(7150), focus(big)])
start_renaming(7150)
write(big, "By touch")
start_renaming(3820)
check("touching elsewhere saves it, and does what was touched", name_of(7150) == "By touch" and big.js("document.activeElement.value") == "My friends", [name_of(7150), focus(big)])
type_key(big, "Escape", 27)
check("none of that opened a bookmark or asked for its band", [state_of(big)[3], asked(), big.text("#bands [aria-pressed=true]")] == was, [state_of(big)[3], asked(), was])
hint = lambda: big.js("[...document.querySelectorAll('#marks .mk')].find((e) => e.mark.f === 3820).querySelector('button').title")
check("a bookmark says when something is sent there", bool(until(lambda: hint() == "Something is being sent here now")), hint())
signals = standin.SIGNALS["80m"]
standin.SIGNALS["80m"] = [s for s in signals if abs(s[0] - 3.82e6) > 5000]
check("and no longer than that", bool(until(lambda: hint() == "", 10)), hint())
standin.SIGNALS["80m"] = signals

# ---------- a message that is refused ----------
for words_ in big.js("fetch('/chat.js').then((r) => r.text()).then((t) => JSON.parse(t.match(/REFUSALS = (\\[.*?\\])/)[1].replaceAll(\"'\", '\"')))") or []:
    check(f"the server still refuses a message with “{words_}”", any(f'"{words_}"' in (HERE.parent.parent / "crates/server/src" / f).read_text() for f in ("chat.rs", "session.rs")))
open_window(big, "chatb")
field = lambda: big.js("document.querySelector('#chat [aria-label=\"Your message\"]').value")
def send_line(words):
    press(big, '#chat [aria-label="Your message"]')
    write(big, words)
    press(big, "#chat form button:not([type])")
send_line("good  morning")
until(lambda: "good  morning" in big.text("#chat .said") or "good morning" in big.text("#chat .said"))
server.station.refuses = "That is a lot at once. Wait a moment."
send_line("too much")
check("a message that is refused is back in the field, and the page says why", bool(until(lambda: field() == "too much")) and big.said().startswith("That is a lot at once.") and "in the field" in big.said(), [field(), big.said()])
time.sleep(0.3)
big.shot("chat-refused")
big.js("document.querySelector('#chat [aria-label=\"Your message\"]').value = ''")
server.station.refuses = None
session(server).on_say = lambda name, text: None  # the answer takes a while
send_line("the first")
send_line("the second")
write(big, "written since")
del session(server).on_say
session(server).on_say("", "the first")
session(server).text("error", about=None, message="That is a lot at once. Wait a moment.")
until(lambda: "when the field is empty" in big.said())
check("what was written since stays", field() == "written since" and "when the field is empty" in big.said(), [field(), big.said()])
press(big, "#chat form button:not([type])")
check("and the right one of two comes back after it", bool(until(lambda: field() == "the second")) and "written since" in (until(lambda: "written since" in big.text("#chat .said") and big.text("#chat .said")) or ""), field())
session(server).text("error", about=None, message="Too many people are listening back right now. Here is the live radio.")
time.sleep(0.4)
check("other complaints touch nothing there", field() == "the second" and "Too many" in big.said(), [field(), big.said()])
press(big, "#chat .cl")

# ---------- how far back the search goes ----------
open_window(big, "memb")
check("the search says how much the station keeps", "at most the last 5 minutes" in big.text("#mem .hits") and "10 minutes" not in big.text("#mem"), big.text("#mem"))
write(big, "nobody")
check("also when it finds nothing", bool(until(lambda: "at most the last 5 minutes" in big.text("#mem .hits") and "nobody" in big.text("#mem .hits"))), big.text("#mem .hits"))
big.shot("search-phone")
big.clean("bookmarks, chat and search on a phone")
big.call("Page.navigate", url="about:blank")
before, server.station.bookmarks, server.station.no_guide = server.station.bookmarks, [], True
bare = handheld(390, 844, THREE, '"marks":[],')  # said outright, or another tab would bring its own back
bare.js("document.querySelector('#hello .go')?.click()")
press(bare, "#savedb")
check("without any bookmark it says where to begin, by the name of that button", bool(until(lambda: "All controls and Bookmark" in bare.text("#marks .hits"))) and bare.text(".pan .mo") == "All controls", bare.text("#marks .hits"))
bare.clean("no bookmarks")
bare.call("Page.navigate", url="about:blank")
server.station.bookmarks, server.station.no_guide = before, False
server.station.features = ["search", "world", "captions", "digital", "chat", "gallery"]
held.js("m.tune(m.receivers[0], 3700); m.pick(m.receivers[0])")
until(lambda: held.js("document.getElementById('bench').scrollLeft") == 0)
time.sleep(0.4)
# The time is a thin line until a finger comes near.
strip = lambda: held.js("[document.getElementById('time').offsetHeight, document.getElementById('live').checkVisibility({ visibilityProperty: true })]")
check("the time is a thin line", strip() == [16, False], strip())
tap(held, 200, 844 - 24)
time.sleep(0.4)
check("which opens when a finger comes near, and moves nobody", strip() == [46, True] and held.js("document.getElementById('live').ariaPressed") == "true", strip())
tap(held, 120, 844 - 24)
time.sleep(5.5)
check("it stays as long as you are back in time", strip() == [46, True] and held.js("document.getElementById('live').ariaPressed") == "false", strip())
press(held, "#live")
check("and closes some seconds after you are live again", bool(until(lambda: strip() == [16, False], 8)), strip())
# The keyboard, and those who listen to the page.
held.js("document.getElementById('findm').open = true; document.getElementById('kitb').focus()")
held.call("Input.dispatchKeyEvent", type="keyDown", key="Enter", windowsVirtualKeyCode=13, text="\r")
held.call("Input.dispatchKeyEvent", type="keyUp", key="Enter", windowsVirtualKeyCode=13)
until(lambda: held.count("#kit") == 1)
inside = held.js("document.activeElement.id")
held.key("Escape")
check("with the keyboard a window takes the focus and gives it back", inside == "kit" and held.count(".side") == 0 and held.js("document.activeElement.tagName") == "SUMMARY", [inside, held.js("document.activeElement.outerHTML.slice(0, 80)")])
open_window(held, "memb")
held.key("Escape")
check("also one from the menu", held.count(".side") == 0 and held.js("document.activeElement.closest('#findm') !== null && document.activeElement.tagName") == "SUMMARY", held.js("document.activeElement.outerHTML.slice(0, 80)") + str(held.js("[...document.querySelectorAll('.side')].map((e) => e.id)")))
held.js("document.querySelectorAll('.pan')[1].querySelector('.fr').focus()")
check("and the next receiver comes up when the keyboard gets there", bool(until(lambda: held.js(letter) == "B", 3)), held.js(letter))
# A chat that is open stays while the station does something by itself; what someone chose comes up.
press(held, "#savedb")
held.js("m.findVoice(true)")
time.sleep(0.4)
stays = held.count(".side")
held.js("m.openMark({ f: 3700.5, mode: 'LSB' })")
check("scanning leaves a window open, and choosing something shows it", stays == 1 and bool(until(lambda: held.count(".side") == 0, 2)), [stays, held.count(".side")])
# Places on a computer are none of a phone's business.
held.js("import('/state.js').then((s) => s.save())")
time.sleep(0.5)
kept = held.js("JSON.parse(localStorage.cqusdr).layouts['80m'].slice(0, 2).map((r) => [r.x, r.y, r.w, r.h])")
check("a visit with a phone leaves the places of the windows alone", kept == [[700, 300, 300, 280], [100, 200, 310, 290]], kept)
held.call("Emulation.setSafeAreaInsetsOverride", insets={"top": 47, "bottom": 34})
time.sleep(0.4)
clear = held.js("(() => { const at = (id) => document.getElementById(id).getBoundingClientRect(); return [at('sound').top, innerHeight - at('tl').bottom, innerHeight - at('time').bottom, at('desk').top] })()")
check("nothing lies under the notch or the home bar", clear[0] >= 47 and clear[1] >= 34 and clear[2] == 0 and clear[3] == 95, clear)
held.shot("tray-notch")
held.clean("the tray")

# ---------- the day ----------
fresh("owner")
server.station.features = ["world", "captions"]
# Made-up call signs. The farthest would be one that came once, out of the noise.
server.station.day = [(300, "K1ABC", "80m", "ft8", 3_574_000, 4, -7, (43.5, -74.0)), (1200, "W9XYZ", "40m", "ft8", 7_075_000, 2, -12, (47.5, 8.0)), (2000, "N0CALL", "40m", "ft8", 7_075_500, 1, -24, (-45.0, 170.0)),
                      (2400, "VK0AAA", "40m", "wspr", 7_040_100, 1, -4, None), (3 * 3600, "VK0AAA", "40m", "wspr", 7_040_100, 6, -20, (-33.5, 151.0)), (9 * 3600, "G0AAA", "80m", "ft8", 3_575_000, 3, -15, (51.5, -1.0))]
day = Page(store='{"theme":"plain","world":true,"layouts":{"80m":[]}}')
line = lambda page=day: page.text("#dayline") or ""
kept = lambda page=day: page.js("import('/map-items.js').then((m) => m.count('contacts'))")
until(lambda: "Farthest" in line())
check("World shows at once who was heard before the page was opened", kept() == 4 and line().startswith("4 stations in the last hour. Farthest: about 16,") and line().endswith("on 40 m."), [kept(), line()])
check("with the last hour first", day.js("[...document.querySelectorAll('#daybar .seg button')].map((b) => b.getAttribute('aria-pressed') + b.textContent)") == ["falseNow", "trueLast hour", "falseLast day"])
day.press("#daybar .seg button:last-child")
check("the whole day is one press away", bool(until(lambda: line().startswith("5 stations in the last day."))) and kept() == 5, [kept(), line()])
time.sleep(0.5)
day.shot("world-day")
day.press("#dayline")
check("the line flies to the farthest, which is no false one", bool(until(lambda: day.js("import('/map-view.js').then(({ cam }) => cam.lon)") > 145)) and "VK0AAA" in day.text("#about") and "on 40 m" in day.text("#about"), day.text("#about"))
day.press("#about .cl")
day.press("#daybar .seg button:first-child")
check("Now is about the last minutes", bool(until(lambda: line().startswith("1 station in the last 10 minutes."))) and kept() == 1, [kept(), line()])
day.js("""import('/map-view.js').then((m) => { m.turnTo(-75, 40); const real = CanvasRenderingContext2D.prototype.moveTo; window.starts = [];
    CanvasRenderingContext2D.prototype.moveTo = function (x, y) { if (this.canvas.id === 'world' && y === 0 && this.lineWidth === 2.5) starts.push(x); return real.call(this, x, y); }; })""")
day.js("import('/view.js').then((v) => v.look(3800, 40))")
time.sleep(1.5)
session(server).text("decoded", id=None, item={"decoder": "ft8", "at": server.station.at(session(server).now()), "freq_hz": 3.574e6, "snr_db": -3, "topic": "ham_contact",
                     "payload": {"type": "message", "text": "CQ K2NEW FN20", "from": "K2NEW", "to": None, "position": {"lat": 40.5, "lon": -75.0, "radius_km": 99, "altitude_ft": None}}})
tell("adsb", "EXA9", 41.5, -75.0)
beam = until(lambda: day.js("starts.length && [Math.min(...starts), Math.max(...starts), document.getElementById('world').clientWidth]"))
check("a line from a signal outside the view starts at the waterfall's edge", bool(beam) and 0 <= beam[0] <= beam[1] < 40, beam)
day.shot("world-beam")
day.js("import('/view.js').then((v) => v.showAll())")
check("and counts who is heard meanwhile", bool(until(lambda: line().startswith("2 stations"))), line())
day.press("#daybar .seg button:last-child")
session(server).on_ask_band("40m")
until(lambda: day.js("import('/state.js').then((m) => m.station.band.id)") == "40m")
time.sleep(1.2)
check("another band changes nothing on the map", kept() == 6 and line().startswith("6 stations"), [kept(), line()])
day.js("document.getElementById('actb').click()")
until(lambda: day.count("#act .seg button"))
day.js("document.querySelectorAll('#act .seg button')[1].click()")
earlier = lambda page=day: page.js("[...document.querySelectorAll('#act .hs.was')].map((r) => r.textContent)")
check("Stations goes on with those of earlier today, on any band", bool(until(lambda: len(earlier()) == 6)) and day.text("#act .cut") == "Earlier today" and any("K1ABC" in r and "80 m, 4 times, about 270 km northwest" in r for r in earlier()), earlier())
session(server).text("decoded", id=None, item={"decoder": "ft8", "at": server.station.at(session(server).now()), "freq_hz": 7.075e6, "snr_db": -3, "topic": "ham_contact",
                     "payload": {"type": "message", "text": "K1ABC W9XYZ -05", "from": "W9XYZ", "to": "K1ABC", "position": None}})
check("nobody is in both lists, and each row says where", bool(until(lambda: day.count("#act .hs:not(.was)") == 1)) and "km" in day.text("#act .hs:not(.was) .far") and not any("W9XYZ" in r for r in earlier()), [day.text("#act .hs:not(.was)"), earlier()])
time.sleep(0.3)
day.shot("stations-day")
day.js("document.querySelectorAll('#act .seg button')[0].click(); document.getElementById('actb').click()")

# A window that reads begins with what is known already.
moment = session(server).now()
def hears(id, words, call, ago=0, hz=7.0755e6):
    s = session(server)
    s.text("decoded", id=id, item={"decoder": "ft8", "at": server.station.at(moment - ago), "freq_hz": hz, "snr_db": -9, "topic": "ham_contact", "payload": {"type": "message", "text": words, "from": call, "to": None, "position": None}})
day.js("import('/state.js').then((m) => m.station.decoders.add('ft8'))")
hears(None, "CQ K1ABC FN33", "K1ABC", 30_000)
hears(None, "CQ W9XYZ JN47", "W9XYZ", 15_000)
hears(None, "CQ K5FAR EM12", "K5FAR", 15_000, 7.2e6)
until(lambda: day.js("import('/heard.js').then((m) => m.heard().some((e) => e.text === 'CQ K5FAR EM12'))"))
day.js("import('/receivers.js').then((m) => { window.reader = m.add({ shade: false, mode: 'FT8', f: 7074 }); })")
inside = lambda: day.js("[...window.reader.q('.tx').querySelectorAll(':scope>:not(.slot)')].map((e) => (e.classList.contains('was') ? 'was ' : '') + (e.querySelector?.('.ws')?.textContent ?? e.textContent))")
was = ["was CQ K1ABC FN33", "was CQ W9XYZ JN47", "was K1ABC W9XYZ -05", "Before you came"]
# Its own decoder may have written something below that already.
check("a window that reads isn't empty when it opens", bool(until(lambda: day.js("!!window.reader?.rid"))) and inside()[:len(was)] == was and not any(w.startswith("was ") for w in inside()[len(was):]), inside())
check("and shows the end of it", day.js("(() => { const box = window.reader.q('.tx'); return box.scrollHeight - box.scrollTop - box.clientHeight < 3 })()"))
END = "(() => { const box = window.reader.q('.tx'); return box.scrollHeight > box.clientHeight && box.scrollHeight - box.scrollTop - box.clientHeight < 3 })()"
rolled = "import('/themes.js').then((m) => { const r = window.reader; r.unrolled = 0; r.q('.tx').style.cssText = 'min-height:0;max-height:30px'; m.roll(r); m.roll(r); })"
day.js(rolled)
check("also after it was made small and opened again", day.js(END), day.js("[window.reader.q('.tx').scrollTop, window.reader.q('.tx').scrollHeight, window.reader.q('.tx').clientHeight]"))
day.js("window.reader.q('.tx').style.cssText = ''; window.reader.q('.tx').scrollTop = 1e6; import('/windows.js').then((m) => m.place(window.reader))")
until(lambda: any(r["decoder"] == "ft8" for r in session(server).receivers.values()))
number = day.js("window.reader.rid")
hears(number, "CQ W9XYZ JN47", "W9XYZ", 15_000)  # its own decoder says it once more
hears(None, "W9XYZ K1ABC -04", "K1ABC", -15_000)
hears(number, "W9XYZ K1ABC -04", "K1ABC", -15_000)
check("goes on live below, and says nothing twice", bool(until(lambda: "W9XYZ K1ABC -04" in inside())) and [w for w in inside() if "<img" not in w and "TEST" not in w and "K1ABC " != w][:5] == [*was, "W9XYZ K1ABC -04"], inside())
time.sleep(0.3)
day.shot("before-you-came")
day.js("window.reader.q('.er')?.click()")
day.js("import('/receivers.js').then((m) => m.clearReceivers())")

# The owner decides.
day.settings("kept")
check("the owner is told what is kept of whom", bool(until(lambda: day.js(day.row("Who was heard", "select") + "?.value") == "24h")) and "never what was said" in day.words("Who was heard"), day.text("#set main"))
day.shot("settings-day")
day.follow("Clear now")
day.turn("Who was heard")
check("forgetting it can be undone for a moment", "Clearing who was heard" in day.said() and server.station.volume == 1, day.said())
check("and then it is forgotten", bool(until(lambda: kept() == 0 and server.station.volume == 2, 9)), kept())
day.settings("kept")
day.fill("Who was heard", "off", "select")
check("or not kept at all", bool(until(lambda: server.station.keep["heard"] == "off")))
day.leave()
check("the line says so when nothing is known", bool(until(lambda: line() == "Nobody has said where they are yet. News comes every 15 seconds where FT8 is on.")), line())
day.clean("the day")

server.station.day = [(9 * 3600, "G0AAA", "80m", "ft8", 3_575_000, 3, -15, (51.5, -1.0))] + [(3660 + n * 60, f"K{n % 10}A{chr(65 + n // 26 % 26)}{chr(65 + n % 26)}", "40m", "ft8", 7_075_000, 2, -9, (math.sin(n) * 60, n * 7 % 360 - 180.0)) for n in range(600)]
server.station.day_away = True
for name, wide, high in (("wide", 1440, 900), ("short", 1024, 560), ("phone", 390, 844)):
    late = Page(store='{"theme":"plain","world":true,"layouts":{"80m":[],"40m":[]}}', width=wide, height=high)
    if name == "wide":
        check("trouble with the day costs only the day", "Nobody has said" in (until(lambda: line(late)) or "") and until(lambda: server.station.day_asked), line(late))
        late.clean("a day that can't be had")
        server.station.day_away = False
        late.js("import('/day.js').then((m) => { m.forgetDay(); return m.learnDay(); })")
    check(f"{name}: after a quiet hour the whole day shows by itself", bool(until(lambda: line(late).startswith("601 stations in the last day."))), line(late))
    late.js("document.getElementById('dayline').scrollIntoView({ block: 'nearest' })")
    fits = late.js("""(() => { const box = (s) => document.querySelector(s).getBoundingClientRect(), over = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
        const line = box('#dayline'), seg = box('#daybar .seg'), bar = box('#mapbar'), globe = box('#globe'), dock = box('#dock');
        return [!over(line, seg), !over(line, bar), !over(seg, bar), !over(line, dock), !over(seg, dock), line.left >= 0 && seg.right <= innerWidth, line.bottom <= globe.bottom] })()""")
    check(f"{name}: its words and buttons have room", all(fits), fits)
    time.sleep(0.4)
    late.shot(f"world-day-{name}")
    late.js("document.getElementById('capx').click()")  # where little height is left, windows may cover it
    late.js("import('/receivers.js').then((m) => { m.add({ shade: false, mode: 'LSB', f: 3520 }); m.add({ shade: false, mode: 'LSB', f: 3980 }); })")
    if name == "phone":
        late.js("document.getElementById('actb').click()")
        check("the raised tray leaves the rest to the globe", bool(until(lambda: late.js("getComputedStyle(document.getElementById('daybar')).visibility") == "hidden")))
        late.js("document.getElementById('actb').click()")
        check("and the low one brings back who was heard", bool(until(lambda: late.js("getComputedStyle(document.getElementById('daybar')).visibility") == "visible")))
        late.call("Emulation.setDeviceMetricsOverride", width=844, height=390, deviceScaleFactor=1, mobile=True)
        late.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
        time.sleep(0.5)
        room = late.js("""(() => { const box = (s) => document.querySelector(s).getBoundingClientRect(), seg = box('#daybar .seg'), bar = box('#mapbar'), line = box('#dayline'), globe = box('#globe');
            return [bar.left - seg.right, line.top - seg.bottom, globe.bottom - line.bottom] })()""")
        check("held sideways the globe lies free between them", room[0] >= 6 and room[1] >= 60 and room[2] >= 0, room)
        late.shot("world-day-sideways")
    else:
        places = "[...document.querySelectorAll('.pan')].map((p) => { const b = p.getBoundingClientRect(); return [Math.round(b.x), Math.round(b.y), Math.round(b.bottom)] })"
        late.press("#vw")
        time.sleep(0.2)
        before = late.rest(lambda: late.js(places))  # they grow for a moment
        late.press("#vg")
        time.sleep(0.2)
        top = late.js("Math.min(document.querySelector('#dayline').getBoundingClientRect().top, document.querySelector('#daybar .seg').getBoundingClientRect().top)")
        check(f"{name}: in World no window lies on who was heard", all(b <= top for _, _, b in late.js(places)), [late.js(places), top])
        late.press("#vw")
        time.sleep(0.2)
        check(f"{name}: and back at the waterfall the windows stand where they stood", late.rest(lambda: late.js(places)) == before, [before, late.js(places)])
        late.press("#vg")
    late.clean(f"the day, {name}")
server.station.day_hides = ("40m",)
late.js("(() => { const real = performance.now.bind(performance); performance.now = () => real() + 70000; })()")
check("a band the owner takes back leaves the map as well", bool(until(lambda: kept(late) == 1 and line(late).startswith("1 station"))), [kept(late), line(late)])

# ---------- the day, played ----------
fresh("owner")
server.station.features = ["world"]
# Seconds ago, who, where. One that is heard again and again, and one on another band.
AGO = {"K1QAA": 80_000, "G4QAB": 50_000, "K6QAC": 20_000}
server.station.day = [(80_000, "K1QAA", "80m", "ft8", 3_575_000, 2, -9, (42.0, -90.0)), (50_000, "G4QAB", "40m", "ft8", 7_075_000, 2, -9, (45.0, -40.0)), (20_000, "K6QAC", "80m", "ft8", 3_575_000, 2, -9, (37.0, -110.0))]
server.station.day_on = ((86_400, 60_000, "80m"), (55_000, 45_000, "40m"), (30_000, 0, "80m"))
# And with this a page finds no graphics card at all, as in browsers without one.
NO_CARD = "(() => { const real = HTMLCanvasElement.prototype.getContext; HTMLCanvasElement.prototype.getContext = function (kind, more) { return kind === 'webgl2' ? null : real.call(this, kind, more); }; })();"
ROOM = '{"theme":"plain","world":true,"captions":false,"layouts":{"80m":[]}}'


def sun_at(ms):
    """Where the sun stands straight above, in degrees, as the Astronomical Almanac works it out."""
    n = ms / 86_400_000 + 2440587.5 - 2451545.0
    mean, g = (280.460 + 0.9856474 * n) % 360, math.radians((357.528 + 0.9856003 * n) % 360)
    ecliptic, tilt = math.radians(mean + 1.915 * math.sin(g) + 0.020 * math.sin(2 * g)), math.radians(23.439 - 4e-7 * n)
    right = math.degrees(math.atan2(math.cos(tilt) * math.sin(ecliptic), math.cos(ecliptic)))
    sidereal = (6.697375 + 0.0657098242 * (n - ((ms / 3_600_000) % 24) / 24) + 1.0027379 * ((ms / 3_600_000) % 24)) % 24 * 15
    return math.degrees(math.asin(math.sin(tilt) * math.sin(ecliptic))), (right - sidereal + 540) % 360 - 180


def high(sun, lat, lon):
    """Sine of the height of the sun above a place."""
    a, b, d = math.radians(lat), math.radians(sun[0]), math.radians(lon - sun[1])
    return math.sin(a) * math.sin(b) + math.cos(a) * math.cos(b) * math.cos(d)


def world(before=CARD, width=1440, height=900, calm=False):
    page = Page(store=ROOM, width=width, height=height, before=before)
    if calm:
        page.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}])
        page.go()
    until(lambda: page.js("import('/map-data.js').then((m) => m.haveWorld() && m.station.grid)") == "FN42")
    until(lambda: page.js("!document.getElementById('playday')?.hidden"))
    time.sleep(1.5)
    return page


on_card = lambda page: page.js("import('/globe-light.js').then((m) => m.onCard())")
facing = lambda page: page.js("import('/map-view.js').then(({ cam }) => [cam.lon, cam.lat, cam.R, cam.flat])")
moment = lambda page: page.js("import('/play-day.js').then((m) => m.moment())")
# How long ago that is. While it stands still the moment itself goes on as fast as any clock.
behind_now = lambda page: page.js("Promise.all([import('/play-day.js'), import('/clock.js')]).then(([m, c]) => c.live() - m.moment())")
def dot(lat, lon, page):
    """Where a place is on the screen."""
    return page.js(f"import('/map-view.js').then((m) => {{ const p = m.project({lon}, {lat}), b = document.getElementById('world').getBoundingClientRect(); return [p.x + b.x, p.y + b.y] }})")


lit = lambda page: page.js("""Promise.all([import('/play-day.js'), import('/map-view.js')]).then(([m]) => m.isPlaying() ? m.drawDay(document.createElement('canvas').getContext('2d'), null).map((s) => s.item.name).sort() : null)""")
clock = lambda page: page.text("#dayclock b")
# How bright the globe is at a place, from what is really on the screen: its surface and what is on it.
BRIGHT = """(async () => {
  const [{ drawWorld }, { project, cam }, { onCard }, { liveShare }] = await Promise.all([import('/world.js'), import('/map-view.js'), import('/globe-light.js'), import('/play-day.js')]);
  drawWorld(performance.now());
  const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true }), W = cam.W, H = cam.H;
  c.canvas.width = W; c.canvas.height = H;
  if (onCard()) { // its picture is gone after this moment, so it is drawn once more
    const g = document.getElementById('light').getContext('webgl2');
    g.drawArrays(g.TRIANGLES, 0, 3);
    c.drawImage(g.canvas, 0, 0, W, H);
  }
  c.drawImage(document.getElementById('world'), 0, 0, W, H);
  return %s.map(([lat, lon]) => { const p = project(lon, lat); if (!p.on || p.x < 0 || p.y < 0 || p.x >= W || p.y >= H) return null; const d = c.getImageData(p.x, p.y, 1, 1).data; return [d[0], d[1], d[2]]; });
})()"""
bright = lambda page, places: page.js(BRIGHT % json.dumps(places))


def scrub(page, share):
    b = page.js("(() => { const b = document.getElementById('dayslide').getBoundingClientRect(); return [b.x, b.y + b.height / 2, b.width] })()")
    page.click(b[0] + b[2] * share, b[1])
    time.sleep(0.25)


def daylight(page, name):
    """Sun, clock and picture at three moments of the day."""
    seas = [(lat, lon) for lat in (12, 30, 36) for lon in (-62, -50, -40, -30)]  # open sea, far from the places used here
    for share in (0.2, 0.5, 0.85):
        scrub(page, share)
        ms, drawn = page.js("import('/play-day.js').then((m) => [m.moment(), m.sunTime()])")
        sun, ours = sun_at(ms), page.js(f"import('/globe-light.js').then((m) => m.sunAt({ms}))")
        lat, lon = math.degrees(math.asin(ours[2])), math.degrees(math.atan2(ours[1], ours[0]))
        off = math.hypot(lat - sun[0], (lon - sun[1] + 540) % 360 - 180)
        wall = page.js(f"[-1500, 0, 1500].map((off) => new Date({ms} + off).toLocaleTimeString([], {{ hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }}))")  # a minute may end meanwhile
        check(f"{name}: at {share} of the day the clock and the sun agree with the sky", off < 0.1 and 0 <= drawn - ms < 2000 and clock(page).startswith(tuple(wall)), [off, clock(page), wall])
        seen = [(high(sun, *at), sum(color)) for at, color in zip(seas, bright(page, seas)) if color]
        day, night = [s for h, s in seen if h > 0.25], [s for h, s in seen if h < -0.18]
        check(f"{name}: and it is day and night where they say", len(day) + len(night) > 0 and all(s > 95 for s in day) and all(s < 50 for s in night), seen)


show = world()
check("the graphics card draws the globe, when there is one", on_card(show) and show.js("!document.getElementById('light').hidden"))
check("a button plays the day", show.text("#playday") == "Play" and show.js("getComputedStyle(document.getElementById('playbar')).display") == "none")
show.js("""(async () => { const m = await import('/play-day.js'), c = await import('/clock.js'); window.begun = null;
  (function look() { if (!m.isPlaying()) return requestAnimationFrame(look); window.begun = [c.live() - m.moment(), m.drawDay(document.createElement('canvas').getContext('2d'), null).length]; })(); })()""")
show.press("#playday")
check("it begins a day ago, with nobody", bool(until(lambda: show.js("begun"))) and show.js("begun[0]") > 86_400_000 * 0.97 and show.js("begun[1]") == 0, show.js("begun"))
# A picture that took longer than a quarter of a second counts for that much, so nobody who looked away misses a part.
speed = show.js("""import('/play-day.js').then((m) => new Promise((done) => { let from = null, was = 0, passed = 0;
  requestAnimationFrame(function next(now) { if (from == null) from = m.moment(); else passed += Math.min(250, now - was); was = now; passed > 2000 ? done((m.moment() - from) / passed) : requestAnimationFrame(next); }); }))""")
check("and goes on by itself, a day in half a minute", 2300 < speed < 3100, speed)
show.press("#mapbar button:nth-of-type(2)")
check("where buttons don't end it", show.js("import('/play-day.js').then((m) => m.isPlaying())"))
show.js("document.activeElement.blur()")
show.key(" ")
time.sleep(0.2)
held = behind_now(show)
time.sleep(0.5)
check("Space pauses", abs(behind_now(show) - held) < 10 and show.js("document.querySelector('#playbar button').title") == "Go on", [held, behind_now(show)])
show.key(" ")
time.sleep(0.4)
check("and goes on", held - behind_now(show) > 100_000)
show.js("document.querySelector('#playbar button').focus()")
show.call("Input.dispatchKeyEvent", type="keyDown", key=" ", code="Space", text=" ", windowsVirtualKeyCode=32)
show.call("Input.dispatchKeyEvent", type="keyUp", key=" ", code="Space", windowsVirtualKeyCode=32)
time.sleep(0.2)
held = behind_now(show)
time.sleep(0.4)
check("also on its own button, once", abs(behind_now(show) - held) < 10, [held, behind_now(show)])
daylight(show, "with a card")
# Not a moment too early.
seen = {}
for name, ago in AGO.items():
    share = 1 - ago / 86_400
    scrub(show, share - 0.012)
    early = lit(show)
    scrub(show, share + 0.012)
    seen[name] = (name in early, name in lit(show))
check("everyone lights up at their time and not before", all(pair == (False, True) for pair in seen.values()), seen)
scrub(show, 1 - 57_500 / 86_400)
check("the clock grows dim while no radio listened", show.js("document.getElementById('dayclock').classList.contains('silent')") and "m" not in clock(show), clock(show))
scrub(show, 1 - 50_000 / 86_400 + 0.01)
check("and names the band when one did", clock(show).endswith(", 40 m") and not show.js("document.getElementById('dayclock').classList.contains('silent')"), clock(show))
check("with two bands there is a small legend", show.js("[...document.querySelectorAll('#dayclock span')].map((e) => e.textContent)") == ["80 m", "40 m"])
scrub(show, 0.2)
check("and with one there is none", show.count("#dayclock span") == 0)
scrub(show, 0.9)
show.shot("day-played")
show.js("document.querySelector('#playbar button').click()")
show.click(*dot(45, -40, show))
check("a click on a dot stops there and says who, how far and when", bool(until(lambda: "G4QAB" in (show.text("#about") or ""))) and "km" in show.text("#about") and " on 40 m" in show.text("#about") and show.count("#about .go:not([hidden])") == 0, show.text("#about"))
held = behind_now(show)
time.sleep(0.4)
check("and it stays", abs(behind_now(show) - held) < 10, [held, behind_now(show)])
show.call("Input.dispatchMouseEvent", type="mouseMoved", x=dot(42, -90, show)[0], y=dot(42, -90, show)[1])
check("pointing at another tells about that one", bool(until(lambda: "K1QAA" in (show.text("#near") or "") and " km " in show.text("#near") and not show.js("document.getElementById('near').hidden"))), show.text("#near"))
# Nothing but contacts, for the owner too.
tell("adsb", "EXA9", 40.0, -70.0)
tell("ft8", "K9QAF", 30.0, -80.0, f=3.575e6)
time.sleep(0.4)
scrub(show, 0.995)
check("aircraft are never in it", "EXA9" not in lit(show) and len(lit(show)) == 3, lit(show))
show.key("Escape")
time.sleep(1.2)
over = lambda page: page.js("import('/play-day.js').then((m) => [m.isPlaying(), m.liveShare()])") == [False, 1]
check("Escape ends it, back to now", over(show) and abs(show.js("Promise.all([import('/play-day.js'), import('/clock.js')]).then(([m, c]) => m.sunTime() - c.live())")) < 50 and show.js("document.getElementById('about').hidden"))
check("with the whole day still to be seen", show.js("document.querySelector('#daybar .seg [aria-pressed=true]').textContent") == "Last day" and "in the last day" in line(show), line(show))
show.press("#playday")
time.sleep(0.3)
show.drag(900, 500, 960, 510)
check("a drag of the globe ends it as well", show.js("import('/play-day.js').then((m) => m.isPlaying())") is False)
time.sleep(1.1)
show.press("#playday")
show.js("document.querySelector('#playbar button').click()")
scrub(show, 0.975)
last = show.js("Promise.all([import('/play-day.js'), import('/clock.js')]).then(([m, c]) => c.live() - m.moment())")
show.js("""(async () => { const m = await import('/play-day.js'), c = await import('/clock.js'); window.gaps = []; const look = () => { gaps.push([m.isPlaying(), m.sunTime() - c.live(), m.liveShare()]); if (!(m.liveShare() === 1 && !m.isPlaying())) requestAnimationFrame(look); }; document.querySelector('#playbar button').click(); look(); })()""")
until(lambda: over(show))
gaps = show.js("gaps")
steps = [abs(b[1] - a[1]) for a, b in zip(gaps, gaps[1:])]
check("left alone it ends at now, without a jump", last > 60_000 and over(show) and abs(gaps[-1][1]) < 50 and max(steps) < 86_400_000 / 30_000 * 260 and any(0 < g[2] < 1 for g in gaps), [last, max(steps), gaps[-1]])
wide = lambda page: page.js("(() => { const c = document.getElementById('world'), d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 3; i < d.length; i += 4) n += d[i] > 0; return n })()")
check("the pictures lie on the card's globe", wide(show) < 200_000, wide(show))

# The card is taken away, and given back.
show.js("window.lost = document.getElementById('light').getContext('webgl2').getExtension('WEBGL_lose_context'); lost.loseContext()")
check("when the card is taken away, the globe is drawn without", bool(until(lambda: on_card(show) is False and show.js("document.getElementById('light').hidden") and wide(show) > 200_000)), wide(show))
show.js("lost.restoreContext()")
check("and with it when it comes back", bool(until(lambda: on_card(show) and not show.js("document.getElementById('light').hidden") and wide(show) < 200_000)))

# Nothing goes on where nobody looks.
COUNT = """(() => { const g = document.getElementById('light').getContext('webgl2'); if (!g.real) { g.real = g.drawArrays; g.drawArrays = (...a) => { window.drawn++; g.real(...a); }; } window.drawn = 0; })()"""
def drawn_in_a_second():
    show.js(COUNT)
    time.sleep(1)
    return show.js("drawn")


# The better map may still be on its way back to the card.
check("a still globe isn't drawn again and again", until(lambda: drawn_in_a_second() <= 1), show.js("drawn"))
show.press("#playday")
time.sleep(0.5)
show.press("#vw")
show.js(COUNT)
time.sleep(0.6)
check("closing World ends the day and all drawing", show.js("drawn") == 0 and show.js("import('/play-day.js').then((m) => m.isPlaying())") is False, show.js("drawn"))
show.clean("the day, played")

# ---------- room for the globe ----------
show.js("import('/receivers.js').then((m) => { m.add({ shade: false, mode: 'LSB', f: 3650 }); m.add({ shade: false, mode: 'LSB', f: 3950 }); m.add({ shade: false, mode: 'USB', f: 3800 }); })")
until(lambda: show.count(".pan") == 3)
time.sleep(0.4)
where_they_are = lambda page: page.rest(lambda: page.js("import('/receivers.js').then((m) => m.receivers.map((r) => { const b = r.el.getBoundingClientRect(); return [Math.round(b.x), Math.round(b.y), Math.round(b.width), Math.round(b.height)] }))"))
kept_places = lambda page: page.js("Promise.all([import('/state.js'), import('/receivers.js')]).then(([s, r]) => { r.rememberLayout(); return s.store.layouts['80m'].map((o) => [o.x, o.y]) })")
before, kept_before = where_they_are(show), kept_places(show)
show.press("#vg")
time.sleep(1.4)
column = where_they_are(show)
check("in World receivers stand in a column at the left", len({x for x, *_ in column}) == 1 and column[0][0] < 20 and all(a[1] + a[3] <= b[1] for a, b in zip(column, column[1:])), column)
look = lambda: show.js("import('/map-view.js').then(({ cam }) => [cam.x, cam.W, cam.left])")
right = max(x + w for x, _, w, _ in column)
middle = lambda x, wide, _: abs(x - (right + wide) / 2) < 2
check("and the globe is in the middle of the rest", bool(until(lambda: middle(*look()))), [look(), right])  # it glides there
check("which is not what is kept", kept_places(show) == kept_before, [kept_before, kept_places(show)])
show.shot("world-room")
x, y = show.js("import('/receivers.js').then((m) => { const b = m.receivers[1].el.querySelector('header').getBoundingClientRect(); for (let x = b.x + 30; x < b.right; x += 2) if (!document.elementFromPoint(x, b.y + 12).closest('button,input,select')) return [x, b.y + 12]; })")
show.drag(x, y, x + 500, y + 60)
time.sleep(0.3)
moved = where_they_are(show)
show.js("import('/windows.js').then((m) => m.placeAll())")
check("one that is moved by hand stays there", moved[1][0] > 300 and where_they_are(show)[1] == moved[1] and moved[0][0] == column[0][0], moved)
show.press("#vw")
time.sleep(0.4)
check("and at the waterfall all stand where they stood", where_they_are(show) == before and kept_places(show) == kept_before, [before, where_they_are(show)])
show.press("#vg")
show.js("import('/receivers.js').then((m) => { for (const f of [3560, 3600, 3700]) m.add({ shade: false, mode: 'LSB', f }); })")
time.sleep(0.5)
crowd = sorted(b for b in where_they_are(show))
bar = show.js("document.getElementById('dayline').getBoundingClientRect().top")
check("where they don't all fit, some are rolled up", all(a[1] + a[3] <= b[1] for a, b in zip(crowd, crowd[1:])) and crowd[-1][1] + crowd[-1][3] <= bar and len({h for *_, h in crowd}) > 1, [crowd, bar])
small_one = show.js("import('/receivers.js').then((m) => m.receivers.findIndex((r) => r.el.classList.contains('shade') && r.el.getBoundingClientRect().x < 50))")
b = where_they_are(show)[small_one]
show.click(b[0] + 90, b[1] + 8)
time.sleep(0.3)
check("and a click opens it", where_they_are(show)[small_one][3] > 100, where_they_are(show))
check("which nobody sees at the waterfall", not show.js("import('/receivers.js').then((m) => m.receivers.some((r) => r.shade))"))
show.js("import('/receivers.js').then((m) => m.clearReceivers())")

# 'Globe' leads home, and a beam from beside the waterfall's view starts at its edge.
show.js("import('/map-view.js').then((m) => { m.zoomTo(3000); m.turnTo(20, -20); })")
time.sleep(1)
show.press("#mapbar button:nth-of-type(2)")
check("Globe also turns home to the station", bool(until(lambda: facing(show)[3] == 0 and abs(facing(show)[0] + 71) < 1)), facing(show))
show.js("import('/view.js').then((v) => v.look(3600, 20))")
beams = """(async () => {
  const { drawWorld } = await import('/world.js'), c = document.getElementById('world').getContext('2d'), P = CanvasRenderingContext2D.prototype, real = P.createLinearGradient, from = [];
  P.createLinearGradient = function (...a) { if (this === c) from.push(a); return real.apply(this, a); };
  await new Promise((r) => setTimeout(r, 400));
  P.createLinearGradient = real;
  return [from.length, Math.min(...from.map((a) => a[0])), Math.max(...from.map((a) => a[0]))];
})()"""
time.sleep(0.3)
tell("ft8", "K2QAG", 35.0, -80.0, f=3.9e6)
time.sleep(0.2)
came = show.js(beams)
check("a beam from beyond the view starts at its edge", came[0] > 0 and came[1] == came[2] == show.js("import('/map-view.js').then(({ cam }) => cam.W - 8)"), came)
show.clean("room for the globe")

# In a low window there isn't room for all.
low = world(NO_CARD, 1024, 430)
low.js("import('/receivers.js').then((m) => { m.clearReceivers(); m.add({ shade: false, mode: 'LSB', f: 3650 }); m.add({ shade: false, mode: 'LSB', f: 3950 }); m.add({ shade: false, mode: 'USB', f: 3800 }); })")
until(lambda: low.count(".pan:not(.leaving)") == 3)
time.sleep(0.4)
stands = lambda: [b for b in where_they_are(low) if b[3]]
edges = low.js("[document.getElementById('scope').getBoundingClientRect().top + parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--top')), document.getElementById('daybar').getBoundingClientRect().top]")
check("in a low window the column covers neither the frequencies nor the line about the day", bool(stands()) and all(edges[0] <= y and y + h <= edges[1] + 1 for _, y, _, h in stands()), [stands(), edges])
check("some have only their tags left", 0 < len(stands()) < 3, stands())
low.press(".probe:has(+ .probe) .hd")
time.sleep(0.3)
check("and pressing one brings its window back", len(low.js("import('/receivers.js').then((m) => m.receivers.filter((r) => r.f === 3650 && r.el.clientHeight > 80).map((r) => r.f))")) == 1, stands())
lost = low.js("import('/receivers.js').then((m) => m.receivers.filter((r) => r.el.style.display === 'none').map((r) => { window.lost = r; return [r.probe.querySelector('.hd').tabIndex, r.probe.querySelector('.hd').getAttribute('aria-label')] }))")
check("the keyboard reaches the tags whose window is gone, and they say what they do", len(lost) > 0 and all(t == 0 and name.startswith("Show receiver ") for t, name in lost), lost)
low.js("lost.probe.querySelector('.hd').focus(); document.activeElement.click()")
time.sleep(0.3)
check("and bring it back, with the keyboard in it", low.js("lost.el.style.display !== 'none' && lost.el.contains(document.activeElement) && lost.probe.querySelector('.hd').tabIndex === -1"))
low.clean("a low window")

# Most never open World, and don't pay for it.
idle = Page(store='{"theme":"plain"}', before=CARD)
time.sleep(2)
fetched = lambda: idle.js("performance.getEntriesByType('resource').filter((e) => e.name.includes('map-world')).length")
check("without World nothing of the globe is fetched or made ready", fetched() == 0 and on_card(idle) is False, fetched())
idle.clean("the waterfall alone")

# ---------- without a graphics card, and with little movement ----------
bare = world(NO_CARD)
check("without a card the globe is drawn, too", on_card(bare) is False and wide(bare) > 200_000 and bare.js("document.getElementById('light').hidden"))
bare.press("#playday")
bare.js("document.querySelector('#playbar button').click()")
daylight(bare, "without a card")
bare.shot("day-no-card")
bare.key("Escape")
bare.clean("without a graphics card")

still = world(NO_CARD, calm=True)
still.press("#playday")
steps = still.js("""(async () => { const m = await import('/play-day.js'), c = await import('/clock.js'), seen = []; for (const end = performance.now() + 4500; performance.now() < end;) { const hour = (m.moment() - c.live()) / 3600000 + 24; const now = Math.round(hour * 100) / 100 + 0; if (seen.at(-1) !== now) seen.push(now); await new Promise(requestAnimationFrame); } return seen })()""")
check("with little movement it goes by the hour", len(steps) in (3, 4, 5) and steps == list(range(len(steps))), steps)
still.key("Escape")
check("and ends at once", over(still))
still.clean("the day by the hour")

for name, wide_, high_ in (("short", 1024, 560), ("phone", 390, 844)):
    tiny = world(NO_CARD, wide_, high_)
    tiny.js("document.getElementById('playday').click(); document.querySelector('#playbar button').click()")
    scrub(tiny, 0.9)
    fits = tiny.js("""(() => { const box = (s) => document.querySelector(s).getBoundingClientRect(), over = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
        const bar = box('#playbar'), clock = box('#dayclock'), map = box('#mapbar'), dock = box('#dock'), globe = box('#globe');
        return [!over(bar, clock), !over(bar, map), !over(clock, map), !over(bar, dock), !over(clock, dock), bar.left >= 0 && bar.right <= innerWidth && bar.bottom <= globe.bottom] })()""")
    check(f"{name}: the clock and the line have room", all(fits), fits)
    tiny.shot(f"day-played-{name}")
    tiny.clean(f"the day played, {name}")

# ---------- grid squares and the owner's markers ----------
fresh("owner")
server.station.features = ["world"]
server.station.day = [(300, "K1QAA", "80m", "ft8", 3_575_000, 2, -9, (42.5, -73.0)), (900, "K1QAB", "80m", "ft8", 3_575_000, 2, -9, (42.5, -73.0)), (50_000, "G4QAB", "80m", "ft8", 3_575_000, 2, -9, (51.5, -1.0))]
marked = world(NO_CARD)
choice = lambda page, name: page.js(f"(() => {{ const b = [...document.querySelectorAll('#layers button')].find((b) => b.textContent.startsWith({name!r})); return b && [b.textContent, b.getAttribute('aria-pressed')] }})()")
go_to = lambda page, scale, lon, lat: (page.js(f"import('/map-view.js').then((m) => {{ m.zoomTo({scale}); m.hold({{ lon: {lon}, lat: {lat} }}, m.cam.x, m.cam.y); document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', {{ key: 'ArrowUp' }})); m.hold({{ lon: {lon}, lat: {lat} }}, m.cam.x, m.cam.y); }})"), time.sleep(0.8))
# Every word that is written on the map in one picture.
written = lambda page: set(page.js("""(async () => { const P = CanvasRenderingContext2D.prototype, real = P.fillText, all = new Set(), { drawWorld } = await import('/world.js');
  P.fillText = function (words, ...at) { if (this.canvas.id === 'world') all.add(words); return real.call(this, words, ...at); };
  document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp' })); document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown' }));
  drawWorld(performance.now()); P.fillText = real; return [...all]; })()"""))
marked.press("#mapbar [aria-controls=layers]")
check("grid squares are off until chosen, and say how many were heard today", choice(marked, "Grid") == ["Grid squares2 today", "false"], choice(marked, "Grid"))
check("without markers there is no choice of them", choice(marked, "Markers") is None and server.station.markers_asked == 0, server.station.markers_asked)
marked.js("[...document.querySelectorAll('#layers button')].find((b) => b.textContent.startsWith('Grid')).click()")
marked.key("Escape")
wholeglobe = written(marked)
check("the globe has the large ones with their two letters", "FN" in wholeglobe and all(len(w) == 2 for w in wholeglobe if w.isupper()), sorted(wholeglobe)[:20])
go_to(marked, 5000, -73, 42.5)
closer = written(marked)
check("closer there are squares with two digits more", {"FN32", "FN42", "FN31"} <= closer and "FN" not in closer, sorted(closer)[:20])
marked.shot("grid-squares")
go_to(marked, 90_000, -71.2, 42.4)
closest = written(marked)
check("and from close by those with six characters", "FN42jj" in closest, sorted(closest)[:20])
names = marked.js("import('/grid.js').then((g) => [g.nameOf(2, Math.floor((-71.06 + 180) * 12), Math.floor((42.36 + 90) * 24)), g.nameOf(1, 0, 0), g.nameOf(1, 179, 179), g.middleOf('FN42'), g.middleOf('FN42ll'), g.middleOf('ZZ99'), g.middleOf('FN42zz')])")
check("they are called what amateurs call them", names[:4] == ["FN42li", "AA00", "RR99", {"lon": -71, "lat": 42.5}] and abs(names[4]["lat"] - 42.479) < 0.001 and names[5:] == [None, None], names)
seam = marked.js("(async () => { const m = await import('/map-view.js'), { drawWorld } = await import('/world.js'); m.zoomTo(4000); m.hold({ lon: 180, lat: 10 }, m.cam.x, m.cam.y); drawWorld(performance.now()); return m.cam.lon })()")
time.sleep(0.6)
check("they go on across the date line", {"RK90", "AK00"} <= written(marked), [seam, sorted(written(marked))[:20]])

# A marker is made by pressing on the map.
go_to(marked, 20_000, -71, 42.5)
marked.press("#mapbar [aria-controls=layers]")
marked.press("#layers .own")
check("the owner gets a window to add markers", marked.count("#places") == 1 and "repeaters, clubs" in marked.text("#places .hits"), marked.text("#places"))
marked.press("#places .foot button")
marked.js("Object.assign(document.querySelector('#places form input'), { value: 'Hill <b>one</b>' })")
marked.click(*dot(42.6, -70.8, marked))
place = marked.js("document.querySelector('#places label:nth-of-type(5) input').value")
spot_ = [float(v) for v in place.split(",")]
check("pressing on the map puts it there", abs(spot_[0] - 42.6) < 0.01 and abs(spot_[1] + 70.8) < 0.01, place)
marked.shot("marker-form")
marked.js("(() => { const e = document.querySelectorAll('#places form input'); e[1].value = '146.88 MHz'; e[2].value = 'hill.example/one'; })()")
marked.press("#places .do .go")
check("and it is kept for everyone", bool(until(lambda: len(server.station.markers) == 1)) and {**server.station.markers[0], "lat": 0, "lon": 0} == {"id": 1, "name": "Hill <b>one</b>", "kind": "repeater", "note": "146.88 MHz", "link": "https://hill.example/one", "lat": 0, "lon": 0}, server.station.markers)
until(lambda: marked.count("#places .mk") == 1)
marked.press("#places .cl")
marked.click(*dot(42.6, -70.8, marked))
card = lambda page: page.js("(() => { const c = document.getElementById('about'), a = c.querySelector('a'); return c.hidden ? null : [c.querySelector('b').textContent, c.querySelector('small').textContent, c.querySelector('.words').textContent, a.hidden ? '' : a.href, a.rel, [...c.querySelectorAll('button:not([hidden])')].map((b) => b.textContent)] })()")
check("pressed, it tells what it is, as text", card(marked) == ["Hill <b>one</b>", "Repeater", "146.88 MHz", "https://hill.example/one", "noopener noreferrer", ["×", "Change"]], card(marked))
marked.shot("marker-card")
marked.press("#about>button:last-child")
marked.js("Object.assign(document.querySelector('#places form input'), { value: 'Refused' })")
marked.press("#places .do .go")
check("what the station refuses stays in the form, with the reason", bool(until(lambda: "room for 2000" in (marked.text("#toast span") or ""))) and marked.js("!document.querySelector('#places form').hidden && document.querySelector('#places form input').value === 'Refused'"), marked.text("#toast span"))
marked.js("(() => { const e = document.querySelectorAll('#places form input'); e[0].value = 'Hill two'; e[3].value = 'nowhere'; e[3].dispatchEvent(new Event('input')); })()")
marked.press("#places .do .go")
check("a place that is none is not sent", server.station.markers[0]["name"].startswith("Hill <b>") and "latitude" in marked.text("#toast span"), marked.text("#toast span"))
marked.js("(() => { const e = document.querySelectorAll('#places form input'); e[3].value = 'fn42'; e[3].dispatchEvent(new Event('input')); })()")
marked.press("#places .do .go")
check("a grid square is a place, too, and a change keeps the marker's number", bool(until(lambda: server.station.markers[0]["name"] == "Hill two")) and [server.station.markers[0][k] for k in ("id", "lat", "lon")] == [1, 42.5, -71], server.station.markers)

# A list from a file.
until(lambda: marked.count("#places .foot button"))
marked.js("""(() => { const pick = document.querySelector('#places input[type=file]'), box = new DataTransfer(); box.items.add(new File(['name,lat,lon\\n' + Array.from({ length: 1999 }, (_, i) => `Far ${i},${20 + i % 40},${i % 97}`).join('\\n')], 'list.csv')); pick.files = box.files; pick.dispatchEvent(new Event('change')); })()""")
check("a list from a file goes on the map", bool(until(lambda: "Added 1,999" in (marked.text("#toast span") or ""))) and len(server.station.markers) == 2000, marked.text("#toast span"))
check("and the window shows the owner's own first, and a part of the others", bool(until(lambda: marked.count("#places .mk") == 200)) and marked.text("#places .mk span:last-child") == "Hill two" and "1800 more" in marked.text("#places .hits"), marked.count("#places .mk"))
marked.press("#places .cl")
go_to(marked, 5000, 48, 40)
took = marked.js("""(async () => { const { drawWorld } = await import('/world.js'), { drag } = await import('/map-view.js'), c = document.getElementById('world'), took = [];
  for (let n = 0; n < 60; n++) { c.dispatchEvent(new KeyboardEvent('keydown', { key: n % 2 ? 'ArrowLeft' : 'ArrowRight' })); drag(3, 0); const from = performance.now(); drawWorld(from); took.push(performance.now() - from); await new Promise(requestAnimationFrame); }
  return took.sort((a, b) => a - b)[30] })()""")
print("     2000 markers and the grid on a moving map, milliseconds:", took)
timed("2000 markers and the grid leave time for 60 pictures a second", took < 8, took)
marked.shot("markers-many")
marked.press("#mapbar [aria-controls=layers]")
marked.press("#layers .own")
marked.press("#places .foot button:last-of-type")
check("those from files go together, and the owner's own stay", bool(until(lambda: len(server.station.markers) == 1)), len(server.station.markers))
until(lambda: marked.count("#places .mk") == 1)
marked.press("#places .rm")
until(lambda: not server.station.markers)
marked.press("#toast button")
check("one that was removed can come back", bool(until(lambda: len(server.station.markers) == 1)) and server.station.markers[0]["name"] == "Hill two", server.station.markers)
# Another page of the owner removes it while it is in the form here.
until(lambda: marked.count("#places .mk") == 1)
marked.press("#places .mk>button")
server.station.markers = []
marked.press("#places .do .go")
check("one that is gone meanwhile can't be changed, and says so", bool(until(lambda: "removed that marker" in (marked.text("#toast span") or ""))), marked.text("#toast span"))
marked.press("#places .do button")
check("and then the list doesn't show it either", bool(until(lambda: marked.count("#places .mk") == 0)), marked.text("#places .hits"))
marked.press("#places .cl")
# Three on one tower, of which only the first can show, and one from a file.
server.station.mark([{"name": n, "kind": "repeater", "lat": 42.5, "lon": -71.0} for n in ("One", "Two", "Three")])
server.station.mark([{"name": "Theirs", "kind": "receiver", "lat": 42.9, "lon": -71.6}], from_file_ms=5)
marked.press("#mapbar [aria-controls=layers]")
marked.js("[...document.querySelectorAll('#layers button')].find((b) => b.textContent.startsWith('Markers'))?.click()")
marked.press("#layers .own")
check("opening the window asks what there is now", bool(until(lambda: marked.count("#places .mk") == 4)), marked.count("#places .mk"))
marked.js("[...document.querySelectorAll('#places .rm')].find((b) => b.ariaLabel === 'Remove Theirs' || b.getAttribute('aria-label') === 'Remove Theirs').click()")
until(lambda: len(server.station.markers) == 3)
marked.press("#toast button")
check("one from a file that is put back still counts as from a file", bool(until(lambda: len(server.station.markers) == 4)) and server.station.markers[-1].get("from_file_ms") == 5, server.station.markers)
# The station takes its time, and the owner goes on with another one.
until(lambda: marked.count("#places .mk") == 4)
server.station.slow_markers = 1.5
marked.press("#places .mk>button")
marked.js("document.querySelectorAll('#places form input')[1].value = 'Slow'")
marked.press("#places .do .go")
marked.press("#places .do button")
marked.press("#places .foot button")
marked.js("document.querySelector('#places form input').value = 'Next'")
kept_ = until(lambda: any(m.get("note") == "Slow" for m in server.station.markers) and "Changed for everyone" in (marked.text("#toast span") or ""))
server.station.slow_markers = 0
check("what is written while the one before is saved stays", bool(kept_) and marked.js("!document.querySelector('#places form').hidden && document.querySelector('#places form input').value") == "Next", [kept_, marked.text("#toast span")])
marked.press("#places .do button")
marked.press("#places .cl")
marked.js("import('/map-items.js').then((m) => m.show('markers', false))")
marked.press("#mapbar [aria-controls=layers]")
marked.press("#layers .own")
check("who changes markers sees them, even if they were hidden", marked.js("import('/map-items.js').then((m) => m.shown('markers'))"))
marked.press("#places .cl")
go_to(marked, 20_000, -71, 42.5)
marked.click(*dot(42.5, -71, marked))
seen = []
for n in range(3):
    seen.append(card(marked)[0])
    marked.js("[...document.querySelectorAll('#about>button')].find((b) => b.textContent === 'Next of 3 here').click()")
check("those on the same place are shown one after the other", sorted(seen) == ["One", "Three", "Two"] and card(marked)[0] == seen[0], seen)
marked.shot("marker-next")
marked.press("#about .cl")
marked.press("#vg")
marked.press("#mapbar [aria-controls=layers]")
marked.press("#layers .own")
marked.press("#vw")
check("the window goes with the map", marked.count("#places") == 0)
# Both share what the browser keeps. Written later, the view chosen here would open there, too.
until(lambda: marked.js("JSON.parse(localStorage.getItem('cqusdr')).world === false"))
server.station.markers = [{"id": 90, "name": "Hill two", "kind": "repeater", "lat": 42.5, "lon": -71, "note": "146.88 MHz, tone 88.5. Open to all, and linked with the others on Sundays.", "link": "https://hill.example/one"}]
marked.clean("grid squares and markers")

server.station.role = "visitor"
guest = Page(store='{"theme":"plain","world":true,"captions":false,"layouts":{"80m":[]}}', width=390, height=844, before=NO_CARD)
guest.js("document.querySelector('#hello .go')?.click()")
until(lambda: guest.js("import('/markers.js').then((m) => m.allMarkers().length)") == 1)
guest.press("#mapbar [aria-controls=layers]")
check("visitors see markers and can hide them, but not change them", choice(guest, "Markers") == ["Markers1", "true"] and guest.count("#layers .own") == 0, choice(guest, "Markers"))
within = guest.js("(() => { const b = document.getElementById('layers').getBoundingClientRect(); return [b.left >= 0, b.right <= innerWidth, b.bottom <= document.getElementById('dock').getBoundingClientRect().top, Math.min(...[...document.querySelectorAll('#layers button')].map((e) => e.offsetHeight))] })()")
guest.shot("layers-phone")
guest.key("Escape")
go_to(guest, 20_000, -71, 42.5)
guest.click(*dot(42.5, -71, guest))
check("nor from the card", bool(card(guest)) and card(guest)[5] == ["×"], card(guest))
check("the choice of layers fits a phone", within[:3] == [True, True, True] and (within[3] or 0) > 0, within)
guest.clean("markers for a visitor")
server.station.role = "owner"
boss_ = Page(store='{"theme":"plain","world":true,"captions":false,"layouts":{"80m":[]}}', width=390, height=844, before=NO_CARD)
boss_.js("document.querySelector('#hello .go')?.click()")
until(lambda: boss_.js("import('/markers.js').then((m) => m.allMarkers().length)") == 1)
boss_.press("#mapbar [aria-controls=layers]")
boss_.press("#layers .own")
boss_.press("#places .foot button")
time.sleep(0.4)
save_ = boss_.js("(() => { const b = document.querySelector('#places .do .go').getBoundingClientRect(); return document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)?.textContent })()")
boss_.shot("marker-form-phone")
check("on a phone Save is in reach without scrolling", save_ == "Save", save_)
boss_.clean("adding a marker on a phone")
server.station.role = "visitor"
aside = Page(store='{"theme":"plain","world":true,"captions":false,"layouts":{"80m":[]}}', width=844, height=390, before=NO_CARD)
aside.call("Emulation.setDeviceMetricsOverride", width=844, height=390, deviceScaleFactor=1, mobile=True)
aside.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
aside.js("document.querySelector('#hello .go')?.click()")
until(lambda: aside.js("import('/markers.js').then((m) => m.allMarkers().length)") == 1)
go_to(aside, 20_000, -71, 42.5)
aside.click(*dot(42.5, -71, aside))
clear = aside.js("""(() => { const c = document.getElementById('about').getBoundingClientRect(), x = document.querySelector('#about .cl').getBoundingClientRect(), apart = (id) => { const b = document.getElementById(id).getBoundingClientRect(); return c.right <= b.left || c.left >= b.right || c.bottom <= b.top || c.top >= b.bottom; };
  return [apart('mapbar'), apart('dock') && c.bottom <= document.getElementById('globe').getBoundingClientRect().bottom, document.elementFromPoint(x.x + x.width / 2, x.y + x.height / 2)?.className] })()""")
aside.shot("marker-aside")
check("on a phone held sideways the card stays clear of the buttons", clear == [True, True, "cl"], clear)
aside.clean("markers on a phone held sideways")

# ---------- narrow screens ----------
fresh("owner")
server.station.features = ["world", "captions", "chat", "search", "gallery"]
slim = Page(store='{"theme":"plain","world":true}', height=560)
until(lambda: slim.count(".world #globe"))
sized = lambda width, height=560: (slim.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=False), time.sleep(0.15))
def apart(width):
    sized(width)
    return slim.js("document.getElementById('mapbar').getBoundingClientRect().left - document.getElementById('dock').getBoundingClientRect().right")
gaps = {w: round(apart(w)) for w in (1440, 1431, 1430, 1241, 1240, 1101, 1100, 1081, 1080, 881, 880, 861, 860, 780, 761)}
check("the map's buttons and the actions leave each other room at any width", min(gaps.values()) >= 6, gaps)
sized(1024)
slim.shot("world-short")
sized(390, 800)
slim.settings("station")
time.sleep(0.4)
seen = lambda pick: slim.js(f"(() => {{ const e = {pick}, b = e.getBoundingClientRect(); return b.left >= 0 && b.right <= document.documentElement.clientWidth && e.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)) }})()")
out = lambda: seen("document.querySelector('#set main .x')") and seen("document.querySelector('#set .back')")
check("on a phone the settings show one page, and how to leave it", slim.text("#set h3") == "Station" and not slim.js("document.querySelector('#set nav').checkVisibility()") and out())
slim.js("document.querySelector('#set main').scrollTop = 400")
check("and nothing lies over the way out", out())
check("nothing sticks out at the side", slim.js("document.querySelector('#set main').scrollWidth <= document.querySelector('#set main').clientWidth"))
slim.shot("phone-settings")
slim.clean("narrow screens")

# ---------- people, and who may come in ----------
fresh("owner")
boss = Page(store=plain)
until(lambda: boss.count(".pan") == 2)
boss.settings("people")
main = lambda: boss.text("#set main") or ""
rules = lambda: server.station.door["rules"]
check("the owner sees who else may do something, as text", bool(until(lambda: "Hana <b>H</b>" in main())) and "Signed in now" in main() and boss.count("#set main b b") == 0, main()[:300])
boss.fill("Name", "Otto <i>O</i>")
boss.fill("Pass-phrase", "short")
boss.turn("")
check("a short pass-phrase is refused, and what was typed stays", bool(until(lambda: "at least 12" in boss.said())) and boss.js(boss.row("Name") + ".value") == "Otto <i>O</i>", boss.said())
boss.fill("Pass-phrase", "")
boss.turn("")
check("without one the server makes it up, and it is shown", bool(until(lambda: "abcde-fghij-kmnpq" in (boss.text("#set .keep") or ""))) and "Otto <i>O</i>" in boss.text("#set .keep") and boss.count("#set .keep i") == 0, boss.text("#set .keep"))
boss.shot("people")
boss.undo()
check("Undo takes them away again", bool(until(lambda: len(server.station.people) == 1 and "Otto" not in boss.names().__str__())), server.station.people)
boss.fill("Name", "Otto <i>O</i>")
boss.turn("")
until(lambda: len(server.station.people) == 2)
check("somebody has a page of their own", boss.follow("Hana <b>H</b>") == "Hana <b>H</b>" and boss.count("#set h3 b") == 0)
without = lambda: server.station.people[0]["without"]
check("their page says in words what they may do", "may: change the band without a vote; remove chat messages; edit" in main(), main()[:300])
boss.turn("Remove chat messages")
check("the owner takes a right away", bool(until(lambda: without() == ["chat"] and "Hana <b>H</b> may no longer remove chat messages." in boss.said())), (without(), boss.said()))
check("and reads what is left", bool(until(lambda: "may: change the band without a vote; edit" in main())), main()[:300])
boss.shot("person-rights")
boss.undo()
check("which can be undone", bool(until(lambda: without() == [])), without())
boss.fill("Helper or owner", "owner", "select")
check("where they can be made an owner", bool(until(lambda: server.station.people[0]["rank"] == "owner")))
until(lambda: "an owner now" in boss.said())
boss.undo()
check("and a helper again", bool(until(lambda: server.station.people[0]["rank"] == "helper")))
boss.shot("person")
boss.turn("Remove them")
check("removing someone leads back to the others, and can be undone for a moment", boss.text("#set h3") == "Owners and helpers" and len(server.station.people) == 2 and "Removing Hana" in boss.said(), boss.said())
check("a pass-phrase that was shown is not shown again", boss.count("#set .keep") == 0)
check("and then they are gone", bool(until(lambda: "Hana <b>H</b>" not in boss.names() and [p["name"] for p in server.station.people] == ["Otto <i>O</i>"], 9)), main()[:300])
server.station.deeds = [{"at_ms": 1.7e12 - n * 60_000, "who": "Hana <b>H</b>", "kind": "unsaid", "what": f"Removed <i>{n}</i>", "times": 12 if n == 1 else 1} for n in range(230)]
boss.settings("deeds")
check("the owner reads what helpers did, as text", bool(until(lambda: "Removed <i>0</i>" in boss.names())) and "Hana <b>H</b>, " in main() and boss.count("#set main b b, #set main i") == 0, main()[:300])
check("and how often, if it was more than once", "Removed <i>1</i>, 12 times" in boss.names() and "Hana <b>H</b>, last " in main(), main()[:300])
check("the last hundred first", "130 more" in boss.names() and "Removed <i>100</i>" not in boss.names())
boss.turn("130 more")
check("and more on a press", bool(until(lambda: "Removed <i>199</i>" in boss.names() and "30 more" in boss.names())))
boss.shot("deeds")
boss.settings("stay")
check("nothing limits visitors by itself", rules()["listen_s"] == 0 and rules()["idle_s"] == 0 and rules()["which"] == "everyone" and "Then a pause of" not in main())
boss.fill("Listening in one go", "3600", "select")
check("the owner limits how long someone listens", bool(until(lambda: rules()["listen_s"] == 3600 and "Then a pause of" in main())), rules())
boss.fill("A page nobody touches stays connected", "7200", "select")
check("and pages nobody touches", bool(until(lambda: rules()["idle_s"] == 7200)) and rules()["listen_s"] == 3600, rules())
until(lambda: "2 hours" in boss.said())
boss.undo()
check("Undo takes back the last of them only", bool(until(lambda: rules()["idle_s"] == 0)) and rules()["listen_s"] == 3600, rules())
boss.settings("door")
boss.turn("Turn programs away")
check("programs can be let in", bool(until(lambda: rules()["robots"] is False and boss.js(boss.row("Turn programs away", "button") + ".getAttribute('aria-checked')") == "false")), rules())
give = lambda content: boss.give("List of addresses", content.encode(), "countries.bin")
check("countries need a list first", "None yet" in main() and "Let in" not in boss.names())
give("nonsense")
check("which has to be one", bool(until(lambda: "countries.py" in boss.said())), boss.said())
give("CQC1 and so on")
check("then they have names", bool(until(lambda: "From 2026-01-31" in main() and "New Zealand" in main())) and "You come from France" in main(), main()[-900:])
boss.fill("Let in", "only", "select")
check("letting nobody in is not possible", "Choose the countries" in boss.said() and rules()["which"] == "everyone" and boss.js(boss.row("Let in", "select") + ".value") == "everyone", boss.said())
boss.fill("Choose a country", "NZ", "select")
until(lambda: rules()["countries"] == ["NZ"])
boss.fill("Let in", "except", "select")
check("one is kept out", bool(until(lambda: rules()["which"] == "except" and "Kept out" in main())), rules())
boss.turn("The network you are on now")
check("and the owner's network always let in", bool(until(lambda: rules()["always"] == ["203.0.113.5"] and "You are there now" in main())), rules())
boss.shot("people-countries")
boss.clean("people")

fresh("visitor")
server.station.features = ["chat"]
server.station.lines = [{"id": 1, "name": "Someone", "text": "hello", "at_ms": 1.7e12, "owner": False}]
hana = Page(store=plain)
until(lambda: hana.count("#hello .go"))
hana.js("document.querySelector('#hello .go').click()")
hana.settings()
hana.nav("Sign in")
hana.js("(() => { const [name, key] = document.querySelectorAll('#own input'); name.value = 'Hana'; key.value = 'seven quiet geese' })()")
hana.shot("sign-in")
hana.press("#own form button")
helps = "import('/state.js').then((s) => s.isHelper() && !s.isOwner())"
check("a helper signs in by name", bool(until(lambda: hana.js(helps))), hana.text("#toast span"))
hana.settings()
listed = lambda page: page.js("[...document.querySelectorAll('#set nav button')].filter((b) => b.dataset.name).map((b) => b.dataset.name)")
check("a helper's settings are the listeners and what is their own", listed(hana) == ["Listeners", "Look", "Sound and captions", "Notifications", "Sign out"], listed(hana))
hana.leave()
hana.js("document.getElementById('chatb').click()")
session(server).text("said", lines=server.station.lines)
check("a helper can take a line out of the chat", bool(until(lambda: hana.count("#chat .said button") == 1)))
hana.js("document.getElementById('savedb').click()")
check("and look after everyone's bookmarks, but not the guide", bool(until(lambda: "Import a repeater list" in (hana.text("#marks") or hana.js("document.body.textContent")))) and "Import a shortwave guide" not in hana.js("[...document.querySelectorAll('button')].map((b) => b.textContent).join()"))
server.station.guests = {"here": [{"id": 2, "address": "203.0.x.x", "since_ms": 1e12, "owner": False, "name": None}],
                         "blocked": [["198.51.x.x", {"until_ms": None, "by": "Hana", "id": "abc"}], ["192.0.x.x", {"until_ms": None}]]}
hana.settings("radios")
check("a helper sees who listens and nothing else of the station", bool(until(lambda: "203.0.x.x" in (hana.text("#set main") or ""))) and hana.text("#set h3") == "Listeners" and hana.count("#set .sw") == 0, hana.text("#set"))
check("and takes back only what a helper did", hana.js("[...document.querySelectorAll('#set main button')].filter((b) => b.textContent === 'Let in again').length") == 1 and "By the owner" in hana.text("#set main"), hana.text("#set main"))
hana.shot("helper")
hana.nav("Sign out")
check("and signs out", bool(until(lambda: not hana.js(helps))))
hana.clean("helper")

# ---------- limits, as a visitor meets them ----------
fresh("visitor")
guest = Page(store=plain)
until(lambda: guest.count("#hello .go"))
guest.press("#hello .go")
until(lambda: guest.count(".pan") >= 1)
bar = lambda: guest.text("#notice span") if guest.js("!document.getElementById('notice').hidden") else ""
session(server).text("error", about=None, message="Your time here ends in 5 minutes, so that others get a turn. You can come back 15 minutes later.")
check("a visitor is told before their time ends, and it stays on the screen", bool(until(lambda: "ends in 5 minutes" in bar())) and guest.text("#notice button") == "All right", bar())
guest.shot("time-ends")
guest.press("#notice button")
check("until they have read it", bar() == "")
still = "Are you still there? Nobody has touched this page for a long time."
views = lambda: len(sent(server, lambda m: "columns" in m))
before = views()
session(server).text("error", about=None, message=still)
check("someone who just did something is not asked", bool(until(lambda: views() > before)) and bar() == "", bar())
guest.js("window.real = Date.now; Date.now = () => real() + 600000")
before = views()
session(server).text("error", about=None, message=still)
check("a page nobody touched asks", bool(until(lambda: "still there" in bar())) and views() == before and guest.text("#notice button") == "I am here", bar())
guest.call("Input.dispatchMouseEvent", type="mouseMoved", x=600, y=420)
check("and moving the pointer is answer enough", bool(until(lambda: views() > before and bar() == "")), bar())
guest.js("Date.now = real")
old, open_now = session(server), guest.count(".pan")
old.end("Nobody has touched this page for a long time, so it was let go to make room for others.")
check("a page that was let go says so and waits", bool(until(lambda: "let go" in bar())) and guest.text("#notice button") == "Come back", bar())
time.sleep(1.5)
check("without coming back by itself", not server.station.sessions, len(server.station.sessions))
guest.shot("let-go")
guest.press("#notice button")
check("one click returns, with the windows", bool(until(lambda: server.station.sessions and session(server) is not old and bar() == "")) and guest.count(".pan") >= open_now, (bar(), guest.count(".pan"), open_now))
until(lambda: len(session(server).receivers) >= 1)
session(server).end("This station isn't open to your country.")
check("whoever is kept out can still sign in", bool(until(lambda: "your country" in bar())) and guest.settings() == "Look")
guest.nav("Sign in")
guest.js("document.querySelector('#own [type=password]').value = 'letmein'")
guest.press("#own form button")
check("which brings them in", bool(until(lambda: guest.js("import('/state.js').then((s) => s.station.role)") == "owner" and bar() == "")), bar())
guest.settings()
guest.nav("Sign out")  # the next page is a visitor's again
until(lambda: guest.js("import('/state.js').then((s) => s.station.role)") == "visitor")
guest.clean("limits")

# ---------- several tabs ----------
fresh("owner")
server.station.features = ["search"]
old_entry = {"t": "11:11", "f": "3.7000", "m": "LSB", "n": "from before"}
one = Page(store=json.dumps({"theme": "plain", "layouts": {"80m": [], "40m": []}, "log": [old_entry, old_entry], "marks": [{"n": "Mine", "f": 3650, "mode": "LSB"}]}))
two = Page(store=None)
kept = lambda: one.js("JSON.parse(localStorage.getItem('cqusdr'))")
notes = lambda tab: tab.js("[...document.querySelectorAll('#lg .lr input')].map((e) => e.value)")
note = lambda tab, words: tab.js(f"(() => {{ const e = document.querySelector('#lg .lr input'); e.focus(); e.value = {words!r}; e.dispatchEvent(new Event('input')) }})()")
until(lambda: len(server.station.sessions) == 2)
time.sleep(0.8)  # both have saved what they started with
one.js("import('/receivers.js').then((m) => { const r = m.add({ shade: false, mode: 'LSB', f: 3700 }); r.q('.lo').click(); })")
one.js("import('/bookmarks.js').then((b) => b.keepThis({ f: 3777, mode: 'LSB' }))")
note(one, "first tab")
check("a tab saves its window, its log and its bookmark", bool(until(lambda: len(kept()["log"]) == 3 and len(kept()["marks"]) == 2 and len(kept()["layouts"]["80m"]) == 1)), kept())
two.settings("look")
two.turn("Words on the waterfall")
check("another tab saves what was changed in it", bool(until(lambda: kept()["words"] is False)))
check("and erases nothing of the first", [len(kept()["log"]), len(kept()["marks"]), len(kept()["layouts"]["80m"])] == [3, 2, 1], kept())
today = time.strftime("%Y-%m-%d", time.gmtime())
check("a log entry keeps its date", kept()["log"][0].get("d") == today and one.text("#lg h3") == today, kept()["log"][0])
two.js("document.getElementById('log').click()")
check("it shows what the first one logged, and entries from before there were dates", notes(two) == ["first tab", "from before", "from before"] and two.js("[...document.querySelectorAll('#lg h3')].map((e) => e.textContent)") == [today, "Without a date"], notes(two))
two.js("import('/logbook.js').then((l) => l.addLogEntry({ d: '2026-01-31', t: '12:00', f: '3.7000', m: 'LSB', n: 'second tab' }))")
one.js("(() => { const e = document.querySelector('#lg .lr input'); e.focus(); e.setSelectionRange(2, 2); })()")
check("an entry shows in the other tab at once", bool(until(lambda: notes(one) == ["second tab", "first tab", "from before", "from before"])), notes(one))
check("without disturbing who is writing there", one.js("[document.activeElement.value, document.activeElement.selectionStart]") == ["first tab", 2], one.js("document.activeElement.outerHTML"))
one.js("document.querySelector('#lg .lr:last-child button').click()")
check("deleting one of two alike deletes one", bool(until(lambda: notes(two) == ["second tab", "first tab", "from before"])) and len(kept()["log"]) == 3, notes(two))
one.js("import('/logbook.js').then((l) => l.addLogEntry({ t: '1', f: '1', m: 'LSB', n: 'A' }))")
two.js("import('/logbook.js').then((l) => l.addLogEntry({ t: '2', f: '2', m: 'LSB', n: 'B' }))")
check("what is written in both at the same time is kept from both", bool(until(lambda: sorted(notes(one)[:2]) == sorted(notes(two)[:2]) == ["A", "B"] and len(kept()["log"]) == 5)), (notes(one), notes(two)))
# On a slow machine a tab may save before it has seen what another just saved. Here the second one always does.
two.js("""(() => {
  const all = Storage.prototype, { getItem, setItem } = all, old = localStorage.getItem('cqusdr');
  all.getItem = () => old;
  all.setItem = function (...what) { Object.assign(all, { getItem, setItem }); window.unseen = !getItem.call(this, 'cqusdr').includes('"n":"D"'); setItem.apply(this, what); };
})()""")
one.js("import('/state.js').then((s) => { s.store.volume = 41; })")
one.js("import('/logbook.js').then((l) => l.addLogEntry({ t: '3', f: '3', m: 'LSB', n: 'C' }))")
until(lambda: len(kept()["log"]) == 6)
two.js("import('/logbook.js').then((l) => l.addLogEntry({ t: '4', f: '4', m: 'LSB', n: 'D' }))")
check("also when one writes over what it hadn't seen", bool(until(lambda: two.js("window.unseen") and sorted(notes(one)[:4]) == sorted(notes(two)[:4]) == ["A", "B", "C", "D"] and len(kept()["log"]) == 7 and kept()["volume"] == 41)), (notes(one), notes(two), kept()["volume"]))
one.js("document.querySelector('#lg .lr button').click()")
check("and what is deleted then stays deleted", bool(until(lambda: len(notes(one)) == len(notes(two)) == len(kept()["log"]) == 6)), (notes(one), notes(two)))
time.sleep(0.5)
all_of_it = two.js("localStorage.getItem('cqusdr')")
two.js("""localStorage.clear(); localStorage.setItem('cqusdr', '{"theme":"plain"}')""")
time.sleep(0.8)
check("whoever empties the store finds it empty", kept() == {"theme": "plain"}, kept())
two.js(f"localStorage.setItem('cqusdr', {all_of_it!r})")
two.js("document.getElementById('savedb').click()")
two.js("[...document.querySelectorAll('#marks .mk')].find((e) => e.textContent.includes('Mine')).querySelector('.rm').click()")
check("a bookmark removed in one is gone in both", bool(until(lambda: [m["f"] for m in kept()["marks"]] == [3777])) and bool(until(lambda: "Mine" not in one.text("#marks"))), kept()["marks"])
one.js("document.querySelector('#bands button:nth-child(2)').click()")
until(lambda: one.text("#bands [aria-pressed=true]") == two.text("#bands [aria-pressed=true]") == "40 m")
time.sleep(0.6)
two.js("import('/receivers.js').then((m) => { m.add({ shade: false, mode: 'LSB', f: 7200 }); m.pick(m.receivers[0]); })")
two.turn("Fade steady lines")
check("the windows of each band stay, whichever tab saved them", bool(until(lambda: len(kept()["layouts"]["40m"]) == 1)) and len(kept()["layouts"]["80m"]) == 1, kept()["layouts"])
two.clean("the second tab")

# ---------- keys behind the settings ----------
one.settings()
one.js("document.querySelector('#set nav button').focus()")
one.key("/")
time.sleep(0.2)
check("the key / opens nothing behind the settings", one.count("#mem") == 0)
check("which are called what they say", one.js("document.getElementById('set').ariaLabel") == "Settings")
one.press("#set main .x")
until(lambda: one.js("document.getElementById('set').hidden"))
one.js("document.activeElement.blur()")
one.key("/")
check("and Search without them", bool(until(lambda: one.count("#mem") == 1)))
one.clean("the first tab")

# ---------- both channels of broadcast FM ----------
fresh("owner")
server.station.stereo = True
both = Page(store='{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"WFM","f":3740},{"shade":false,"mode":"LSB","f":3900}]}}')
until(lambda: both.count(".pan") == 2)
both.js("window.files = []; URL.createObjectURL = (b) => { files.push(b); return 'about:blank#' }; HTMLAnchorElement.prototype.click = function () { files.push(this.download) }; 0")
both.js("import('/receivers.js').then((m) => { [window.fm, window.ssb] = m.receivers; })")
until(lambda: both.js("!!window.fm"))
asked = lambda at=both: at.js("[...document.querySelectorAll('.pan')].length") and [m["spec"]["stereo"] for m in sent(server, lambda m: "spec" in m) if m["spec"]["mode"] == "wfm"]
status = lambda: both.js("fm.q('.st').textContent")
check("both channels are asked for, and the receiver says Stereo", bool(until(lambda: status() == "Stereo")) and asked()[-1] is True, (status(), asked()))
check("only for broadcast FM", not any(m["spec"]["stereo"] for m in sent(server, lambda m: "spec" in m) if m["spec"]["mode"] == "lsb") and both.js("ssb.q('.st').textContent") == "" and both.js("ssb.q('.sb').hidden && !fm.q('.sb').hidden"))
both.js("fm.q('.mo').click(); fm.q('[data-tab=filter]').click()")
time.sleep(0.4)
check("the choice stands with the others, and is on", both.js("[fm.q('.sb').getAttribute('aria-pressed'), fm.q('.sb').checkVisibility(), fm.q('.sb').parentElement === fm.q('.wh').parentElement]") == ["true", True, True])
fits = both.js("(() => { const w = fm.el.getBoundingClientRect(); return [...fm.el.querySelectorAll('.act button')].filter((b) => b.checkVisibility()).every((b) => { const r = b.getBoundingClientRect(); return r.left >= w.left && r.right <= w.right && r.bottom <= w.bottom }) })()")
check("and fits in the window", fits)
both.shot("stereo")
both.js("fm.q('.rc').click()")
time.sleep(1.2)
server.station.stereo = False
check("when the station or the line has only one, it no longer says so", bool(until(lambda: status() != "Stereo" and both.js("import('/audio.js').then((a) => !a.inStereo(fm.rid))"))), status())
server.station.stereo = True
time.sleep(1)
both.js("fm.q('.rc').click()")
tape = until(lambda: both.js("""files.length == 2 && files[0].arrayBuffer().then((b) => {
    const v = new DataView(b), s = new Int16Array(b.slice(44)), left = [], right = []; s.forEach((x, i) => (i % 2 ? right : left).push(x));
    // Seconds in which the right is silent while the left isn't, and in which both are the same.
    const parts = Array.from({ length: Math.floor(left.length / 1200) }, (_, i) => [left, right].map((c) => Math.max(...c.slice(i * 1200, i * 1200 + 1200).map(Math.abs))));
    const step = Math.max(...left.slice(1).map((x, i) => Math.abs(x - left[i])));
    return { channels: v.getUint16(22, true), rate: v.getUint32(24, true), block: v.getUint16(32, true), size: b.byteLength === v.getUint32(40, true) + 44,
             apart: parts.filter(([l, r]) => l > 12000 && r < 600).length, same: parts.filter(([l, r]) => l > 6000 && Math.abs(l - r) < 100).length, step } })"""))
check("a recording has both channels, and the same on both sides where there was one", bool(tape) and tape["channels"] == 2 and tape["rate"] == 12000 and tape["block"] == 4 and tape["size"] and tape["apart"] >= 8 and tape["same"] >= 5, tape)
# 440 Hz of twice 9000 moves by 4150 from one sample to the next.
check("without a click where the second one goes and comes", tape["step"] < 5200, tape)
both.press("#sound")
until(lambda: both.js("import('/audio.js').then((a) => a.isOn())"))
both.js("fm.q('.sb').click()")
check("a listener can have mono", bool(until(lambda: asked()[-1] is False)) and bool(until(lambda: status() == "", 4)) and both.js("fm.q('.sb').getAttribute('aria-pressed')") == "false", (asked(), status()))
time.sleep(0.6)
both.go()
until(lambda: both.count(".pan") == 2)
check("which is remembered", bool(until(lambda: asked() and asked()[-1] is False)), asked())
both.js("import('/receivers.js').then((m) => { window.fm = m.receivers[0]; import('/audio.js').then((a) => { window.sound = a; }) })")
until(lambda: both.js("!!window.sound"))
wide = both.js("""(() => {
    const s = () => { const { left, right, wide } = sound.soundOf(fm.rid); return [left, right, wide]; };
    fm.pan = -1; sound.mix([fm]);
    const before = s(); sound.openStream(fm.rid, 70001, 100);
    return [before, s()]; })()""")
check("a receiver at one side keeps both channels there after the line was lost", wide[0][2] == 0 and wide[0] == wide[1], wide)
# A slow made-up stream, so that hours fit in a moment.
long = both.js("""(async () => {
    const tape = (minutes) => new Promise((done) => {
        sound.startTape(fm.rid, (file) => file.slice(0, 44).arrayBuffer().then((b) => done([new DataView(b).getUint16(22, true), new DataView(b).getUint32(40, true)])));
        for (const two of minutes) sound.onAudio({ stream: 70001, at: { epoch: 1, sample: 0 }, samples: new Float32Array(60000), side: two ? new Float32Array(60000).fill(.1) : null });
        sound.stopTape(fm.rid);
    });
    return [await tape(Array(9).fill(false).concat(true, false)), await tape(Array(9).fill(true))]; })()""")
check("a long recording in mono isn't cut short by a second channel", long[0] == [1, 11 * 60000 * 2], long)
check("and one in stereo ends after an hour", long[1] == [2, 7 * 60000 * 4], long)
both.clean("stereo")
# Phones: one that says it is on mobile data, one on Wi-Fi, and one that says nothing.
for line, usual, may in (("{ type: 'cellular', addEventListener() {} }", False, False), ("{ type: 'wifi', addEventListener() {} }", True, True), ("undefined", False, True)):
    fresh("owner")
    server.station.stereo = True
    pocket = Page("icon.svg", store='{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"WFM","f":3740,"more":true}]}}', before=f"Object.defineProperty(Navigator.prototype, 'connection', {{ get: () => (window.lineNow ??= {line}) }});")
    pocket.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=1, mobile=True)
    pocket.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
    pocket.go()
    until(lambda: pocket.count(".pan"))
    until(lambda: asked(pocket))
    kind = line.split("'")[1] if "'" in line else "unknown"
    check(f"a phone on a line of kind {kind} begins in {'stereo' if usual else 'mono'}", asked(pocket) and asked(pocket)[-1] is usual, asked(pocket))
    pocket.js("import('/receivers.js').then((m) => { window.fm = m.receivers[0]; })")
    until(lambda: pocket.js("!!window.fm"))
    if not usual:
        pocket.js("fm.q('.sb').click()")
        time.sleep(0.5)
        check(f"  and {'can have both' if may else 'stays so, and says why'}", asked(pocket)[-1] is may and ("save your data" in (pocket.text("#toast span") or "")) is not may, (asked(pocket), pocket.text("#toast span")))
    pocket.shot(f"stereo-phone-{kind}")
    pocket.clean(f"stereo on a phone, {kind}")

# ---------- lost sound ----------
fresh("owner")
player = Page(store='{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3700}]}}')
player.js("""(() => { window.told = []; const post = MessagePort.prototype.postMessage;
    MessagePort.prototype.postMessage = function (m, ...more) { if (m?.type === 'samples') told.push([m.lost, m.jump]); return post.call(this, m, ...more); }; })()""")
player.press("#sound")
until(lambda: player.js("told.length > 10"))
player.js("told.length = 0")
until(lambda: player.js("told.length > 25"))
check("the player hears of no loss while there is none", player.js("told.every(([lost, jump]) => lost === 0 && !jump)"), player.js("told"))
for frames in (1, 3):
    player.js("told.length = 0")
    session(server).drop_audio = frames
    until(lambda: player.js("told.some(([lost, jump]) => lost || jump)"), 3)
    time.sleep(0.3)
    check(f"{frames} lost in a row {'is' if frames == 1 else 'are'} told to the player", player.js("told.filter(([lost, jump]) => lost || jump)") == [[480 * frames, False]], player.js("told"))
player.js("told.length = 0")
session(server).drop_audio = 12
until(lambda: player.js("told.some(([lost, jump]) => lost || jump)"), 3)
check("a long hole is a new beginning instead", player.js("told.filter(([lost, jump]) => lost || jump)") == [[0, True]], player.js("told"))

# ---------- paused, or back in time, while the connection is lost ----------
state = "import('/clock.js').then((c) => [c.isLive(), c.isPaused(), c.playhead()])"
def lose(restart=False, **more):
    """The connection breaks, or the whole server starts again."""
    before = session(server)
    if restart:
        server.stop()
        time.sleep(0.3)
        Current.now = Server(PAGE, themes=options.themes, role="owner", **more)
    else:
        before.sock.shutdown(2)
    until(lambda: server.station.sessions and session(server) is not before and session(server).receivers, 15)
    time.sleep(0.6)
player.press("#pz")
time.sleep(0.4)
was = player.js(state)
lose()
now = player.js(state)
check("a paused page is still paused after a lost connection", now[:2] == [False, True] and bool(session(server).paused), now)
check("at the same moment", abs(now[2] - was[2]) < 300 and abs(session(server).paused - was[2]) < 300, (was, now, session(server).paused))
order = [next((i for i, m in enumerate(session(server).log) if key in m), 99) for key in ("on", "spec")]
check("and says so before it opens its receivers", order[0] < order[1], session(server).log)
time.sleep(1)
player.press("#pz")
check("Play goes on from there", bool(until(lambda: player.js(state)[:2] == [False, False])) and player.js(state)[2] - was[2] < 2500, player.js(state))
player.js("import('/clock.js').then((c) => c.seek(100))")
time.sleep(0.5)
lose()
ago = player.js("import('/clock.js').then((c) => c.secondsAgo())")
check("a page that was back in time goes back again", 99 < ago < 102 and 99 < session(server).back / 1000 < 102, (ago, session(server).back))
player.press("#pz")
time.sleep(0.4)
player.js("document.getElementById('toast').style.display = 'none'")
lose(restart=True, history_s=5)
check("paused at a moment the restarted station doesn't have, it stays paused and says so", player.js(state)[:2] == [False, True] and bool(session(server).paused) and "no longer kept" in player.text("#toast span") and player.js("document.getElementById('toast').style.display") == "flex", (player.js(state), player.text("#toast span")))
player.press("#live")
until(lambda: player.js(state)[0])
lose()
check("a live page is live again", player.js(state)[:2] == [True, False] and not session(server).back, player.js(state))
player.clean("reconnecting")

# ---------- a link to what is heard ----------
import standin
from datetime import datetime, timezone
fm_band = {"id": "fm", "name": "FM", "low_hz": 92.2e6, "high_hz": 92.6e6, "center_hz": 92.4e6, "rate": standin.RATE, "segments": [[92.2e6, "Broadcast"]]}
standin.BANDS.append(fm_band)
standin.SIGNALS["fm"] = [(92.4e6, -90_000, 90_000, "wfm", None, None, 30)]
stamp = lambda ago: datetime.fromtimestamp(time.time() - ago, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
door = lambda p: p.text("#hello .gift")
card = lambda p: p.text("#shared") if p.js("!document.getElementById('shared').hidden") else None
windows = lambda p: p.js("import('/receivers.js').then((m) => m.receivers.map((r) => [r.mode, r.f, r.mute]))")
audible = lambda p: [w[:2] for w in windows(p) if not w[2]]
clock = lambda p: p.js("import('/clock.js').then((c) => [c.isLive(), c.secondsAgo(), c.isPaused()])")
address = lambda p: p.js("location.hash")
bands_asked = lambda: [m for s in server.station.sessions for m in s.log if "band" in m]
toasted = lambda p: p.text("#toast span") if p.js("document.getElementById('toast').style.display") == "flex" else ""
# The headless browser has no clipboard to look into.
CLIP = "(() => { Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (words) => { window.copied = words; } } }); })()"
layout = '{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3700},{"shade":false,"mode":"LSB","f":3900}]}}'


def station_for_links(role="visitor", band="80m", **more):
    fresh(role, **more)
    server.station.ft8 = True
    if band != "80m":
        server.station.radio.go(band)
    server.station.radio.epoch["started_ms"] -= 60_000  # its memory is full, and drops the oldest


# One gives it away, another opens it.
for band, mode, khz, link, said in (("80m", "LSB", 3860, "#3860-lsb", "A voice on 3.860"), ("80m", "FT8", 3573, "#3573-ft8", "FT8 data on 3.573"), ("fm", "WFM", 92400, "#92400-wfm", "An FM station on 92.400")):
    station_for_links(band=band)
    giver = Page(store=f'{{"theme":"plain","layouts":{{"{band}":[{{"shade":false,"mode":"{mode}","f":{khz},"more":true,"tab":"tools"}}]}}}}')
    giver.js(CLIP)
    giver.js("document.querySelector('#hello .go').click()")
    until(lambda: giver.count(".pan"))
    giver.press(".pan .sh")
    until(lambda: giver.js("window.copied"))
    live_link = giver.js("copied")
    check(f"{mode}: the link says frequency and mode and nothing else", live_link == f"http://127.0.0.1:{PAGE}/{link}", live_link)
    check("and what it does", toasted(giver) == f"Copied. It opens on {khz / 1000:.3f}.", toasted(giver))
    time.sleep(1.2)
    check("the address of the page is the same", address(giver) == link, address(giver))
    giver.js("window.copied = null; import('/clock.js').then((c) => c.seek(120))")
    time.sleep(0.5)
    giver.press(".pan .sh")
    until(lambda: giver.js("window.copied"))
    past_link = giver.js("copied")
    sent_ms = datetime.strptime(past_link.partition("@")[2], "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc).timestamp()
    check("while back in time it carries the moment", past_link.startswith(live_link + "@") and 118 < time.time() - sent_ms < 123, past_link)
    check("and says for how long that is good", toasted(giver).startswith(f"Copied. Whoever opens it hears {khz / 1000:.3f} from ") and toasted(giver).endswith(", for about the next 3 minutes."), toasted(giver))
    giver.clean(f"giving {mode}")
    friend = Page(past_link.rpartition("/")[2], store=plain)
    check("the door offers it first", bool(until(lambda: friend.js("document.querySelector('#hello .go')?.classList.contains('gift')"))) and door(friend) == f"Hear what was shared with you{said}, 2 minutes ago.", door(friend))
    until(lambda: friend.count("#hello .go") > 1)
    time.sleep(1)
    check("with the usual button below", friend.count("#hello .go") > 1 and friend.count(".pan") == 0, friend.text("#hello"))
    friend.press("#hello .gift")
    until(lambda: friend.count(".pan"))
    time.sleep(1.5)
    now = clock(friend)
    check("one click opens that receiver, audible, and nothing else", windows(friend) == [[mode, khz, False]] and friend.js("import('/audio.js').then((a) => a.isOn())"), windows(friend))
    near = friend.js("import('/view.js').then((v) => [v.view.lo, v.view.w])")
    check("seen from near", near[0] <= khz <= near[0] + near[1] and near[1] <= {"LSB": 40, "FT8": 40, "WFM": 400}[mode] + .1, near)
    check("at that moment", not now[0] and abs(time.time() - now[1] - sent_ms) < 4 and abs(session(server).back / 1000 - now[1]) < 2, (now, session(server).back))
    order = [next((i for i, m in enumerate(session(server).log) if key in m), 99) for key in ("seconds_ago", "spec")]
    check("which the server hears before the receiver opens", order[0] < order[1], order)
    friend.clean(f"opening {mode}")
check("no link asked for a band", not bands_asked(), bands_asked())

# Shortly after a start nothing is dropped yet, so even the oldest moment is worth sending.
fresh("visitor", history_s=12)
young = Page(store='{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3860,"more":true,"tab":"tools"}]}}')
young.js(CLIP)
young.js("document.querySelector('#hello .go').click()")
until(lambda: young.count(".pan"))
young.js("import('/clock.js').then((c) => c.seek(9))")
time.sleep(0.5)
young.press(".pan .sh")
until(lambda: young.js("window.copied"))
check("while the station's memory still fills, a link keeps its moment", "#3860-lsb@" in young.js("copied") and "no longer" not in toasted(young) and "for " not in toasted(young), (young.js("copied"), toasted(young)))
young.clean("a young station")
# The address of one's own page, from a bookmark.
station_for_links()
own = Page("#3900-lsb", store=layout)
until(lambda: own.count(".pan") == 2)
time.sleep(1)
check("the address of what is open here anyway is no gift", card(own) is None, card(own))
own.clean("an address of one's own")

station_for_links()
friend = Page(f"#3860-lsb@{stamp(500)}", store=plain)
until(lambda: door(friend))
check("a moment that is over says so and offers now", door(friend) == "Hear 3.860 nowThat moment is no longer kept.", door(friend))
friend.shot("link-over")
friend.press("#hello .gift")
until(lambda: friend.count(".pan"))
check("which it opens live", audible(friend) == [["LSB", 3860]] and clock(friend)[0], (windows(friend), clock(friend)))

# Only what makes sense is taken, and nothing of what was written is ever shown.
future = stamp(-600)
friend.go("icon.svg")  # or it may save its own receivers over the empty layout of the next page
bad = ["#<img src=x onerror=alert(1)>", "#3860-<b>lsb</b>", "#99999999999999999999-lsb", "#NaN-lsb", "#Infinity-lsb", "#-3860-lsb", "#3860.123-lsb", "#1e3-lsb", "#3860-xyz", "#3860-constructor", "#3860-LSB",
       "#0-lsb", "#3860-lsb@", "#3860-lsb@2026-02-31T00:00:00Z", "#3860-lsb@9999-99-99T99:99:99Z", f"#3860-lsb@{stamp(90_000)}", f"#3860-lsb@{future}", "#3860-lsb " + stamp(60), "#3860-lsb#3860-lsb", "#%33860-lsb", "#" + "a" * 10_000, "#3860-lsb" + "b" * 10_000, "#hello", "#set"]
visitor = Page(bad[0], store=plain)
until(lambda: visitor.count("#hello .go"))
time.sleep(1.5)
check("markup in a link opens the usual door", visitor.count("#hello .gift, #hello .lost") == 0 and visitor.count("#hello img") == 0 and address(visitor) == "", (visitor.text("#hello"), address(visitor)))
visitor.js("document.querySelector('#hello .go').click()")
visitor.js("import('/receivers.js').then((m) => { m.clearReceivers(); m.add({ shade: false, mode: 'LSB', f: 3700 }); })")
before, asked = windows(visitor), len(bands_asked())
shown = visitor.js(f"""(async () => {{ const out = [];
  for (const words of {json.dumps(bad)}) {{ location.hash = words; await new Promise((r) => setTimeout(r, 60)); if (!document.getElementById('shared').hidden) out.push(words.slice(0, 60)); }}
  return out; }})()""")
time.sleep(1.5)
check("two dozen hostile ones do nothing", shown == [] and windows(visitor) == before and len(bands_asked()) == asked and clock(visitor)[0], (shown, windows(visitor)))
check("and the page puts its own address back", address(visitor) == "#3700-lsb", address(visitor))
visitor.clean("hostile links")

# The address follows, without a step back for every turn.
steps = visitor.js("history.length")
visitor.js("import('/receivers.js').then(async (m) => { window.writes = 0; const began = performance.now(), real = history.replaceState; history.replaceState = function (...a) { writes++; return real.apply(this, a); }; for (let i = 0; i < 60; i++) { m.tune(m.receivers[0], 3700 + i); await new Promise((r) => setTimeout(r, 40)); } m.tune(m.receivers[0], 3812.345); window.took = (performance.now() - began) / 1000; })")
check("the address follows the tuning", bool(until(lambda: address(visitor) == "#3812.35-lsb" or address(visitor) == "#3812.34-lsb")), address(visitor))
check("once a second at most, and not in the browser's history", 1 <= visitor.js("writes") <= visitor.js("took") + 2.6 and visitor.js("history.length") == steps, (visitor.js("writes"), visitor.js("took"), steps, visitor.js("history.length")))
visitor.js("location.reload()")
time.sleep(1)
until(lambda: visitor.count("#hello .go"))
check("reloading the page is no present to oneself", visitor.count("#hello .gift") == 0 and card(visitor) is None, visitor.text("#hello"))

# Someone who has windows here.
back = Page(f"#3860-lsb@{stamp(100)}", store=layout)
until(lambda: card(back))
check("whoever has windows gets a small card over them", card(back) == "Hear what was shared with youA voice on 3.860, 2 minutes ago.×" and back.js("document.getElementById('hello').hidden") and back.count(".pan") == 2, card(back))
check("and nothing moves before a click", clock(back)[0] and len(windows(back)) == 2 and address(back).startswith("#3860-lsb@"), windows(back))
back.press("#shared .go")
time.sleep(1)
check("it opens beside the others, the only one to be heard", audible(back) == [["LSB", 3860]] and [w[:2] for w in windows(back)][:2] == [["LSB", 3700], ["LSB", 3900]] and 98 < clock(back)[1] < 106, (windows(back), clock(back)))
back.press("#toast button")
check("and Undo lets them be heard again", len(audible(back)) == 3, windows(back))
back.js(f"location.hash = '#3700-lsb'")
check("a link opened in an open page gives the same card", bool(until(lambda: card(back) == "Hear what was shared with youLive on 3.700.×")), card(back))
back.press("#shared .go")
check("a frequency alone leads to now, in the window that is there", bool(until(lambda: clock(back)[0] and audible(back) == [["LSB", 3700]])) and len(windows(back)) == 3, (clock(back), windows(back)))
back.js(f"import('/receivers.js').then((m) => m.add({{ shade: false, mode: 'LSB', f: 3600 }}))")
back.js(f"location.hash = '#3650-lsb'")
until(lambda: card(back))
back.press("#shared .go")
time.sleep(0.6)
check("with every receiver in use one of them goes there", audible(back) == [["LSB", 3650]] and len(windows(back)) == 4 and toasted(back).startswith("Moved receiver "), (windows(back), toasted(back)))
back.press("#toast button")
check("and Undo brings it back", sorted(w[1] for w in windows(back)) == [3600, 3700, 3860, 3900], windows(back))
back.js(f"location.hash = '#3777-usb'")
until(lambda: card(back))
back.press("#shared .cl")
time.sleep(1.3)
check("a card that is not wanted goes away for good", card(back) is None and len(windows(back)) == 4 and "3777" not in address(back), (card(back), address(back)))
back.js("location.hash = '#145000-fm'")
check("what this station doesn't have is said plainly", bool(until(lambda: toasted(back) == "That link leads to something this station doesn't offer now.")) and card(back) is None, toasted(back))
server.station.playheads_full = True
back.js(f"location.hash = '#3860-lsb@{stamp(60)}'")
until(lambda: card(back))
back.press("#shared .go")
check("with too many in the past already, it is heard live", bool(until(lambda: toasted(back) == "Too many people are listening back right now. Hear it live.")) and until(lambda: clock(back)[0]) and audible(back) == [["LSB", 3860]], (toasted(back), clock(back)))
server.station.playheads_full = False
back.js("document.querySelector('#pz').click()")
until(lambda: clock(back)[2])
back.js(f"location.hash = '#3860-lsb@{stamp(90)}'")
until(lambda: card(back))
back.press("#shared .go")
check("a paused page plays", bool(until(lambda: not clock(back)[2])) and 88 < clock(back)[1] < 96, clock(back))
back.clean("links with windows")

# A band the owner keeps to himself looks like one there never was.
station_for_links()
theirs = Page("#92400-wfm", store=plain)
server.station.sessions[-1].text("bands", bands=[b for b in server.station.bands() if b["id"] != "fm"])
check("a band for the owner only is the usual door and a plain line", bool(until(lambda: theirs.text("#hello .lost") == "That link leads to something this station doesn't offer now." and theirs.count("#hello .go") == 1)) and theirs.count("#hello .gift") == 0 and "FM" not in theirs.text("#hello"), theirs.text("#hello"))
theirs.shot("link-none")

# Another band is on.
station_for_links()
sitter = Page(store='{"theme":"plain","layouts":{"80m":[]}}')
until(lambda: sitter.count("#hello .go"))
sitter.js("document.querySelector('#hello .go').click()")
# Both share what the browser keeps. Written later, what opened here would open there, too.
until(lambda: sitter.js("JSON.parse(localStorage.getItem('cqusdr')).layouts?.['80m']?.length"))
far = Page(f"#7200-lsb@{stamp(100)}", store=plain)
until(lambda: door(far))
time.sleep(2)
check("on another band it says so", door(far) == "Go to 40 mThis was on 40 m. 80 m is on now.", door(far))
check("and asks nobody without a click", not bands_asked() and server.station.radio.band["id"] == "80m", bands_asked())
far.shot("link-away")
far.press("#hello .gift")
check("a click asks the others, as always", bool(until(lambda: "40 m" in (sitter.text("#vote span") or "") and not sitter.js("document.getElementById('vote').hidden"))) and server.station.radio.band["id"] == "80m", sitter.text("#vote span"))
time.sleep(1.5)
check("and nothing else opens meanwhile", windows(far) == [], windows(far))
sitter.press("#vote button")
check("and once they agree it opens there", bool(until(lambda: audible(far) == [["LSB", 7200]])) and far.text("#bands [aria-pressed=true]") == "40 m", windows(far))
time.sleep(1.5)
check("alone", len(windows(far)) == 1, windows(far))
far.clean("a link to another band")
sitter.clean("the one who was asked")

# A grabbed piece.
station_for_links("owner")
grabber = Page(store=layout)
until(lambda: grabber.count(".pan") == 2)
grabber.js(CLIP)
time.sleep(4)
grabber.js("import('/grab.js').then((m) => m.setGrab(true))")
grabber.drag(grabber.x_of(3690), 160, grabber.x_of(3706), 210)
until(lambda: grabber.count(".clip"))
pressed = grabber.js("[...document.querySelectorAll('.clip button')].filter((b) => b.getAttribute('aria-pressed') === 'true').map((b) => b.textContent)")
check("nothing of a grabbed piece looks pressed", pressed == [], pressed)
grabber.js("[...document.querySelectorAll('.clip button')].find((b) => b.textContent === 'Copy link').click()")
clip_link = until(lambda: grabber.js("window.copied")) or ""
ago = time.time() - datetime.strptime(clip_link.partition("@")[2] or stamp(0), "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc).timestamp()
check("a grabbed piece has a link to where it begins", "/#3700-lsb@" in clip_link and 2 < ago < 8, (clip_link, ago))
grabber.clean("a link to a grabbed piece")

# A phone has a sheet for it.
phone = Page("icon.svg", store=layout)
phone.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=1, mobile=True)
phone.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
phone.go(f"#3860-lsb@{stamp(100)}")
until(lambda: card(phone))
inside = phone.js("(() => { const b = document.getElementById('shared').getBoundingClientRect(); return [b.left, b.right, b.top, b.bottom] })()")
check("on a phone the card fits", inside[0] >= 8 and inside[1] <= 382 and inside[3] < 598, inside)
phone.js("document.querySelector('#shared .cl').click(); navigator.share = async (what) => { window.shared = what; }; import('/receivers.js').then((m) => m.redrawWindows())")
time.sleep(0.3)
check("there the button is called what it is", phone.js("document.querySelector('.pan .sh').getAttribute('aria-label')") == "Share link", phone.text(".pan .sh"))
phone.js("document.querySelector('.pan.sel .sh').click()")
check("and opens the phone's own sheet with the link alone", bool(until(lambda: phone.js("window.shared"))) and phone.js("Object.keys(shared).join()") == "url" and "Copied" not in toasted(phone), phone.js("window.shared"))
phone.js("document.getElementById('toast').style.display = 'none'; navigator.share = async () => { throw new DOMException('no', 'AbortError'); }; document.querySelector('.pan.sel .sh').click()")
time.sleep(0.3)
check("closing that sheet is no news", toasted(phone) == "", toasted(phone))
phone.clean("a link on a phone")
standin.BANDS.remove(fm_band)

# ---------- the end of a session ----------
fresh("visitor")
boss = Page(store=plain)
def sign_in(key):
    boss.settings()
    boss.nav("Sign in")
    boss.js(f"document.querySelector('#own [type=password]').value = {key!r}")
    boss.js("document.querySelector('#own form button').click()")
rank = "import('/state.js').then((s) => s.station.role)"
def menu():
    """What the settings offer about signing in and out."""
    boss.settings()
    return boss.js("[...document.querySelectorAll('#set .last button')].map((b) => b.dataset.name)")
said = lambda: boss.text("#toast span") if boss.js("document.getElementById('toast').style.display") == "flex" else ""
full_menu = ["See it as a visitor", "Sign out"]
until(lambda: boss.count("#hello .go"))
sign_in("letmein")
until(lambda: menu() == full_menu)
time.sleep(0.5)
boss.nav("See it as a visitor")
until(lambda: boss.js("!document.getElementById('hello').hidden"))
check("the owner looks at the page as a visitor", bool(until(lambda: "Back to the owner view" in menu())), menu())
boss.settings()
boss.nav("Sign out")
until(lambda: boss.js(rank) == "visitor")
time.sleep(0.8)
check("signing out is said as what it is", said() == "Signed out.", said())
check("and ends that view", boss.js("JSON.parse(localStorage.getItem('cqusdr')).visitorView") is False)
boss.js("import('/state.js').then((s) => { s.store.visitorView = true; s.save(); })")  # as an older page left it
sign_in("letmein")
check("signing in gives the owner's menu", bool(until(lambda: boss.js(rank) == "owner" and menu() == full_menu)), menu())
time.sleep(0.5)
for words in ("You signed out.", "You are no longer signed in."):
    boss.js("document.getElementById('toast').style.display = 'none'")
    server.station.forgets = True
    bar = boss.js("""(() => { window.bars = []; new MutationObserver(() => bars.push(document.querySelector('#notice span').textContent)).observe(document.getElementById('notice'), { subtree: true, childList: true, characterData: true }); })()""")
    session(server).end(words)
    check(f"whose session someone else ended is told so ({words})", bool(until(lambda: boss.js(rank) == "visitor" and said() == "You are no longer signed in. Sign in again if you need to.")) and boss.js("bars[0]") == "You are no longer signed in. Trying again…", (said(), boss.js("bars")))
    server.station.forgets = False
    sign_in("letmein")
    until(lambda: boss.js(rank) == "owner")
    time.sleep(0.5)
boss.settings()
boss.nav("Sign out")
until(lambda: boss.js(rank) == "visitor")
boss.clean("the end of a session")

demo = Page("?demo", store=plain)
until(lambda: demo.count(".pan") == 2)
time.sleep(5)
demo.shot("demo")
demo.press("#vg")
time.sleep(4)
check("the demo's globe shows where signals came from", demo.js("document.getElementById('world').clientHeight") > 300)
demo.shot("demo-world")
check("the made-up day can be played", bool(until(lambda: demo.js("!document.getElementById('playday').hidden"))) and demo.js("import('/day.js').then((m) => [...m.contacts()].length)") > 300)
demo.press("#playday")
time.sleep(2)
check("and somebody lights up", bool(until(lambda: demo.js("import('/play-day.js').then((m) => m.drawDay(document.createElement('canvas').getContext('2d'), null).length)"))))
demo.shot("demo-day")
demo.key("Escape")
demo.js("import('/map-view.js').then((m) => m.wholeGlobe())")
time.sleep(1)
for step in range(4):
    demo.press("#mapbar button:last-child")
    time.sleep(1.5)
    demo.shot(f"demo-map-{step}")
check("and a flat map from close by", demo.js("import('/map-view.js').then(({ cam }) => cam.flat)") == 1)
demo.clean("demo")
# The same on a phone.
demo.go("icon.svg")
demo.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=1, mobile=True)
demo.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
demo.go("?demo")
until(lambda: demo.count(".turn p") and demo.count("#others button"), 15)  # people pause there as well
box = "getBoundingClientRect()"
inside = lambda: demo.js(f"(() => {{ const c = document.getElementById('capt').{box}, t = document.getElementById('bench').{box}, l = document.querySelector('#capt .turn:last-child').{box}; return [c.left >= 0 && c.right <= innerWidth, l.height, t.top - c.bottom] }})()")
check("on a phone the captions are one line just above the tray", bool(until(lambda: inside()[0] and inside()[1] == 24 and 2 <= inside()[2] <= 12)), inside())
demo.js("document.getElementById('savedb').click()")
time.sleep(0.6)
check("and they rise with it", 2 <= inside()[2] <= 12, inside())
demo.js("document.getElementById('savedb').click()")
time.sleep(0.4)
demo.js("document.getElementById('actb').click()")
until(lambda: demo.count("#act .hr") > 50)
check("and what was decoded scrolls in its own window", demo.js(f"document.querySelector('#act').{box}.height") < 844, demo.js(f"document.querySelector('#act').{box}.height"))
check("your own tags lie over the marks of others", demo.js("""(() => {
    const tag = document.querySelector('.probe:not(.sel) .hd b'), mark = document.querySelector('#others button'), b = tag.getBoundingClientRect();
    mark.style.cssText = `left:${b.x + b.width / 2}px;top:${b.y - document.getElementById('scope').getBoundingClientRect().y}px`;
    scrollTo(0, 0);
    const at = tag.getBoundingClientRect(), top = document.elementFromPoint(at.x + at.width / 2, at.y + at.height / 2);
    return tag.contains(top) })()"""))
demo.clean("the demo on a phone")

finish()
