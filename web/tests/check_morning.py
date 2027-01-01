"""The owner's morning: whether all is well, missing programs, settings changed on two devices, and the station's name."""
from browser import *

LAYOUT = '{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3860,"x":40,"y":240}]}}'
def opened(**more):
    page = Page(store=LAYOUT, **more)
    until(lambda: page.count(".pan") == 1)
    return page


def answer(page, words):
    page.js(f"[...document.querySelectorAll('#set .need button')].find((b) => b.textContent === {words!r}).click()")


dotted = lambda page: page.js("['more', 'setb'].map((id) => document.getElementById(id).hasAttribute('data-needs'))")
bands = lambda: {b["id"]: b for b in server.station.setup["radios"][0]["bands"]}
said = lambda page: page.text("#toast span") or ""
main = lambda page: page.text("#set main") or ""

# ---------- the overview ----------
fresh("owner")
page = opened()
until(lambda: server.station.looked_over)
check("while all is well there is no dot", dotted(page) == [False, False])
check("the settings open on the overview", page.settings() == "Overview")
head = lambda: page.text("#set .state p") or ""
check("all is well, in one sentence", bool(until(lambda: head() == "All is well.")) and page.text("#set .state small") == "Running for 6 days.", page.text("#set .state"))
check("nothing asks for anything", page.count("#set .need") == 0)
tiles = page.js("[...document.querySelectorAll('#set .well div')].map((e) => e.textContent)")
check("four numbers", tiles == ["80 mon the radio", "3listeners", "1,212heard so far", "23%of one core"], tiles)
check("with what was heard and what was sent", "SSTV on 80 m, a minute ago" == page.words("Last heard") and "214 sent, the last 4 minutes ago" in page.words("Reports to others"), page.names())
check("names stay text", page.js("document.querySelector('#set .well div').title") == "Test <b>radio</b>: 80 m" and page.count("#set main b b") == 0)
time.sleep(.3)
page.shot("overview-well")
page.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=1, mobile=False)
time.sleep(.3)
page.shot("overview-well-phone")
page.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)
server.station.down = True
check("a radio that just stopped is not called well", bool(until(lambda: "isn't answering right now" in head(), 14)), head())
server.station.down = False
server.station.needs = [{"kind": "radio", "radio": "radio", "name": "Test <b>radio</b>", "for_s": 180}, {"kind": "program", "radio": "radio", "band": "40m", "decoders": ["ft8"], "for_s": 90}, {"kind": "captions", "for_s": 300}, {"kind": "from later", "for_s": 1}]
server.station.odd = {"/api/overview"}  # for the last of them
check("within ten seconds it says what needs the owner", bool(until(lambda: page.count("#set .need") == 3, 14)), main(page))
check("and counts them", head() == "3 things need you.", head())
check("in plain sentences, as text", "Test <b>radio</b> has sent nothing for 3 minutes." in main(page) and "FT8 is switched on, but its program isn't on this computer." in main(page) and page.count("#set main b b") == 0, main(page))
check("and the menu has a dot", dotted(page) == [True, True])
check("which is said aloud too", "needs you" in page.js("document.querySelector('#more summary').ariaLabel") or "need you" in page.js("document.querySelector('#more summary').ariaLabel"))
answer(page, "What to do")
check("what has no page says how to do it", page.count(".need .steps") == 1 and "speech.sh" in page.text(".need .steps code"))
page.js("document.querySelector('[aria-expanded=true]').focus()")
asked = server.station.looked_over
until(lambda: server.station.looked_over > asked, 14)
time.sleep(.3)
check("it stays open and keeps the keyboard while nothing changes", page.js("!!document.querySelector('.need .steps') && document.activeElement.textContent === 'What to do'"))
page.shot("overview-needs")
needs = server.station.needs
server.station.needs = [{"kind": "failing", "radio": "radio", "band": "80m", "decoders": ["ft8", "wspr"], "for_s": 200}, {"kind": "disk", "free": 1_400_000_000, "for_s": 90}]
server.station.odd = set()
check("programs that only fail and a full disk are told too", bool(until(lambda: "FT8 and WSPR are switched on, but their programs fail every time." in main(page) and "The disk is nearly full: 1.4 GB left." in main(page), 14)), main(page))
answer(page, "What to do")
check("with a way to look into the first", "docker image ls" in page.text(".need .steps code"))
page.shot("overview-failing")
answer(page, "See what is kept")
check("and what is kept for the second", bool(until(lambda: page.text("#set h3") == "What is kept")), page.text("#set h3"))
page.settings("overview")
server.station.needs, server.station.odd = needs, {"/api/overview"}
until(lambda: page.count("#set .need") == 3, 14)
for width, height, name in ((1024, 560, "short"), (390, 844, "phone")):
    page.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=False)
    time.sleep(.3)
    check(f"at {width} pixels nothing sticks out at the side", page.js("document.querySelector('#set main').scrollWidth <= document.querySelector('#set main').clientWidth && [...document.querySelectorAll('#set main *')].every((e) => e.getBoundingClientRect().right <= innerWidth)"))
    page.shot(f"overview-{name}")
check("and buttons there are big enough for a finger", page.js("[...document.querySelectorAll('.need button')].every((b) => b.getBoundingClientRect().height >= 44)"))
page.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)

# ---------- a check of everything ----------
page.settings("overview")
server.station.check_takes = 1
check("the overview leads to a check of the station", page.follow("Check this station") == "Check this station", page.text("#set h3"))
button = lambda: page.js("(() => { const b = document.querySelector('#set main .btn'); return [b.textContent, b.disabled] })()")
check("which begins at once and can't be begun twice", button() == ["Checking…", True], button())
check("and gives a line for each thing", bool(until(lambda: page.count("#set .found") == 4, 5)) and server.station.checks == 1, main(page))
found = page.js("[...document.querySelectorAll('#set .found')].map((e) => [e.dataset.is, e.querySelector('em').textContent, e.querySelector('b').textContent, e.querySelectorAll('p').length])")
check("with what it is, how it is, why and what to do", found == [["ok", "OK", "Data folder", 1], ["wrong", "Wrong", "Disk", 2], ["skipped", "Skipped", "Radio Test <b>radio</b>", 1], ["missing", "Missing", "Program jt9", 2]], found)
check("what is to be typed can be copied as it is", page.text("#set .found code") == "sudo apt install --no-install-recommends wsjtx" and "`" not in main(page), page.text("#set .found code"))
check("counted above, and all of it as text", page.text("#set .state p") == "1 thing is wrong." and page.js("[...document.querySelectorAll('#set .state small')].map((e) => e.textContent)") == ["1 thing is missing.", "1 thing was not looked at. Below is why."] and page.count("#set .found b b") == 0, page.text("#set .state"))
for width, height, name in ((1440, 900, ""), (390, 844, "-phone"), (320, 568, "-small")):
    page.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=False)
    time.sleep(.3)
    check(f"at {width} pixels it fits", page.js("document.querySelector('#set main').scrollWidth <= document.querySelector('#set main').clientWidth"))
    page.shot(f"check{name}")
page.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)
all_found = server.station.found_out["lines"]
server.station.found_out = {"lines": [all_found[0], {**all_found[2], "why": "Not measured, because the server has it. It says: no samples for 3 seconds."}]}
page.js("document.querySelector('#set main .btn').click()")
check("a radio that was not looked at is not called well", bool(until(lambda: page.text("#set .state p") == "Nothing that was looked at is wrong." and page.count("#set .found") == 2, 5)), main(page))
server.station.found_out = {"lines": all_found[:1]}
page.js("document.querySelector('#set main .btn').click()")
check("it can be done again", bool(until(lambda: page.text("#set .state p") == "Nothing is wrong." and page.count("#set .found") == 1, 5)) and server.station.checks == 3, main(page))
page.settings("overview")

# ---------- a program that isn't there ----------
answer(page, "Show me")
check("its button leads to what is always decoded", bool(until(lambda: page.text("#set h3") == "Always decode")))
chip = lambda band, name: f"[...document.querySelectorAll('#set [role=group][aria-label={json.dumps(band)}] button')].find((b) => b.firstChild.textContent === {name!r})"
pressed = lambda band, name: page.js(f"{chip(band, name)}.ariaPressed") == "true"
check("where the mode is dimmed and says why", "its program isn't on this computer" in page.js(f"{chip('40 m', 'FT8')}.ariaLabel") and page.js(f"getComputedStyle({chip('40 m', 'FT8')}).opacity < .6"))
check("and how to add it", "jt9" in page.text("#set .steps p") and page.text("#set .steps code") == "sudo apt install --no-install-recommends wsjtx", page.text("#set .steps"))
page.shot("program-missing")
page.js(f"{chip('40 m', 'FT8')}.click()")
check("pressed again it is explained no more", page.count("#set .steps") == 0)
page.js(f"{chip('40 m', 'FT8')}.click()")
check("one that is off can't be switched on", bands()["40m"]["background"] == [] and not pressed("40 m", "FT8") and page.count("#set .steps") == 1)
# The ready-made image has few programs, and nothing can be added to it.
plain = server.station.overview
server.station.overview = lambda: {**plain(), "ready_made": True}
page.settings("overview")
page.settings("decode")
def explained():
    page.js(f"{chip('40 m', 'FT8')}.click()")
    return page.text("#set .steps code") == "echo CQ_IMAGE=cqusdr >>.env && docker compose up --detach --build"
check("in the ready-made image it says how to build one that has it", bool(until(explained, 8)) and "jt9, which the ready-made image doesn't have" in page.text("#set .steps p"), page.text("#set .steps"))
server.station.overview = plain
page.settings("overview")
page.settings("decode")
# Pressed quickly after each other, all of them count.
page.js(f"{chip('80 m', 'SSTV')}.click(); {chip('40 m', 'WSPR')}.click(); {chip('40 m', 'FT4')}.click()")
check("three modes in a row are all saved", bool(until(lambda: (bands()["80m"]["background"], sorted(bands()["40m"]["background"])) == ([["sstv", 3845000]], [["ft4", 7047500], ["wspr", 7038600]]))), bands())
check("one that works says what it heard", bool(until(lambda: page.js(f"{chip('80 m', 'SSTV')}.ariaLabel") == "SSTV, 412 heard")), page.js(f"{chip('80 m', 'SSTV')}.ariaLabel"))
until(lambda: said(page) == "FT4 on 40 m: on")
page.undo()
check("Undo takes back the last one", bool(until(lambda: bands()["40m"]["background"] == [["wspr", 7038600]] and not pressed("40 m", "FT4"))), bands()["40m"]["background"])
bands()["40m"]["background"] = [["ft8", 7074000]]
server.station.revision += 1
page.settings("decode")
check("one that is on without a program can be switched off", bool(until(lambda: pressed("40 m", "FT8"))))
page.js(f"{chip('40 m', 'FT8')}.click()")
check("and then it is off", bool(until(lambda: bands()["40m"]["background"] == [])))
check("the settings close", page.leave() and page.js("document.getElementById('set').childNodes.length") == 0)
page.clean("the overview")

# ---------- two devices ----------
fresh("owner")
first, second = opened(), Page(store=None)
until(lambda: second.count("#bands button"))
replaced = "It replaces what somebody else just changed."
first.settings("band", "80m")
second.settings("band", "40m")
first.fill("Name", "Eighty")
until(lambda: bands()["80m"]["name"] == "Eighty")
second.js(second.row("Name") + ".focus()")
second.js(f"(() => {{ const i = {second.row('Name')}; i.value = 'Fort' }})()")
check("what the other device saved arrives by itself", bool(until(lambda: second.js("[...document.querySelectorAll('#bands button')].some((b) => b.textContent === 'Eighty')"), 8)))
check("and what is being typed stays, with the keyboard", second.js(second.row("Name") + ".value") == "Fort" and second.js(f"document.activeElement === {second.row('Name')}"))
second.fill("Name", "Forty")
check("different things from two devices are both saved", bool(until(lambda: [b["name"] for b in bands().values()] == ["Eighty", "Forty"])) and replaced not in said(second), (said(second), bands()))

def at_once(change, elsewhere):
    """Change something on the first page at the same moment as another device does, which it can't know yet:
    the other one's arrives just before it."""
    station = server.station
    take = station.set_up

    def after_the_other(asked):
        station.set_up = take
        elsewhere(station.setup["radios"][0])
        station.revision += 1
        return take(asked)

    station.set_up = after_the_other
    change()


first.settings("band", "40m")
until(lambda: first.js(first.row("Name") + ".value") == "Forty")
at_once(lambda: first.turn("Only for me"), lambda r: r["bands"][1].update(name="20 A"))
check("a change made elsewhere at the same time is put together with mine", bool(until(lambda: (bands()["40m"]["name"], bands()["40m"]["owner_only"]) == ("20 A", True))), bands()["40m"])
check("without a word, as nothing was replaced", bool(until(lambda: said(first) == "Forty is only for you now.")), said(first))
until(lambda: first.js(first.row("Name") + ".value") == "20 A")
at_once(lambda: first.fill("Name", "20 B"), lambda r: r["bands"][1].update(name="20 C"))
check("where both changed the very same, the one just made counts", bool(until(lambda: bands()["40m"]["name"] == "20 B")), bands()["40m"]["name"])
check("and says so", bool(until(lambda: said(first) == f"It is called 20 B now. {replaced}")), said(first))
first.shot("replaced")
first.undo()
check("Undo gives the other one its own back", bool(until(lambda: bands()["40m"]["name"] == "20 C")), bands()["40m"]["name"])
check("nobody is asked which one counts", first.count("#set .need") == 0 and "Which one" not in main(first))

# What two devices do to the list of bands.
for tab, name, start in ((first, "Mine", "14"), (second, "Yours", "21")):
    tab.settings("new-band", "radio")
    tab.fill("Name", name)
    tab.fill("From", start)
    tab.fill("To", f"{start}.35")
for tab in (first, second):
    tab.turn("")
check("a band added on each device: both are there, with ids of their own", bool(until(lambda: sorted(b["name"] for b in server.station.setup["radios"][0]["bands"][2:]) == ["Mine", "Yours"])) and len(bands()) == 4, list(bands()))
check("and opens", bool(until(lambda: first.text("#set h3") == "Mine")), first.text("#set h3"))
until(lambda: len(first.js("[...document.querySelectorAll('#bands details button')].map((b) => b.textContent)")) == 4)
at_once(lambda: first.turn("Remove this band"), lambda r: r["bands"].append({**r["bands"][0], "id": "late", "name": "Late"}))
check("one removed here while another was added elsewhere", bool(until(lambda: sorted(b["name"] for b in bands().values()) == ["20 C", "Eighty", "Late", "Yours"])), [b["name"] for b in bands().values()])
until(lambda: said(first) == "Mine is removed.")
first.undo()
check("Undo brings it back, whole", bool(until(lambda: next((b for b in bands().values() if b["name"] == "Mine"), {}).get("low_hz") == 14e6)) and len(bands()) == 5, list(bands()))
second.settings("band", "late")
del server.station.setup["radios"][0]["bands"][-1:]
server.station.setup["radios"][0]["bands"] = [b for b in server.station.setup["radios"][0]["bands"] if b["id"] != "late"]
server.station.revision += 1
check("a page about a band that was removed elsewhere leads back to the list", bool(until(lambda: second.text("#set h3") == "Radios and bands", 9)), second.text("#set h3"))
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
second.settings("station")
check("the front door is there, as it is now", second.text(".door b") == "A test radio" and "across the world" in second.text(".door p"))
typed = lambda name, value: f"(() => {{ const i = {second.row(name)}; i.value = {value!r}; i.dispatchEvent(new Event('input')) }})();"
# All in one go, before news from the station can draw the page again.
door = second.js(typed("Name", "The <i>Hill</i>") + typed("A sentence for visitors", "A long wire above a barn.") + "['b', 'p'].map((e) => document.querySelector('.door ' + e).textContent).concat(document.querySelectorAll('.door i').length)")
check("and changes while the owner types, as text", door == ["The <i>Hill</i>", "A long wire above a barn.", 0] and not server.station.about["station"].get("name"), door)
second.shot("name")
second.fill("Name", "The <i>Hill</i>")
until(lambda: server.station.about["station"].get("name"))
until(lambda: second.js("document.title") == "The <i>Hill</i>")
second.fill("A sentence for visitors", "A long wire above a barn.")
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
boss.settings()
boss.nav("See it as a visitor")
check("but not in the visitor's view", bool(until(lambda: dotted(boss) == [False, False])))
boss.settings()
boss.nav("Back to the owner view")
check("and again after it", bool(until(lambda: dotted(boss) == [True, True])))
server.station.needs = []
boss.settings()
check("it goes away with its reason", bool(until(lambda: dotted(boss) == [False, False], 14)))
boss.clean("the dot")

finish()
