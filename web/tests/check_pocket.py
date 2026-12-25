"""A radio that is left on: what is asked for while nobody looks, and the controls on a phone's lock screen."""
from browser import *

# What a phone would do with the page is written down here, and the controls can be used.
PHONE = """
    window.out = { straight: 0, elements: [], controls: {} };
    const connect = AudioNode.prototype.connect;
    AudioNode.prototype.connect = function (to, ...more) { if (to instanceof AudioDestinationNode) out.straight++; return connect.call(this, to, ...more); };
    const Element = window.Audio;
    window.Audio = function () { const e = new Element(); out.elements.push(e); return e; };
    const Context = window.AudioContext;
    window.AudioContext = function () { return out.context = new Context(); };
    const set = MediaSession.prototype.setActionHandler;
    MediaSession.prototype.setActionHandler = function (name, does) { out.controls[name] = does; return set.call(this, name, does); };
    window.look = (away) => { Object.defineProperty(document, 'hidden', { configurable: true, get: () => away }); document.dispatchEvent(new Event('visibilitychange')); };
"""
LAYOUT = '{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3860,"x":40,"y":240}]}}'
views = lambda: sent(server, lambda m: "columns" in m)
sound = lambda page: (page.text("#sound"), page.js("navigator.mediaSession.playbackState"), page.js("import('/audio.js').then((a) => a.isOn())"))
ON, OFF = ("Listening", "playing", True), ("Listen", "paused", False)
title = lambda page: page.js("navigator.mediaSession.metadata?.title")
use = lambda page, control: page.js(f"void out.controls.{control}()")


def opened(touch):
    page = Page(store=LAYOUT, **({"width": 390, "height": 844} if touch else {}))
    if touch:
        page.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=1, mobile=True)
        page.call("Emulation.setTouchEmulationEnabled", enabled=True)
    page.call("Page.addScriptToEvaluateOnNewDocument", source=PHONE)
    page.go()
    until(lambda: page.count(".pan") == 1 and len(views()))
    time.sleep(0.5)
    return page


# ---------- nobody looks ----------
fresh("owner")
page = opened(touch=False)
page.press("#sound")
until(lambda: sound(page) == ON)
check("each pixel gets one column of the band", views()[-1]["columns"] == page.js("import('/view.js').then((v) => v.width())"), views()[-1])
# Edges that aren't round numbers, as they are after zooming.
found = page.js("""import('/history.js').then((h) => {
    const levels = new Uint8Array(1440).fill(60), out = new Float32Array(1440), lo = 3550.1, wide = 399.7;
    for (let x = 7; x < 1440; x += 40) levels[x] = 160;
    h.addRow(1000, lo, lo + wide, levels, 300);
    h.sampleRow(h.slotOf(1000), lo, wide, out);
    return [...out].filter((v, x) => Math.round(v) !== levels[x]).length;
})""")
check("and shows exactly that one, however the edges are rounded", found == 0, found)
page.js("import('/view.js').then((v) => v.look(3840, 40))")
time.sleep(0.5)
real, asked = views()[-1], len(views())
check("the part of the band on the screen is asked for", real["columns"] > 1000 and real["high_hz"] - real["low_hz"] == 60_000, real)
page.js("look(true)")
time.sleep(4)
page.js("look(false)")
time.sleep(8)
check("a look into another tab changes nothing", len(views()) == asked, views()[asked:])
page.js("look(true)")
check("while nobody looks the whole band is asked for, as coarse as it goes", bool(until(lambda: len(views()) > asked, 13)) and views()[-1] == {**real, "low_hz": 3.55e6, "high_hz": 3.95e6, "columns": 256}, views()[asked:])
heard = page.js("import('/audio.js').then((a) => [...a.reports.keys()].map((id) => a.soundOf(id).written)[0])")
time.sleep(1)
check("the sound goes on", page.js("import('/audio.js').then((a) => [...a.reports.keys()].map((id) => a.soundOf(id).written)[0])") > heard + 6000 and sound(page) == ON, sound(page))
server.station.move("40m", "Somebody")
until(lambda: views()[-1]["low_hz"] > 6e6)
server.station.move("80m", "Somebody")
check("another band changes nothing about that", bool(until(lambda: views()[-1]["high_hz"] == 3.95e6)) and all(v["columns"] == 256 for v in views()[asked:]), views()[asked:])
page.js("import('/view.js').then((v) => v.look(3840, 40))")
time.sleep(0.5)
page.js("look(false)")
check("whoever comes back gets the real picture at once", bool(until(lambda: views()[-1] == real, 1)), views()[-1])
page.clean("hidden")

# ---------- the controls, on a computer and on a phone ----------
for touch in (False, True):
    where = "on a phone" if touch else "on a computer"
    fresh("owner")
    page = opened(touch)
    page.press("#sound")
    check(f"{where}: Listen starts the sound", bool(until(lambda: sound(page) == ON)), sound(page))
    way = page.js("[out.straight, out.elements.length, out.elements.filter((e) => !e.paused && e.srcObject?.active).length]")
    check("  one way out, " + ("through an element that the phone keeps playing" if touch else "without a detour"), way == ([0, 1, 1] if touch else [1, 0, 0]), way)
    check("  its title says what is on", title(page) == "3.860 MHz, voice" and page.js("navigator.mediaSession.metadata.artist") == page.js("import('/state.js').then((s) => s.station.name)"), title(page))
    page.js("import('/receivers.js').then((r) => r.tune(r.selected, 3700.5))")
    check("  and follows the receiver", bool(until(lambda: title(page) == "3.7005 MHz, voice", 3)), title(page))
    use(page, "pause")
    check("  pause is the Listen button", bool(until(lambda: sound(page) == OFF)), sound(page))
    page.js("look(true); look(false)")
    time.sleep(0.5)
    check("  who paused it finds it paused", sound(page) == OFF, sound(page))
    use(page, "play")
    check("  play too", bool(until(lambda: sound(page) == ON)), sound(page))
    use(page, "previoustrack")
    check("  back is Again", bool(until(lambda: sent(server, lambda m: "seconds" in m))) and page.js("document.querySelector('.pan.sel .ag').ariaPressed") == "true", session(server).log[-3:])
    at = page.js("import('/receivers.js').then((r) => r.selected.f)")
    use(page, "nexttrack")
    check("  next is Find a voice, and the title says where", bool(until(lambda: page.js("import('/receivers.js').then((r) => r.selected.f)") != at)) and title(page).startswith(page.js("import('/receivers.js').then((r) => (r.selected.f / 1000).toFixed(3))")), title(page))
    page.js("out.elements[0].pause()" if touch else "out.context.suspend()")
    check("  when something else stops the sound, the button says so", bool(until(lambda: sound(page) == OFF)), sound(page))
    page.js("look(true); look(false)")
    check("  and coming back brings it back", bool(until(lambda: sound(page) == ON)), sound(page))
    page.js("out.context.suspend()")
    until(lambda: sound(page) == OFF)
    page.press("#sound")
    check("  as does one press", bool(until(lambda: sound(page) == ON)), sound(page))
    if touch:
        page.shot("pocket")
    page.clean(where)

# An element that doesn't play must not cost anybody the sound.
fresh("owner")
page = opened(touch=True)
page.js("HTMLMediaElement.prototype.play = () => Promise.reject(new DOMException('no', 'NotAllowedError'))")
page.press("#sound")
check("where the element refuses, the sound goes straight out", bool(until(lambda: sound(page) == ON)) and page.js("[out.straight, out.elements[0].srcObject]") == [1, None], sound(page))
page.clean("refused")
finish()
