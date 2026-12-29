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
    const said = s.saidNear('voice', 3900, 1).flatMap((o) => o.words.map((w) => w.text)).join(' '), read = r.receivers.map((q) => q.el.querySelector('.tx').textContent).join(' ');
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
finish()
