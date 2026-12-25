"""What all parts of the browser check share: the page, the station and the counting."""
import argparse, json, math, os, pathlib, struct, sys, time, urllib.request

HERE = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent.parent / "tools")]
from cdp import Tab
from standin import Server, adpcm

options = argparse.ArgumentParser()
options.add_argument("--port", type=int, default=9334)
options.add_argument("--themes")
options.add_argument("--shots")
options = options.parse_args()
# Each part has a station of its own.
PAGE = next((port for part, port in (("more", 8792), ("sound", 8793), ("line", 8794), ("pocket", 8795), ("morning", 8796), ("glide", 8797)) if part in sys.argv[0]), 8791)
failures = []


def check(name, good, detail=""):
    print(f"{'ok  ' if good else 'FAIL'} {name}{'' if good else f'  ({detail})'}", flush=True)
    if not good:
        failures.append(name)


# On a shared machine without a graphics card, how long something takes says nothing about the page.
SLOW = bool(os.environ.get("CQ_SLOW"))


def timed(name, good, detail=""):
    """A check of speed, which only counts on a machine of one's own."""
    if good or not SLOW:
        return check(name, good, detail)
    print(f"slow {name}  ({detail})", flush=True)


def until(test, seconds=6):
    seconds *= 3 if SLOW else 1
    end = time.time() + seconds
    while time.time() < end:
        value = test()
        if value:
            return value
        time.sleep(0.05)
    return None


class Page(Tab):
    def __init__(self, path="", width=1440, height=900, store="{}", before=""):
        super().__init__(f"http://127.0.0.1:{PAGE}/icon.svg", width, height, options.port)
        until(lambda: self.js("location.pathname") == "/icon.svg")
        if store is not None:  # another tab beside those that are open
            self.js(f"localStorage.clear(); localStorage.setItem('cqusdr', {store!r}); localStorage.setItem('cqusdr-demo', {store!r})")
        # Blocked scripts and styles are errors too, though the page itself never hears of them.
        self.call("Page.addScriptToEvaluateOnNewDocument", source="""
            window.trouble = [];
            document.addEventListener('securitypolicyviolation', (e) => trouble.push(`${e.violatedDirective} ${e.blockedURI} ${e.sourceFile}:${e.lineNumber}`));
            addEventListener('unhandledrejection', (e) => trouble.push(String(e.reason)));
        """ + before)
        self.go(path)

    def go(self, path=""):
        self.call("Page.navigate", url=f"http://127.0.0.1:{PAGE}/{path}")
        until(lambda: self.js("document.querySelectorAll('#bands button').length") or 0)

    def count(self, selector):
        return self.js(f"document.querySelectorAll({selector!r}).length")

    def widen(self):
        """Open every receiver up. They start as small bars."""
        self.js("import('/receivers.js').then((m) => { for (const r of m.receivers) r.shade = false; m.redrawWindows(); })")

    def text(self, selector):
        return self.js(f"document.querySelector({selector!r})?.textContent")

    def middle(self, selector):
        return self.js(f"(() => {{ const b = document.querySelector({selector!r}).getBoundingClientRect(); return [b.x + b.width / 2, b.y + b.height / 2] }})()")

    def press(self, selector):
        # What lies in a menu is reached by opening it first, as people do.
        if self.js(f"(() => {{ const e = document.querySelector({selector!r}), menu = e?.closest('details:not([open])'); if (!menu || e.closest('summary') === menu.firstElementChild) return false; menu.open = true; return true }})()"):
            time.sleep(0.05)
        self.js(f"document.querySelector({selector!r}).scrollIntoView({{ block: 'nearest' }})")
        # What still moves would be missed.
        at = self.middle(selector)
        for patience in range(20):
            time.sleep(0.04)
            before, at = at, self.middle(selector)
            if before == at:
                break
        self.click(*at)

    def key(self, key, up=True):
        code = {"p": 80, "/": 191}.get(key, 0)
        self.call("Input.dispatchKeyEvent", type="keyDown", key=key, windowsVirtualKeyCode=code)
        if up:
            self.call("Input.dispatchKeyEvent", type="keyUp", key=key, windowsVirtualKeyCode=code)

    def settle_on(self, name):
        """In the settings, once they are open: go to the page of a band, a radio or anything else in the list."""
        there = f"[...document.querySelectorAll('#set nav>button')].find((b) => b.firstChild.textContent === {name!r})"
        until(lambda: self.js(f"!!{there}"))
        self.js(f"{there}.click()")
        return until(lambda: self.text("#set h3") == name)

    def x_of(self, khz):
        return self.js(f"import('/view.js').then((v) => v.at({khz}) / 100 * v.width())")

    def shot(self, name):
        if options.shots:
            self.screenshot(str(pathlib.Path(options.shots) / f"{name}.png"))

    def clean(self, name):
        check(f"{name}: no script or policy errors", not self.errors and not self.js("trouble.length"), f"{self.errors} {self.js('trouble')}")


# Pages opened with this draw the globe on Chrome's stand-in for a graphics card, which they would otherwise refuse.
CARD = """(() => { const real = HTMLCanvasElement.prototype.getContext; HTMLCanvasElement.prototype.getContext = function (kind, more) { return real.call(this, kind, kind === 'webgl2' ? { ...more, failIfMajorPerformanceCaveat: false } : more); }; })();"""

# The waterfall's canvas is larger than the screen. After this, shown() tells which and from where.
SHOWN = "import('/waterfall.js').then((w) => { window.shown = w.shown; })"


def tone_frames(count):
    index, frames = 0, []
    for k in range(count):
        data, index = adpcm([int(9000 * math.sin(2 * math.pi * 440 * (k * 480 + i) / 12000)) for i in range(480)], index)
        frames.append((struct.pack("<BBHIIQ", 2, 1, 480, 1, 1, k * 20000) + data).hex())
    return frames


def session(server):
    return server.station.sessions[-1]


def sent(server, kind):
    return [m for m in session(server).log if kind(m)]


def close_tabs():
    """Old tabs would come back to the new station by themselves and confuse the counts."""
    base = f"http://127.0.0.1:{options.port}/json"
    for tab in json.load(urllib.request.urlopen(f"{base}/list", timeout=10)):
        if f":{PAGE}/" in tab["url"]:
            urllib.request.urlopen(f"{base}/close/{tab['id']}", timeout=10).read()


class Current:
    """The station that is running now."""
    now = None

    def __getattr__(self, name):
        return getattr(Current.now, name)


server = Current()


def fresh(role, **more):
    """A new station with nobody connected."""
    close_tabs()
    if Current.now:
        server.stop()
        time.sleep(0.3)
    for patience in range(20):  # the old one may need a moment to let go of its port
        try:
            Current.now = Server(PAGE, themes=options.themes, role=role, **more)
            return
        except OSError:
            time.sleep(0.25)
    sys.exit(f"port {PAGE} is taken")


def finish():
    close_tabs()
    server.stop()
    print(f"\n{len(failures)} failed" if failures else "\nall passed")
    sys.exit(bool(failures))
