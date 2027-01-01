"""The settings: every page of them, what is saved and put back, and who sees what."""
import re

from browser import *

LAYOUT = '{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3860,"x":40,"y":240}]}}'
FEATURES = ["world", "chat", "search", "gallery", "captions"]


def opened(**more):
    page = Page(store=more.pop("store", LAYOUT), **more)
    until(lambda: page.count("#bands button"))
    return page


def size(page, width, height, touch=False):
    page.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=False)
    page.call("Emulation.setTouchEmulationEnabled", enabled=touch)
    time.sleep(0.3)


def saves(page, name, change, good, words=None):
    """A change is saved at once without asking, says so, and Undo puts it back."""
    now = lambda: [server.station.setup, server.station.about["station"], server.station.options, server.station.keep, server.station.door["rules"]]
    was = json.loads(json.dumps(now()))
    page.js("document.getElementById('toast').style.display = 'none'")  # what was said before is no answer to this
    change()
    check(f"{name} is saved at once", bool(until(good)), (server.station.setup["radios"][0], page.said()))
    check(f"{name}: and says what was done", bool(until(lambda: page.said() not in ("", "As it was.") if words is None else page.said() == words)), page.said())
    page.undo()
    check(f"{name}: Undo puts it back", bool(until(lambda: now() == was)), (was, now()))
    until(lambda: page.said() == "As it was.")


radio = lambda n=0: server.station.setup["radios"][n]
band = lambda n: radio()["bands"][n]
about = lambda: server.station.about["station"]
options_now = lambda: server.station.options
main = lambda page: page.text("#set main") or ""

# ---------- every page ----------
fresh("owner")
server.station.features = list(FEATURES)
server.station.ft8 = True
server.station.options = {**options_now(), "speech": "127.0.0.1:8178", "trusted_proxies": ["10.0.0.7"],
                          "nets": [{"name": "Evening <i>net</i>", "freq_hz": 3_905_000.0, "within_hz": 500.0, "mode": None, "starts_min": 90, "minutes": 60, "days": [1, 3]}]}
page = opened()
# They are a sixth of the program, and most people never open them.
came = lambda: page.js("performance.getEntriesByType('resource').some((e) => e.name.endsWith('/settings.js'))")
check("the page starts without the settings", not came())
page.press("#more summary")
check("and fetches them when the menu opens", bool(until(came)))
menu = page.js("[...document.querySelectorAll('#more button')].map((b) => b.textContent)")
check("the menu is short", menu == ["Gallery", "Logbook", "Tidy windows", "Help", "Settings"] and page.count("#more #vol") == 1, menu)
page.js("(() => { const s = document.getElementById('qcolors'); s.value = 'amber'; s.dispatchEvent(new Event('change', { bubbles: true })) })()")
kept = page.js("import('/state.js').then((m) => m.store.ramp)")
check("the colors of the waterfall are chosen in the menu, which stays open", kept == "amber" and page.js("document.getElementById('more').open") and bool(until(lambda: "amber" in page.js("JSON.stringify(localStorage)"))), kept)
themes = page.js("[...document.querySelectorAll('#qtheme option')].map((o) => o.value)")
check("and the theme, where the station has any", themes[0] == "plain" and page.js("document.getElementById('qtheme').checkVisibility()") == (len(themes) > 1), themes)
if len(themes) > 1:
    pick = lambda slug: page.js(f"(() => {{ const s = document.getElementById('qtheme'); s.value = {slug!r}; s.dispatchEvent(new Event('change', {{ bubbles: true }})) }})()")
    pick(themes[1])
    check("which the windows wear at once", bool(until(lambda: page.js("import('/themes.js').then((m) => m.themeNow())") == themes[1])))
    page.shot("menu-themed")
    pick("plain")
    until(lambda: page.js("import('/themes.js').then((m) => m.themeNow())") == "plain")
page.shot("menu")
page.js("(() => { const s = document.getElementById('qcolors'); s.value = 'cqusdr'; s.dispatchEvent(new Event('change', { bubbles: true })) })()")
page.press("#helpb")
contents = "[...document.querySelectorAll('#help .ways button')].map((b) => b.textContent)"
until(lambda: page.js(contents))
check("Help opens on its contents", page.js(contents)[:1] == ["Reading the waterfall"] and "Keys and gestures" in page.js(contents), page.js(contents))
page.js("[...document.querySelectorAll('#help .ways button')].find((b) => b.textContent === 'Keys and gestures').click()")
check("and the keys are a topic in it", page.text("#help .topics h3") == "Keys and gestures" and "Go to a frequency" in page.text("#help .topics") and page.count("#help table tr") > 8, page.text("#help .topics")[:200])
page.shot("help")
page.press("#help .cl")
page.press("#more summary")
page.press("#setb")
check("the owner's settings open on the overview", bool(until(lambda: page.text("#set h3") == "Overview")))
lists = page.js("[...document.querySelectorAll('#set nav h2, #set nav button')].filter((e) => e.checkVisibility()).map((e) => e.dataset.name ?? e.textContent)")
check("the list has what is the station's and what is one's own", lists == ["This station", "Overview", "Station", "Listeners", "Radios and bands", "Always decode", "Connections", "What is kept", "Only for you, on this device", "Look", "Sound and captions", "Notifications", "See it as a visitor", "Sign out"], lists)
check("the band goes on beside it and can be used", page.js("!document.getElementById('desk').inert && document.elementFromPoint(20, 400).closest('#desk') !== null"))

# Name of the page, what it is about, its title, and a row that is on it.
PAGES = [("overview", None, "Overview", "Version"), ("changes", None, "What is new", None), ("check", None, "Check this station", None), ("station", None, "Station", "Call sign"), ("files", None, "Bookmarks for everyone", "Repeaters"), ("listeners", None, "Listeners", "Chat"), ("now", None, "Listening now", "10.0.0.9"),
         ("nets", None, "Captions and nets", "Write captions"), ("net", 0, "Evening <i>net</i>", "Lasts"), ("new-net", None, "Add a net", "Frequency"), ("people", None, "Owners and helpers", "Hana <b>H</b>"), ("person", 1, "Hana <b>H</b>", "Remove them"), ("deeds", None, "What helpers did", "Blocked 198.51.x.x for 24 hours"),
         ("stay", None, "How long visitors stay", "Listening in one go"), ("door", None, "Robots and countries", "Turn programs away"), ("radios", None, "Radios and bands", "80 m"), ("radio", "radio", "Test radio", "Frequency correction"),
         ("program", "radio", "Its program", "Who starts it"), ("rest", "radio", "When nobody listens", "Add a time"), ("new-band", "radio", "Add a band", "From"), ("find-radios", None, "Find radios", None), ("band", "80m", "80 m", "Opens with"),
         ("fine", "80m", "Sample rate, center and gain", "Center"), ("recorders", "80m", "Record what is said", "A frequency to record"), ("balloons", "80m", "Weather balloons", "A balloon to listen for"), ("decode", None, "Always decode", None),
         ("links", None, "Connections", "PSKReporter"), ("programs", None, "Other programs", "Raw signal"), ("mqtt", None, "Home automation", "Send to it"), ("outside", None, "Address and proxy", "10.0.0.7"), ("kept", None, "What is kept", "Time machine"),
         ("clear", None, "Clear now", "All of it"), ("look", None, "Look", "Fade steady lines"), ("themes", None, "Themes for everyone", "Add a theme"), ("sound", None, "Sound and captions", "Even loudness"), ("notify", None, "Notifications", "A new picture")]
SIDE = "[...document.querySelectorAll('#set main *')].filter((e) => e.checkVisibility() && !e.closest('.sample,.frame') && e.getBoundingClientRect().right > document.querySelector('#set').getBoundingClientRect().right + .5).map((e) => e.outerHTML.slice(0, 90))"
LOW = "[...document.querySelectorAll('#set button, #set select, #set input:not([type=range],[type=file])')].filter((b) => b.checkVisibility() && Math.min(b.getBoundingClientRect().height, b.getBoundingClientRect().width) < 43.5).map((b) => b.outerHTML.slice(0, 90))"
CUT = "[...document.querySelectorAll('#set :is(header h3, nav button span, .way b, .opt b, .lv span, .well b)')].filter((e) => e.checkVisibility() && (e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline' || e.matches('.lv span') && e.getBoundingClientRect().right > e.nextElementSibling.getBoundingClientRect().left)).map((e) => e.outerHTML.slice(0, 90))"
# A choice shows the whole of what is chosen, and a time all of itself.
SHORT = """(() => { const c = document.createElement('canvas').getContext('2d'); return [...document.querySelectorAll('#set main select, #set main input[type=time]')].filter((e) => {
    if (!e.checkVisibility()) return false;
    const s = getComputedStyle(e), said = e.matches('select') ? e.selectedOptions[0]?.text ?? '' : '00:00 AM';
    c.font = `${s.fontWeight} ${s.fontSize} ${s.fontFamily}`;
    return c.measureText(said).width > e.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight) - (e.matches('select') ? 14 : 24);
}).map((e) => `${e.ariaLabel} ${e.clientWidth} ${e.value}`); })()"""
NAMELESS = "[...document.querySelectorAll('#set button, #set input:not([hidden]), #set select')].filter((e) => !(e.ariaLabel || e.textContent.trim())).map((e) => e.outerHTML.slice(0, 90))"
for wide, high, touch, kind in ((1440, 900, False, ""), (1024, 560, False, "-short"), (820, 1180, True, "-tablet"), (390, 844, True, "-phone"), (320, 568, True, "-small"), (844, 390, True, "-lying")):
    size(page, wide, high, touch)
    wrong = []
    for id, arg, title, row in PAGES:
        got = page.settings(id, arg)
        if row:
            until(lambda: row in page.names(), 2)
        time.sleep(0.05)
        for what, bad in (("title", got != title and got), ("row", row and row not in page.names() and page.names()), ("sticks out", page.js(SIDE)), ("no name", page.js(NAMELESS)), ("small", touch and page.js(LOW)), ("cut off", page.js(CUT)), ("cut short", page.js(SHORT)), ("markup", page.count("#set main b b, #set main b i, #set h3 *"))):
            if bad:
                wrong.append((id, what, bad))
        if kind in ("", "-phone", "-tablet") or id in ("look", "band", "radios"):
            page.shot(f"set-{id}{kind}")
    check(f"at {wide} x {high} every page opens, fits, has names for all and room for a hand", not wrong, wrong[:6])
page.clean("every page")
size(page, 390, 844, True)
page.settings("programs")
until(lambda: "Raw signal" in page.names())
narrow = page.js("[...document.querySelectorAll('#set main .opt > :first-child')].filter((e) => e.textContent.length > 60 && e.getBoundingClientRect().width < 150).map((e) => e.textContent.slice(0, 40))")
check("on a phone long words don't stand in a narrow column", narrow == [], narrow)
size(page, 1440, 900)

# ---------- a phone: a list, then a page ----------
size(page, 390, 844, True)
page.settings()
seen = lambda what: page.js(f"document.querySelector({what!r})?.checkVisibility() ?? false")
check("on a phone the list comes first", seen("#set nav") and not seen("#set main") and page.js("getComputedStyle(document.getElementById('set')).inset") == "0px")
check("and nothing behind it can be reached", page.js("document.getElementById('desk').inert && document.querySelector('.bar').inert"))
page.shot("set-list-phone")
page.nav("Radios and bands")
check("then one page", seen("#set main") and not seen("#set nav") and page.js("document.activeElement.textContent") == "Radios and bands", page.js("document.activeElement.outerHTML"))
page.follow("40 m")
page.follow("Sample rate, center and gain")
check("and further in, the way back says where it leads", page.js("document.querySelector('#set .back').ariaLabel") == "Back to 40 m", page.js("document.querySelector('#set .back').ariaLabel"))
page.js("history.back()")
check("the phone's own way back goes one step", bool(until(lambda: page.text("#set h3") == "40 m")))
check("to the row one came from", page.js("document.activeElement.dataset.name") == "Sample rate, center and gain", page.js("document.activeElement.outerHTML.slice(0, 90)"))
page.key("Escape")
check("so does Escape", page.text("#set h3") == "Radios and bands")
page.js("document.querySelector('#set .back').click()")
check("and the button, up to the list", seen("#set nav") and not seen("#set main"))
page.js("history.back()")
check("and then out", bool(until(lambda: page.js("document.getElementById('set').hidden"))) and page.js("!document.getElementById('desk').inert") and page.js("location.pathname") == "/")
check("while the message with Undo is not hidden from a screen reader", page.js("!document.getElementById('set').ariaModal && !document.getElementById('toast').closest('[inert]')"))
page.settings("look")
top = page.js("document.getElementById('set').getBoundingClientRect().top")
check("the look is chosen on a lower sheet, with the band in sight", 300 < top < 420, top)
page.leave()
time.sleep(0.3)
page.settings("sound")
check("closed and opened again it stays open", not until(lambda: page.js("document.getElementById('set').hidden"), 0.8))
page.leave()
size(page, 1440, 900)

# ---------- what is said stays in sight ----------
until(lambda: page.js("document.querySelector('#capt.line')?.checkVisibility()"))
OVER = "(() => { const c = document.getElementById('capt').getBoundingClientRect(), s = document.getElementById('set').getBoundingClientRect(); return !c.height || c.left < s.right && s.left < c.right && c.top < s.bottom && s.top < c.bottom ? [c.top, c.bottom, s.top, s.bottom] : null })()"
for wide, high, touch, where in ((1440, 900, False, "overview"), (1280, 620, False, "look"), (1024, 768, True, "listeners"), (390, 844, True, "look"), (320, 568, True, "look"), (844, 390, True, "look")):
    size(page, wide, high, touch)
    page.settings(where)
    check(f"at {wide} x {high} the captions can be read beside “{where}”", bool(until(lambda: page.js(OVER) is None, 2)), page.js(OVER))
    page.leave()
    time.sleep(0.3)
# All that was said, in a strip of its own, on phones as well.
page.js("Promise.all([import('/state.js'), import('/captions.js')]).then(([s, c]) => { s.store.captionLines = true; c.applyLines(true); })")
READ = "(() => { const [p, s, c] = ['#capt .turn:last-child p', '#set', '#capt'].map((q) => document.querySelector(q).getBoundingClientRect()); return p.height > 9 && p.left >= c.left && p.right <= c.right && p.top >= 0 && p.bottom <= innerHeight && (p.right <= s.left || p.left >= s.right || p.bottom <= s.top || p.top >= s.bottom) ? null : [p, s] })()"
for wide, high, touch, where in ((1440, 900, False, "overview"), (1280, 620, False, "look"), (1000, 450, False, "look"), (820, 1180, True, "look"), (390, 844, True, "look"), (320, 568, True, "look"), (844, 390, True, "look")):
    size(page, wide, high, touch)
    page.settings(where)
    time.sleep(0.3)
    check(f"at {wide} x {high} several lines of them, too", bool(until(lambda: page.js(READ) is None, 2)), page.js(READ))
    page.shot(f"set-lines-{wide}x{high}")
    page.leave()
    time.sleep(0.3)
page.js("Promise.all([import('/state.js'), import('/captions.js')]).then(([s, c]) => { s.store.captions = true; c.showCC(); window.showing = (lines) => { s.store.captions = lines !== null; s.store.captionLines = !!lines; c.applyLines(!!lines); c.showCC(); }; })")
for wide, high, touch, lines in ((1440, 900, False, "null"), (1280, 690, False, "null"), (1024, 560, False, "null"), (1000, 450, False, "null"), (1024, 768, True, "null"), (1280, 620, False, "false"), (1280, 620, False, "true"), (1440, 900, False, "true"), (1024, 768, True, "true")):
    size(page, wide, high, touch)
    page.js(f"showing({lines})")
    captions = {"null": "captions off", "false": "one line", "true": "several lines"}[lines]
    for where in ("overview", "look"):
        page.settings(where)
        time.sleep(0.2)
        hit = page.js("(() => { const b = document.getElementById('cc').getBoundingClientRect(), e = document.elementFromPoint(b.x + b.width / 2, b.y + 3); return !!e?.closest('#cc') || e?.outerHTML.slice(0, 90) })()")
        check(f"at {wide} x {high} with {captions} the Captions button can be pressed beside “{where}”", hit is True, hit)
        page.leave()
page.js("showing(false)")
size(page, 1440, 900)
page.press("#vg")
page.settings("listeners")
check("and beside World, too", bool(until(lambda: page.js("document.documentElement.classList.contains('world')") and page.js(OVER) is None, 3)), page.js(OVER))
page.leave()
page.press("#vw")
until(lambda: page.js("!document.documentElement.classList.contains('world')"))

# ---------- keys, focus and the bar ----------
page.js("document.getElementById('more').open = false; document.querySelector('#more summary').focus()")
page.press("#more summary")
page.js("document.getElementById('setb').focus()")
page.key("Enter")
page.js("document.getElementById('more').open && document.getElementById('setb').click()")
until(lambda: page.text("#set h3") == "Overview")
check("the keyboard goes into the settings", page.js("document.activeElement.closest('#set') !== null"))
page.nav("Look")
box = page.js("(() => { const b = document.getElementById('set').getBoundingClientRect(); return [b.left, innerWidth - b.right] })()")
check("for the look it steps aside", box[0] > 600 and box[1] < 20, box)
page.nav("Radios and bands")
page.follow("80 m")
page.key("Escape")
page.key("Escape")
check("Escape goes back and then out", page.js("document.getElementById('set').hidden"))
check("and the keyboard is where it was", page.js("!!document.activeElement.closest('#more')"), page.js("document.activeElement.outerHTML.slice(0, 90)"))
page.settings("sound")
control = "Input.dispatchKeyEvent"
page.turn("Several lines instead of one")
page.call(control, type="keyDown", key="z", modifiers=2, windowsVirtualKeyCode=90)
check("Ctrl+Z is Undo while that is offered", page.said() == "As it was." and page.js(page.row("Several lines instead of one", "button") + ".ariaChecked") == "false", page.said())
page.js(page.row("Several lines instead of one", "button") + ".focus()")
page.turn("Several lines instead of one")
page.js("document.querySelector('#toast button').focus()")
page.undo()
check("and after its button the keyboard is back at the switch", page.js("document.activeElement === " + page.row("Several lines instead of one", "button")), page.js("document.activeElement.outerHTML.slice(0, 90)"))
until(lambda: page.js("!document.getElementById('cc').hidden"))
page.press("#cc")
check("the Captions button and the switch are one", page.js("document.getElementById('cc').ariaPressed") == "false" and page.js(page.row("Show captions", "button") + ".ariaChecked") == "false")
page.turn("Show captions")
check("whichever is pressed", page.js("document.getElementById('cc').ariaPressed") == "true")
page.undo()
check("with Undo", page.js("document.getElementById('cc').ariaPressed") == "false")
page.press("#cc")
page.js("(() => { const i = document.querySelector('#set main [aria-label=Volume]'); i.value = 25; i.dispatchEvent(new Event('input', { bubbles: true })) })()")
check("both volumes show the same", page.js("document.getElementById('vol').value") == "25" and page.js("import('/state.js').then((s) => s.store.volume)") == 25)
page.turn("Even loudness")
check("voices are evened out where they are received", bool(until(lambda: sent(server, lambda m: m.get("spec", {}).get("clarity", {}).get("level") == 60))))
page.undo()
page.settings("look")
own = lambda key: page.js(f"import('/state.js').then((s) => s.store.{key})")
for name, key in (("Fade steady lines", "calm"), ("Words on the waterfall", "words"), ("Signal line in color", "tint"), ("Where others listen", "others")):
    was = own(key)
    page.turn(name)
    turned = own(key)
    page.undo()
    check(f"“{name}” counts at once, and Undo puts it back", turned is not was and own(key) is was, (was, turned, own(key)))
page.press("#ramps [data-ramp=turbo]")
check("so do colors", own("ramp") == "turbo" and page.count("#ramps [aria-pressed=true]") == 1)
page.undo()
check("and theirs", own("ramp") == "cqusdr" and page.js("document.querySelector('#ramps [aria-pressed=true]').dataset.ramp") == "cqusdr")
page.clean("what is one's own")

# ---------- finding a setting ----------
def find(words):
    page.js(f"(() => {{ const f = document.querySelector('#set .find'); f.focus(); f.value = {words!r}; f.dispatchEvent(new Event('input')) }})()")
    return page.names()


for words, wanted in (("dark", "Colors"), ("colour", "Colors"), ("sound", "Volume"), ("mute", "Volume"), ("password", "Owners and helpers"), ("callsign", "Call sign"), ("clear", "Clear now"), ("cache", "What is kept"), ("history", "Time machine"), ("vote", "Anyone can change the band"), ("ppm", "Frequency correction"), ("dark mode", "Colors"), ("turn off the chat", "Chat"), ("80m", "80 m"), ("noise reduction", "Fade steady lines"), ("frames", "Windows"), ("log out", "Sign out"), ("version", "What is new"), ("backup", "Settings in one file"), ("url", "Address and proxy")):
    got = find(words) + page.js("[...document.querySelectorAll('#set main h4')].map((e) => e.textContent)")
    check(f"“{words}” finds “{wanted}”", wanted in got, got)
find("chat")
check("a row works right where it was found", page.names()[0] == "Chat" and page.text("#set h3") == "Found", page.names())
page.shot("set-found")
find("sonde")
where = page.js("document.querySelector('#set main [data-name=\"Weather balloons\"] small')?.textContent")
check("a page that only its own name finds says which page it is below", where == "80 m", where)
check("short words only count where a word begins", "Fade steady lines" not in find("ai") and "Its bands" not in find("ai"), page.names())
first = lambda words: (find(words), page.js("document.querySelector('#set main h4').textContent"))[1]
check("what is called that goes before what only tells of it", first("alert") == "Notifications", first("alert"))
find("chat")
page.turn("Chat")
check("and is saved from there", bool(until(lambda: options_now()["chat"] is False)))
check("while the search stays, with its words", page.js("document.querySelector('#set .find').value") == "chat" and page.js(page.row("Chat", "button") + ".ariaChecked") == "false")
until(lambda: "Chat: off" in page.said())
check("the chat is gone from pages that are open", bool(until(lambda: page.js("document.getElementById('chatb').hidden"))))
page.undo()
until(lambda: options_now()["chat"])
check("what nothing is called says so", find("xyzzy") == [] and "No setting" in main(page))
page.key("Escape")
check("Escape ends the search first", page.text("#set h3") == "Look" and page.js("document.querySelector('#set .find').value") == "", page.text("#set h3"))
size(page, 390, 844, True)
page.settings()
find("serial")
page.shot("set-found-phone")
find("")
page.js("document.querySelector('#set .find').focus()")
for letter in "chat":
    page.call("Input.insertText", text=letter)
    time.sleep(0.05)
check("on a phone one can go on typing while it finds", page.js("document.activeElement.value") == "chat" and seen("#set .find") and page.names()[0] == "Chat" and seen("#set main [data-name]"), (page.js("document.activeElement.outerHTML.slice(0, 90)"), page.names()))
check("the results are below it", page.js("document.querySelector('#set .find').getBoundingClientRect().bottom <= document.querySelector('#set main').getBoundingClientRect().top"))
page.shot("set-typed-phone")
page.js("history.back()")
time.sleep(0.4)
check("on a phone the way back from it is the list", seen("#set nav") and not seen("#set main"))
size(page, 1440, 900)
lost = opened()
lost.call("Network.enable")
lost.call("Network.setBlockedURLs", urls=["*/settings.js*"])
lost.press("#more summary")
lost.press("#setb")
check("settings that don't come say so", bool(until(lambda: "didn't come" in lost.said())), lost.said())
FRAMES = "new Promise((done) => { let last = performance.now(); const all = [], end = last + 4000; (function next(t) { all.push(performance.now() - last); last = performance.now(); last > end ? done(all.slice(2).sort((a, b) => a - b)) : requestAnimationFrame(next); })(); })"
page.leave()
without = page.js(FRAMES)
page.settings("overview")
beside = page.js(FRAMES)
typical = lambda all: all[len(all) * 9 // 10]
timed("the waterfall goes on as smoothly beside the settings", typical(beside) < typical(without) * 1.5 + 4, (typical(without), typical(beside)))
page.leave()
page.clean("finding a setting")

# ---------- radios and bands, saved at once ----------
page.settings("band", "80m")
check("a band's page says that the radio is there", "here now" in page.text("#set .lead"), page.text("#set .lead"))
saves(page, "a name", lambda: page.fill("Name", "Eighty"), lambda: band(0)["name"] == "Eighty" and page.text("#bands [aria-pressed=true]") == "Eighty", "It is called Eighty now.")
saves(page, "only for me", lambda: page.turn("Only for me"), lambda: band(0)["owner_only"], "80 m is only for you now.")
saves(page, "where it opens", lambda: page.fill("Opens with", "own", "select"), lambda: band(0).get("opens_with"))
page.fill("Opens with", "own", "select")
until(lambda: band(0).get("opens_with"))
page.fill("Opens with", "3.6")
check("at a frequency of its own", bool(until(lambda: band(0)["opens_with"][0] == 3.6e6)), band(0)["opens_with"])
until(lambda: "3.6" in page.said())
page.fill("Opens with", "3650")
check("also in kHz", bool(until(lambda: band(0)["opens_with"][0] == 3.65e6)), band(0)["opens_with"])
until(lambda: "3.65" in page.said())
page.fill("Opens with", "3600")
until(lambda: band(0)["opens_with"][0] == 3.6e6)
until(lambda: "3.6 MHz" in page.said())  # told later, it would take the place of the refusal
page.fill("Opens with", "5.1")
check("which has to be on the band", bool(until(lambda: "80 m goes from" in page.said())) and page.js(page.row("Opens with") + ".value") == "3.6000", page.said())
# Only a hand in the file puts a mode there that the page doesn't offer.
band(0)["opens_with"] = [3.6e6, "dstar"]
server.station.revision += 1
page.settings("band", "80m")
until(lambda: page.js("import('/radio-store.js').then((m) => m.bandOf('80m').opens_with[1])") == "dstar")
shown = page.js("document.querySelector('#set [aria-label=\"Opens in this mode\"]').selectedOptions[0].textContent")
check("a mode that the list doesn't have is shown as it is", shown == "DSTAR", shown)
band(0)["opens_with"] = [3.6e6, "lsb"]
server.station.revision += 1
page.settings("band", "40m")
saves(page, "an edge", lambda: page.fill("From", "6.9"), lambda: band(1)["low_hz"] == 6.9e6 and band(1)["high_hz"] == 7.3e6)
band(1)["segments"] = []
server.station.revision += 1
page.settings("band", "40m")
until(lambda: page.js("import('/radio-store.js').then((m) => m.bandOf('40m').segments.length)") == 0)
saves(page, "the name of a band without named parts, which gets none by it,", lambda: page.fill("Name", "Forty"), lambda: band(1)["name"] == "Forty" and band(1)["segments"] == [])
saves(page, "another edge, for which the server names the parts,", lambda: page.fill("From", "6.9"), lambda: band(1)["segments"] == [[6.9e6, "Voice"]])
for typed, hz in (("6900", 6.9e6), ("6,900", 6.9e6), ("6950.5 kHz", 6_950_500), ("6,920 kHz", 6.92e6), ("6.9 MHz", 6.9e6)):
    saves(page, f"“{typed}” as an edge", lambda: page.fill("From", typed), lambda: band(1)["low_hz"] == hz)
page.fill("From", "1500")
check("what can mean two things is said to, and changes nothing", page.said() == "That can be 1.5 MHz or 1500 MHz. Write kHz or MHz after it." and band(1)["low_hz"] == 7e6 and page.js(page.row("From") + ".value") == "7", (page.said(), band(1)))
check("and a phone's keyboard has letters for that then", page.js(page.row("From") + ".inputMode") == "text")
page.fill("From", "9000")
check("what the radio only receives one way is meant that way", bool(until(lambda: band(1)["low_hz"] == 9e6)), (page.said(), band(1)))
page.undo()
until(lambda: band(1)["low_hz"] == 7e6 and page.said() == "As it was.")
page.fill("From", "9000 MHz")
check("what it can't receive is told", page.said() == "The radio can't receive 9000 MHz." and band(1)["low_hz"] == 7e6, page.said())
page.fill("From", "seven")
check("and what is no frequency", "no frequency" in page.said() and band(1)["low_hz"] == 7e6, page.said())
meant = lambda typed, rules: page.js(f"import('/frequencies.js').then((m) => m.meant({typed!r}, {rules}))")
check("on a band that begins next to nothing a number is still in MHz", meant("7.1", "{ bands: [{ low_hz: 1000, high_hz: 1e7 }], elsewhere: 'no' }") == {"hz": 7_100_000} and meant("7100", "{ bands: [{ low_hz: 1000, high_hz: 1e7 }], elsewhere: 'no' }") == {"hz": 7_100_000})
check("and where it was tells kHz from MHz, below 1000 too", meant("540", "{ near: 53e4 }") == {"hz": 540_000} and meant("440", "{ near: 144e6 }") == {"hz": 440_000_000}, [meant("540", "{ near: 53e4 }"), meant("440", "{ near: 144e6 }")])
saves(page, "a start beyond the end takes the end along", lambda: page.fill("From", "14"), lambda: (band(1)["low_hz"], band(1)["high_hz"]) == (14e6, 14.3e6))
saves(page, "its place in the list", lambda: page.turn("Place in the list"), lambda: [b["id"] for b in radio()["bands"]] == ["40m", "80m"])
page.follow("Sample rate, center and gain")
saves(page, "a sample rate", lambda: page.fill("Sample rate", "2000000", "select"), lambda: band(1)["rate"] == 2e6)
page.fill("Center", "-3")
check("a center that is none goes back", page.js(page.row("Center") + ".value") == "7.15" and band(1)["center_hz"] == 7.15e6)
page.fill("Gain", "own", "select")
until(lambda: band(1).get("gain") == 60)
slide = "(() => { const i = document.querySelector('#set main [type=range]'), say = (kind) => i.parentElement.dispatchEvent(new PointerEvent(kind, { bubbles: true })); say('pointerdown'); for (const v of [50, 40, 30]) { i.value = v; i.dispatchEvent(new Event('input', { bubbles: true })) } window.letGo = () => { say('pointerup'); i.dispatchEvent(new Event('change', { bubbles: true })) } })()"
before = server.station.revision
page.js(slide)
time.sleep(0.8)
check("a slider sends nothing while it is held", server.station.revision == before and band(1)["gain"] == 60)
page.js("letGo()")
check("and its last value when it is let go", bool(until(lambda: band(1)["gain"] == 30)) and server.station.revision == before + 1, (band(1)["gain"], server.station.revision - before))
page.settings("new-band", "radio")
draft = lambda name, value: page.fill(name, value)
count = len(radio()["bands"])
for name, value in (("Name", "160 m"), ("From", "1800"), ("To", "2000")):
    draft(name, value)
page.turn("")
check("a new band in kHz that can also be one in MHz isn't guessed", "1.8 MHz or 1800 MHz" in page.said() and len(radio()["bands"]) == count, page.said())
draft("From", "1.8")
page.turn("")
check("one edge tells how the other is meant", bool(until(lambda: len(radio()["bands"]) == count + 1 and (radio()["bands"][-1]["low_hz"], radio()["bands"][-1]["high_hz"]) == (1.8e6, 2e6))), (page.said(), radio()["bands"][-1]))
until(lambda: "is added" in page.said())
page.undo()
until(lambda: len(radio()["bands"]) == count)
page.settings("new-band", "radio")
for name, value in (("Name", "20 m"), ("From", "14000"), ("To", "14350")):
    draft(name, value)
page.turn("")
check("and one that no radio hears in MHz is taken in kHz", bool(until(lambda: len(radio()["bands"]) == count + 1 and (radio()["bands"][-1]["low_hz"], radio()["bands"][-1]["high_hz"]) == (14e6, 14.35e6))), (page.said(), radio()["bands"][-1]))
until(lambda: "is added" in page.said())
page.undo()
until(lambda: len(radio()["bands"]) == count)
page.settings("recorders", "40m")
page.turn("A frequency to record")
until(lambda: band(1).get("recorders"))
page.fill("Record at", "am", "select")
check("a recorder has its own frequency and mode", bool(until(lambda: band(1)["recorders"] == [[7.15e6, "am"]])), band(1).get("recorders"))
page.turn("Another frequency")
until(lambda: len(band(1)["recorders"]) == 2)
page.fill("Record at", "7.2", nth=1)
until(lambda: band(1)["recorders"][1][0] == 7.2e6)
page.fill("Record at", "7.1", nth=0)
check("changing one leaves the other alone", bool(until(lambda: [r[0] for r in band(1)["recorders"]] == [7.1e6, 7.2e6])), band(1)["recorders"])
page.shot("set-recorders-two")
page.settings("band", "40m")
whole = json.loads(json.dumps(band(1)))
page.turn("Remove this band")
check("a band is removed at once, and the list is back", bool(until(lambda: len(radio()["bands"]) == 1)) and page.text("#set h3") == "Radios and bands")
until(lambda: page.said() == "40 m is removed.")
page.undo()
check("Undo brings it back whole", bool(until(lambda: len(radio()["bands"]) == 2)) and band(1) == whole, (whole, radio()["bands"][-1]))
until(lambda: page.said() == "As it was.")
page.settings("band", "80m")
server.station.set_up_real, refuse = server.station.set_up, lambda change: (422, b"80 m: <b>no</b>.")
server.station.set_up = refuse
page.fill("Name", "Nope")
check("what the server refuses goes back, with the reason as text", bool(until(lambda: page.said() == "80 m: <b>no</b>.")) and bool(until(lambda: page.js(page.row("Name") + ".value") == "80 m")) and page.count("#toast b") == 0, page.said())
server.station.set_up = server.station.set_up_real

# ---------- the radio ----------
page.settings("radios")
page.fill("When nobody listens", "own", "select")
check("a plan of one's own opens", bool(until(lambda: page.text("#set h3") == "When nobody listens")))
page.fill("From", "20:30")
offset = page.js("new Date().getTimezoneOffset()")
check("the radio gets a plan for when nobody listens", bool(until(lambda: radio().get("rest") == [[(20 * 60 + 30 + offset) % 1440, "80m"]])), radio().get("rest"))
page.fill("From", "rise", "select")
until(lambda: radio()["rest"][0][0] != (20 * 60 + 30 + offset) % 1440)
check("a time by the sun needs to know where the station is", bool(until(lambda: "grid square" in page.words("From"))))
server.station.sun = {"day": "usual", "rise": 700, "set": 30}
page.settings("rest", "radio")
until(lambda: "Today at" in page.words("From"))
page.fill("From", "-40")
sunrise = (660 - offset) % 1440
check("with it, today's time is shown", bool(until(lambda: page.words("From") == f"Today at {sunrise // 60:02}:{sunrise % 60:02}. 40 minutes before the sun rises.")), page.words("From"))
page.turn("Add a time")
check("and both kinds of times are kept", bool(until(lambda: radio()["rest"] == [[720, "80m"], [{"sun": "rise", "offset": -40}, "80m"]])), radio()["rest"])
page.shot("set-rest-two")
until(lambda: page.said() == "A time is added.")  # its Undo would be pressed for the gain
page.settings("radio", "radio")
saves(page, "the gain", lambda: page.fill("Gain", "own", "select"), lambda: radio().get("gain") == 60)
saves(page, "a filter", lambda: page.turn("Block digital broadcast"), lambda: radio()["block_dab"] is False)
page.fill("Frequency correction", "abc")
check("words are no number", "number" in page.said() and page.js(page.row("Frequency correction") + ".value") == "0")
page.follow("Its program")
page.fill("Who starts it", "here", "select")
until(lambda: radio().get("runs"))
check("only programs that can drive this kind are offered", bool(until(lambda: page.js(page.row("Program", "select") + "?.length") == 1)))
page.fill("Serial number", "ONE")
check("the owner has the server start the radio's program", bool(until(lambda: radio().get("runs") == {"where": "here", "program": "soapy_connector", "serial": "ONE"})), radio().get("runs"))
check("and sees how it does, as text", bool(until(lambda: "<b>ready</b>" in (page.text("#set .said") or ""), 9)) and page.count("#set .said b") == 0, main(page))
page.turn("How it is doing")
check("and starts it again", bool(until(lambda: "Started 2 times" in main(page))), server.station.restarts)
page.shot("set-program-runs")
page.settings("radio", "radio")
page.fill("Kind", "rtl_sdr", "select")
check("another kind says it is not tested", bool(until(lambda: "Not tested by us" in page.words("Kind"))))
page.follow("Its program")
check("a stick has more programs, with what is missing", page.js(f"[...{page.row('Program', 'select')}.options].map((o) => o.textContent)") == ["cqusdr-soapy", "rtl_connector, not installed", "rtl_tcp"])
page.fill("Who starts it", "there", "select")
until(lambda: "Computer" in page.names())
page.fill("Program", "rtl_tcp", "select")
check("one that runs elsewhere has an address", bool(until(lambda: "Computer" in page.names() and "Port for commands" not in page.names())), page.names())
until(lambda: page.said() == "Program: rtl_tcp")
page.fill("Port", "99999")
check("a port is a port", "1 to 65535" in page.said() and radio()["runs"]["port"] != 99999, page.said())
# A stick below 24 MHz.
def adds(lo, hi):
    page.settings("new-band", "radio")
    until(lambda: page.text("#set h3") == "Add a band")
    page.fill("Name", "40 m")
    page.fill("From", lo)
    page.fill("To", hi)
    page.turn("")
adds("7", "7.2")
check("a usual stick gets no band on shortwave", bool(until(lambda: "can't receive" in page.said())) and len(radio()["bands"]) == 2, page.said())
page.settings("radios")
page.settings("radio", "radio")
until(lambda: "Below 24 MHz" in page.names())
check("a stick is the usual one until its owner says so", page.js(page.row("Below 24 MHz", "select") + ".value") == "" and "begins at 24 MHz" in page.words("Below 24 MHz") and "stick" not in radio() and "bias_tee" not in radio(), radio())
page.fill("Below 24 MHz", "v4", "select")
check("the server gets that it is a V4", bool(until(lambda: radio().get("stick") == "v4")), radio())
check("and which driver that needs", bool(until(lambda: "librtlsdr 2.0.0" in page.words("Below 24 MHz"))) and "Ubuntu 24.04" in page.words("Below 24 MHz"), page.words("Below 24 MHz"))
page.fill("Below 24 MHz", "direct", "select")
check("the server gets direct sampling", bool(until(lambda: radio().get("stick") == "direct")), radio())
check("with what it does at 14.4 MHz and to the gain", bool(until(lambda: "14.4 MHz" in page.words("Below 24 MHz"))) and "does nothing below 24 MHz" in page.words("Gain"), page.words("Gain"))
page.shot("set-stick-direct")
page.fill("Below 24 MHz", "up", "select")
check("the server gets an upconverter", bool(until(lambda: radio().get("stick") == {"upconverter": 125_000_000})), radio())
until(lambda: page.js(page.row("Below 24 MHz") + "?.value") == "125")
page.fill("Below 24 MHz", "120.0031")
check("the server gets its exact frequency", bool(until(lambda: radio().get("stick") == {"upconverter": 120_003_100})), radio())
until(lambda: "adds 120.0031 MHz" in page.said())  # or that would take the place of what comes next
page.fill("Below 24 MHz", "5")
check("but none that would end up below the tuner", bool(until(lambda: "24 to 1700 MHz" in page.said())) and radio()["stick"] == {"upconverter": 120_003_100}, page.said())
page.shot("set-stick-upconverter")
check("the bias tee is off, and says what it can damage", page.js(page.row("Bias tee", "button") + ".ariaChecked") == "false" and "can damage" in page.words("Bias tee"), page.words("Bias tee"))
page.turn("Bias tee")
check("the server gets the bias tee", bool(until(lambda: radio().get("bias_tee") is True)), radio())
check("and the page says that there is voltage", bool(until(lambda: "voltage" in page.said())), page.said())
page.turn("Bias tee")
check("the server gets the bias tee off again", bool(until(lambda: "bias_tee" not in radio())), radio())
page.settings("new-band", "radio")
page.fill("Name", "Half a band")
page.settings("radio", "radio")
check("what was typed on one page is not on another", page.js(page.row("Name") + ".value") == radio()["name"], page.js(page.row("Name") + ".value"))
page.settings("radios")
check("nor is it saved there", radio()["name"] != "Half a band", radio()["name"])
page.settings("new-band", "radio")
page.fill("Name", "Half a band")
page.js("import('/settings-kit.js').then((m) => m.redraw())")
check("but it stays on its own when that is drawn anew", page.js(page.row("Name") + ".value") == "Half a band")
page.settings("radio", "radio")
page.turn("Bias tee")
until(lambda: radio().get("bias_tee") is True)
page.settings("program", "radio")
page.fill("Computer", "other.example")
check("another stick gets no voltage from the one before", bool(until(lambda: radio()["runs"]["host"] == "other.example")) and "bias_tee" not in radio() and bool(until(lambda: "bias tee is off" in page.said())), (radio(), page.said()))
page.fill("Computer", "127.0.0.1")
until(lambda: radio()["runs"]["host"] == "127.0.0.1")
adds("7", "7.2")
check("now it gets a band on shortwave, at its real frequency", bool(until(lambda: len(radio()["bands"]) == 3)) and radio()["bands"][-1]["center_hz"] == 7_100_000, radio()["bands"][-1])
until(lambda: "is added" in page.said())
page.undo()
until(lambda: len(radio()["bands"]) == 2)
page.settings("program", "radio")
page.fill("Program", "soapy_connector", "select")
until(lambda: radio()["runs"]["program"] == "soapy_connector")
page.settings("radio", "radio")
page.fill("Below 24 MHz", "direct", "select")
check("direct sampling needs rtl_tcp, and the server says so", bool(until(lambda: "needs rtl_tcp" in page.said())) and radio()["stick"] == {"upconverter": 120_003_100}, page.said())
page.settings("program", "radio")
page.fill("Program", "rtl_tcp", "select")
until(lambda: radio()["runs"]["program"] == "rtl_tcp")
page.settings("radio", "radio")
page.fill("Kind", "other", "select")
until(lambda: radio()["kind"] == "other")
check("what only a stick has goes with its kind", "stick" not in radio() and "bias_tee" not in radio(), radio())
page.follow("Its program")
page.fill("Who starts it", "here", "select")
check("a kind nobody knows needs the name of its driver first", "Driver" in page.names() and "driver" in page.said() and "runs" not in radio(), (page.names(), page.said()))
page.fill("Driver", "bladerf")
check("and then it is started", bool(until(lambda: radio().get("runs") == {"where": "here", "program": "soapy_connector", "driver": "bladerf"})), radio().get("runs"))
page.settings("find-radios")
until(lambda: "Not while Test radio is on" in main(page))
page.turn("Look for radios")
check("radios that are plugged in are found, as text", bool(until(lambda: "HackRF <i>One</i>" in main(page), 10)) and "0077" in main(page) and "not tested by us" in main(page), main(page))
check("the radio in use was not looked at", server.station.looked == [[]], server.station.looked)
page.shot("set-found-radios")
page.turn("Not while Test radio is on")
check("unless the owner says so", bool(until(lambda: "SDRplay RSP1A" in main(page), 10)) and server.station.looked[-1] == ["radio"], server.station.looked)
page.js("document.querySelector('#set [aria-label^=\"Add HackRF\"]').click()")
check("one that is added opens", bool(until(lambda: page.text("#set h3") == "HackRF One")) and "Switched off" in main(page), main(page))
new = radio(1)
check("nothing has an id twice", len({i for r in server.station.setup["radios"] for i in [r["id"], *(b["id"] for b in r["bands"])]}) == 2 + 4, new)
page.turn("Remove this radio")
check("and can be removed again", bool(until(lambda: len(server.station.setup["radios"]) == 1)) and page.text("#set h3") == "Radios and bands")
page.give("Settings of OpenWebRX", b"{}", "settings.json")
check("an import says what it brought", bool(until(lambda: "16 new bands" in (page.text("#set .keep") or ""))) and page.count("#set .keep b") == 1 and len(radio()["bands"]) == 18, page.text("#set .keep"))
until(lambda: page.said() == "Brought in.")
page.shot("set-many-bands")
page.undo()
check("and Undo takes all of it away", bool(until(lambda: len(radio()["bands"]) == 2)), len(radio()["bands"]))
radio()["bands"].append({"id": "uhf", "name": "UHF", "low_hz": 402e6, "high_hz": 402.4e6, "center_hz": 402.2e6, "rate": 500_000, "owner_only": False, "segments": [], "background": []})
server.station.revision += 1
page.settings("band", "80m")
until(lambda: page.js("import('/radio-store.js').then((m) => !!m.bandOf('uhf'))"))
page.settings("balloons", "uhf")
page.turn("A balloon to listen for")
until(lambda: radio()["bands"][-1]["background"])
page.fill("Balloon", "402.1")
check("the owner says where the weather balloons are", bool(until(lambda: radio()["bands"][-1]["background"] == [["rs41", 402_100_000]])), radio()["bands"][-1])
page.clean("radios and bands")

# ---------- the station, and whom it tells ----------
fresh("owner")
server.station.features = [f for f in FEATURES if f != "captions"]
server.station.by_hand = {"mistake": "line 7: <b>odd</b>", "restart": False, "through": "127.0.0.1", "unlisted": None}
server.station.options = {**options_now(), "speech": None, "nets": [], "trusted_proxies": ["127.0.0.1"], "chat": True}
page = opened()
page.settings("links")
until(lambda: "PSKReporter" in page.names())
page.turn("PSKReporter")
check("reports need a call sign first", bool(until(lambda: "call sign" in page.said())) and not about()["pskreporter"] and bool(until(lambda: page.js(page.row("PSKReporter", "button") + ".ariaChecked") == "false")), page.said())
page.settings("station")
check("a mistake in the file is told, as text", "won't start again until it is put right: line 7: <b>odd</b>" in (page.text("#set main .keep") or ""), main(page))
saves(page, "the call sign", lambda: page.fill("Call sign", "K1ABC"), lambda: about()["call"] == "K1ABC", "Call sign: K1ABC")
page.fill("Call sign", "K1ABC")
page.fill("Grid square", "FN42")
until(lambda: about()["grid"] == "FN42")
page.fill("Part of the world", "europe_africa", "select")
check("the region can be chosen", bool(until(lambda: about().get("region") == "europe_africa")), about())
about()["call"] = "W9XYZ"
page.fill("Grid square", "JO62")
check("changing one field leaves alone what another owner changed", bool(until(lambda: about()["grid"] == "JO62")) and about()["call"] == "W9XYZ", about())
about()["grid"] = "JN58"
page.fill("Grid square", "FN42")
check("the very same field is replaced, and says so", bool(until(lambda: about()["grid"] == "FN42" and "replaces" in page.said())), page.said())
page.undo()
check("and Undo gives the other owner's back", bool(until(lambda: about()["grid"] == "JN58")), about()["grid"])
page.settings("links")
page.turn("PSKReporter")
check("then reports are switched on at once", bool(until(lambda: about()["pskreporter"])))
check("APRS and SondeHub say what goes public", "your call sign" in page.words("APRS-IS") and "public" in page.words("APRS-IS") and "public map" in page.words("SondeHub") and "your call sign" in page.words("SondeHub"))
check("the HamDV map says what goes public and when", all(w in page.words("HamDV map") for w in ("public map", "your call sign", "frequency", "Only while you listen")), page.words("HamDV map"))
page.turn("HamDV map")
check("and is switched on", bool(until(lambda: about()["hamdv"])) and "as soon as you listen" in page.words("HamDV map"), page.words("HamDV map"))
page.turn("APRS-IS")
check("the APRS gateway is switched on", bool(until(lambda: about()["aprs"] and "APRS passcode" in page.names())))
page.fill("APRS passcode", "12345")
check("a passcode goes in and is not shown again", bool(until(lambda: server.station.told.get("aprs_passcode") == "12345" and page.js(page.row("APRS passcode") + ".placeholder").startswith("Set"))) and page.js(page.row("APRS passcode") + ".value") == "")
page.undo()
check("the first one can be taken back at once", bool(until(lambda: server.station.told["aprs_passcode"] == "")), server.station.told)
until(lambda: page.said() == "As it was.")
page.fill("APRS passcode", "12345")
until(lambda: "Set" in page.js(page.row("APRS passcode") + ".placeholder"))
page.fill("APRS passcode", "777")
page.fill("APRS passcode", "778")
time.sleep(0.5)
check("another one waits, as nobody could bring the old one back", server.station.told["aprs_passcode"] == "12345" and "Changing" in page.said(), page.said())
check("and is the one typed last", bool(until(lambda: server.station.told["aprs_passcode"] == "778", 8)), server.station.told)
page.turn("APRS passcode")
page.undo()
time.sleep(5.3)
check("forgetting it can be thought over", server.station.told["aprs_passcode"] == "778")
page.turn("APRS passcode")
check("and is done after a moment", bool(until(lambda: server.station.told["aprs_passcode"] == "", 8)))
page.fill("APRS passcode", "abc")
check("a passcode is a number", "a number" in page.said(), page.said())
page.shot("set-links-on")
page.settings("mqtt")
page.turn("Send to it")
check("a broker needs an address first", bool(until(lambda: "broker" in page.said())) and not about()["mqtt"], page.said())
page.fill("Address of the broker", "192.168.1.5")
until(lambda: about()["mqtt_host"] == "192.168.1.5")
page.turn("Send to it")
check("then it can be switched on, and sends nothing by itself", bool(until(lambda: about()["mqtt"])) and about()["mqtt_topics"] == [])
page.turn("Aircraft")
check("the owner allows each kind", bool(until(lambda: about()["mqtt_topics"] == ["aircraft"])), about())
page.fill("Port", "1884")
check("and says which port", bool(until(lambda: about()["mqtt_port"] == 1884)), about())
check("speech is not among them", not any(word in name.lower() for name in page.names() for word in ("speech", "captions", "talk")) and "never sent" in main(page))

# ---------- captions, nets, programs and proxies ----------
page.settings("listeners")
saves(page, "who may change the band", lambda: page.turn("Anyone can change the band"), lambda: about().get("open_bands"))
saves(page, "captions of amateurs", lambda: page.turn("Captions of amateurs for everyone"), lambda: about().get("keep_captions"))
saves(page, "how many listen at once", lambda: page.fill("Listeners at once", "25"), lambda: options_now()["limits"] == {"listeners": 25, "receivers": 4})
page.fill("Receivers for each", "99")
check("a limit has its own limits", "from 1 to 16" in page.said() and options_now()["limits"]["receivers"] == 4, page.said())
voices = lambda: {r["decoder"] for r in session(server).receivers.values() if r["spec"]["mode"] == "lsb"}
check("without captions a voice asks for none", bool(until(lambda: voices() == {None})), voices())
server.station.by_hand = {**server.station.by_hand, "speech_given": "speech:8178", "captions": True}
page.settings("listeners")
check("where the command line sends sound is told", bool(until(lambda: "written down at speech:8178" in main(page))), main(page))
page.settings("nets")
check("and can't be changed on the page", "is written down at speech:8178" in main(page) and page.count("#set main input") == 0, main(page))
server.station.by_hand = {k: v for k, v in server.station.by_hand.items() if k not in ("speech_given", "captions")}
page.settings("listeners")
page.settings("nets")
page.turn("Write captions")
check("captions are switched on with the usual address", bool(until(lambda: options_now()["speech"] == "127.0.0.1:8178" and "They work." in main(page))))
check("and pages that are open have the button", bool(until(lambda: page.js("!document.getElementById('cc').hidden"))))
check("in voices that are open, too", bool(until(lambda: voices() == {"captions"})), voices())
page.fill("Speech recognition", "192.168.1.5:80")
check("speech never goes to another computer", "looks like" in page.said() and options_now()["speech"] == "127.0.0.1:8178", page.said())
page.follow("Add a net")
page.turn("")
check("a net needs a name", "name first" in page.said() and options_now()["nets"] == [], page.said())
page.fill("Name", "Evening <i>net</i>")
page.fill("Frequency", "3905")
server.station.slow_options = 0.5
page.turn("")
page.turn("")
check("and then has a page of its own, also if it was pressed twice on a slow line", bool(until(lambda: page.text("#set h3") == "Evening <i>net</i>")) and len(options_now()["nets"]) == 1 and options_now()["nets"][0]["freq_hz"] == 3_905_000, options_now()["nets"])
server.station.slow_options = 0
for typed, hz in (("3,860", 3.86e6), ("7200", 7.2e6), ("14230", 14.23e6), ("3.905", 3.905e6)):
    page.fill("Frequency", typed)
    check(f"a net at “{typed}” is where it is meant", bool(until(lambda: options_now()["nets"][0]["freq_hz"] == hz)), options_now()["nets"][0])
    check("and it is told whether a band has it", bool(until(lambda: ("No band" in page.words("Frequency")) == (hz == 14.23e6))), page.words("Frequency"))
page.fill("Frequency", "1840")
check("and one that can mean two things is asked about", "1.84 MHz or 1840 MHz" in page.said() and options_now()["nets"][0]["freq_hz"] == 3.905e6, page.said())
page.fill("It is on", "", "select")
until(lambda: "Begins" in page.names())
page.fill("Begins", "20:30")
until(lambda: "begins at 20:30" in page.said())
page.fill("Lasts", "45")
until(lambda: options_now()["nets"][0]["minutes"] == 45)
page.js("document.querySelector('#set [aria-label=Monday]').click()")
until(lambda: len(options_now()["nets"][0]["days"]) == 1)
page.js("document.querySelector('#set [aria-label=Sunday]').click()")
behind = page.js("new Date().getTimezoneOffset()")
over = (20 * 60 + 30 + behind) // 1440
net = until(lambda: len(options_now()["nets"][0]["days"]) == 2 and options_now()["nets"][0]) or {}
check("a net is kept in UTC", (net.get("starts_min"), net.get("minutes"), net.get("days")) == ((20 * 60 + 30 + behind) % 1440, 45, sorted((d - 1 + over) % 7 + 1 for d in (1, 7))), options_now()["nets"])
page.shot("set-net-days")
page.js("document.querySelector('#set .back').click()")
check("and told in the owner's time, as text", bool(until(lambda: page.words("Evening <i>net</i>") == "3.9050 MHz, Mon, Sun from 20:30 to 21:15")) and page.count("#set main i:not(.icon)") == 0, page.names())
check("times move over midnight and the week", page.js("import('/nets.js').then((m) => [m.moved(1200, [7, 3], 300), m.moved(60, [1], -300), m.moved(60, [], 0)])") == [[60, [1, 4]], [1200, [7]], [60, []]])
page.follow("Evening <i>net</i>")
page.turn("Remove this net")
check("a net can be removed", bool(until(lambda: options_now()["nets"] == [])))
until(lambda: "is removed" in page.said())
page.undo()
check("and comes back whole", bool(until(lambda: options_now()["nets"] == [net])), options_now()["nets"])
page.settings("programs")
page.fill("Tune a receiver", "here", "select")
check("a link is switched on for this computer", bool(until(lambda: options_now()["links"]["control"] == "127.0.0.1:4532" and "At 127.0.0.1:4532" in main(page))))
page.fill("Raw signal", "all", "select")
check("or for the network, which has no password and says so", bool(until(lambda: options_now()["links"]["raw"] == "0.0.0.0:1235" and "At port 1235 of this computer" in main(page) and "without a password" in main(page))))
page.fill("Raw signal", "99999")
check("a port is a port", "1 to 65535" in page.said() and options_now()["links"]["raw"] == "0.0.0.0:1235", page.said())
page.fill("Raw signal", "1300")
check("and can be another", bool(until(lambda: options_now()["links"]["raw"] == "0.0.0.0:1300")))
page.turn("Live sound")
check("the sound gets an address", bool(until(lambda: page.count("#set [aria-label='Address of the live sound']") == 1)))
check("and receivers can be chosen for them at once", page.js("import('/link-out.js').then((m) => m.canLink())"))
page.settings("outside")
check("the proxy one comes through can't be removed", page.js(page.row("127.0.0.1", "button") + ".disabled") and "You come through it now" in main(page))
page.fill("Another proxy", "my proxy")
page.turn("Another proxy")
check("a mistake is told and stays to be put right", bool(until(lambda: "made of numbers" in page.said())) and page.js(page.row("Another proxy") + ".value") == "my proxy", page.said())
page.fill("Another proxy", "10.0.0.7")
page.turn("Another proxy")
check("another can be added", bool(until(lambda: options_now()["trusted_proxies"] == ["127.0.0.1", "10.0.0.7"] and "10.0.0.7" in page.names())))
saves(page, "removing it", lambda: page.turn("10.0.0.7"), lambda: options_now()["trusted_proxies"] == ["127.0.0.1"])
server.station.by_hand = {"mistake": None, "restart": False, "through": None, "unlisted": "172.18.0.1"}
server.station.options = {**options_now(), "trusted_proxies": []}
server.station.needs = [{"kind": "proxy", "for_s": 300}]
page.settings("overview")
until(lambda: page.count("#set .need") == 1, 14)
page.js("document.querySelector('#set .need button').click()")
check("a proxy that isn't listed is told where it can be listed", bool(until(lambda: "Everyone seems to come from one address" in (page.text("#set .keep") or "") and "172.18.0.1" in page.text("#set .keep"))), main(page))
page.shot("set-proxy")
page.js("document.querySelector('#set .keep button').click()")
check("with one press", bool(until(lambda: options_now()["trusted_proxies"] == ["172.18.0.1"] and page.count("#set .keep") == 0)))

# ---------- what is kept ----------
page.settings("kept")
until(lambda: "Messages" in page.names())
check("it says how much there is, and how far back the past reaches", "Reaches back 25 minutes on 80 m" in page.words("Time machine") and "after a restart" in page.words("Time machine") and "214 now" in page.words("Messages") and "32 now, 8 MB" in page.words("Pictures and charts"), main(page))
saves(page, "how long messages stay", lambda: page.fill("Messages", "1h", "select"), lambda: server.station.keep["messages"] == "1h", "Messages: 1 hour")
server.station.keep = {**server.station.keep, "pictures": "1d"}
page.fill("Pictures and charts", "7d", "select")
check("another device's choice is replaced by the one just made, which says so", bool(until(lambda: server.station.keep["pictures"] == "7d" and "replaces" in page.said())), page.said())

def downloads(tab, press):
    """What the browser saves when that is pressed: its name, and how much came."""
    got, read = {}, tab.file.read

    def listening(size):
        data = read(size)
        if data.startswith(b'{"method":"Page.download'):
            got.update(json.loads(data)["params"])
        return data

    tab.file.read = listening
    # Inside the container of the browser, which goes after the checks.
    tab.call("Page.setDownloadBehavior", behavior="allow", downloadPath="/tmp")
    press()
    until(lambda: tab.js("1") and got.get("state") == "completed", 10)
    tab.file.read = read
    return got


NAME = "Settings in one file"
for wide, high, touch, kind in ((1440, 900, False, ""), (390, 844, True, "-phone"), (320, 568, True, "-small")):
    size(page, wide, high, touch)
    page.js(page.row(NAME, "button") + ".scrollIntoView({ block: 'center' })")
    check(f"at {wide} x {high} it says what a copy is good for, that the keys are in it and what isn't", "To keep, or to move to another computer." in page.words(NAME) and "keys and passwords are in it" in page.words(NAME) and "sign in as the owner, so keep it private" in page.words(NAME) and "Pictures, recordings and who was heard are not in it" in main(page) and "cqusdr --restore FILE" in main(page), main(page))
    check(f"at {wide} x {high} with room for the words", page.js(page.row(NAME, "small") + ".getBoundingClientRect().width") > 160)
    before = server.station.copies
    saved = downloads(page, lambda: page.press(f"#set [data-name='{NAME}'] button"))
    check(f"at {wide} x {high} one press saves the file", saved.get("state") == "completed" and saved.get("suggestedFilename") == "cqusdr-settings-2026-12-27.tar" and saved.get("receivedBytes") == len(server.station.copy[1]) and server.station.copies == before + 1, (saved, server.station.copies))
    check("and says again to keep it private", page.said() == "Saved. Keep the file private: your keys are in it.", page.said())
    page.shot(f"set-backup{kind}")
size(page, 1440, 900)
server.station.left_out = 2
page.turn(NAME)
check("files that don't fit in are told", bool(until(lambda: page.said() == "Saved, but 2 files are not in it. The server's log says which.")), page.said())
page.js("window.real = window.fetch; window.fetch = async (...all) => { await new Promise((done) => setTimeout(done, 400)); return real(...all) }")
before = server.station.copies
page.turn(NAME)
page.turn(NAME)
until(lambda: page.said().startswith("Saved"))
check("pressed twice it is saved once", server.station.copies == before + 1, server.station.copies - before)
page.js("window.fetch = real")
usual, server.station.copy = server.station.copy, (403, b"The owner's key is <b>in</b> this file.")
page.js("window.files = 0; window.make = URL.createObjectURL; URL.createObjectURL = (b) => { files++; return make(b) }")
page.turn(NAME)
check("a refusal is told in the server's words, and saves nothing", bool(until(lambda: page.said() == "The owner's key is <b>in</b> this file.")) and page.js("files") == 0, page.said())
server.station.copy = usual

page.settings("overview")
until(lambda: "Version" in page.names())
check("the overview says which version this is, of which commit and how old", re.fullmatch(r"0\.1\.0, commit 1a2b3c4d5, built 20\d\d-\d\d-\d\d, 3 days ago", page.words("Version")) is not None, page.words("Version"))
link = page.js("(() => { const a = document.querySelector('#set main .opt[data-name=Version] a'); return [a.href, a.target, a.rel, a.ariaLabel] })()")
check("and leads to the releases, in a tab of their own", link == ["https://github.com/0xc0re/cqusdr/releases", "_blank", "noopener noreferrer", "Releases on GitHub, in a new tab"], link)
overview = server.station.overview
server.station.overview = lambda: {**overview(), "commit": None, "built_ms": None}
page.settings("changes")
check("one that knows neither says only its version", bool(until(lambda: page.settings("overview") == "Overview" and page.words("Version") == "0.1.0", 15)), page.words("Version"))
server.station.overview = overview
page.turn("Version")
until(lambda: page.count("#set .changes li") == 2)
check("and what is new in it, as plain text", page.text("#set h3") == "What is new" and page.text("#set .changes li") == "Backups: <b>one button</b> saves them." and page.count("#set .changes li *") == 0 and "Version 0.1.0" in main(page), main(page))
STACK = "(() => { const [a, b, p] = ['#set .changes li', '#set .changes li + li', '#set main .why:last-of-type'].map((q) => document.querySelector(q).getBoundingClientRect()); return b.top >= a.bottom && a.top >= p.bottom && a.left === b.left && a.width > 200 })()"
for wide, high, touch, kind in ((1440, 900, False, ""), (390, 844, True, "-phone")):
    size(page, wide, high, touch)
    check(f"at {wide} x {high} one below the other", page.js(STACK), page.js(STACK))
    page.shot(f"set-whats-new{kind}")
size(page, 1440, 900)
page.js("document.querySelector('#set .back').click()")
check("with the way back to the overview", page.text("#set h3") == "Overview")

page.settings("kept")
page.follow("Clear now")
page.turn("Messages")
time.sleep(0.5)
check("clearing waits a moment", server.station.cleared == [] and page.said() == "Clearing messages.", page.said())
page.undo()
time.sleep(5.5)
check("in which it can be taken back", server.station.cleared == [])
page.turn("All of it")
page.js("window.dispatchEvent(new PageTransitionEvent('pagehide'))")
check("and is done even if the page is left meanwhile", bool(until(lambda: sorted(server.station.cleared) == sorted(["history", "messages", "heard", "pictures", "recordings"]), 2)), server.station.cleared)
page.clean("the station's settings")

# ---------- who sees what ----------
page.settings("listeners")
page.follow("1 visitor")
until(lambda: "10.0.0.9" in page.names())
page.js("[...document.querySelectorAll('#set main button')].find((b) => b.textContent === 'Block').click()")
check("the owner can keep someone out", bool(until(lambda: "Kept out for good" in main(page))) and len(server.station.guests["here"]) == 1, main(page))
until(lambda: "Blocked" in page.said())
page.undo()
check("and Undo lets them in again", bool(until(lambda: server.station.guests["blocked"] == [])), server.station.guests)
server.station.guests["here"].append({"id": 3, "address": "10.0.0.7", "since_ms": 1e12, "owner": False})
page.settings("listeners")
page.settings("now")
until(lambda: "10.0.0.7" in page.names())
page.js("[...document.querySelectorAll('#set main button')].find((b) => b.textContent === 'End').click()")
check("ending a connection says that it is done", bool(until(lambda: page.said() == "The connection is ended.")) and len(server.station.guests["here"]) == 1 and page.js("trouble.length") == 0, [page.said(), page.js("trouble")])
page.nav("See it as a visitor")
until(lambda: page.js("document.getElementById('set').hidden"))
page.js("document.querySelector('#hello .go')?.click()")
listed = lambda page: page.js("[...document.querySelectorAll('#set nav button')].filter((b) => b.dataset.name).map((b) => b.dataset.name)")
page.settings("radios")
check("as a visitor the owner sees a visitor's settings, and the way back", listed(page) == ["Look", "Sound and captions", "Notifications", "Back to the owner view", "Sign out"] and page.text("#set h3") == "Look", listed(page))
page.nav("Back to the owner view")
check("which gives all of them back", bool(until(lambda: "Station" in listed(page))))
page.nav("See it as a visitor")
page.settings()
page.nav("Back to the owner view")
fresh("visitor")
server.station.features = ["world"]
guest = opened()
until(lambda: guest.count("#hello .go"))
guest.js("document.querySelector('#hello .go').click()")
check("without captions there is no button for them", guest.js("document.getElementById('cc').hidden"))
guest.press("#more summary")
guest.shot("menu-visitor")
guest.press("#setb")
check("a visitor has only what is their own", bool(until(lambda: listed(guest) == ["Look", "Sound and captions", "Notifications", "Sign in"])) and guest.count("#set .way") == 0, listed(guest))
for id in ("overview", "changes", "check", "radios", "station", "kept", "themes", "band"):
    guest.settings(id)
    check(f"and doesn't get to “{id}”", guest.text("#set h3") == "Look", guest.text("#set h3"))
guest.settings("sound")
check("nor is offered captions", "Show captions" not in guest.names() and "Volume" in guest.names(), guest.names())
guest.js("(() => { const f = document.querySelector('#set .find'); f.value = 'gain'; f.dispatchEvent(new Event('input')) })()")
check("nor finds what isn't theirs", guest.names() == [], guest.names())
guest.shot("set-visitor")
for wide, high, touch, kind in ((1440, 900, False, ""), (820, 1180, True, "-tablet"), (390, 844, True, "-phone")):
    size(guest, wide, high, touch)
    for id in ("look", "sound", "notify"):
        guest.settings(id)
        time.sleep(0.2)
        wrong = [bad for bad in (guest.js(SIDE), guest.js(CUT), guest.js(SHORT), guest.js(NAMELESS), touch and guest.js(LOW)) if bad]
        check(f"at {wide} a visitor's “{id}” fits", not wrong, wrong)
        guest.shot(f"set-visitor-{id}{kind}")
guest.settings()
guest.shot("set-visitor-phone")
guest.nav("Sign in")
check("signing in is where the settings are", bool(until(lambda: guest.js("document.getElementById('set').hidden && !!document.querySelector('#own [type=password]')?.checkVisibility()"))))
guest.clean("a visitor's settings")

# ---------- two owners at once, and a bad line ----------
fresh("owner")
server.station.options = {**options_now(), "nets": [{"name": n, "freq_hz": hz, "within_hz": 500.0, "mode": None, "starts_min": 90, "minutes": 60, "days": [1, 3]} for n, hz in (("One", 3.9e6), ("Two", 3.91e6), ("Three", 7.2e6))]}
about()["mqtt_topics"] = []
page = opened()
nets = lambda: [n["name"] for n in options_now()["nets"]]
page.settings("mqtt")
until(lambda: "Aircraft" in page.names())
about()["mqtt_topics"] = ["ham_contact"]
page.turn("Aircraft")
check("two who allow different kinds both get their way", bool(until(lambda: sorted(about()["mqtt_topics"]) == ["aircraft", "ham_contact"])), (about(), page.said()))
until(lambda: page.said() == "Aircraft: on")
page.undo()
check("and Undo only takes back one's own", bool(until(lambda: about()["mqtt_topics"] == ["ham_contact"])), about()["mqtt_topics"])
page.settings("listeners")
server.station.options = {**options_now(), "limits": {"listeners": 7, "receivers": 4}}
page.fill("Receivers for each", "2")
check("the other limit stays as another device has set it", bool(until(lambda: options_now()["limits"] == {"listeners": 7, "receivers": 2})), options_now()["limits"])
page.settings("stay")
until(lambda: "Listening in one go" in page.names())
rules = lambda: server.station.door["rules"]
server.station.door = {**server.station.door, "rules": {**rules(), "robots": False}}
page.fill("Listening in one go", "3600", "select")
check("so do the other rules for visitors", bool(until(lambda: rules()["listen_s"] == 3600)) and rules()["robots"] is False, rules())

page.settings("nets")
page.follow("Two")
server.station.options = {**options_now(), "nets": options_now()["nets"][1:]}
page.fill("Lasts", "45")
check("a net is found where it is now", bool(until(lambda: [(n["name"], n["minutes"]) for n in options_now()["nets"]] == [("Two", 45), ("Three", 60)])), options_now()["nets"])
check("and its page goes on being about it", page.text("#set h3") == "Two" and page.js(page.row("Name") + ".value") == "Two", page.text("#set h3"))
until(lambda: "45 minutes" in page.said())
server.station.options = {**options_now(), "nets": [{**options_now()["nets"][0], "name": "Zwei"}, options_now()["nets"][1]]}
page.undo()
check("Undo leaves the name another device gave it", bool(until(lambda: [(n["name"], n["minutes"]) for n in options_now()["nets"]] == [("Zwei", 60), ("Three", 60)])), options_now()["nets"])
until(lambda: page.text("#set h3") == "Zwei")
saves(page, "removing the first of two nets, which goes back to its place,", lambda: page.turn("Remove this net"), lambda: nets() == ["Three"])
page.settings("nets")
page.follow("Three")
saves(page, "a net that is always on, with its days,", lambda: page.fill("It is on", "1", "select"), lambda: options_now()["nets"][1]["starts_min"] is None)
server.station.options = {**options_now(), "nets": options_now()["nets"][:1]}
page.fill("Lasts", "50")
check("one that was removed meanwhile is not said to be changed", bool(until(lambda: "removed meanwhile" in page.said())) and nets() == ["Zwei"], (page.said(), nets()))

band(0)["background"] = [["ft8", 3573000], ["sstv", 3845000]]
server.station.revision += 1
page.settings("decode")
until(lambda: page.count("#set .modes [aria-pressed=true]") == 2)
saves(page, "a mode, which goes back to its place,", lambda: page.js("document.querySelector('#set .modes [aria-pressed=true]').click()"), lambda: len(band(0)["background"]) == 1)
page.settings("radio", "radio")
saves(page, "another kind of radio, with rates it can do,", lambda: page.fill("Kind", "hack_rf", "select"), lambda: radio()["kind"] == "hack_rf" and [b["rate"] for b in radio()["bands"]] == [2e6, 2e6])
band(0).update(low_hz=1e6, high_hz=6e6, center_hz=3.5e6, rate=6e6)
server.station.revision += 1
page.settings("radio", "radio")
until(lambda: page.js("import('/radio-store.js').then((m) => m.bandOf('80m').rate)") == 6e6)
page.fill("Kind", "airspy_hf", "select")
check("a kind that can't hear a whole band says which", "80 m is too wide" in page.said() and radio()["kind"] == "sdrplay" and page.js(page.row("Kind", "select") + ".value") == "sdrplay", page.said())

merge = lambda *all: page.js(f"import('/together.js').then((t) => t.likewise(...{json.dumps(all)}))")
check("what was done to a list is done to another", [merge([1, 2, 3], [1, 3], [1, 2, 3, 4]), merge([1, 3], [1, 2, 3], [1, 3, 4]), merge([1, 3], [0, 1, 3], [3]), merge([1, 2], [1, 5], [2, 4])] == [[1, 3, 4], [1, 2, 3, 4], [0, 3], [5, 4]])

# A line that loses answers, and one that gives an old one late.
page.settings("station")
page.js("window.real = fetch; window.fetch = (path, how) => how?.method === 'PATCH' ? real(path, how).then(() => { throw new TypeError('lost'); }) : real(path, how)")
page.fill("Name", "Lost")
check("an answer that got lost is told as what it is", bool(until(lambda: "may not be saved" in page.said())) and about()["name"] == "Lost", page.said())
check("and what counts is asked for", bool(until(lambda: page.js("import('/station-store.js').then((s) => s.stationReply().station.name)") == "Lost")))
page.js("window.fetch = async (path, how) => { const reply = await real(path, how); if (path === '/api/station' && how.method === 'GET') await new Promise((go) => setTimeout(go, 900)); return reply; }; import('/station-store.js').then((s) => { s.loadStation(); })")
time.sleep(0.2)
page.fill("Name", "Newer")
until(lambda: about()["name"] == "Newer")
time.sleep(1.2)
check("an answer from before a change doesn't bring the old back", page.js(page.row("Name") + ".value") == "Newer", page.js(page.row("Name") + ".value"))
page.js("window.fetch = real")
about()["name"] = "Elsewhere"
check("what another device changes shows by itself", bool(until(lambda: page.js(page.row("Name") + ".value") == "Elsewhere", 14)))

page.settings("people")
page.follow("Hana <b>H</b>")
page.turn("Pass-phrase")
check("a new pass-phrase waits a moment, too", not until(lambda: server.station.asked_people, 0.6) and "Making a new" in page.said(), page.said())
page.nav("Station")
page.nav("Look")
until(lambda: server.station.asked_people, 8)
page.nav("Listeners")
page.follow("Owners and helpers")
check("and is still shown to an owner who went elsewhere", bool(until(lambda: page.count("#set .key") == 1)), main(page))
page.nav("Station")
page.nav("Listeners")
page.follow("Owners and helpers")
check("but only once", page.count("#set .key") == 0)
page.clean("two owners and a bad line")

# ---------- on the waterfall ----------
fresh("visitor")
CLOSE = [(3860, "LSB"), (3862, "LSB"), (3861, "AM"), (3861.5, "FT8")]
near = lambda all: json.dumps({"theme": "plain", "layouts": {"80m": [{"shade": True, "mode": m, "f": f, "x": 40, "y": 240 + 40 * n} for n, (f, m) in enumerate(all)]}})
OVERLAP = "(() => { const all = [...document.querySelectorAll('.probe .hd')].filter((e) => e.checkVisibility()).map((e) => { const b = e.getBoundingClientRect(), edge = parseFloat(getComputedStyle(e).borderTopWidth); return [b.left, b.right, b.top + edge, b.bottom - edge, e.textContent] }); return [all.length, all.flatMap((a, i) => all.slice(i + 1).filter((b) => a[0] < b[1] && b[0] < a[1] && a[2] < b[3] && b[2] < a[3]).map((b) => [a, b])), all.filter((a) => a[0] < 0 || a[1] > innerWidth)] })()"
page = opened(store=near(CLOSE))
page.js("document.querySelector('#hello .go')?.click()")
for wide, high, touch in ((1440, 900, False), (820, 1180, True), (390, 844, True)):
    size(page, wide, high, touch)
    for first in (3860, 3551, 3945):
        page.js(f"import('/receivers.js').then((m) => m.receivers.forEach((r, i) => m.tune(r, {first} + [0, 2, 1, 1.5][i])))")
        got = until(lambda: (lambda g: g[0] == 4 and not g[1] and not g[2] and g)(page.js(OVERLAP)), 3)
        check(f"at {wide} x {high} the tags of four receivers around {first} kHz can all be read", bool(got), page.js(OVERLAP))
        page.shot(f"tags-{wide}-{first}")
page.js("import('/receivers.js').then((m) => { while (m.receivers.length) m.receivers[0].q('.cl').click(); })")
page.js("import('/state.js').then(({ store }) => { store.marks.push({ n: 'My friends', f: 3905, mode: 'LSB' }, { n: 'Others', f: 7200, mode: 'LSB' }); })")
page.press("#savedb")
until(lambda: page.count("#marks .hits"))
listed = lambda words: page.js(f"(() => {{ const i = document.querySelector('#marks .ask input'); i.value = {words!r}; i.dispatchEvent(new Event('input')); return [...document.querySelectorAll('#marks .mk button > span:nth-child(2)')].map((e) => e.textContent) }})()")
for typed in ("3905", "3.905", "3,905", "3905 kHz", "3.905 MHz", "friends"):
    check(f"“{typed}” finds a bookmark", listed(typed) == ["My friends"], listed(typed))
check("and a frequency nothing is saved on is told as one", listed("14230") == [] and "Nothing is saved on 14.2300 MHz." in page.text("#marks .hits"), page.text("#marks .hits"))
page.js("document.querySelector('#marks .cl').click()")
invited = lambda: page.text("#empty")
check("where the pointer is a finger one is told to tap", bool(until(lambda: invited() == "Tap any signal to listen.")), invited())
size(page, 1440, 900)
check("and to click with a mouse", bool(until(lambda: invited() == "Click any signal to listen.")), invited())
page.clean("on the waterfall")

if options.themes:
    fresh("owner")
    themed = opened(store='{"theme":"e13"}')
    until(lambda: themed.js("document.documentElement.classList.contains('themed')"))
    themed.settings("look")
    until(lambda: themed.count("#set .sample") >= 2)
    colors = themed.js("[getComputedStyle(document.querySelector('#set main')).color, getComputedStyle(document.getElementById('set')).backgroundColor]")
    check("in a theme the settings stay as readable as they are", colors == ["rgb(238, 242, 236)", "rgb(17, 27, 31)"], colors)
    middle = themed.js("[...document.querySelectorAll('#set .frame .sample')].map((e) => { const a = e.getBoundingClientRect(), b = e.parentElement.getBoundingClientRect(); return Math.abs(a.x + a.width / 2 - b.x - b.width / 2) < 3 && a.width > 60 })")
    check("each theme's picture is in the middle of its button", len(middle) >= 2 and all(middle), middle)
    check("and show which one is worn", themed.js("document.querySelector('#set [data-theme][aria-pressed=true]').dataset.theme") == "e13")
    themed.shot("set-look-themed")
    themed.clean("settings in a theme")

# ---------- a change before the server's first answer ----------
fresh("owner")
early = Page()
SHELF = """import(document.querySelector('script[type=module]').src.replace('/main.js', '/settings-kit.js')).then((kit) => {
    const none = [], shelf = kit.kept({ load: async () => ({ revision: 1, list: ['a'] }), part: (reply) => reply?.list ?? none, send: async (from, to, reply) => ({ revision: reply.revision + 1, list: to }) });
    const late = new Promise((done) => setTimeout(done, 1000, 'never')), add = (what) => shelf.change((all) => [...all, what], 'One more');
    return Promise.race([late, %s.then(() => shelf.now.join())]);
})"""
kept = early.js(SHELF % "shelf.change((all) => all, 'Nothing').then(() => add('b'))")
check("one that changes nothing doesn't hold up those after it", kept == "a,b", kept)
kept = early.js(SHELF % "add('b').then(() => add('c'))")
check("a change before the first answer goes on top of what the server has", kept == "a,b,c", kept)
kept = early.js(SHELF % "add('b').then(() => { kit.forgetKept(); document.querySelector('#toast button').click(); return add('c'); })")
check("and so does an Undo after signing out, when nothing is known any more", kept == "a,c", kept)
kept = early.js("""import(document.querySelector('script[type=module]').src.replace('/main.js', '/settings-kit.js')).then(async (kit) => {
    let sent = 0;
    const shelf = kit.kept({ load: async () => ({ failed: 0 }), part: (reply) => reply?.list ?? [], send: async () => { sent++; return { list: [] }; } });
    return [await shelf.change((all) => [...all, 'b'], 'One more'), sent, document.querySelector('#toast span').textContent];
})""")
check("without any answer nothing is sent, and that is said", kept == [False, 0, "The server didn't answer, so this wasn't saved."], kept)
early.clean("a change before the first answer")

finish()
