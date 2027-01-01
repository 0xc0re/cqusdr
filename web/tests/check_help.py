"""Help: a topic for everything, the ways to it and back, its search, and who gets which topics."""
import re
from browser import *

FEATURES = ["world", "chat", "captions", "search", "gallery", "elsewhere"]
STORE = '{"theme":"plain","layouts":{"80m":[{"mode":"LSB","f":3860,"x":40,"y":240}]}}'
PRIVACY = "What this station keeps about you"
NONE = "No topic has all of these words."
SOURCE = "\n".join(f.read_text(encoding="utf-8") for f in HERE.parent.glob("*.[jt]s"))


# ---------- what the topics say, read here once more and not by the page ----------
class Topic:
    def __init__(self, file, words):
        notes = dict(re.findall(r"^<!-- (\w+): (.*) -->$", words, re.M))
        self.file, self.words, self.title = file, words, words.split("\n")[0].removeprefix("# ")
        self.roles, self.needs, self.explains = notes.get("for", "").split(), notes.get("needs"), notes.get("explains", "").split()
        self.modes = [m.strip() for m in notes.get("modes", "").split(";") if m.strip()]

    def is_for(self, role, features):
        return (not self.roles or role in self.roles) and (not self.needs or self.needs in [*features, "3d"])


class Topics:
    """All that the station sends, as it sends it."""

    def __init__(self):
        files = json.load(urllib.request.urlopen(f"http://127.0.0.1:{PAGE}/help.json", timeout=10))
        self.groups = []
        for line in files["README.md"].split("\n"):
            link = re.match(r"- \[.+\]\((.+)\)$", line)
            if line.startswith("## "):
                self.groups.append((line[3:], []))
            elif link and link[1] in files:
                self.groups[-1][1].append(Topic(link[1], files[link[1]]))
        self.all = [t for _, topics in self.groups for t in topics]

    def contents(self, role, features=FEATURES):
        """The groups, each with its titles."""
        out = [[name, [t.title for t in topics if t.is_for(role, features)]] for name, topics in self.groups]
        return [g for g in out if g[1]]

    def claim(self, place, role):
        """The title of the topic for a place. The one for fewer people counts, and two of the same kind are a mistake."""
        found = [t for t in self.all if place in t.explains and t.is_for(role, FEATURES)]
        weight = lambda t: len(t.roles) or 9
        best = [t.title for t in found if weight(t) == min(map(weight, found))]
        return best[0] if len(best) == 1 else best


# ---------- the page ----------
shown = lambda page: page.text("#help .topics") or ""
title = lambda page: page.text("#help .topics h3[tabindex]")
contents = lambda page: page.js("[...document.querySelectorAll('#help .topics > h3')].map((h) => [h.textContent, [...h.nextElementSibling.querySelectorAll('button')].map((b) => b.textContent)])")
found = lambda page: page.js("[...document.querySelectorAll('#help .found')].map((b) => [...b.childNodes].map((n) => n.textContent))")
sees = lambda page, selector: page.js(f"!!document.querySelector({selector!r})?.checkVisibility()")
focus = lambda page: page.js("(({ tagName, id, textContent }) => [tagName, id, textContent.slice(0, 60)])(document.activeElement)")
scroll = lambda page, selector="#help .topics": page.js(f"Math.round(document.querySelector({selector!r}).scrollTop)")
came = lambda page: page.js("performance.getEntriesByType('resource').map((e) => e.name.split('/').at(-1)).filter((n) => /^help(-text\\.js|\\.json)/.test(n))")
CODES = {"Tab": 9, "Enter": 13, "Escape": 27, "PageDown": 34, "?": 191}


def strike(page, key, shift=False, **more):
    """A key as the keyboard sends it, so that it writes where one can write."""
    words = {"Enter": "\r"}.get(key, key if len(key) == 1 else "")
    about = {"key": key, "windowsVirtualKeyCode": CODES[key], "modifiers": 8 if shift or key == "?" else 0, **more}
    page.call("Input.dispatchKeyEvent", type="keyDown", **about, **({"text": words} if words and "modifiers" not in more else {}))
    page.call("Input.dispatchKeyEvent", type="keyUp", **about)


def tab(page, there, back=False):
    """Go on with Tab until the focus is on something, which `there` tells of `e`."""
    for _ in range(90):
        strike(page, "Tab", back)
        if page.js(f"((e) => !!({there}))(document.activeElement)"):
            return True
    return False


def opened(wide, high, touch, store=STORE):
    page = Page(width=wide, height=high, store=store, before=CARD)
    if touch:
        page.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
        page.go()
    until(lambda: page.count("#hello:not([hidden]) .go"))
    return page


def opens(page, name, wanted):
    """What was just pressed brings this topic. Then its title has the focus."""
    until(lambda: title(page) == wanted)
    check(f"{name}: {wanted}", title(page) == wanted and focus(page)[0] == "H3", (title(page) or shown(page)[:80], focus(page)))


def follows(page, name, role, features=FEATURES):
    wanted = topics.contents(role, features)
    until(lambda: contents(page) == wanted)
    check(name, contents(page) == wanted, contents(page))


def shut(page, back=False):
    """Close Help by its button, or by the way back of a phone."""
    page.js("history.back()") if back else page.press("#help .cl")
    return until(lambda: not page.count("#help"))


def sign_in(page, name, key):
    page.settings()
    page.nav("Sign in")
    until(lambda: page.count("#own form"))
    page.js(f"(() => {{ const [name, key] = document.querySelectorAll('#own input'); name.value = {name!r}; key.value = {key!r} }})()")
    page.press("#own form button")
    until(lambda: not page.count("#own"))


def sign_out(page):
    page.settings()
    page.nav("Sign out")
    until(lambda: page.js(WHO) == "visitor")
    page.leave()


WHO = "import('/state.js').then((s) => s.isOwner() ? 'owner' : s.isHelper() ? 'helper' : s.station.role)"

fresh("visitor", features=FEATURES)
topics = Topics()


# ---------- a topic for everything ----------
def everything(page):
    """Each mode, window and view that the page has is claimed once, for everybody."""
    modes = page.js("import('/modes.js').then((m) => Object.keys(m.MODES))")
    listed = [m for t in topics.all for m in t.modes]
    check("every mode is in one topic", len(modes) > 50 and sorted(listed) == sorted(modes), (f"in none: {set(modes) - set(listed)}", f"twice: {[m for m in set(listed) if listed.count(m) > 1]}", f"no such mode: {set(listed) - set(modes)}"))
    check("and those topics are for everybody, whatever the station has", all(not t.roles and not t.needs for t in topics.all if t.modes))
    windows = {*page.js("import('/windows.js').then((w) => w.sides.map((s) => s.el.id).filter(Boolean))"), *re.findall(r"\bside\('([\w-]+)'", SOURCE)} - {"help"}
    views = set(re.findall(r"'(view:\w+)'", SOURCE))
    check("the page tells which windows and views it has", {"act", "clip", "own"} <= windows and {"view:fall", "view:world"} <= views, (windows, views))
    for role in ("visitor", "helper", "owner"):
        claims = {place: topics.claim(place, role) for place in sorted(windows | views)}
        check(f"{role}: every window and view has one topic", all(isinstance(c, str) for c in claims.values()), {p: c for p, c in claims.items() if not isinstance(c, str)})
    places = {p for t in topics.all for p in t.explains if not p.startswith("settings:")}
    check("and no topic explains one that isn't there", places <= windows | views, places - windows - views)


def links(page):
    """As the owner, who gets everywhere."""
    pages = {p for t in topics.all for p in re.findall(r"\]\(settings:([^)]*)\)", t.words)} | {p[9:] for t in topics.all for p in t.explains if p.startswith("settings:")}
    lost = []
    for name in sorted(pages):
        page.js(f"import('/open-settings.js').then((s) => s.openSettings({name!r}))")
        if not until(lambda: page.js("import('/open-settings.js').then((s) => s.settingsPlaces()[0])") == f"settings:{name}", 2):
            lost.append(name)
    check("every page of the settings that a topic names is there", len(pages) > 8 and not lost, lost)
    page.leave()


# ---------- the ways in ----------
def windows(page, phone):
    """The "?" of each side window. On a phone Help takes its place and gives it back, otherwise it stands beside it."""
    page.js("import('/windows.js').then((w) => { window.w = w; })")
    page.js("import('/grab.js').then((g) => g.setGrab(true))")
    x = page.x_of(3700)
    page.drag(x - 25, 165, x + 25, 260)
    until(lambda: page.count(".clip"))
    ids = page.js("w.sides.map((s) => s.el.id || 'clip').filter((id) => id !== 'help')")
    check("a clip is a window, too", ids.count("clip") == 1, ids)
    ids.sort(key=lambda id: id != "clip")  # on a phone the next window ends it
    for n, id in enumerate(ids):
        there = ".clip" if id == "clip" else f"#{id}"
        if id != "clip":
            page.js(f"w.openSide(w.sides.find((s) => s.el.id === {id!r}))")
        page.js(f"(() => {{ const i = document.querySelector('{there} input:is([type=text],[type=search],:not([type]))'); if (i) i.value = 'half a wo'; }})()")
        page.press(f"{there} .qm")
        opens(page, f"? of {id}", topics.claim(id, "visitor"))
        check(f"{id}: Help {'takes its place' if phone else 'stands beside it'}", sees(page, there) == (not phone))
        shut(page, back=phone and n % 2 == 0)
        typed = page.js(f"document.querySelector('#bench {there} input:is([type=text],[type=search],:not([type]))')?.value ?? 'half a wo'")
        check(f"{id}: after Help it is there with what was typed", page.count(f"#bench {there}") == 1 and sees(page, there) and typed == "half a wo", typed)
        page.press(f"{there} .cl")
        until(lambda: not page.count(there))


def views(page, phone):
    """The key ? asks about the view, or about the window with the focus."""
    def ask(name, place):
        page.js("document.activeElement.blur()")
        strike(page, "?")
        opens(page, f"the key ? {name}", topics.claim(place, "visitor"))
        shut(page)

    choose = lambda view: page.js(f"import('/views.js').then((v) => v.choose({view!r}))")
    ask("on the waterfall", "view:fall")
    for view in ("talk", "world"):
        choose(view)
        until(lambda: page.js(f"document.documentElement.classList.contains({view!r})"))
        ask(f"in {view}", f"view:{view}")
    choose("fall")
    if not phone:
        page.press("#three")
        until(lambda: page.js("import('/view.js').then((v) => v.land.on)"))
        ask("in 3D", "view:3d")
        page.press("#three")
        until(lambda: not page.js("import('/view.js').then((v) => v.land.on)"))
        page.press("#actb")
        page.js("document.querySelector('#act').focus()")
        strike(page, "?")
        opens(page, "the key ? in a window", topics.claim("act", "visitor"))
        shut(page)
        page.press("#act .cl")
    for modifiers in (1, 2, 4):
        strike(page, "?", modifiers=modifiers)
    check("not with Alt, Ctrl or Cmd", page.count("#help") == 0)


def typing(page):
    """? is only a character for whoever is typing."""
    def types(name, field, opened=0):
        page.js(f"{field}.focus()")
        strike(page, "?")
        check(f"? typed into {name} goes into it and opens nothing", page.js(f"{field}.value.endsWith('?') && document.activeElement === {field}") and page.count("#help") == opened and not title(page), (page.js(f"{field}?.value"), page.count("#help")))

    last = lambda box: f"[...document.querySelectorAll('{box} input')].at(-1)"
    page.press("#chatb")
    types("the chat", last("#chat"))
    page.press("#chat .cl")
    page.js("import('/search.js').then((s) => s.openSearch())")
    types("the search", last("#mem"))
    page.press("#mem .cl")
    page.js("import('/go-to.js').then((g) => g.openGoTo())")
    types("a frequency", last("#goto"))
    page.key("Escape")
    page.settings()  # on a phone the list, which has the field
    types("the search of the settings", last("#set nav"))
    page.leave()
    page.js("import('/help.js').then((h) => h.openHelp())")
    page.js("document.querySelector('#help .back')?.click()")
    types("Find in Help", last("#help"), 1)
    shut(page)


def whole(page, phone):
    """A receiver has a line about its mode, also on the whole screen, which comes back after Help."""
    about = topics.all[[("LSB" in t.modes) for t in topics.all].index(True)].title
    page.js("import('/receivers.js').then((m) => { window.r = m.receivers[0]; })")
    if not phone:
        page.js("r.shade = false; r.more || r.acts.more(); import('/receivers.js').then((m) => m.redrawWindows())")
        check("a receiver has a line about its mode", page.text(".pan:not(.side) .ab") == "About LSB", page.text(".pan:not(.side) .ab"))
        page.press(".pan:not(.side) .ab")
        opens(page, "About LSB", about)
        shut(page)
    check("there is no ? but in the titles of windows and of the settings", page.js("[...document.querySelectorAll('button')].filter((b) => (b.textContent.trim() === '?' || b.matches('.qm')) && !b.closest('.side header, #set header')).length") == 0)
    page.js("r.acts.whole()")
    until(lambda: sees(page, "#whole"))
    page.js("document.querySelector('#whole .sheet').classList.contains('up') || document.querySelector('#whole .grip').click(); r.more || r.acts.more()")
    # The browser's own full screen, which phones have, comes and goes a moment later. Sooner than that is tried at the end.
    settled = lambda on: until(lambda: page.js("!!document.fullscreenElement") == (on and phone))
    entries = page.js("history.length")
    for way in ("by the way back", "by its button"):
        settled(True)
        page.press("#whole .ab")
        far = scroll(page, ".pan:not(.side) .in")
        opens(page, "on the whole screen", about)
        check("Help takes the place of the whole screen", not sees(page, "#whole"))
        settled(False)
        shut(page, way == "by the way back")
        until(lambda: sees(page, "#whole"))
        check(f"closed {way}, the same receiver is there with its controls", sees(page, "#whole") and page.text("#whole .who b") == "A" and page.js("document.querySelector('#whole .sheet').classList.contains('up')") and scroll(page, "#whole .in") == far, (page.text("#whole .who b"), scroll(page, "#whole .in"), far))
    check("and the history has not grown", page.js("history.length") == entries, (entries, page.js("history.length")))
    settled(True)
    page.js("history.back()")
    check("the way back then leads to the band", bool(until(lambda: not sees(page, "#whole"))) and page.js("location.pathname") == "/")


def settings(page, role, phone):
    """The "?" of every main page that this one can open."""
    place = lambda: page.js("import('/open-settings.js').then((s) => s.settingsPlaces())")
    page.settings()
    names = page.js("[...document.querySelectorAll('#set nav button')].filter((b) => b.dataset.name && !b.closest('.last')).map((b) => b.dataset.name)")
    check(f"{role}: the settings have their pages", len(names) >= {"visitor": 3, "helper": 4, "owner": 10}[role], names)
    for n, name in enumerate(names):
        page.nav(name)
        until(lambda: page.text("#set h3") == name)
        [id] = place()
        claim = topics.claim(id, role)
        check(f"{role}: {id} has one topic", isinstance(claim, str), claim)
        page.press("#set .qm")
        opens(page, f"{role}: ? of {name}", claim)
        gone = not sees(page, "#set")
        shut(page, back=phone and n % 2 == 0)
        until(lambda: sees(page, "#set"))
        check(f"{role}: Help takes the place of {name} and gives it back", gone and sees(page, "#set") and page.text("#set h3") == name and "qm" in page.js("document.activeElement.className"), (gone, page.text("#set h3"), focus(page)))
    if role == "owner":
        page.settings("people")
        field = "document.querySelector('#set main input')"
        until(lambda: page.js(f"!!{field}"))
        page.js(f"(() => {{ const i = {field}; i.focus(); i.value = 'Ann'; i.dispatchEvent(new Event('input', {{ bubbles: true }})) }})()")
        page.press("#set .qm")
        opens(page, "a page without a topic has that of the one above it", topics.claim("settings:listeners", "owner"))
        shut(page)
        until(lambda: sees(page, "#set"))
        check("and what was typed there stays", page.js(f"{field}?.value") == "Ann" and place()[0] == "settings:people", (page.js(f"{field}?.value"), place()))
    page.leave()


def search(page):
    def seek(words):
        page.js(f"(() => {{ const i = document.querySelector('#help input'); i.value = {json.dumps(words)}; i.dispatchEvent(new Event('input', {{ bubbles: true }})) }})()")

    page.press("#more summary")
    page.press("#helpb")
    until(lambda: page.count("#help .topics"))
    page.js("document.querySelector('#help .back')?.click()")
    until(lambda: page.count("#help .ways"))
    for words in ("<b>", "x9kQ2jv8Lm4Zp7Rt1Wc6Yb3Nd5Hf0Gs8Ae2Uo4Ti", "<img src=x onerror=trouble.push(1)>", "((("):
        seek(words)
        check(f"a search for {words[:12]} finds nothing and stays text", shown(page) == NONE and page.count("#help .topics *") == 1, shown(page)[:100])
    seek("chat")
    check("a title is found first", found(page)[:1] == [["Chat"]], found(page)[:2])
    page.js("document.querySelector('#help input').focus()")
    strike(page, "Escape")
    check("Escape empties the field and stays", page.js("document.querySelector('#help input').value") == "" and len(contents(page) or []) > 1)
    shut(page)


# ---------- both sizes ----------
def door(page, phone):
    """What the station keeps can be read before going in."""
    reads = lambda: page.text("#hello .topics h3")
    at_door = lambda: page.count("#hello .go") == 1 and sees(page, "#hello")
    check("the door is there, and nothing opened by itself", at_door() and page.count("#help") == 0 and page.text("#hello .keeps") == PRIVACY)
    check("Help comes only when it is asked for", came(page) == [], came(page))
    server.station.lost = {"/help.json"}
    if phone:
        page.press("#hello .keeps")
    else:
        check("the link is reached by Tab", tab(page, "e.matches('.keeps')"))
        strike(page, "Enter")
    until(lambda: page.count("#hello .again"))
    check("what can't be loaded is told at the door", "Help could not be loaded: HTTP 404." in (page.text("#hello .topics") or ""), page.text("#hello .topics"))
    server.station.lost = set()
    page.press("#hello .again")
    until(reads)
    check("and Try again brings it", reads() == PRIVACY and page.count("#help") == 0 and focus(page)[0] == "H3", (reads(), focus(page)))
    check("in the door links to other topics are only words", page.count("#hello .topics .to") == 0)
    page.js("history.back()") if phone else strike(page, "Escape")
    until(at_door)
    check("the way back leads to the door", at_door() and page.js("location.pathname") == "/" and focus(page)[2] == PRIVACY, focus(page))
    strike(page, "?")
    until(reads)
    check("the key ? opens it in the door, too", reads() == PRIVACY and page.count("#help") == 0)
    page.press("#hello .back")
    until(at_door)
    page.press("#more summary")
    page.press("#helpb")
    until(lambda: contents(page))
    follows(page, "Help from the menu begins with the contents", "visitor")
    check("and the door steps aside for it", not sees(page, "#hello") and sees(page, "#help"))
    shut(page, back=phone)
    check("and comes back", bool(until(at_door)))
    page.press("#hello .go")
    check("then one can go in", bool(until(lambda: not sees(page, "#hello"))) and page.count("#help") == 0)


def keyboard(page):
    """All of it without a mouse."""
    page.js("document.activeElement.blur()")
    good = tab(page, "e.matches('#more summary')")
    strike(page, "Enter")
    good = good and tab(page, "e.id === 'helpb'")
    strike(page, "Enter")
    until(lambda: page.count("#help .topics"))
    check("the keyboard opens Help", good and page.count("#help") == 1 and page.js("document.querySelector('#help').contains(document.activeElement)"), focus(page))
    check("and gets to its search", tab(page, "e.matches('#help input')"))
    page.call("Input.insertText", text="windows and themes")
    until(lambda: found(page))
    first = found(page)[0][0]
    check("and to what was found", tab(page, "e.matches('#help .found')"))
    strike(page, "Enter")
    opens(page, "Enter opens it", first)
    strike(page, "PageDown")
    check("the keys scroll it", bool(until(lambda: scroll(page) > 0)))
    now = "On a phone"
    check("a link is reached by Tab", tab(page, f"e.matches('#help .to[role=link]') && e.textContent === {now!r}"))
    strike(page, "Enter")
    opens(page, "and followed by Enter", now)
    check("All topics is one step back", tab(page, "e.matches('#help .back')", back=True))
    strike(page, "Enter")
    check("and leads to where one was in the contents", focus(page) == ["BUTTON", "", now], focus(page))
    strike(page, "Escape")
    check("Escape closes it and gives the focus back", page.count("#help") == 0 and focus(page)[0] != "BODY", focus(page))
    page.settings("look")
    check("in the settings Tab gets to the ?", tab(page, "e.matches('#set .qm')"))
    strike(page, "Enter")
    opens(page, "Enter on it", topics.claim("settings:look", "visitor"))
    strike(page, "Escape")
    check("Escape brings the settings back, with the focus where it was", sees(page, "#set") and "qm" in page.js("document.activeElement.className"), focus(page))
    page.leave()


def remembers(page):
    page.js("import('/help.js').then((h) => h.openHelp('keys.md'))")
    until(lambda: title(page))
    page.js("document.querySelector('#help .topics').scrollTop = 300")
    shut(page)
    page.press("#more summary")
    page.press("#helpb")
    check("Help opens where it was left", title(page) == "Keys and gestures" and scroll(page) == 300, (title(page), scroll(page)))
    heads = set(page.js("[...document.querySelectorAll('#help th:first-child')].map((h) => h.textContent)"))
    wanted = {"Touch"} if page.js("matchMedia('(pointer:coarse)').matches") else {"Mouse", "Keys"}
    check(f"of the gestures only what fits this device is shown: {' and '.join(sorted(wanted))}", heads & {"Mouse", "Touch", "Keys"} == wanted, heads)
    page.press("#help .back")
    shut(page)


def markers(page):
    """Markers gave way to Help, and somebody changes one from its card on the map."""
    server.station.mark([{"name": "Hill", "kind": "repeater", "lat": 42.5, "lon": -71.0}])
    page.js("import('/views.js').then((v) => v.choose('world'))")
    page.js("import('/marker-window.js').then((m) => m.openMarkers())")
    until(lambda: page.count("#places .mk") == 1)
    page.press("#places .qm")
    opens(page, "from Markers", topics.claim("places", "owner"))
    page.rest(lambda: page.js("document.getElementById('world').getBoundingClientRect().y"))
    # Between the bar of the map and Help, which has the lower half.
    page.js("""import('/map-view.js').then((m) => { const b = document.getElementById('world').getBoundingClientRect(); m.zoomTo(20000);
        document.getElementById('world').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp' })); m.hold({ lon: -71, lat: 42.5 }, 80 - b.x, 330 - b.y); })""")
    time.sleep(0.3)  # the marker can be touched once it is drawn
    page.click(80, 330)
    change = "[...document.querySelectorAll('#about > button')].find((b) => b.textContent === 'Change' && b.checkVisibility())"
    until(lambda: page.js(f"!!{change}"))
    check("a marker on the map can still be touched above Help", page.js(f"!!{change}") and page.count("#help") == 1, page.text("#about"))
    page.js(f"{change}?.click()")
    until(lambda: sees(page, "#places form"))
    check("Change on its card ends Help and shows the form with it", sees(page, "#places form") and page.js("document.querySelector('#places form input').value") == "Hill" and page.count("#help") == 0, (page.count("#places"), page.count("#help")))
    page.js("document.querySelector('#places .cl')?.click()")
    page.js("import('/views.js').then((v) => v.choose('fall'))")


def show_contents(page):
    page.js("import('/help.js').then((h) => h.openHelp())")
    until(lambda: page.count("#help .topics h3"))
    page.js("document.querySelector('#help .back')?.click()")


# ---------- a computer ----------
page = opened(1280, 800, False)
everything(page)
door(page, False)
windows(page, False)
views(page, False)
typing(page)
whole(page, False)
search(page)
keyboard(page)
remembers(page)
settings(page, "visitor", False)

show_contents(page)
for name, features in (("the owner switches Chat off: its topic goes at once", [f for f in FEATURES if f != "chat"]), ("and comes back with it", FEATURES)):
    session(server).text("features", features=features)
    follows(page, name, "visitor", features)
page.js("document.querySelector('#help .topics').scrollTop = 100")
sign_in(page, "Hana", "seven quiet geese")
follows(page, "a helper signs in while Help is open: the contents follow", "helper")
check("as far down as before", scroll(page) == 100, scroll(page))
shut(page)
settings(page, "helper", False)
page.js("import('/help.js').then((h) => h.openHelp('helpers.md'))")
until(lambda: title(page) == "What helpers can do")
check("a helper reads what helpers can do", title(page) == "What helpers can do")
sign_out(page)
follows(page, "signed out, that topic gives way to the contents", "visitor")
sign_in(page, "", "letmein")
follows(page, "the owner signs in while Help is open: the contents follow", "owner")
shut(page)
settings(page, "owner", False)
links(page)
show_contents(page)
page.settings()
page.nav("See it as a visitor")
follows(page, "the owner looks as a visitor: so do the contents, also without what is only theirs", "visitor", [f for f in FEATURES if f != "elsewhere"])
page.settings()  # the front door took their place
page.nav("Back to the owner view")
follows(page, "and back", "owner")
page.leave()
page.js("import('/help.js').then((h) => h.openHelp('kept.md'))")
until(lambda: title(page) == "What is kept, and copies")
check("the owner reads a topic of theirs", title(page) == "What is kept, and copies")
sign_out(page)
follows(page, "the owner signs out: it gives way to the contents", "visitor")
page.shot("help-contents")
page.clean("a computer")


# ---------- a phone ----------
page = opened(390, 844, True)
door(page, True)
windows(page, True)

page.press("#chatb")
page.press("#chat .qm")
opens(page, "from Chat", "Chat")
page.press("#savedb")
until(lambda: page.count("#bench #marks"))
check("Bookmarks opened from Help that came from Chat: Help ends", page.count("#bench #marks") == 1 and page.count("#help") == 0 and page.count("#chat") == 0, [page.count(s) for s in ("#bench #marks", "#help", "#chat")])
page.press("#marks .cl")
until(lambda: not page.count("#marks"))
time.sleep(0.2)  # for what must not come
check("and Chat doesn't come back after it", page.count(".side") == 0, page.count(".side"))

page.js("import('/help.js').then((h) => h.openHelp('windows.md'))")
look = "[...document.querySelectorAll('#help .to')].find((e) => e.textContent === 'Look')"
until(lambda: page.js(f"!!{look}"))
page.js(f"{look}?.click()")
check("a link in Help leads to the settings", bool(until(lambda: page.text("#set h3") == "Look")), page.text("#set h3"))
steps = []
for _ in range(3):
    page.js("history.back()")
    time.sleep(0.2)
    steps.append(["the list" if sees(page, "#set nav") else "the settings" if sees(page, "#set") else "Help" if sees(page, "#help") else "the band", page.js("location.pathname")])
check("the way back leads out of them, to Help and to the band", steps == [["the list", "/"], ["Help", "/"], ["the band", "/"]], steps)

views(page, True)
typing(page)
whole(page, True)
search(page)
remembers(page)
settings(page, "visitor", True)
sign_in(page, "Hana", "seven quiet geese")
until(lambda: page.js(WHO) == "helper")
settings(page, "helper", True)
show_contents(page)
follows(page, "a helper's contents on a phone", "helper")
shut(page)
sign_out(page)
sign_in(page, "", "letmein")
until(lambda: page.js(WHO) == "owner")
settings(page, "owner", True)
show_contents(page)
follows(page, "the owner's contents on a phone", "owner")
shut(page)
markers(page)
page.js("import('/help.js').then((h) => h.openHelp('kept.md'))")
until(lambda: title(page) == "What is kept, and copies")
page.shot("help-phone")
check("a topic is no wider than the phone", page.js("((e) => e.scrollWidth <= e.clientWidth)(document.querySelector('#help .topics'))"))
server.station.forgets = True
session(server).end("You are no longer signed in.")
follows(page, "the station ends the session: the owner's topic gives way", "visitor")
page.js("fetch('/api/sign-out', { method: 'POST' }).then((r) => r.status)")
shut(page, back=True)
page.clean("a phone")
page.js("history.back()")
check("with everything closed the way back leaves the page", bool(until(lambda: page.js("location.pathname") == "/icon.svg")), page.js("location.pathname"))


# ---------- what can't be loaded, and a station newer than the page ----------
fresh("visitor", features=[])
page = opened(1280, 800, False)
page.press("#hello .go")
again = lambda: page.press("#help .again")


def fails(name, reason):
    until(lambda: reason in shown(page))
    check(f"{name}: Help says so", shown(page) == f"Help could not be loaded: {reason}.Try again", shown(page))


server.station.lost = {"/help-text.js"}
page.press("#more summary")
page.press("#helpb")
fails("a module is missing", "HTTP 404")
server.station.lost = {"/help.json"}
again()
until(lambda: "help.json" in came(page))
fails("the topics are missing", "HTTP 404")

# The page would load itself again, but does that only once a minute.
page.js("sessionStorage.setItem('cqusdr-reloaded', Date.now()); window.old = true")
server.stop()
again()
fails("the station is away", "no connection to the station")
Current.now = Server(PAGE, themes=options.themes, role="visitor")
server.station.page = "second"
NEW = {
    "README.md": "# Help\n\n## Listening\n\n- [By its text](text.md)\n- [By another word](word.md)\n- [All about zanzibar](title.md)\n- [Not for visitors](owner.md)\n- [Of the future](future.md)\n- [Missing](missing.md)\n- [Chat](chat.md)\n- [World](world.md)\n",
    "text.md": "# By its text\n\nThe first sentence. Click **here** for `zanzibar` at once. The last one.\n",
    "word.md": "# By another word\n\nNothing to see.\n\n<!-- also: zanzibar -->\n<!-- modes: FT8; Zanzibar 9; CW -->\n",
    "title.md": "# All about zanzibar\n\nSee [the text](text.md), [Look](settings:look), [Kept](settings:kept), [a new page](settings:zebra), [the owner's](owner.md), [none](missing.md), [the guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md) or [another site](https://receiver.example/).\n\n<!-- colour: red -->\n<!-- explains: act view:zebra -->\n",
    "owner.md": "# Not for visitors\n\nA zanzibar for the owner.\n\n<!-- for: owner -->\n",
    "future.md": "# Of the future\n\nA zanzibar that this page doesn't know.\n\n<!-- needs: teleport -->\n",
    "chat.md": "# Chat\n\nTalk.\n\n<!-- needs: chat -->\n",
    "world.md": "# World\n\nThe globe.\n\n<!-- needs: world -->\n",
}
server.station.topics = NEW
until(lambda: "has been updated" in page.js("document.body.textContent"), 12)
check("a new version of the station is there, and the page is still the old one", page.js("window.old === true"))
again()
until(lambda: contents(page))
check("Try again brings the new topics, without what this page doesn't know", contents(page) == [["Listening", ["By its text", "By another word", "All about zanzibar"]]], contents(page))
page.press("#help input")
page.call("Input.insertText", text="zanzibar")
until(lambda: found(page))
check("search: titles first, then other words, then the text with its sentence, and nothing of the owner's", found(page) == [["All about zanzibar"], ["By another word"], ["By its text", "Click here for zanzibar at once."]], found(page))
strike(page, "Enter")
opens(page, "Enter opens the first", "All about zanzibar")
ways = lambda: page.js("[...document.querySelectorAll('#help .to, #help a')].map((e) => [e.textContent, e.target ?? '', e.rel ?? ''])")
wanted = [["the text", "", ""], ["Look", "", ""], ["the guide", "_blank", "noopener noreferrer"]]
until(lambda: ways() == wanted)
check("links lead only to what this visitor can open", ways() == wanted, ways())
page.js("[...document.querySelectorAll('#help .to')].find((e) => e.textContent === 'Look').click()")
check("one to the settings opens that page", bool(until(lambda: page.text("#set h3") == "Look")), page.text("#set h3"))
page.leave()
page.js("import('/help.js').then((h) => h.openHelp('word.md'))")
until(lambda: title(page) == "By another word")
modes = page.js("[...document.querySelectorAll('#help .modelist b')].map((b) => b.textContent)")
check("a mode that this page doesn't know is left out", modes == ["FT8", "CW"], modes)
page.clean("a station newer than the page")


# ---------- past the door while it is aside ----------
page = opened(1280, 800, False, '{"theme":"plain"}')
aside = lambda: page.js("document.documentElement.classList.contains('ajar')")
tuned = lambda: page.js("import('/receivers.js').then((m) => m.receivers.map((r) => Math.round(r.f)))")
page.press("#more summary")
page.press("#helpb")
until(lambda: page.count("#help .ways"))
page.js("document.activeElement.blur()")
was = aside() and not sees(page, "#hello")
strike(page, "Escape")
until(lambda: sees(page, "#hello .go"))
check("Escape with the door aside closes Help and brings the door back, with nothing opened", was and sees(page, "#hello .go") and not aside() and page.count("#help") == 0 and tuned() == [], (was, aside(), page.count("#help"), tuned()))
page.press("#more summary")
page.press("#helpb")
until(lambda: page.count("#help .ways"))
page.click(page.x_of(3820) - 5, 300)
until(tuned)
check("a click on the band goes in: the receiver opens beside Help, with sound", len(tuned()) == 1 and abs(tuned()[0] - 3820) < 5 and page.count("#help") == 1 and bool(until(lambda: page.js("import('/audio.js').then((a) => a.isOn())"))), (tuned(), page.count("#help")))
shut(page)
time.sleep(0.2)  # for what must not come
check("and the door stays away when Help is closed", page.js("document.getElementById('hello').hidden") and not aside() and len(tuned()) == 1, (aside(), tuned()))
page.clean("past the door")


# ---------- quickly, on a phone ----------
fresh("visitor", features=FEATURES)
page = opened(390, 844, True)
page.press("#hello .go")
for name, place, go in (("the settings", "#set .qm", lambda: page.settings("look")), ("the whole screen", "#whole .ab", lambda: page.js("import('/receivers.js').then((m) => { const [r] = m.receivers; r.more || r.acts.more(); r.acts.whole(); document.querySelector('#whole .grip').click(); })"))):
    page.go()
    until(lambda: page.count(".pan:not(.side)"))
    page.js("document.querySelector('#hello .go')?.click()")
    go()
    until(lambda: sees(page, place))
    check("nothing of Help is there yet", came(page) == [], came(page))
    page.press(place)
    until(lambda: title(page))
    check(f"the first topic from {name} has the focus on its title, though it had to come first", bool(title(page)) and focus(page)[0] == "H3", (title(page), focus(page)))
    page.press("#help .cl")
    until(lambda: sees(page, place))
until(lambda: page.js("!!document.fullscreenElement"))
quick = page.js("""import('/receivers.js').then(async (m) => { const full = !!document.fullscreenElement; m.receivers[0].acts.about(); document.querySelector('#help .cl').click();
    await new Promise((done) => setTimeout(done, 700)); return [full, !document.getElementById('whole').hidden]; })""")
check("Help closed before the browser has left its full screen: the receiver stays on the whole screen", quick == [True, True], quick)
page.clean("quickly")
finish()
