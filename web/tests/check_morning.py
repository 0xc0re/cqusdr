"""The owner's morning: the overview, settings changed on two devices, missing programs, and the station's name."""
from browser import *

LAYOUT = '{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3860,"x":40,"y":240}]}}'
setting = lambda name, control="input": f"[...document.querySelectorAll('#set .opt')].find((o) => o.querySelector('b').textContent === {name!r}).querySelector({control!r})"


def put(page, name, value, control="input"):
    page.js(f"(() => {{ const i = {setting(name, control)}; i.value = {value!r}; i.dispatchEvent(new Event('change')) }})()")


def opened(**more):
    page = Page(store=LAYOUT, **more)
    until(lambda: page.count(".pan") == 1)
    return page


def settings(page, name=None):
    page.js("document.getElementById('setb').click()")
    until(lambda: page.count("#set nav button"))
    if name:
        page.settle_on(name)


def save(page):
    page.js("[...document.querySelectorAll('#set .foot button')].at(-1).click()")


def answer(page, words):
    page.js(f"[...document.querySelectorAll('#set .need button')].find((b) => b.textContent === {words!r}).click()")


dotted = lambda page: page.js("['more', 'setb'].map((id) => document.getElementById(id).hasAttribute('data-needs'))")
bands = lambda: {b["id"]: b for b in server.station.setup["radios"][0]["bands"]}
said = lambda page: page.text("#toast span") or ""
together = lambda page: bool(until(lambda: said(page) == "Saved, together with what you changed elsewhere."))
main = lambda page: page.text("#set main") or ""

# ---------- the overview ----------
fresh("owner")
page = opened()
until(lambda: server.station.looked_over)
check("while all is well there is no dot", dotted(page) == [False, False])
settings(page)
check("all is well, in one sentence", bool(until(lambda: page.text("#set h3") == "All is well.80 m, 3 people listening, running for 6 days.")), page.text("#set h3"))
check("nothing asks for anything", page.count("#set .need") == 0)
lines = page.js("[...document.querySelectorAll('#set .calm dd')].map((e) => e.textContent)")
check("at most six calm lines", len(lines) == 6 and page.count("#set main table, #set main canvas, #set main svg") == 0, lines)
check("with what was heard and what was sent", "1,212 heard since the start, the last a minute ago" in lines[2] and "214 sent, the last 4 minutes ago" in lines[3], lines)
check("names stay text", lines[0] == "Test <b>radio</b> on 80 m. The time machine reaches back 25 minutes." and page.count("#set main b") == 0)
time.sleep(.3)
page.shot("overview-well")
page.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=1, mobile=False)
time.sleep(.3)
page.shot("overview-well-phone")
page.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)
server.station.down = True
check("a radio that just stopped is not called well", bool(until(lambda: "isn't answering right now" in page.text("#set h3"), 14)), page.text("#set h3"))
server.station.down = False
server.station.needs = [{"kind": "radio", "radio": "radio", "name": "Test <b>radio</b>", "for_s": 180}, {"kind": "program", "radio": "radio", "band": "40m", "decoders": ["ft8"], "for_s": 90}, {"kind": "proxy", "for_s": 300}, {"kind": "from later", "for_s": 1}]
check("within ten seconds it says what needs the owner", bool(until(lambda: page.count("#set .need") == 3, 14)), main(page))
check("and counts them", page.text("#set h3") == "3 things need you.", page.text("#set h3"))
check("in plain sentences, as text", "Test <b>radio</b> has sent nothing for 3 minutes." in main(page) and "FT8 is switched on, but its program isn't on this computer." in main(page) and page.count("#set main b") == 0, main(page))
check("and the menu has a dot", dotted(page) == [True, True])
check("which is said aloud too", "needs you" in page.js("document.querySelector('#more summary').ariaLabel") or "need you" in page.js("document.querySelector('#more summary').ariaLabel"))
answer(page, "How to list it")
check("what has no page says how to do it", page.js("!document.querySelector('.need .steps').hidden") and "trusted_proxies" in page.text(".need .steps code"))
page.js("document.querySelector('[aria-expanded=true]').focus()")
asked = server.station.looked_over
until(lambda: server.station.looked_over > asked, 14)
time.sleep(.3)
check("it stays open and keeps the keyboard while nothing changes", page.js("!document.querySelector('.need .steps').hidden && document.activeElement.textContent === 'How to list it'"))
page.shot("overview-needs")
for width, height, name in ((1024, 560, "short"), (390, 844, "phone")):
    page.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=False)
    time.sleep(.3)
    check(f"at {width} pixels nothing sticks out at the side", page.js("document.querySelector('#set main').scrollWidth <= document.querySelector('#set main').clientWidth && [...document.querySelectorAll('#set main *')].every((e) => e.getBoundingClientRect().right <= innerWidth)"))
    page.shot(f"overview-{name}")
check("and buttons there are big enough for a finger", page.js("[...document.querySelectorAll('.need button')].every((b) => b.getBoundingClientRect().height >= 44)"))
page.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)

# ---------- a program that isn't there ----------
answer(page, "Show me")
check("its button leads to the band", bool(until(lambda: page.text("#set h3") == "40 m")))
missing = "document.querySelector('#set .sw[data-missing]')"
check("where the switch is dimmed and says why", page.js(f"{missing}.ariaLabel") == "Always decode FT8" and "Its program isn't on this computer" in main(page))
check("one that is off can't be switched on", page.js(f"{missing}.disabled"))
page.settle_on("40 m")
answers = "[...document.querySelectorAll('#set .how')]"
page.js(f"{answers}[0].click()")
check("and how to add it", "jt9" in page.text(".steps p") and page.text(".steps code") == "sudo apt install --no-install-recommends wsjtx", page.text(".steps"))
page.js(f"{missing}.scrollIntoView({{ block: 'center' }})")
page.shot("program-missing")
page.js(setting("Everything", "button") + ".click()")
check("everything means everything that is there", page.js(f"{missing}.ariaChecked") == "false" and page.js(setting("WSPR", "button") + ".ariaChecked") == "true")
page.js("[...document.querySelectorAll('#set .foot button')][0].click()")
bands()["40m"]["background"] = [["ft8", 7074000]]
bands()["80m"]["background"] = [["sstv", 3845000]]
server.station.revision += 1
page.js("[...document.querySelectorAll('#set .foot button')].at(-1).click()")
settings(page, "80 m")
heard = setting("Pictures (SSTV)", "small") + ".textContent"
check("one that works says what it heard", bool(until(lambda: page.js(heard) == "At 3.845 MHz. 412 heard since the start, the last a minute ago.")), page.js(heard))
page.settle_on("40 m")
check("one that is on without a program isn't green, and can be switched off", page.js(f"{missing}.ariaChecked === 'true' && !{missing}.disabled && getComputedStyle({missing}).backgroundColor") == "rgba(255, 255, 255, 0.18)", page.js(f"getComputedStyle({missing}).backgroundColor"))
page.js(f"{missing}.click()")
save(page)
check("and then it is off", bool(until(lambda: bands()["40m"]["background"] == [])))
until(lambda: page.text("#set .go") == "Done")
save(page)
check("the settings close", bool(until(lambda: page.js("document.getElementById('set').hidden"))))
page.clean("the overview")

# ---------- two devices ----------
fresh("owner")
first, second = opened(), Page(store=None)
until(lambda: second.count("#bands button"))
settings(first, "80 m")
settings(second, "40 m")
put(first, "Name", "Eighty")
save(first)
until(lambda: bands()["80m"]["name"] == "Eighty")
put(second, "Name", "Forty")
save(second)
check("different things from two devices are both saved", together(second) and [b["name"] for b in bands().values()] == ["Eighty", "Forty"], (said(second), bands()))
check("and Save works on", second.text("#set .go") == "Done")
check("the page shows what came from elsewhere", second.js("[...document.querySelectorAll('#set nav>button')].some((b) => b.firstChild.textContent === 'Eighty')"))

# The first page is behind now, and both change the same.
until(lambda: first.text("#set .go") == "Done")
put(second, "Name", "20 A")
save(second)
until(lambda: bands()["40m"]["name"] == "20 A")
first.settle_on("40 m")
put(first, "Name", "20 B")
until(lambda: first.text("#set .go") == "Save")
put(first, "Only for me", "", "button")
first.js(setting("Only for me", "button") + ".click()")
save(first)
check("the same thing changed on both is asked about", bool(until(lambda: "is called “20 A” on another device and “20 B” here." in main(first))), main(first))
buttons = first.js("[...document.querySelectorAll('#set .need button')].map((b) => b.textContent)")
check("with a button for each value", buttons == ["“20 A”", "“20 B”"], buttons)
first.shot("conflict")
first.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=1, mobile=False)
time.sleep(.3)
first.shot("conflict-phone")
first.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)
check("until then nothing is saved and nothing is lost", bands()["40m"]["name"] == "20 A" and first.js("[...document.querySelectorAll('#set nav>button')].some((b) => b.firstChild.textContent === '20 B')"))
first.key("Escape")
check("and the settings stay open", first.js("!document.getElementById('set').hidden"))
first.js("document.querySelector('#set .need button').focus()")
answer(first, "“20 B”")
check("the answer is saved with everything else", together(first) and (bands()["40m"]["name"], bands()["40m"]["owner_only"]) == ("20 B", True), bands()["40m"])
check("and the page that was open is back", first.text("#set h3") == "20 B", first.text("#set h3"))
put(second, "Name", "20 C")
save(second)
until(lambda: second.count("#set .need"))
answer(second, "“20 B”")
check("the other value can win as well", bool(until(lambda: second.text("#set h3") == "20 B")) and bands()["40m"]["name"] == "20 B" and second.text("#set .go") == "Done")

# What two devices do to the list of bands.
for tab in (first, second):
    tab.js("[...document.querySelectorAll('#set .foot button')].at(-1).click()")
    settings(tab)
for tab, name in ((first, "Mine"), (second, "Yours")):
    tab.js("[...document.querySelectorAll('#set nav .add')][0].click()")
    put(tab, "Name", name)
    save(tab)
    until(lambda: name in [b["name"] for b in bands().values()])
check("a band added on each device: both are there, with ids of their own", [b["name"] for b in server.station.setup["radios"][0]["bands"]][2:] == ["Mine", "Yours"] and len(bands()) == 4, list(bands()))
until(lambda: first.text("#set .go") == "Done")
first.settle_on("Mine")
first.js("[...document.querySelectorAll('#set main button')].find((b) => b.textContent === 'Remove this band').click()")
save(first)
check("one removed here while another was added elsewhere", together(first) and [b["name"] for b in bands().values()][2:] == ["Yours"], list(bands()))
first.clean("the first device")
second.clean("the second device")

# The rules by themselves, with invented bands.
merge = lambda was, mine, theirs, choice="undefined": second.js(f"import('/together.js').then(({{ together }}) => {{ const {{ radios, asks }} = together({json.dumps(was)}, {json.dumps(mine)}, {json.dumps(theirs)}, () => {choice}); return [radios, asks.map((a) => a.field)] }})")
band = lambda id, **more: {"id": id, "name": id, "low_hz": 1e6, "high_hz": 2e6, "center_hz": 1.5e6, "rate": 2e6, "segments": [[1e6, "All"]], "background": [], **more}
radio = lambda *bands, **more: [{"id": "r", "name": "R", "on": True, "bands": list(bands), **more}]
ids = lambda out: [b["id"] for b in out[0][0]["bands"]]
a, b, c, d = map(band, "abcd")
check("nothing changed is nothing to ask", merge(radio(a, b), radio(a, b), radio(a, b)) == [radio(a, b), []])
check("an order from here and a new band from there", ids(merge(radio(a, b, c), radio(c, a, b), radio(a, d, b, c))) == ["c", "a", "d", "b"])
check("two orders are asked about", merge(radio(a, b, c), radio(b, a, c), radio(a, c, b))[1] == ["order"])
check("removed here and changed there is asked about", merge(radio(a, b), radio(a), radio(a, {**b, "gain": 4}))[1] == ["gone"])
check("and either answer counts", [ids(merge(radio(a, b), radio(a), radio(a, {**b, "gain": 4}), which)) for which in ("'mine'", "'theirs'")] == [["a"], ["a", "b"]])
check("decoders are put together one by one", sorted(merge(radio(a), radio({**a, "background": [["ft8", 1.1e6]]}), radio({**a, "background": [["wspr", 1.2e6]]}))[0][0]["bands"][0]["background"]) == [["ft8", 1.1e6], ["wspr", 1.2e6]])
check("where a band is stays in one piece", merge(radio(a), radio({**a, "low_hz": 1.1e6}), radio({**a, "high_hz": 1.9e6}))[1] == ["place"])
check("what no longer fits together is asked about", merge(radio(a), radio({**a, "high_hz": 1.4e6}), radio({**a, "background": [["ft8", 1.8e6]]}))[1] == ["whole"])
check("a plan doesn't lead to a band that is gone", merge(radio(a, b, rest=[[1, "a"], [2, "b"]]), radio(a, b, rest=[[1, "a"], [2, "b"]]), radio(a, rest=[[1, "a"]]))[0][0]["rest"] == [[1, "a"]])

# ---------- the station's name ----------
second.settle_on("Station")
typed = lambda name, value: second.js(f"(() => {{ const i = {setting(name)}; i.value = {value!r}; i.dispatchEvent(new Event('input')) }})()")
check("the front door is there, as it is now", second.text(".door b") == "A test radio" and "across the world" in second.text(".door p"))
typed("Name", "The <i>Hill</i>")
typed("A sentence for visitors", "A long wire above a barn.")
check("and changes while the owner types, as text", second.text(".door b") == "The <i>Hill</i>" and second.count(".door i") == 0 and second.text(".door p") == "A long wire above a barn." and not server.station.about["station"].get("name"))
second.shot("name")
put(second, "Name", "The <i>Hill</i>")
until(lambda: server.station.about["station"].get("name"))
until(lambda: second.js("document.title") == "The <i>Hill</i>")
put(second, "A sentence for visitors", "A long wire above a barn.")
check("both are kept, and count on this page at once", bool(until(lambda: server.station.about["station"].get("about") == "A long wire above a barn." and second.js("document.querySelector('meta[name=description]').content") == "A long wire above a barn.")) and second.js("document.title") == "The <i>Hill</i>")
second.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=1, mobile=False)
time.sleep(.3)
second.shot("name-phone")
second.clean("the name")

# ---------- never for a visitor ----------
fresh("visitor")
server.station.needs = [{"kind": "captions", "for_s": 300}]
guest = opened()
time.sleep(1)
check("a visitor sees no dot, and the page doesn't even ask", dotted(guest) == [False, False] and server.station.looked_over == 0)
guest.clean("a visitor")
fresh("owner")
server.station.needs = [{"kind": "captions", "for_s": 300}]
boss = opened()
check("the owner sees it without opening anything", bool(until(lambda: dotted(boss) == [True, True])))
boss.shot("dot")
boss.js("document.getElementById('role').click()")
check("but not in the visitor's view", bool(until(lambda: dotted(boss) == [False, False])))
boss.js("document.getElementById('role').click()")
check("and again after it", bool(until(lambda: dotted(boss) == [True, True])))
server.station.needs = []
settings(boss)
check("it goes away with its reason", bool(until(lambda: dotted(boss) == [False, False], 14)))
boss.clean("the dot")

finish()
