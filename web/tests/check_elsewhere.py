"""Listening from elsewhere: who is offered it, and what the page makes of what the station says."""
from browser import *

LAYOUT = '{"theme":"plain","layouts":{"80m":[{"shade":false,"more":%s,"mode":"%s","f":3860,"x":40,"y":60}]}}'
MODULES = "Promise.all(['/receivers.js', '/audio.js', '/elsewhere.js', '/state.js'].map((p) => import(document.querySelector('script[type=module]').src.replace('/main.js', p)))).then(([m, a, e, s]) => { Object.assign(window, { m, a, e, s }); })"
ROW = ".pan .ew"


def opened(mode="LSB", more="true", store=None, **size):
    page = Page(store=store or LAYOUT % (more, mode), **size)
    until(lambda: page.count(".pan") >= 1 and session(server).receivers)
    page.js(MODULES)
    return page


def hand(page, width, height):
    page.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=True)
    page.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
    page.go()
    until(lambda: page.count(".pan") and session(server).receivers)
    page.js(MODULES)
    time.sleep(0.5)


asks = lambda: sent(server, lambda m: "places" in m)
last = lambda: {k: v for k, v in (asks() or [{}])[-1].items() if k != "id"}
rx = lambda: next(iter(session(server).receivers))
tell = lambda places=None, **more: session(server).tell_elsewhere(rx(), places, **more)
way = lambda page, name: page.js(f"[...document.querySelectorAll('.pan .ew .seg button')].find((b) => b.textContent === {name!r}).click()")
chosen = lambda page: page.js("[...document.querySelectorAll('.pan .ew .seg [aria-pressed=true]')].map((b) => b.textContent).join()")
rows = lambda page: page.js("[...document.querySelectorAll('.pan .places li')].map((l) => [...l.querySelectorAll('b, span, p:not([hidden])')].map((e) => e.textContent))")
status = lambda page: page.js("(document.querySelector('#whole>.pic .st') ?? document.querySelector('.pan .st')).textContent")
seen = lambda page, what: page.js(f"document.querySelector({what!r})?.checkVisibility() ?? false")
place = lambda page, id: page.js(f"document.querySelector('.pan li[data-id={id}] .one').click()")
# As if these had been heard before, so that the page doesn't choose, nor look for others when one fails.
used = lambda page, *ids: page.js(f"m.receivers[0].places = {json.dumps(ids)}")
READY = {"hill": {"state": "ready", "clear_db": 17.2, "share": 1.0}, "ours": {"share": 0.0}}

# ---------- who is offered it ----------
for role, features in (("owner", ["world", "chat"]), ("visitor", ["world", "chat"])):
    fresh(role, features=features)
    page = opened()
    name = f"{role}, {'with' if 'elsewhere' in features else 'without'} the feature"
    check(f"{name}: nothing is offered", not seen(page, ROW) and not seen(page, ".ew .row"))
    session(server).text("elsewhere", id=1, play=None, only=None, why=None, late_ms=0, ends_in_s=None, places=[])
    time.sleep(0.5)
    check(f"{name}: and nothing is asked for", not asks() and not server.station.places_asked)
    page.clean(name)
fresh("owner", features=["world"])
page = opened()
page.settings("elsewhere")
check("nor is its page in the settings, where the station can't", page.text("#set h3") != "Listen from elsewhere", page.text("#set h3"))
page.settings("links")
check("nor the way to it", "Listen from elsewhere" not in page.names(), page.names())

fresh("owner", features=["elsewhere", "captions"])
page = opened()
check("the owner has the row under all controls", bool(until(lambda: seen(page, ROW))) and page.js("[...document.querySelectorAll('.ew .seg button')].map((b) => b.textContent)") == ["Off", "Beside", "Best", "Blend"])
check("and it is off", chosen(page) == "Off" and rows(page) == [] and not asks(), [chosen(page), asks()])
modes = {}
for mode in ("USB", "AM", "SAM", "FM", "WFM", "CW", "PSK31", "LSB"):
    page.js(f"m.receivers[0].acts.mode({mode!r})")
    modes[mode] = seen(page, ROW)
check("only for voices on USB, LSB, AM and SAM", modes == {"USB": True, "AM": True, "SAM": True, "FM": False, "WFM": False, "CW": False, "PSK31": False, "LSB": True}, modes)
until(lambda: len(session(server).receivers) == 1 and page.js("m.receivers[0].running"))
page.js("s.store.visitorView = true")
check("not while the owner looks as a visitor", bool(until(lambda: not seen(page, ROW), 2)))
page.js("s.store.visitorView = false")
until(lambda: seen(page, ROW))

# ---------- on, and what the places say ----------
before = page.js("m.receivers[0].h")
page.shot("off")
used(page, "hill", "coast")
way(page, "Best")
check("one press asks once, for the places on the list", bool(until(asks)) and len(asks()) == 1 and last() == {"places": ["hill", "coast"], "play": "best", "only": None}, asks())
check("ours is heard until another is there", bool(until(lambda: rows(page)[1:] == [["<b>Hill</b>", "connecting"], ["Coast", "connecting"]])) and rows(page)[0] == ["Ours", "9 dB, heard now"] and status(page) == "Hearing ours", [rows(page), status(page)])
heights = {tab: page.js(f"(() => {{ m.receivers[0].acts.tab({tab!r}); return m.receivers[0].h }})()") for tab in ("filter", "tools", "sound")}
check("the other controls don't keep the room of the list", heights["filter"] == heights["tools"] == before - 36 and heights["sound"] > before + 60, [before, heights])
check("a name is only text", page.count(".places b b") == 0)
time.sleep(0.4)
check("the window has room for the list", page.js("(() => { const i = document.querySelector('.pan .in'); return i.scrollHeight <= i.clientHeight + 1 && !document.querySelector('.pan.tight') })()"), page.js("(() => { const i = document.querySelector('.pan .in'); return [i.scrollHeight, i.clientHeight] })()"))
page.shot("connecting")
tell({"hill": {"state": "lining_up", "why": "Syncing: waiting for speech that both receivers hear."}, "coast": {"state": "busy", "why": "All listener slots taken. Site says: <img src=x onerror=trouble.push(1)>"}})
check("lining up says what it waits for", bool(until(lambda: rows(page)[1] == ["<b>Hill</b>", "syncing", "Syncing: waiting for speech that both receivers hear."])), rows(page))
check("and a refusal why, as text only", rows(page)[2] == ["Coast", "busy", "All listener slots taken. Site says: <img src=x onerror=trouble.push(1)>"] and page.count(".ew img") == 0, rows(page))
said = {}
for state, words in (("connecting", "connecting"), ("lining_up", "syncing"), ("ready", "ready"), ("other_band", "on another band"), ("busy", "busy"), ("refused", "refused"), ("waiting", "waiting"), ("gone", "gone"), ("constructor", "not known")):
    tell({"coast": {"state": state, "why": None}}, odd=state == "constructor")
    if not until(lambda: rows(page)[2][1] == words, 2):
        said[state] = rows(page)[2]
check("each state has plain words, and an unknown one does no harm", not said, said)
tell({"coast": {"state": "ready", "why": None, "clear_db": None, "share": 0.0}, "hill": {**READY["hill"], "why": None}, "ours": READY["ours"]})
check("the one that is heard says so", bool(until(lambda: rows(page)[1] == ["<b>Hill</b>", "17 dB, heard now"])) and rows(page)[0] == ["Ours", "9 dB"], rows(page))
check("so does the label on the picture", bool(until(lambda: status(page) == "Hearing <b>Hill</b>")), status(page))
page.shot("best")

# ---------- one of them, and the other ways ----------
place(page, "hill")
check("pressing a place asks to hear only that one", bool(until(lambda: last().get("only") == "hill")) and last()["places"] == ["hill", "coast"] and last()["play"] == "best", last())
check("which the row and the label show", bool(until(lambda: status(page) == "Hearing only <b>Hill</b>")) and page.js("document.querySelector('li[data-id=hill] .one').ariaPressed") == "true", status(page))
place(page, "hill")
check("and pressing it again goes back to all", bool(until(lambda: last().get("only") is None)), last())
place(page, "ours")
check("ours can be heard alone, too", bool(until(lambda: last().get("only") == "ours")), last())
count = len(asks())
way(page, "Beside")
tell({"ours": {"share": 0.5}, "hill": {"share": 0.5}})
check("beside asks once more, and says who is where", bool(until(lambda: status(page) == "Ours left, <b>Hill</b> right")) and len(asks()) == count + 1 and last() == {"places": ["hill", "coast"], "play": "beside", "only": None}, [status(page), last()])
check("each has a side of its own, whatever the balance was", page.js("(() => { m.receivers[0].pan = -.8; m.receivers[0].onElsewhere(); const s = a.soundOf(m.receivers[0].rid); return [Math.abs(s.left - s.right) < 1e-6, s.wide, document.querySelector('.pan input[data-k=pan]').disabled] })()") == [True, 1, True])
check("in two channels", bool(until(lambda: page.js("a.inStereo(m.receivers[0].rid)"))))
page.shot("beside")
way(page, "Blend")
until(lambda: session(server).others[rx()]["play"] == "blend")  # the sound goes by the station's answer, the label by the press
tell({"ours": {"share": 0.2}, "hill": {"share": 0.8}})
check("blend tells how much of each", bool(until(lambda: status(page) == "Blending ours and <b>Hill</b>" and [r[1] for r in rows(page)[:2]] == ["9 dB, a little", "17 dB, most of it"])), [status(page), rows(page)])
check("and the balance counts again", page.js("(() => { const s = a.soundOf(m.receivers[0].rid); return s.left > s.right * 2 && !document.querySelector('.pan input[data-k=pan]').disabled })()"))
page.shot("blend")
tell(why="Ours is heard alone until they line up.")
check("why something else is heard is said below", bool(until(lambda: page.text(".ew > p") == "Ours is heard alone until they line up." and seen(page, ".ew > p"))))
tell(why=None)

# ---------- what goes with it, and what doesn't ----------
held = page.js("['.gp', '.rc'].map((c) => { const b = document.querySelector('.pan ' + c); b.click(); return [b.ariaDisabled, b.title.startsWith('Only what this station hears')] })")
check("Grab and Record are off, and say why", held == [["true", True]] * 2 and page.said().startswith("Only what this station hears can be kept") and page.js("a.taped(m.receivers[0].rid) === null && !document.documentElement.classList.contains('grab')"), [held, page.said()])
count, rid = len(asks()), rx()
page.js("m.tune(m.receivers[0], 3862)")
page.js("m.receivers[0].acts.mode('USB')")
until(lambda: session(server).receivers[rx()]["spec"]["mode"] == "usb")
check("tuning and another voice mode keep it on, in the same receiver", rx() == rid and len(asks()) == count and chosen(page) == "Blend" and session(server).receivers[rid]["spec"]["freq_hz"] == 3_862_000, [rx(), rid, chosen(page)])
page.js("m.receivers[0].acts.captions()")
time.sleep(0.4)
check("so does taking its captions away", rx() == rid and chosen(page) == "Blend")
page.js("m.receivers[0].acts.captions()")
page.js("m.receivers[0].replaying = performance.now()")
time.sleep(0.7)
check("being held back is no replay", "Replaying" not in status(page) and page.js("a.secondsBehind(m.receivers[0].rid)") > 1.6, [status(page), page.js("a.secondsBehind(m.receivers[0].rid)")])
page.js("m.receivers[0].replaying = 0")
page.js("a.listen(true)")
until(lambda: page.js("a.isOn()"))
page.press(".pan .ag")
check("a replay ends it, and says so", bool(until(lambda: page.said() == "You hear only this station now. Replay has only our own sound. Other places disconnected.")) and chosen(page) == "Off" and rows(page) == [], [page.said(), chosen(page)])
check("and is labeled as before", bool(until(lambda: status(page).startswith("Replaying, "))), status(page))
page.js("a.listen(false)")
check("the window is as it was", page.js("m.receivers[0].h") == before, [page.js("m.receivers[0].h"), before])
check("Grab and Record are back", page.js("['.gp', '.rc'].every((c) => !document.querySelector('.pan ' + c).ariaDisabled)"))

# ---------- leaving, losing, and still being there ----------
way(page, "Best")
until(lambda: len(session(server).others) == 1)
page.js("document.querySelector('li[data-id=coast] .off').click()")
check("one place can be left", bool(until(lambda: last()["places"] == ["hill"])) and bool(until(lambda: len(rows(page)) == 2)), last())
check("and taken in again", bool(until(lambda: seen(page, ".ew select"))) and page.js("(() => { const s = document.querySelector('.ew select'); s.value = 'coast'; s.onchange(); return true })()") and bool(until(lambda: last()["places"] == ["hill", "coast"])), last())
tell({"coast": {"state": "gone", "why": None}, **READY})
time.sleep(0.4)
check("one that is gone is not yet worth a message", "gone" not in page.said(), page.said())
tell({"hill": {"state": "gone", "why": "Connection lost again after one reconnect.", "share": 0.0}, "ours": {"share": 1.0}})
check("the last one is", bool(until(lambda: page.said() == "<b>Hill</b>: Connection lost again after one reconnect. You hear ours.")) and status(page) == "Hearing ours", page.said())
page.shot("gone")
tell(READY, ends_in_s=290)
question = lambda: page.text("#notice span") if seen(page, "#notice") else ""
check("before the hour is over the page asks", bool(until(lambda: question() == "Still listening from elsewhere? It ends in 5 minutes.")) and seen(page, ".ew .still"), question())
page.shot("still")
tell(ends_in_s=170)
check("and counts down", bool(until(lambda: "3 minutes" in question())), question())
time.sleep(0.3)
check("but never answers by itself", not any(m.get("still_here") for m in asks()))
page.press("#notice button")
check("a press does", bool(until(lambda: last().get("still_here") is True)) and last()["places"] == ["hill", "coast"] and bool(until(lambda: not question())), last())
session(server).end_elsewhere(rx(), "An hour is over.")
check("when the station ends it, it says why", bool(until(lambda: page.said() == "You hear only this station now. An hour is over.")) and chosen(page) == "Off", page.said())
way(page, "Best")
until(lambda: session(server).others)
count = len(asks())
way(page, "Off")
check("Off ends it at once", bool(until(lambda: not session(server).others)) and last()["places"] == [] and len(asks()) == count + 1 and status(page) != "Hearing ours", [last(), status(page)])
page.js("m.receivers[0].acts.tape()")
way(page, "Best")
check("a recording is not mixed with others", bool(until(lambda: page.said().startswith("Stop the recording first"))) and chosen(page) == "Off" and not session(server).others, page.said())
page.js("m.receivers[0].acts.tape()")
way(page, "Best")
until(lambda: session(server).others)
page.js("m.receivers[0].acts.mode('CW')")
check("a mode it isn't for ends it", bool(until(lambda: not session(server).others)) and "works only on USB" in page.said(), page.said())
page.js("m.receivers[0].acts.mode('LSB')")
until(lambda: page.js("m.receivers[0].running") and seen(page, ROW))
way(page, "Best")
until(lambda: session(server).others)
page.js("s.store.visitorView = true")
check("and so does looking as a visitor", bool(until(lambda: not session(server).others)))
page.js("s.store.visitorView = false")
until(lambda: seen(page, ROW))
way(page, "Best")
until(lambda: session(server).others)
page.js("s.save()")
time.sleep(0.6)
old = session(server)
page.go()
until(lambda: server.station.sessions and session(server) is not old and session(server).receivers and page.count(".pan"))
page.js(MODULES)
time.sleep(1)
check("a page that is loaded again asks for nothing", not asks() and chosen(page) == "Off", asks())
check("and its window is no taller for it", page.js("m.receivers[0].h") == before, [page.js("m.receivers[0].h"), before])
way(page, "Best")
until(lambda: session(server).others)
old = session(server)
old.sock.shutdown(2)
until(lambda: server.station.sessions and session(server) is not old and session(server).receivers, 10)
check("nor does one whose connection broke", bool(until(lambda: "Connection to this station lost" in page.said())) and not asks() and chosen(page) == "Off", [page.said(), asks()])
page.js("document.querySelector('#toast button').click()")
check("until somebody presses for it", bool(until(asks)) and last()["places"] == ["hill", "coast"], last())
page.js("m.receivers[0].acts.remove()")
check("removing the window ends it", bool(until(lambda: not session(server).others and not session(server).receivers)))
page.clean("the row")

# ---------- no place is held for nobody ----------
LEFT = "No sound here for 60 s. Other places disconnected."
WORDS = {"mute": "muted", "volume": "with the volume at 0", "call": "stopped by a phone call", "solo": "silenced by another one's solo", "sound": "with the page's sound off"}
is_on = lambda: page.js("e.isElsewhere(m.receivers[0])")
fresh("owner", features=["elsewhere"])
page = opened()
page.js("(() => { const now = performance.now.bind(performance); let ahead = 0; performance.now = () => now() + ahead; window.later = (s) => { ahead += s * 1000 } })()")
page.js("window.AudioContext = class extends AudioContext { constructor(...a) { super(...a); window.context = this } }")
check("the sound is off at first", not page.js("a.wantsSound()"))
way(page, "Best")
check("choosing a way turns the sound on as well", bool(until(asks)) and bool(until(lambda: page.js("a.isOn()"))))
page.js("m.add({ mode: 'LSB', f: 3870 })")
until(lambda: len(session(server).receivers) == 2 and page.js("m.receivers[1].running"))
for what, press, back in (("mute", "m.receivers[0].acts.mute()", "m.receivers[0].acts.mute()"), ("volume", "s.store.volume = 0", "s.store.volume = 60"), ("call", "context.suspend()", "context.resume()"), ("solo", "m.receivers[1].acts.solo()", "m.receivers[1].acts.solo()"), ("sound", "a.listen(false)", "a.listen(true)")):
    if not session(server).others:
        way(page, "Best")
        until(lambda: session(server).others)
    count = len(asks())
    page.js(press)
    time.sleep(1.3)
    page.js("later(50)")
    time.sleep(1.3)
    page.js(back)
    time.sleep(1.3)
    page.js("later(50)")
    time.sleep(1.3)
    check(f"{WORDS[what]} for a moment it keeps its places", bool(session(server).others) and len(asks()) == count and is_on(), asks()[count:])
    page.js(press)
    time.sleep(1.3)
    page.js("later(61)")
    check(f"{WORDS[what]} for a minute it leaves them, and says so", bool(until(lambda: not session(server).others and page.said() == LEFT)) and last()["places"] == [] and not is_on(), [page.said(), last()])
    if what == "mute":
        way(page, "Best")
        until(lambda: session(server).others)
        time.sleep(1.3)
        check("chosen again while muted, the minute begins anew", bool(session(server).others) and chosen(page) == "Best", page.said())
    page.js(back)
    time.sleep(0.3)
page.js("a.listen(false)")
count = len(asks())
page.js("(() => { const b = [...document.querySelectorAll('.pan .ew .seg button')]; b[2].click(); b[0].click() })()")
time.sleep(1)
check("Off right after Best asks for nothing", len(asks()) == count and chosen(page) == "Off", asks()[count:])
way(page, "Best")
until(lambda: session(server).others)
page.js("context.suspend()")
until(lambda: not page.js("a.isOn()"))
way(page, "Off")
way(page, "Best")
check("choosing a way brings back sound that a phone call stopped", bool(until(lambda: page.js("a.isOn()"))))
until(lambda: session(server).others)
page.js("a.listen(false)")
old = session(server)
old.sock.shutdown(2)
until(lambda: server.station.sessions and session(server) is not old and len(session(server).receivers) == 2, 10)
until(lambda: "Connection to this station lost" in page.said())
page.js("document.querySelector('#toast button').click()")
check("Turn on again turns the sound on as well", bool(until(asks)) and page.js("a.wantsSound()"), asks())
page.clean("silence")
fresh("owner", features=["elsewhere"])
page = opened()
page.js("delete window.AudioWorkletNode")
way(page, "Best")
check("where there can be no sound, no place is taken", bool(until(lambda: "can't play" in page.said())) and not asks() and bool(until(lambda: chosen(page) == "Off")), [page.said(), asks()])

# ---------- a list that changes while it is on ----------
fresh("owner", features=["elsewhere"])
page = opened()
way(page, "Best")
until(lambda: session(server).others)
page.js("document.querySelector('li[data-id=coast] .off').click()")
until(lambda: last()["places"] == ["hill"])
tell(READY)
page.settings("elsewhere")
ADD_COAST = "(() => { const s = document.querySelector('.ew select'); s.value = 'coast'; s.onchange() })()"
undo = lambda: page.js("(() => { const b = document.querySelector('#toast button'); return b.checkVisibility() && b.textContent === 'Undo' })()")
page.js(f"{page.row('<b>Hill</b>', 'button')}.click()")
check("taking away the only place that is heard ends it", bool(until(lambda: not session(server).others and chosen(page) == "Off")))
time.sleep(0.5)
check("and Undo stays", undo() and page.said() == "<b>Hill</b> is removed.", page.said())
page.undo()
check("which brings the place back", bool(until(lambda: {p["id"] for p in server.station.places} == {"hill", "coast"})), server.station.places)
page.leave()
way(page, "Best")
until(lambda: session(server).others)
page.js(ADD_COAST)
until(lambda: "coast" in session(server).others[rx()]["now"])
tell({**READY, "coast": {"state": "busy", "why": None}})
page.settings("elsewhere")
page.js(f"{page.row('<b>Hill</b>', 'button')}.click()")
check("the same when what is left is busy", bool(until(lambda: [r[0] for r in rows(page)] == ["Ours", "Coast"])) and undo() and page.said() == "<b>Hill</b> is removed.", [rows(page), page.said()])
page.undo()
until(lambda: len(server.station.places) == 2)
page.leave()
way(page, "Off")
until(lambda: not session(server).others)
way(page, "Best")
until(lambda: session(server).others)
page.js("document.querySelector('li[data-id=coast] .off').click()")
until(lambda: last()["places"] == ["hill"] and seen(page, ".ew select"))
tell({"hill": {"state": "ready"}})
server.station.places = [p for p in server.station.places if p["id"] != "coast"]
server.station.places_revision += 1
page.js(ADD_COAST)
check("a place that another device took away is refused", bool(until(lambda: page.said() == "That place is not on the list.")) and last()["places"] == ["hill", "coast"], page.said())
check("and the row is as the station has it", bool(until(lambda: [r[0] for r in rows(page)] == ["Ours", "<b>Hill</b>"] and not seen(page, ".ew select"))), rows(page))
way(page, "Blend")
check("so the next press is not refused, too", bool(until(lambda: last()["play"] == "blend")) and last()["places"] == ["hill"] and bool(until(lambda: session(server).others[rx()]["play"] == "blend")), last())
page.clean("a list that changes")

# ---------- which places hear the frequency ----------
HAM_80, HAM_40 = [3_500_000, 4_000_000], [7_000_000, 7_300_000]
hears = lambda *spans, seen=None, ago=0, taken=False: {"hears": [*spans] or None, "seen": seen and {"low_hz": seen[0], "high_hz": seen[1], "ago_s": ago}, "taken": taken}
some = lambda *ids: [{"id": id, "name": f"The <i>{id}</i>", "kind": "openwebrx", "host": f"{id}.example", "port": 80} for id in ids]
options = lambda page: page.js("[...document.querySelectorAll('.ew select > option')].slice(1).map((o) => o.textContent.replace(/<.?i>|The /g, ''))")
others = lambda page: page.js("[...document.querySelectorAll('.ew select optgroup')].map((g) => [g.label, ...[...g.children].map((o) => o.textContent)])")


def choosing(ids, bands=None, learn=None, wait=1, more="true"):
    fresh("owner", features=["elsewhere"])
    station = server.station
    station.places, station.places_bands, station.places_learn, station.places_wait = some(*ids), bands or {}, learn, wait
    return opened(more=more)


page = choosing(["none", "forty", "eighty", "lately", "away", "now"], {
    "forty": hears(HAM_40), "eighty": hears(HAM_40, HAM_80), "lately": hears(HAM_80, seen=HAM_80, ago=3600),
    "away": hears(HAM_80, seen=HAM_40, ago=300), "now": hears(seen=HAM_80, ago=310)})
until(lambda: server.station.places_asked)
time.sleep(1)
check("a page that opens asks no place what it hears", server.station.places_chosen == 0, server.station.places_chosen)
way(page, "Best")
check("Best begins with those on this band lately, and then others that hear it", bool(until(asks)) and last()["places"] == ["now", "lately", "eighty"], last())
check("and says that somebody is choosing", server.station.places_chosen == 1, server.station.places_chosen)
page.js("document.querySelector('li[data-id=now] .off').click()")
until(lambda: seen(page, ".ew select"))
check("the choice has the best first, in words", options(page) == ["next best one", "now, on this band 5 min ago", "away, on another band 5 min ago", "none, band not known"], options(page))
check("and those that can't hear it last, below a line of their own", others(page) == [["Not on this band", "The <i>forty</i>"]], others(page))
check("names are only text there, too", page.count(".ew select i") == 0)
page.shot("choice")
page.js("document.querySelector('li[data-id=lately] .off').click()")
check("one that was here an hour ago says so", bool(until(lambda: options(page)[2:3] == ["lately, on this band 1 h ago"])), options(page))
page.js("window.first = document.querySelector('.ew select').options[1]; document.querySelector('.ew select').focus()")
server.station.places_bands = {**server.station.places_bands, "none": hears(HAM_40)}
page.js("e.loadPlaces()")
time.sleep(0.5)
check("nothing moves in a choice that is open", page.js("document.querySelector('.ew select').options[1] === first"))
page.js("document.querySelector('.ew select').blur()")
tell({})
check("only afterwards", bool(until(lambda: others(page) == [["Not on this band", "The <i>none</i>", "The <i>forty</i>"]])), others(page))
page.js("(() => { const s = document.querySelector('.ew select'); s.value = 'forty'; s.onchange() })()")
check("one of those can be chosen all the same", bool(until(lambda: last()["places"] == ["eighty", "forty"])), last())
way(page, "Off")
until(lambda: not session(server).others)
way(page, "Best")
check("what was used last counts more than all this", bool(until(lambda: last()["places"] == ["eighty", "forty"])), last())
checked = server.station.places_chosen
time.sleep(3.1)
page.js("document.querySelector('.ew select').onpointerdown()")
check("opening the choice asks as well", bool(until(lambda: server.station.places_chosen == checked + 1)), [checked, server.station.places_chosen])
way(page, "Off")
until(lambda: not session(server).others)
# LSB from 3.4974 to 3.5001 MHz reaches over the edge of what they hear.
server.station.places_bands = {**server.station.places_bands, "now": hears(HAM_80)}
page.js("m.receivers[0].places = null; s.station.band.lo = 3400; m.tune(m.receivers[0], 3500.2)")
way(page, "Best")
check("where nobody hears it no place is taken", bool(until(lambda: page.said() == "None of the other places can hear this frequency.")) and last()["places"] == [] and chosen(page) == "Off", [page.said(), last()])
page.clean("which places hear it")

page = choosing(["a", "b", "c", "d"], {"a": hears(HAM_40, HAM_80), "b": hears([3_500_000, 3_865_000]), "c": hears([3_870_000, 4_000_000]), "d": hears(HAM_80)})
way(page, "Best")
until(asks)
check("of four that are known the three that hear it are asked", last()["places"] == ["a", "b", "d"], last())
page.js("['b', 'd'].forEach((id) => document.querySelector(`li[data-id=${id}] .off`).click())")
until(lambda: options(page) == ["next best one", "b", "d"])
check("the choice is for the frequency", options(page) == ["next best one", "b", "d"] and others(page) == [["Not on this band", "The <i>c</i>"]], [options(page), others(page)])
page.js("m.tune(m.receivers[0], 3880)")
check("and follows when it is tuned", bool(until(lambda: options(page) == ["next best one", "c", "d"])) and others(page) == [["Not on this band", "The <i>b</i>"]], [options(page), others(page)])
page.clean("the choice follows")

page = choosing(["a", "b"], {"a": hears(HAM_80, seen=HAM_40, ago=100), "b": hears(seen=HAM_40, ago=100)})
way(page, "Best")
check("those on another band a moment ago are taken when nobody else is left", bool(until(asks)) and last()["places"] == ["a", "b"], last())

page = choosing(["a", "b", "c", "d"], learn={"a": hears(HAM_40), "b": hears(HAM_80), "d": hears(HAM_80)})
way(page, "Best")
check("while they are asked the page says what it waits for", bool(until(lambda: page.text(".ew > p") == "Finding out which places hear this frequency…")) and chosen(page) == "Best" and not asks(), [page.text(".ew > p"), chosen(page)])
page.shot("finding-out")
check("and then takes the right ones", bool(until(asks)) and last()["places"] == ["b", "d", "c"] and server.station.places_chosen == 1, [last(), server.station.places_chosen])
check("the words are gone", bool(until(lambda: not seen(page, ".ew > p"))))

page = choosing(["a", "b"], learn={"a": hears(HAM_80)}, wait=99)
way(page, "Best")
check("it doesn't wait for ever", bool(until(asks, 8)) and last()["places"] == ["a", "b"] and server.station.places_asked <= 5, [asks(), server.station.places_asked])

page = choosing(["a", "b"], learn={"a": hears(HAM_80)}, wait=99)
way(page, "Best")
until(lambda: chosen(page) == "Best")
way(page, "Off")
check("Off meanwhile shows at once", bool(until(lambda: chosen(page) == "Off", 1)))
time.sleep(5)
check("and nothing is taken later", not asks() and chosen(page) == "Off", asks())

page = choosing(["a", "b"], learn={"a": hears(HAM_40), "b": hears(HAM_80)}, more="false")
time.sleep(0.5)
check("a window without all its controls asks nothing", server.station.places_asked == 0, server.station.places_asked)
page.js("m.receivers[0].acts.more()")
check("opening them does, so that it is known in time", bool(until(lambda: server.station.places_chosen == 1)) and bool(until(lambda: server.station.places_bands)))
time.sleep(0.5)
way(page, "Best")
check("and Best takes the one that hears it", bool(until(asks)) and last()["places"] == ["b"], last())

for name, bands in (("nothing", None), ("a list", []), ("nonsense", {"a": 5, "b": {"hears": "x", "seen": {"low_hz": None}}, "c": {"hears": [None, 3, []], "seen": 1}})):
    page = choosing(["a", "b", "c"])
    server.station.places_bands, server.station.odd = bands, {"/api/elsewhere"}
    way(page, "Best")
    check(f"{name} in place of what they hear does no harm", bool(until(asks)) and len(last()["places"]) in (2, 3), last())
    page.clean(name)

# ---------- down the list by itself ----------
ALL = [f"r{n}" for n in range(1, 13)]
on_80 = lambda ids, **more: {id: {**hears(HAM_80), **more.get(id, {})} for id in ids}
moved = lambda *ids: tell({id: {"state": "other_band", "why": "Now on 6.700 to 7.700 MHz, so 3.860 MHz isn't covered. Disconnected."} for id in ids})
heard = lambda *ids: tell({id: {"state": "ready", "clear_db": 12.0, "share": 0.5} for id in ids})
placed = lambda: last().get("places")
NOBODY = "No other place on your list is on this band now."

page = choosing(ALL[:8], on_80(ALL[:8], r4={"taken": True}, r5=hears(HAM_40), r6=hears(HAM_80, seen=HAM_40, ago=60)))
way(page, "Best")
until(lambda: placed() == ["r1", "r2", "r3"])
heard("r1")
server.station.places_away = True  # so the words stay long enough to be read
moved("r2")
server.station.places_away = False
check("one on another band makes room for the next, and not for one that is taken, away or can't hear it", bool(until(lambda: placed() == ["r1", "r3", "r7"])), last())
check("the row says what goes on", bool(until(lambda: page.text(".ew > p") == "The <i>r2</i> is on another band. Trying the next.")), page.text(".ew > p"))
check("the one that failed is gone from the row", [r[0] for r in rows(page)] == ["Ours", "The <i>r1</i>", "The <i>r3</i>", "The <i>r7</i>"], rows(page))
page.shot("trying-the-next")
heard("r3")
tell({"r7": {"state": "busy", "why": None}})
check("one that is busy as well", bool(until(lambda: placed() == ["r1", "r3", "r8"])), last())
heard("r8")
check("once all are heard the words go", bool(until(lambda: not seen(page, ".ew > p"))), page.text(".ew > p"))
count = len(asks())
tell({"r8": {"state": "gone", "why": "Connection lost again after one reconnect.", "share": 0.0}})
time.sleep(1)
check("one that is lost after it was heard is not replaced", len(asks()) == count and rows(page)[3][1] == "gone", [asks()[count:], rows(page)])
page.clean("the next")

page = choosing(ALL[:4], on_80(ALL[:4]))
way(page, "Blend")
until(lambda: placed() == ["r1", "r2", "r3"])
moved("r1", "r2", "r3")
check("three that fail at once are followed by the one that is left", bool(until(lambda: placed() == ["r4"])) and last()["play"] == "blend", last())
tell({"r4": {"state": "refused", "why": None}})
check("when nobody is left it says so, and ends", bool(until(lambda: page.said() == NOBODY)) and bool(until(lambda: not session(server).others)) and chosen(page) == "Off" and placed() == [], [page.said(), last()])
check("nobody was asked twice", sum("r1" in m["places"] for m in asks()) == 1, asks())
page.clean("nobody left")

page = choosing(ALL, on_80(ALL))
way(page, "Best")
tries = []
until(asks)
for _ in range(12):
    if not until(lambda: placed() and placed() != tries[-1:] and session(server).others and not {*placed()} & {id for ids in tries for id in ids}, 2):
        break
    tries.append(placed())
    moved(*placed())
check("after 8 tries for one press it stops, and says so", sorted(id for ids in tries for id in ids) == ALL[:8] and bool(until(lambda: page.said() == "8 places were tried, and that is enough for now.")) and chosen(page) == "Off", [tries, page.said()])
page.clean("the bound")

for what, stop in (("Off", lambda: way(page, "Off")), ("removing the window", lambda: page.js("m.receivers[0].acts.remove()")), ("another band", lambda: page.js("s.station.band = { ...s.station.band, id: 'other' }"))):
    page = choosing(ALL[:6], on_80(ALL[:6]))
    way(page, "Best")
    until(lambda: placed() == ["r1", "r2", "r3"])
    page.js("window.real = window.fetch; window.fetch = async (...a) => { await new Promise((r) => setTimeout(r, 800)); return real(...a) }")
    moved("r1")
    until(lambda: "Trying the next" in page.text(".ew > p"))
    stop()
    time.sleep(1.5)
    check(f"{what} in the middle stops the search", not any("r4" in m["places"] for m in asks()), asks())

page = choosing(ALL[:6], on_80(ALL[:6]))
way(page, "Best")
until(lambda: placed() == ["r1", "r2", "r3"])
heard("r1", "r2", "r3")
count = len(asks())
page.js("m.tune(m.receivers[0], 3862)")
time.sleep(1)
moved("r1")
time.sleep(1)
check("tuning a little doesn't start it again", len(asks()) == count, asks()[count:])

page = choosing(ALL[:6], on_80(ALL[:6]))
used(page, "r1")
way(page, "Best")
until(lambda: placed() == ["r1"])
heard("r1")
pick = lambda value: page.js(f"(() => {{ const s = document.querySelector('.ew select'); s.value = {value!r}; s.onchange() }})()")
until(lambda: seen(page, ".ew select"))
pick("r3")
until(lambda: placed() == ["r1", "r3"])
count = len(asks())
moved("r3")
time.sleep(1)
check("one that was chosen by name stays and says why", len(asks()) == count and rows(page)[2][1:] == ["on another band", "Now on 6.700 to 7.700 MHz, so 3.860 MHz isn't covered. Disconnected."], [asks()[count:], rows(page)])
check("the choice begins with the next best one", options(page)[0] == "next best one", options(page))
pick("+")
check("which takes the first in the order", bool(until(lambda: placed() == ["r1", "r3", "r2"])), last())
moved("r2")
check("and goes on from there, leaving the others", bool(until(lambda: placed() == ["r1", "r3", "r4"])), last())
moved("r4")
until(lambda: placed() == ["r1", "r3", "r5"])
moved("r5")
until(lambda: placed() == ["r1", "r3", "r6"])
moved("r6")
check("until nobody is left", bool(until(lambda: placed() == ["r1", "r3"] and page.said() == NOBODY)) and chosen(page) == "Best", [last(), page.said()])
page.clean("the next best one")

# ---------- signed out in another tab ----------
fresh("owner", features=["elsewhere"])
page = opened()
way(page, "Best")
until(lambda: session(server).others)
old = session(server)
server.station.role, server.station.features = "visitor", []
old.sock.shutdown(2)
until(lambda: server.station.sessions and session(server) is not old and session(server).receivers, 10)
until(lambda: not page.js("s.isOwner()"))
time.sleep(0.5)
check("who is signed out in another tab asks for nothing and is told nothing wrong", not asks() and "Only the owner" not in page.said(), [asks(), page.said()])
check("and the names of the places are gone", page.count(".pan .ew *") == 0 and not seen(page, ROW), page.js("document.querySelector('.pan .ew').innerHTML"))
page.clean("signed out")

# ---------- a list that is empty, long, or doesn't come ----------
fresh("owner", features=["elsewhere"])
server.station.places = []
page = opened()
check("without any places there is one button", bool(until(lambda: seen(page, ".ew .ad"))) and not seen(page, ".ew .seg"))
page.shot("none")
page.press(".ew .ad")
check("which leads to the settings", bool(until(lambda: page.text("#set h3") == "Listen from elsewhere" and "None yet" in page.text("#set main"))))
place_now = lambda: [(p["name"], p["host"], p["port"], p["kind"]) for p in server.station.places]
add = lambda name, address: (page.fill("Name", name), page.fill("Address", address), page.js("[...document.querySelectorAll('#set main button')].find((b) => b.textContent === 'Add it').click()"))
for typed, host, port in (("receiver.example:8073", "receiver.example", 8073), ("http://receiver.example:8074/#freq=1", "receiver.example", 8074), ("http://receiver.example/", "receiver.example", 80), ("receiver.example", "receiver.example", 8073)):
    server.station.places = []
    server.station.places_revision += 1
    page.js("e.loadPlaces()")
    until(lambda: page.count("#set .opt[data-name='The <i>hill</i>']") == 0)
    add("The <i>hill</i>", typed)
    check(f"{typed} is understood", bool(until(lambda: place_now() == [("The <i>hill</i>", host, port, "openwebrx")])), place_now())
check("it is on the list, as text", bool(until(lambda: "The <i>hill</i>" in page.names())) and page.words("The <i>hill</i>") == "OpenWebRX, receiver.example:8073" and page.count("#set main b i") == 0, page.names())
check("and the form is empty again", bool(until(lambda: page.js(f"{page.row('Name')}.value + {page.row('Address')}.value") == "")))
for typed, kind, port, shown in (("https://receiver.example/", "kiwisdr", 443, "KiwiSDR, https://receiver.example"), ("https://receiver.example:8443", "openwebrx", 8443, "OpenWebRX, https://receiver.example:8443")):
    page.fill("Kind", kind, "select")
    add("Safe", typed)
    check(f"{typed} is taken as it is, with its kind", bool(until(lambda: ("Safe", "receiver.example", port, kind) in place_now() and page.words("Safe") == shown)) and server.station.places[-1]["secure"] is True, [server.station.places, page.names()])
    check("and the choice of a kind begins anew", bool(until(lambda: page.js(f"{page.row('Kind', 'select')}.value") == "openwebrx")))
    page.js(f"{page.row('Safe', 'button')}.click()")
    until(lambda: len(place_now()) == 1)
check("one with http says nothing of https", "secure" not in server.station.places[0], server.station.places)
add("Wrong", "nowhere")
check("a mistake is told in the station's words, and what was typed stays", bool(until(lambda: page.said().startswith("Write only the name"))) and page.js(f"{page.row('Address')}.value") == "nowhere" and "Wrong" not in page.names(), page.said())
server.station.places = [*server.station.places, {"id": "other", "name": "Added elsewhere", "kind": "openwebrx", "host": "other.example", "port": 80}]
server.station.places_revision += 1
page.js(f"{page.row('The <i>hill</i>', 'button')}.click()")
check("Remove takes one away, and leaves what another device added", bool(until(lambda: [p[0] for p in place_now()] == ["Added elsewhere"])), place_now())
until(lambda: "is removed" in page.said())
page.undo()
check("Undo brings it back", bool(until(lambda: sorted(p[0] for p in place_now()) == ["Added elsewhere", "The <i>hill</i>"])), place_now())
check("the windows know of it", bool(until(lambda: seen(page, ".ew .seg") and not seen(page, ".ew .ad"))))
words = page.text("#set main")
check("the page says what it means for others", "takes a place on somebody else's receiver" in words and "They see this station's address" in words)
never = lambda: list(server.station.never_hosts)
block = lambda address: (page.fill("Address never to use", address), page.js("[...document.querySelectorAll('#set main button')].filter((b) => b.textContent === 'Add it').at(-1).click()"))
until(lambda: "Address never to use" in page.names())
block("https://receiver.example:8073/x")
check("an owner who asked is never connected to", bool(until(lambda: never() == ["receiver.example"] and page.said() == "receiver.example is never used now.")) and bool(until(lambda: "receiver.example" in page.names())), [never(), page.said()])
page.undo()
check("with Undo", bool(until(lambda: never() == [])), never())
block("receiver.example")
until(lambda: "receiver.example" in page.names())
server.station.never_hosts, server.station.never_revision = [*never(), "<b>other</b>.example"], server.station.never_revision + 1
page.js(f"{page.row('receiver.example', 'button')}.click()")
check("Remove lets it be used again, and leaves what another device added", bool(until(lambda: never() == ["<b>other</b>.example"] and page.said() == "receiver.example may be used again.")), [never(), page.said()])
page.undo()
check("and Undo puts it back", bool(until(lambda: sorted(never()) == ["<b>other</b>.example", "receiver.example"])) and page.count("#set main b b") == 0, never())
block("nowhere")
check("a mistake there is told, too", bool(until(lambda: page.said().startswith("Write only the name"))) and len(never()) == 2, page.said())
page.shot("settings")
server.station.listens_elsewhere = False
page.js("e.loadPlaces()")
check("and when it can't work now", bool(until(lambda: "can't connect to others" in page.text("#set main"))))
server.station.places = [{"id": f"p{n}", "name": f"Place {n}", "kind": "openwebrx", "host": f"p{n}.example", "port": 80} for n in range(20)]
server.station.places_revision += 1
page.js("e.loadPlaces()")
check("a full list says so", bool(until(lambda: "There is room for 20" in page.text("#set main"))) and "Address" not in page.names())
page.settings("links")
check("the way to it is under Connections, with how many there are", bool(until(lambda: page.js("[...document.querySelectorAll('#set .way')].find((b) => b.dataset.name === 'Listen from elsewhere')?.querySelector('em')?.textContent") == "20")))
page.js("(() => { const f = document.querySelector('#set .find'); f.value = 'openwebrx'; f.oninput() })()")
check("and a search finds it", bool(until(lambda: "Listen from elsewhere" in page.names())), page.names())
page.leave()
way(page, "Best")
check("of a long list the first few are asked", bool(until(asks)) and last()["places"] == ["p0", "p1", "p2"] and not seen(page, ".ew select"), last())
page.clean("the list")

fresh("owner", features=["elsewhere"])
server.station.places_away = True
page = opened()
until(lambda: server.station.places_asked)
way(page, "Best")
check("a list that doesn't come is told", bool(until(lambda: "didn't come" in page.said())) and not asks() and chosen(page) == "Off", page.said())

# ---------- hands, short windows ----------
SMALL = "[...document.querySelectorAll('.ew button, .ew select')].filter((b) => b.checkVisibility() && Math.min(b.getBoundingClientRect().height, b.getBoundingClientRect().width) < 43.5).map((b) => b.outerHTML.slice(0, 90))"
OUTSIDE = "[...document.querySelectorAll('.ew *')].filter((b) => b.checkVisibility() && (b.getBoundingClientRect().right > b.closest('.in').getBoundingClientRect().right + .5 || b.getBoundingClientRect().left < 0)).map((b) => b.outerHTML.slice(0, 90))"
NAMELESS = "[...document.querySelectorAll('.ew button, .ew select')].filter((b) => !(b.ariaLabel || b.textContent.trim())).length"
# The longest that the server says of a place, and how many lines they may take. Only what another site says makes three or four.
WORDS_OF_PLACES = [("Reconnect hold-off: 94 s. Quick reconnects can get this station banned there.", 2), ("Synced: 1,240 ms behind ours, tuned 114 Hz off.", 2), ("Sync uncertain, blending paused: about 1,240 ms behind ours, tuned 114 Hz off.", 2),
                   ("Now on 144.000 to 146.000 MHz (Two meters and more), so 7.185 MHz isn't fully covered. Disconnected.", 3), ("This station is connected there already, for another receiver. One connection per site.", 2),
                   ("Closed by the site before any sound. Next attempt possible in 3 min.", 2), ("Unknown audio compression, can't be played. Next attempt possible in 2 min.", 2), ("Connection lost again after one reconnect. Next attempt possible in 2 min.", 2), ("All listener slots taken. Site says: “Too many users are listening here at the…”. Next attempt possible in 3 min.", 4)]
MANY = [{"id": n, "name": name, "kind": "openwebrx", "host": f"{n}.example", "port": 80} for n, name in (("hill", "The hill"), ("coast", "A very long name of a place on the coast"), ("lake", "Lake"), ("wood", "Wood"))]
for width, height, touch in ((1440, 900, False), (1024, 520, False), (820, 1180, True), (390, 844, True), (320, 568, True)):
    fresh("owner", features=["elsewhere", "captions"])
    server.station.places = MANY
    page = opened(width=width, height=height)
    if touch:
        hand(page, width, height)
    where = f"at {width} x {height}"
    phone = width < 760
    if phone:
        page.js("m.receivers[0].acts.whole(); document.querySelector('#whole .grip').click()")
    until(lambda: seen(page, ".ew .seg"))
    used(page, "hill", "coast", "lake")
    way(page, "Best")
    until(lambda: session(server).others)
    tell({**READY, "coast": {"state": "lining_up"}, "lake": {"state": "other_band", "why": "Now on 6.700 to 7.700 MHz (40 m), so 3.860 MHz isn't covered. Disconnected."}}, ends_in_s=290)
    until(lambda: status(page) == "Hearing The hill" and seen(page, ".ew .still"))
    time.sleep(0.5)
    check(f"{where} all of it fits", page.js(OUTSIDE) == [] and page.js("document.documentElement.scrollWidth <= innerWidth && (() => { const i = document.querySelector('.ew').closest('.in'); return i.scrollWidth <= i.clientWidth })()"), page.js(OUTSIDE))
    check(f"{where} everything has a name{' and room for a hand' if touch else ''}", page.js(NAMELESS) == 0 and (not touch or page.js(SMALL) == []), page.js(SMALL))
    reach = page.js("(() => { document.querySelector('.ew .still').scrollIntoView({ block: 'nearest' }); const b = document.querySelector('.ew .still').getBoundingClientRect(); return document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)?.className })()")
    check(f"{where} its last button can be reached", reach == "still", reach)
    page.shot(f"wide-{width}")
    LINES = "(() => { const p = document.querySelector('.pan li[data-id=hill] p, #whole li[data-id=hill] p'), b = document.querySelector('li[data-id=coast]').getBoundingClientRect(), r = p.getBoundingClientRect(); return [Math.round(p.clientHeight / 17), r.bottom <= b.top + 1 && p.scrollWidth <= p.clientWidth] })()"
    long = {}
    for words, most in WORDS_OF_PLACES:
        tell({"hill": {"why": words}})
        until(lambda: page.js("document.querySelector('li[data-id=hill] p').textContent") == words)
        lines, clear = page.js(LINES)
        if lines > most or not clear or page.js(OUTSIDE):
            long[words] = [lines, clear]
    check(f"{where} the longest words wrap and cover nothing", not long, long)
    tell({"hill": {"why": WORDS_OF_PLACES[0][0]}})
    page.shot(f"words-{width}")
    if phone:
        page.js("document.querySelector('#notice button').click()")
        page.js("document.querySelector('.ew').scrollIntoView({ block: 'end' })")
        page.shot(f"phone-{width}")
        page.js("document.querySelector('#whole .grip').click()")
        time.sleep(0.4)
        clear = page.js("(() => { const a = document.querySelector('#whole .st').getBoundingClientRect(), b = document.querySelector('#whole .lk').getBoundingClientRect(); return a.right <= innerWidth && (a.right <= b.left || a.top >= b.bottom) })()")
        check(f"{where} the label on the picture lies clear of its button", clear)
        page.shot(f"phone-closed-{width}")
        page.js("m.receivers[0].acts.addPlace()")
        until(lambda: page.text("#set h3") == "Listen from elsewhere")
        check(f"{where} the button for a new place leads out of the whole screen", page.js("document.getElementById('whole').hidden") and seen(page, "#set h3"))
        page.leave()
    page.settings("elsewhere")
    until(lambda: "The hill" in page.names())
    time.sleep(0.2)
    check(f"{where} the settings page fits", page.js("document.querySelector('#set main').scrollWidth <= document.querySelector('#set main').clientWidth") and (not touch or page.js("[...document.querySelectorAll('#set main :is(button,input)')].filter((b) => b.checkVisibility()).every((b) => b.getBoundingClientRect().height >= 43.5)")))
    page.shot(f"settings-{width}")
    page.clean(where)
# ---------- a receiver that the station closed ----------
fresh("owner", features=["elsewhere"])
page = opened()
used(page, "hill")
session(server).text("closed", id=rx(), why="The radio was taken away.")
until(lambda: status(page) == "The radio was taken away.")
way(page, "Best")
check("a receiver that the station closed asks no other places, and says why", bool(until(lambda: page.said() == "This receiver isn't running right now.")) and not asks() and chosen(page) == "Off" and rows(page) == [], [page.said(), asks(), chosen(page), rows(page)])
page.clean("a closed receiver")

# ---------- what visitors may do ----------
fresh("owner", features=["elsewhere"])
server.station.visitors = {"revision": 1, "open": False, "shared": []}
page = opened()
page.settings("elsewhere")
may = "[aria-label='Visitors may listen from elsewhere']"
check("visitors may do nothing at first", bool(until(lambda: page.count(may))) and page.js(f"document.querySelector(\"{may}\").getAttribute('aria-checked')") == "false" and "Only you" not in page.js("[...document.querySelectorAll('#set main button')].map((b) => b.textContent)"))
page.js(f"document.querySelector(\"{may}\").click()")
check("one switch lets them", bool(until(lambda: server.station.visitors["open"])) and server.station.visitors["shared"] == [], server.station.visitors)
until(lambda: page.count("[aria-label$='only for you. Change it']") == len(server.station.places))
first = server.station.places[0]["id"]
page.js("document.querySelector(\"[aria-label$='only for you. Change it']\").click()")
check("and each place is only for the owner until it is shared", bool(until(lambda: server.station.visitors["shared"] == [first])), server.station.visitors)
until(lambda: "Visitors can hear" in page.said())
page.shot("visitors")
page.undo()
check("Undo takes that back", bool(until(lambda: server.station.visitors["shared"] == [])), server.station.visitors)
page.clean("visitors")

fresh("visitor", features=["elsewhere"])
server.station.places, server.station.most_at_once = server.station.places[:1], 1
page = opened()
check("a visitor has the row, and nothing to manage", bool(until(lambda: seen(page, ROW))) and not seen(page, ".ew .ad"))
server.station.places = []
server.station.places_revision += 1
page.js("e.loadPlaces()")
check("without anything shared it points to the map", bool(until(lambda: "World, Show, Receivers" in (page.text(".pan .ew") or ""))), page.text(".pan .ew"))
server.station.most_at_once = 3
page.clean("a visitor")
finish()
