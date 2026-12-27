"""Uses the real page on the real band in headless Chrome, as a visitor would."""
import subprocess, time, urllib.request
from cdp import Tab

PORT, NAME = 9333, "cq-chrome-accept"
IMAGE = "chromedp/headless-shell"


def until(test, seconds=10):
    end = time.time() + seconds
    while time.time() < end:
        if value := test():
            return value
        time.sleep(0.1)
    return None


class Browser:
    def __enter__(self):
        subprocess.run(
            ["docker", "run", "-d", "--rm", "--init", "--pull", "never", "--name", NAME, "--network", "host", "--entrypoint", "/headless-shell/headless-shell",
             IMAGE, "--no-sandbox", "--remote-debugging-address=127.0.0.1", f"--remote-debugging-port={PORT}", "--remote-allow-origins=*",
             "--autoplay-policy=no-user-gesture-required"], check=True, stdout=subprocess.DEVNULL)

        def up():
            try:
                return urllib.request.urlopen(f"http://127.0.0.1:{PORT}/json/version", timeout=2)
            except OSError:
                return None
        if not until(up):
            raise SystemExit("Chrome does not answer")

    def __exit__(self, *_):
        subprocess.run(["docker", "rm", "-f", NAME], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


# Loudness of a second of one receiver's sound, and how old it is compared with the live radio.
SOUND = """Promise.all([import('/audio.js'), import('/receivers.js'), import('/clock.js')]).then(([a, r, c]) => new Promise((done) => {
  const from = c.playhead();
  setTimeout(() => done(null), 6000);
  a.record(r.selected.rid, from, from + 1000, (s) => done(s && [Math.sqrt(s.reduce((n, x) => n + x * x, 0) / s.length), c.secondsAgo() + a.secondsBehind(r.selected.rid)]));
}))"""
FREQ = "import('/receivers.js').then((m) => m.selected?.f ?? null)"
# Brightness differs between columns only where something was drawn.
DRAWN = """import('/waterfall.js').then(({ shown }) => { const { canvas, x: left, y: top, W, H } = shown(), d = canvas.getContext('2d').getImageData(left, top, W, H).data;
  let rows = 0; for (let y = 0; y < H; y += 10) { const seen = new Set(); for (let x = 0; x < W; x += 3) seen.add(d[(y * W + x) * 4 + 1]); rows += seen.size > 8; }
  return rows / Math.ceil(H / 10); })"""


def check(url, net_hz, shots):
    good, bad = [], []
    net = net_hz / 1000
    with Browser():
        for width, height in ((1440, 900), (400, 850)):
            size = f"{width}x{height}"

            def step(name, passed, seen=""):
                (good if passed else bad).append(f"{size} {name}" + (f" ({seen})" if seen != "" else ""))

            page = Tab(url, width, height, PORT)
            shot = lambda name: page.screenshot(str(shots / f"{size}-{name}.png"))
            place = lambda selector: page.js(f"(() => {{ const b = document.querySelector({selector!r}).getBoundingClientRect(); return [b.x, b.y, b.width, b.height]; }})()")
            middle = lambda selector: (lambda b: (b[0] + b[2] / 2, b[1] + b[3] / 2))(place(selector))

            def x_of(khz):
                left, _, wide, _ = place("#scope")
                return left + wide * page.js(f"import('/view.js').then((m) => m.at({khz}))") / 100

            until(lambda: page.js("document.querySelectorAll('#hello button').length"))
            step("the band fills the waterfall", (until(lambda: (d := page.js(DRAWN)) and d > 0.9 and d) or 0) > 0.9, page.js(DRAWN))
            shot("1-welcome")
            page.click(*middle("#hello .go"))
            step("the front door turns the sound on", until(lambda: page.js("import('/audio.js').then((m) => m.isOn())")))
            step("signals are found", until(lambda: page.js("import('/signals.js').then((m) => m.signals().length)")))

            # The net pauses now and then, and the recording starts over every minute.
            heard = until(lambda: page.js(f"import('/signals.js').then((m) => m.signals().some((s) => Math.abs(s.f - {net}) < .3))"), 90)
            step("the net is on the list of signals", heard)
            top = place("#fall")[1]
            page.js("document.querySelectorAll('.pan .cl').forEach((b) => b.click())")
            page.click(x_of(net - 1), top + 160)  # below the note about what was removed, which has an Undo
            f = until(lambda: page.js(FREQ)) or 0
            step("a click on the net opens it", abs(f - net) < 0.3 and until(lambda: page.js("document.querySelector('.pan select')?.value") == "LSB"), f"{f} kHz")
            sound = page.js(SOUND)
            step("its sound arrives", sound and sound[0] > 0.003, sound)
            time.sleep(1)
            shot("2-net")

            before = page.js(FREQ)
            x, y = middle(".probe .hd")
            page.drag(x, y, x + 60, y)
            time.sleep(0.5)
            after = page.js(FREQ)
            step("dragging the tag tunes", after > before + 5, f"{before:.1f} to {after:.1f} kHz")
            sound = page.js(SOUND)
            step("sound goes on after tuning", bool(sound))
            page.js("import('/view.js').then((m) => m.zoom(.25, .5))")
            time.sleep(1)
            low = page.js("import('/view.js').then((m) => m.view.lo)")
            page.drag(width * 0.5, top + 100, width * 0.3, top + 103)
            moved = page.js("import('/view.js').then((m) => m.view.lo)") - low
            step("dragging the waterfall moves along the band", moved > 5, f"{moved:.1f} kHz")
            if width > 1000:
                box = place(".pan")
                x, y = middle(".pan header .nm")
                page.drag(x, y - 14, x - 200, y - 114)
                now = place(".pan")
                step("dragging a window moves it", now[0] < box[0] - 100, f"{box[0]:.0f} to {now[0]:.0f}")
            time.sleep(1.5)
            shot("3-zoomed")

            page.js("import('/view.js').then((m) => m.showAll())")
            if width < 760:  # there the time is a thin line, which a first touch only opens
                page.click(*middle("#time"))
                time.sleep(0.5)
            left, y, wide, tall = place("#tl")
            span = page.js("import('/clock.js').then((m) => m.span())")
            page.click(left + wide * (1 - 30 / span), y + tall / 2)
            time.sleep(1.5)
            ago = page.js("import('/clock.js').then((m) => m.secondsAgo())")
            sound = page.js(SOUND)
            step("the timeline goes back", abs(ago - 30) < 4 and sound and abs(sound[1] - 30) < 6, f"{ago:.1f} s, sound {sound and round(sound[1], 1)} s old")
            step("the waterfall is full in the past", (until(lambda: (d := page.js(DRAWN)) and d > 0.9 and d) or 0) > 0.9, page.js(DRAWN))
            shot("4-past")
            page.click(*middle("#live"))
            time.sleep(1)
            sound = page.js(SOUND)
            step("and returns to live", page.js("import('/clock.js').then((m) => m.isLive())") and sound and sound[1] < 1, sound and round(sound[1], 2))
            page.click(*middle("#findm summary"))
            page.click(*middle("#kitb"))
            time.sleep(0.5)
            shot("5-modes")
            step("no script errors", not page.errors, "; ".join(page.errors)[:300])
    return good, bad
