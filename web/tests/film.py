"""Films the made-up station behind ?demo being used, and nothing else: what "See how it works" shows.

    tools/page-check.sh --only film --shots web

With PAGE_LANE=1 CQ_FILM=film-pc and PAGE_LANE=2 CQ_FILM=film-phone before that, both are made at the same time.

The page is the real one, with real clicks. Its clock is stepped from picture to picture, so that it moves
smoothly however long a picture takes. Never film a real station: its call signs and words would become public.
"""
import base64
from browser import *

if not options.shots:
    sys.exit("say where the films go: --shots web")
RATE = 20  # pictures a second
MOST = 3_000_000  # bytes of a film, as the Rust test has it
CLOCK = """(() => {
  let now = performance.now(), id = 1e6, frames = new Map();
  const wall = Date.now() - now, timers = new Map(), D = Date;
  performance.now = () => now;
  window.Date = class extends D { constructor(...a) { if (a.length) super(...a); else super(wall + now); } static now() { return wall + now; } };
  const add = (f, ms, again, a) => { timers.set(++id, { f, at: now + Math.max(1, ms || 0), again: again && Math.max(4, ms || 0), a }); return id; };
  window.setTimeout = (f, ms, ...a) => add(f, ms, false, a);
  window.setInterval = (f, ms, ...a) => add(f, ms, true, a);
  window.clearTimeout = window.clearInterval = (i) => { timers.delete(i); };
  window.requestAnimationFrame = (f) => { frames.set(++id, f); return id; };
  window.cancelAnimationFrame = (i) => { frames.delete(i); };
  window.step = (ms) => {
    const end = now + ms;
    for (let n = 0; n < 500; n++) {
      let next = null;
      for (const [i, t] of timers) if (t.at <= end && (!next || t.at < next[1].at)) next = [i, t];
      if (!next) break;
      const [i, t] = next;
      now = Math.max(now, t.at);
      if (t.again) t.at += t.again; else timers.delete(i);
      t.f(...t.a);
    }
    now = end;
    const run = frames;
    frames = new Map();
    for (const f of run.values()) f(now);
    window.framesDrawn++;
  };
})();
addEventListener('DOMContentLoaded', () => {
  const e = document.createElement('div');
  Object.assign(e.style, { position: 'fixed', left: 0, top: 0, width: '26px', height: '26px', margin: '-13px', borderRadius: '50%', background: '#ffffff59', border: '2px solid #fff', boxShadow: '0 1px 8px #000', zIndex: 99999, pointerEvents: 'none' });
  document.documentElement.append(e);
  window.hand = (x, y, on) => { e.style.translate = `${x}px ${y}px`; e.style.scale = on ? .6 : 1; e.style.background = on ? '#f2c14e' : '#ffffff59'; };
});"""
# Draws the pictures one after another, with the words in a strip below them, and records that.
MAKE = """async (s) => {
  const c = document.createElement('canvas'), g = c.getContext('2d'), strip = 52 * s.dense, wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
  c.width = Math.round(s.w * s.dense / 2) * 2; c.height = Math.round((s.h * s.dense + strip) / 2) * 2;
  const paint = async (i) => {
    const p = await createImageBitmap(await (await fetch(`data:image/jpeg;base64,${pictures[i]}`)).blob()), words = s.cues.filter((q) => q[0] <= i).at(-1)[1];
    g.drawImage(p, 0, 0, c.width, c.height - strip); p.close();
    g.fillStyle = '#0a1215'; g.fillRect(0, c.height - strip, c.width, strip);
    g.fillStyle = '#eef2ec'; g.textAlign = 'center';
    let px = (s.dense > 1 ? 16 : 19) * s.dense;
    do g.font = `500 ${px -= .5}px system-ui, sans-serif`; while (g.measureText(words).width > c.width - 20 * s.dense);
    g.fillText(words, c.width / 2, c.height - strip / 2 + px * .35);
  };
  await paint(0);
  const r = new MediaRecorder(c.captureStream(s.rate), { mimeType: 'video/webm;codecs=vp9', videoBitsPerSecond: s.bits }), parts = [], done = new Promise((ok) => { r.onstop = ok; });
  r.ondataavailable = (e) => parts.push(e.data);
  r.start();
  const began = performance.now();
  for (let i = 0; i < pictures.length; i++) { await wait(began + i * 1000 / s.rate - performance.now()); await paint(i); }
  await wait(200); r.stop(); await done;
  const b = new Uint8Array(await new Blob(parts).arrayBuffer());
  let out = '';
  for (let i = 0; i < b.length; i += 30000) out += String.fromCharCode(...b.subarray(i, i + 30000));
  return btoa(out);
}"""


class Camera(Page):
    def __init__(self, phone):
        self.phone, self.pictures, self.cues, self.films, self.held = phone, [], [], False, False
        self.wide, self.high = (390, 780) if phone else (1280, 720)
        super().__init__(width=self.wide, height=self.high, store='{"theme":"plain"}', before=CARD + CLOCK)

    def go(self, path=""):
        if self.phone:
            self.call("Emulation.setDeviceMetricsOverride", width=self.wide, height=self.high, deviceScaleFactor=1.5, mobile=True)
            self.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
        self.call("Page.navigate", url=f"http://127.0.0.1:{PAGE}/?demo")
        clock.sleep(1.5)

    def next(self):
        self.js(f"step({1000 / RATE})")
        if self.films:
            self.pictures.append(self.call("Page.captureScreenshot", format="jpeg", quality=92)["data"])
        else:
            clock.sleep(0.005)

    def wait(self, seconds):
        for _ in range(max(1, round(seconds * RATE))):
            self.next()

    def to(self, x, y, seconds=0.8):
        from_x, from_y = self.at
        steps = round(seconds * RATE)
        for i in range(1, steps + 1):
            part = i / steps
            part *= part * (3 - 2 * part)
            self.point(from_x + (x - from_x) * part, from_y + (y - from_y) * part)
            self.next()

    def point(self, x, y, button="left"):
        self.at = (x, y)
        if self.held or not self.phone:
            self.call("Input.dispatchMouseEvent", type="mouseMoved", x=x, y=y, button=button if self.held else "none", buttons=(2 if button == "right" else 1) if self.held else 0)
        self.js(f"hand({x}, {y}, {str(self.held).lower()})")

    def hold(self, on, button="left"):
        self.held = on
        self.js(f"hand({self.at[0]}, {self.at[1]}, {str(on).lower()})")
        self.call("Input.dispatchMouseEvent", type="mousePressed" if on else "mouseReleased", x=self.at[0], y=self.at[1], button=button, buttons=int(on) * (2 if button == "right" else 1), clickCount=1)

    def tap(self, x, y, seconds=0.8):
        self.to(x, y, seconds)
        self.wait(0.25)
        self.hold(True)
        self.wait(0.12)
        self.hold(False)

    def hit(self, selector, seconds=0.8):
        self.tap(*self.middle(selector), seconds)

    def says(self, words):
        self.cues.append((len(self.pictures), words))


def story(t):
    click, scope = "Tap" if t.phone else "Click", t.js("(() => { const b = document.getElementById('scope').getBoundingClientRect(); return [b.top, b.height] })()")
    t.says(f"{click} a signal to hear it.")
    t.wait(1.2)
    t.tap(t.x_of(14206.5), scope[0] + 260)
    t.wait(3)
    t.says("3D turns the waterfall into a landscape.")
    t.hit("#three", 1)
    t.wait(3.6)
    if not t.phone:
        x, y = t.wide * .42, t.high * .62
        t.to(x, y, .7)
        t.hold(True, "right")
        for i in range(1, 37):  # leans it, and back
            t.point(x, y - 110 * math.sin(i / 36 * math.pi), "right")
            t.next()
        t.hold(False, "right")
    t.wait(1.4)
    t.hit("#three")
    t.wait(1.6)
    t.says(f"{click} another signal. Each gets a receiver of its own.")
    t.tap(t.x_of(14071), scope[0] + (200 if t.phone else 330))
    t.wait(3)
    t.says("Drag the timeline to hear what was on before.")
    if t.phone:  # the first touch only opens it
        t.hit("#tl")
        t.wait(.6)
    x, y, wide = t.js("(() => { const b = document.getElementById('tl').getBoundingClientRect(); return [b.x, b.y + b.height / 2, b.width] })()")
    t.to(x + wide * .97, y)
    t.hold(True)
    t.to(x + wide * .72, y, 1.4)
    t.hold(False)
    t.wait(2.2)
    t.back = t.js("import('/clock.js').then((c) => c.secondsAgo())")
    t.says(f"{click} Live to come back.")
    t.hit("#live")
    t.wait(1.4)
    t.says("The radio is shared. The menu says whom another band moves.")
    t.hit("#bands summary")
    t.wait(3)
    t.hit("#bands button:nth-of-type(2)")
    t.wait(2.6)


fresh("visitor")
for name, phone, bits in (("film-pc", False, 760_000), ("film-phone", True, 760_000)):
    if os.environ.get("CQ_FILM", name) != name:
        continue
    t = Camera(phone)
    time.page = None
    t.at = (t.wide * .5, t.high * .6)
    t.wait(5)
    t.js("if (document.getElementById('cc').getAttribute('aria-pressed') === 'true') document.getElementById('cc').click()")
    t.js("import('/receivers.js').then((m) => m.clearReceivers()); import('/audio.js').then((m) => m.listen(true))")
    t.wait(26)  # until the waterfall reaches the bottom
    t.js("import('/util.js').then((m) => m.hideToast())")
    t.point(*t.at)
    t.films = True
    story(t)
    check(f"{name}: two receivers were opened, it went back in time, and the band changed", t.back > 60 and t.text("#bands summary") == "40 m", [t.back, t.text("#bands summary")])
    check(f"{name}: no script or policy errors", not t.errors and not t.js("trouble.length"), f"{t.errors} {t.js('trouble')}")
    # Another page puts them together, whose clock runs.
    maker = Tab("about:blank", port=options.port)
    maker.sock.settimeout(150)
    maker.js("window.pictures = []")
    for picture in t.pictures:
        maker.js(f"void pictures.push('{picture}')")
    about = json.dumps({"w": t.wide, "h": t.high, "dense": 1.5 if phone else 1, "rate": RATE, "bits": bits, "cues": t.cues})
    film = base64.b64decode(maker.js(f"({MAKE})({about})"))
    check(f"{name}: at most {MOST / 1e6:g} MB", 200_000 < len(film) <= MOST, len(film))
    print(f"     {name}: {len(t.pictures) / RATE:.1f} s, {len(film) / 1e6:.2f} MB", flush=True)
    if not failures:
        (pathlib.Path(options.shots) / f"{name}.webm").write_bytes(film)
    maker.call("Page.navigate", url="about:blank")
finish()
