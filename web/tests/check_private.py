"""What only the owner may read is gone from the page once they sign out, though it doesn't load again."""
import json, time
from browser import Page, check, finish, fresh, server, session, until

plain = '{"theme":"plain"}'


def private(kind, payload):
    s = session(server)
    s.text("decoded", id=None, item={"decoder": kind, "at": server.station.at(s.now()), "freq_hz": 3.7e6, "snr_db": None, "topic": "private_speech", "payload": payload})


def message(words):
    private("aprs", {"type": "message", "text": words, "from": None, "to": None, "position": None})


page_has = lambda page, words: page.js(f"document.body.textContent.includes({json.dumps(words)})")
sign_in = lambda page: page.js("""fetch('/api/sign-in', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{"key": "letmein"}' })
    .then(() => import('/connection.js')).then((c) => c.reconnect())""")
role = lambda: page.js("import('/state.js').then((s) => s.station.role)")
fresh("visitor", features=["search"])
page = Page(store=plain)
until(lambda: page.count("#actb"))
sign_in(page)
check("the owner signs in", bool(until(lambda: role() == "owner", 15)))
searched = lambda: page.js("import('/search.js').then((s) => s.openSearch()).then(() => document.querySelector('#mem .ask input').value)")
searched()
page.js("document.querySelector('#mem .ask input').value = 'a name'; 0")
check("what the owner searches for stays while they are here", searched() == "a name", searched())
page.press("#actb")
message("only for the owner")
check("the owner reads a private message", bool(until(lambda: page_has(page, "only for the owner"))))
page.js("""import('/words.js').then((w) => { window.drawn = [];
    const fill = CanvasRenderingContext2D.prototype.fillText;
    CanvasRenderingContext2D.prototype.fillText = function (words, ...rest) { drawn.push(words); return fill.call(this, words, ...rest); }; })""")
message("falling for the owner")
check("and sees it fall down the waterfall", bool(until(lambda: page.js("drawn.includes('falling for the owner')"))))
page.js("import('/sign-in.js').then((s) => s.signOut())")
check("signing out makes a visitor of them", bool(until(lambda: role() == "visitor", 15)))
check("what they had read is no longer in the list", bool(until(lambda: not page_has(page, "for the owner"), 4)), page.text("#act"))
page.js("drawn.length = 0; import('/view.js').then((v) => v.redraw())")
until(lambda: page.js("drawn.length > 0"), 3)
check("nor on the waterfall", not page.js("drawn.includes('falling for the owner')"))
check("nor is what they had searched for", searched() == "", searched())
page.js("import('/activity.js').then((a) => a.openActivity())")
message("for everybody here")
check("what comes now is shown as usual", bool(until(lambda: page_has(page, "for everybody here"))))
page.js("import('/connection.js').then((c) => c.reconnect())")
until(lambda: len(server.station.sessions) > 3)
check("coming back as the same person keeps it", bool(until(lambda: page_has(page, "for everybody here"))))
page.clean("signing out")

# Words of an open receiver, everywhere they are kept, when the station is not there to answer after signing out.
fresh("visitor", features=["captions"])
page = Page(store='{"theme":"plain","captions":true,"captionLines":true,"layouts":{"80m":[{"mode":"LSB","f":3900},{"mode":"PSK31","f":3580}]}}')
until(lambda: page.count("#actb"))
sign_in(page)
until(lambda: role() == "owner" and len(session(server).receivers) == 2, 15)
HELD = """Promise.all([import('/said.js'), import('/receivers.js')]).then(([s, r]) => {
    const said = s.saidNear(3900, 1).flatMap((o) => o.words.map((w) => w.text)).join(' '), read = r.receivers.map((q) => q.el.querySelector('.tx').textContent).join(' ');
    return { said: said.includes('secret'), read: read.includes('hidden'), strip: document.querySelector('#capt').textContent.includes('secret') }; })"""


def speak(kind, hz, payload):
    s = session(server)
    for id in list(s.receivers):
        s.text("decoded", id=id, item={"decoder": kind, "at": server.station.at(s.now()), "freq_hz": hz, "snr_db": None, "topic": "private_speech", "payload": payload})


def told():
    speak("captions", 3.9e6, {"type": "words", "words": [{"at": server.station.at(session(server).now()), "text": "secret", "sure": 0.9}]})
    speak("psk31", 3.58e6, {"type": "stream", "text": "hidden "})
    time.sleep(0.4)
    return all(page.js(HELD).values())


check("private words stand in the captions, in Conversations and in a window", bool(until(told, 12)), page.js(HELD))
page.js("""window.WebSocket = class { static OPEN = 1; constructor() { setTimeout(() => this.onclose?.({ code: 1006, reason: '' }), 50); } send() {} close() {} }; 0""")
page.settings()
page.nav("Sign out")
check("signing out takes them all, though the station doesn't answer any more", bool(until(lambda: not any(page.js(HELD).values()), 6)), page.js(HELD))
check("while the page still waits for it", role() == "owner", role())
page.clean("no answer")

# Recordings in the gallery, in its window and while Help has taken its place, with one that plays and the list scrolled,
# when it would not look for something new by itself.
RECORDINGS = "[...document.querySelectorAll('#gallery figcaption')].filter((e) => e.textContent.includes('LSB  1:05')).length"
for held in (False, True):
    where = "while Help has its place" if held else "in its window"
    fresh("visitor", features=["gallery"])
    page = Page(store=plain, width=390 if held else 1440, height=844 if held else 900)
    until(lambda: page.count("#actb"))
    sign_in(page)
    until(lambda: role() == "owner", 15)
    server.station.role = "owner"  # the gallery asks for that and not for the session
    page.js("import('/gallery.js').then((g) => g.openGallery())")
    until(lambda: page.js(RECORDINGS))
    page.js("[...document.querySelectorAll('#gallery button')].find((b) => b.textContent === 'Listen').click()")
    check(f"the owner plays a recording in the gallery, {where}", bool(until(lambda: page.js("(window.playing = document.querySelector('#gallery audio'))?.currentTime > .2"))))
    page.js("(e => { e.style.maxHeight = '150px'; e.scrollTop = 60; })(document.querySelector('#gallery .shots'))")
    if held:
        page.js("document.querySelector('#gallery .qm').click()")
        until(lambda: page.count("#help h3"))
        check("which goes on there", page.count("#bench #gallery") == 0 and page.js("!playing.paused"))
    server.station.role = "visitor"
    page.js("import('/sign-in.js').then((s) => s.signOut())")
    check(f"signing out ends it and takes the recordings away, {where}", bool(until(lambda: role() == "visitor" and page.js("playing.paused") and page.js(RECORDINGS) == 0, 15)), (page.js("playing.paused"), page.js(RECORDINGS)))
    if held:
        page.press("#help .cl")
    pictures = lambda: page.count("#bench #gallery img") > 0 and page.js(RECORDINGS) == 0 and "GB used" not in page.js("[...document.querySelectorAll('#gallery .full')].filter((e) => e.checkVisibility()).map((e) => e.textContent).join()")
    check(f"the pictures for everybody are there, {where}", bool(until(pictures)), page.text("#gallery"))
    page.clean(f"the gallery, {where}")

# The settings with who listens now, while Help has their place, when the station ends the session: an owner's and a helper's.
PLACE = {"owner": "198.51.100.7", "helper": "198.51.x.x"}
sign_in_as = lambda page, body: page.js(f"""fetch('/api/sign-in', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: {json.dumps(json.dumps(body))} }})
    .then(() => import('/connection.js')).then((c) => c.reconnect())""")
person = lambda: page.js("import('/state.js').then((s) => s.isOwner() ? 'owner' : s.isHelper() ? 'helper' : 'visitor')")
KNOWN = "Promise.all([import('/listeners.js'), import('/people.js'), import('/station-store.js')]).then(([l, p, s]) => [l.visitors(), p.peopleNow(), p.doorNow(), s.stationReply(), s.optionsReply()].filter((e) => e != null).length)"
for who, body in (("owner", {"key": "letmein"}), ("helper", {"name": "Hana", "key": "seven quiet geese"})):
    for wide, high in ((1440, 900), (390, 844)):
        where = f"{who}, {wide} wide"
        fresh("visitor", features=["search"])
        server.station.guests = {"here": [{"id": 2, "address": PLACE[who], "since_ms": 1e12, "owner": False, "name": None}], "blocked": []}
        page = Page(store=plain, width=wide, height=high)
        until(lambda: page.count("#actb"))
        sign_in_as(page, body)
        until(lambda: person() == who, 15)
        page.settings("now" if who == "owner" else "listeners")
        page.js("document.querySelector('#hello .go')?.click()")
        check(f"{where}: they see who listens", bool(until(lambda: PLACE[who] in (page.text("#set main") or ""))), page.text("#set"))
        page.js("document.querySelector('#set .qm').click()")
        until(lambda: page.count("#help h3"))
        check(f"{where}: Help has the place of the settings, which are kept for them", page.js("document.getElementById('set').hidden") and page_has(page, PLACE[who]))
        server.station.forgets = True
        session(server).end("You are no longer signed in.")
        check(f"{where}: with the session it leaves the hidden page, too", bool(until(lambda: person() == "visitor" and not page_has(page, PLACE[who]), 15)), page.text("#set"))
        check(f"{where}: and nothing of the station is remembered", page.js(KNOWN) == 0, page.js(KNOWN))
        page.press("#help .cl")
        check(f"{where}: what comes back is a visitor's", bool(until(lambda: page.js("!document.getElementById('set').hidden && !!document.querySelector('#set nav button')"))) and not page_has(page, PLACE[who]) and page.js("![...document.querySelectorAll('#set nav button')].some((b) => ['Listeners', 'Overview', 'Sign out'].includes(b.dataset.name))"), page.text("#set"))
        page.clean(where)
        page.js("fetch('/api/sign-out', { method: 'POST' }).then((r) => r.status)")  # or the cookie would sign the next one in

# What a helper may do: told after signing in, and gone from the page as soon as the owner takes it away.
def set_right(page, right, may):
    change = json.dumps({"do": "set_right", "id": 1, "right": right, "may": may})
    return page.js(f"fetch('/api/people', {{ method: 'POST', body: {json.dumps(change)} }}).then((r) => r.status)")


for wide, high in ((1440, 900), (390, 844)):
    where = f"a helper's rights, {wide} wide"
    fresh("visitor", features=["chat"])
    server.station.guests = {"here": [{"id": 2, "address": PLACE["helper"], "since_ms": 1e12, "owner": False, "name": None}], "blocked": []}
    server.station.lines = [{"id": 1, "name": "Ann", "text": "hello", "at_ms": int(time.time() * 1000) - 60_000, "owner": False}]
    page = Page(store=plain, width=wide, height=high)
    until(lambda: page.count("#actb"))
    page.js("""import('/sign-in.js').then((s) => { s.openSignIn();
        const [name, key] = document.querySelectorAll('#own input');
        [name.value, key.value] = ['Hana', 'seven quiet geese'];
        document.querySelector('#own form').requestSubmit(); })""")
    ALL = "Signed in as a helper. You may: change the band without a vote; remove chat messages; edit the bookmarks for everyone; see who listens, and end or block connections."
    check(f"{where}: one line says what they may do", bool(until(lambda: page.said() == ALL, 15)), page.said())
    page.shot(f"helper-signed-in-{wide}")
    check(f"{where}: and fits on the page", page.js("(({ left, right, top, bottom }) => left >= 0 && right <= innerWidth && top >= 0 && bottom <= innerHeight)(document.getElementById('toast').getBoundingClientRect())"))
    page.press("#toast button")
    check(f"{where}: it leads to the topic", bool(until(lambda: page.text("#help .topics h3[tabindex]") == "What helpers can do")), page.text("#help"))
    page.press("#help .cl")

    page.js("import('/chat.js').then((c) => c.toggleChat())")
    removes = lambda: page.js("[...document.querySelectorAll('#chat .said button')].filter((b) => b.textContent === 'Remove').length")
    check(f"{where}: they can remove a message", bool(until(lambda: removes() == 1)), page.text("#chat"))
    set_right(page, "chat", False)
    check(f"{where}: without the right the button is gone at once", bool(until(lambda: removes() == 0)), page.text("#chat"))
    check(f"{where}: and they are told", page.said().startswith("Your owner changed what you may do. You may: change the band without a vote; edit"), page.said())
    set_right(page, "chat", True)
    check(f"{where}: it comes back with the right", bool(until(lambda: removes() == 1)), page.text("#chat"))
    page.press("#chat .cl")

    page.js("import('/bookmarks.js').then((b) => b.toggleBookmarks())")
    until(lambda: page.count("#marks .mk"))
    check(f"{where}: they can change everyone's bookmarks", page.count("#marks .rm") > 0 and page.count("#marks .foot button") == 2, page.text("#marks"))
    set_right(page, "bookmarks", False)
    check(f"{where}: without the right they only read them", bool(until(lambda: page.count("#marks .rm") == 0 and page.count("#marks .foot button") == 0)) and page.count("#marks .mk") > 0, page.text("#marks"))
    page.press("#marks .cl")

    page.settings("listeners")
    check(f"{where}: they see who listens", bool(until(lambda: PLACE["helper"] in (page.text("#set main") or ""))), page.text("#set"))
    set_right(page, "listeners", False)
    check(f"{where}: without the right that page closes", bool(until(lambda: not page_has(page, PLACE["helper"]))) and page.js("![...document.querySelectorAll('#set nav button')].some((b) => b.dataset.name === 'Listeners')"), page.text("#set"))
    asked = server.station.asked_guests
    time.sleep(5.5)
    check(f"{where}: and the station isn't asked for it again", server.station.asked_guests == asked, (asked, server.station.asked_guests))
    for right in ("band", "chat"):
        set_right(page, right, False)
    check(f"{where}: with none left they are told so", bool(until(lambda: "no rights beyond those of visitors" in page.said())), page.said())
    check(f"{where}: and are still signed in", person() == "helper" and page.js("[...document.querySelectorAll('#set nav button')].some((b) => b.dataset.name === 'Sign out')"))
    page.clean(where)
    page.js("fetch('/api/sign-out', { method: 'POST' }).then((r) => r.status)")

# Search is emptied then, and says again what it is for when Help gives it back.
fresh("visitor", features=["search"])
page = Page(store=plain, width=390, height=844)
until(lambda: page.count("#actb"))
sign_in(page)
until(lambda: role() == "owner", 15)
searched()
page.js("document.querySelector('#hello .go')?.click(); document.querySelector('#mem .qm').click()")
until(lambda: page.count("#help h3"))
page.js("import('/sign-in.js').then((s) => s.signOut())")
until(lambda: role() == "visitor", 15)
page.press("#help .cl")
check("Search isn't blank after that", bool(until(lambda: "Type a word or a call sign" in (page.text("#bench #mem .hits") or ""))), page.text("#mem"))
page.clean("search behind Help")
finish()
