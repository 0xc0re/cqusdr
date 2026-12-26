"""Drives the real page in a headless browser against the stand-in station.

Start the browser first; see tools/cdp.py. The halves can run side by side:
    python3 web/tests/check.py [--port 9334] [--themes FOLDER] [--shots FOLDER]
    python3 web/tests/check_more.py   (the same options)
"""
from browser import *

fresh("owner")
plain = '{"theme":"plain"}'

# ---------- drawing ----------
page = Page(store=plain)
until(lambda: page.count(".pan") == 2)
check("the strongest text and voice open on a first visit", page.count(".pan") == 2, page.count(".pan"))
time.sleep(2)
page.js(SHOWN)
bright = page.js("""import('/view.js').then((v) => { const { canvas, x, y } = shown(), c = canvas.getContext('2d');
    const green = (f) => { const d = c.getImageData(x + Math.round(v.at(f) / 100 * v.width()), y + 2, 1, 30).data; return Math.max(...d.filter((_, i) => i % 4 === 1)); };
    return [green(3698.5), green(3818.5), green(3750)]; })""")
check("signals are drawn at their own frequency", max(bright[0], bright[1]) > bright[2] + 60, bright)
check("a name with markup in it stays text", page.count("#bench img, #scope img") == 0 and "<img" in (until(lambda: "<img" in (page.text(".tx") or "") and page.text(".tx"), 8) or ""), page.text(".tx"))
frames = page.js("""new Promise((done) => { let n = 0; const from = performance.now(); (function next() { n++; const t = performance.now() - from; t > 2000 ? done(n / t * 1000) : requestAnimationFrame(next); })(); })""")
paint_time = """Promise.all([import('/waterfall.js'), import('/view.js')]).then(([w, v]) => { const from = performance.now(); for (let i = 0; i < 20; i++) w.drawWaterfall(true); return (performance.now() - from) / 20; })"""
paint = page.js(paint_time)
print(f"     {frames:.0f} frames a second while running, {paint:.1f} ms for a full redraw at 1440 x 900")
timed("a full redraw fits in one frame", paint < 16, paint)
hum = page.js("""import('/waterfall.js').then(({ humOf }) => {
  // For 48 seconds: noise, a steady thin line, Morse, a voice, a broadcaster's carrier, and a wide steady signal.
  const W = 400, rows = Array.from({ length: 48 }, (_, k) => Float32Array.from({ length: W }, (_, x) => 60 + Math.random() * 6
    + (x === 50 ? 25 : 0) + (x === 100 && k % 2 ? 40 : 0) + (x > 150 && x < 170 && k % 5 < 3 ? 30 : 0) + (x === 250 ? 70 : 0) + (x > 300 && x < 330 ? 25 : 0)));
  const { fade } = humOf(rows, W), at = (a, b) => Math.max(...fade.slice(a, b));
  return { line: fade[50], morse: at(95, 106), voice: at(150, 171), station: at(245, 256), wide: at(300, 331), few: Math.max(...humOf(rows.slice(0, 5), W).fade) };
})""")
check("steady thin lines step back, and nothing that people send", hum["line"] > 15 and all(hum[k] == 0 for k in ("morse", "voice", "station", "wide", "few")), hum)
page.shot("desktop")

shade = """(() => { const c = shown(), mean = (y) => { const d = c.canvas.getContext('2d').getImageData(c.x + 1010, c.y + y, 200, 6).data; let t = 0; for (let i = 0; i < d.length; i += 4) t += d[i] + d[i + 1] + d[i + 2]; return t / 1200; }; return [mean(2), mean(120)]; })()"""
time.sleep(5)
page.js("window.flashes = 0; window.last = null; window.watch = setInterval(() => { const m = %s[1]; if (last != null && Math.abs(m - last) > 6) flashes++; last = m; }, 40)" % shade)
def settled():
    first = page.js(shade)
    time.sleep(0.8)
    then = page.js(shade)
    return then if max(abs(a - b) for a, b in zip(first, then)) < 2 else None


before = until(settled, 15) or page.js(shade)
server.station.lift = 34
time.sleep(0.7)
after = page.js(shade)
server.station.lift = 0
time.sleep(0.7)
page.js("clearInterval(window.watch)")
check("a jump in gain neither flashes nor changes the background", abs(after[0] - before[0]) < 12 and page.js("window.flashes") == 0, (before, after, page.js("window.flashes")))
page.press("#more summary")
page.js("(() => { const i = document.querySelector('#tone input'); i.value = 60; i.dispatchEvent(new Event('input', { bubbles: true })) })()")
time.sleep(0.4)
lighter = page.js(shade)
page.shot("tone")
page.js("document.querySelector('#tone input').dispatchEvent(new Event('dblclick'))")
time.sleep(0.4)
check("brightness can be set by hand and goes back to automatic", lighter[1] > before[1] + 20 and abs(page.js(shade)[0] - before[0]) < 6 and page.text("#tone output") == "Automatic", (before, lighter, page.js(shade)))
page.press("#more summary")

# ---------- opening, dragging, levels ----------
x = page.x_of(3818.6)
page.click(x, 400)
check("clicking a signal opens it in its mode", until(lambda: page.count(".pan") == 3) and page.js("[...document.querySelectorAll('.pan select')].at(-1).value") == "LSB")
opened = sent(server, lambda m: "spec" in m)[-1]
small = page.js("(() => { const r = document.querySelector('.pan.sel'); return [r.offsetWidth < 300, r.offsetHeight < 40, ['.fr', 'select', '.mu', '.ex', '.cl'].every((s) => r.querySelector(s).checkVisibility()), r.querySelector('.in').checkVisibility()] })()")
check("a receiver opens as a small bar with its frequency, mode and mute", small == [True, True, True, False], small)
time.sleep(0.5)  # it grows out of its signal
low = page.js("document.querySelector('.pan.sel').getBoundingClientRect().bottom")
page.press(".pan.sel .ex")
time.sleep(0.2)
check("its arrow opens the picture, the volume and what is done most", page.js("['.cu', '.face .lv', '.tools .ag', '.tools .zm', '.tools .gp', '.mo'].every((s) => document.querySelector('.pan.sel ' + s).checkVisibility({ visibilityProperty: true })) && !document.querySelector('.pan.sel .dw').checkVisibility()"))
page.press(".pan.sel .ex")
time.sleep(0.2)
check("and pressed again makes it small, where it was", abs(page.js("document.querySelector('.pan.sel').getBoundingClientRect().bottom") - low) < 1, [low, page.js("document.querySelector('.pan.sel').getBoundingClientRect().bottom")])
page.widen()
check("the server is asked for that signal", opened["spec"]["freq_hz"] == 3_820_000 and opened["spec"]["low_hz"] == -2800, opened)
page.click(x, 420)
time.sleep(0.2)
check("clicking it again opens no second window", page.count(".pan") == 3)

before = page.js("document.querySelector('.probe.sel .hd').getBoundingClientRect().x")
tag = page.middle(".probe.sel .hd")
page.drag(*tag, tag[0] + 120, tag[1])
time.sleep(0.4)
moved = sent(server, lambda m: "spec" in m)[-1]["spec"]["freq_hz"]
check("dragging a tag tunes the receiver", 3_850_000 < moved < 3_856_500, moved)
check("and lands on a whole kilohertz, where people are", moved % 1000 == 0, moved)
line = page.js("(() => { const b = document.querySelector('.probe.sel .gb').getBoundingClientRect(); return [b.x + b.width / 2, 260] })()")
windows = page.count(".pan")
page.mouse("mousePressed", *line)
for step in (20, 45, 80):
    page.mouse("mouseMoved", line[0] + step, 262)
held = page.js("[document.querySelector('.probe.sel').classList.contains('moving'), document.querySelector('.probe.sel .hd').textContent]")
page.shot("line-held")
page.mouse("mouseReleased", line[0] + 80, 262)
time.sleep(0.4)
further = sent(server, lambda m: "spec" in m)[-1]["spec"]["freq_hz"]
check("so does holding its line anywhere on the waterfall", 15_000 < further - moved < 29_000 and page.count(".pan") == windows, (moved, further))
check("which says where it is meanwhile", held[0] and held[1].endswith(page.js("document.querySelector('.pan.sel .fr').value")) and not page.count(".probe.moving"), held)
line[0] += 80
page.drag(*line, line[0], line[1] - 80)
time.sleep(0.3)
check("up and down on the line goes through time, not along the band", sent(server, lambda m: "spec" in m)[-1]["spec"]["freq_hz"] == further and "ago" in (page.text("#when") or ""), page.text("#when"))
page.press("#live")
page.js("import('/receivers.js').then((m) => m.tune(m.selected, %f))" % (moved / 1000))
time.sleep(0.3)
page.js("import('/view.js').then((v) => v.look(3840, 30))")
time.sleep(0.6)
page.mouse("mouseMoved", page.x_of(3848.3), 400)
tip = page.text("#tip")
page.click(page.x_of(3848.3), 400)
time.sleep(0.3)
check("a click beside a round number goes to it, as the tip says", sent(server, lambda m: "spec" in m)[-1]["spec"]["freq_hz"] == 3_848_000 and tip == "3.8480", tip)
page.js("import('/view.js').then((v) => v.look(3847, 4))")
time.sleep(0.6)
page.click(page.x_of(3848.32), 400)
time.sleep(0.3)
check("zoomed in, the places between can be reached", sent(server, lambda m: "spec" in m)[-1]["spec"]["freq_hz"] == 3_848_300, sent(server, lambda m: "spec" in m)[-1])
places = page.js("import('/signals.js').then((m) => [['LSB', 3848.4], ['USB', 5346.6], ['AM', 121512], ['FM', 146921.8], ['CW', 7030.123], ['FT8', 7074.2]].map(([a, f]) => m.settle(a, f, 1e6)))")
check("each mode has its own round numbers, and Morse and data have none", places == [3848, 5346.5, 121500, 146920, 7030.123, 7074.2], places)
page.js("import('/receivers.js').then((m) => m.tune(m.selected, %f))" % (moved / 1000))
page.js("import('/view.js').then((v) => v.look(3840, 30))")
time.sleep(0.6)
edge = page.js("(() => { const e = [...document.querySelectorAll('.probe.sel .eg')].find((e) => e.style.display !== 'none').getBoundingClientRect(); return [e.x + e.width / 2, 300] })()")
page.drag(*edge, edge[0] - 48, edge[1])
time.sleep(0.4)
low = sent(server, lambda m: "spec" in m)[-1]["spec"]["low_hz"]
check("pulling a filter edge widens it", -3900 < low < -3700, low)
page.shot("zoomed")
page.js("import('/view.js').then((v) => v.showAll())")
view = until(lambda: (sent(server, lambda m: "columns" in m)[-1]["high_hz"] == 3.95e6) and sent(server, lambda m: "columns" in m)[-1])
check("the server draws what is on screen", bool(view) and view["low_hz"] == 3.55e6, view)

page.press(".pan.sel .mo")
page.press(".pan.sel .cl4 button:nth-child(3)")
time.sleep(0.3)
clear = sent(server, lambda m: "spec" in m)[-1]["spec"]["clarity"]
check("Clarity sets the levels behind it", clear == {"noise": 60, "tone": 36, "level": 54, "whistle": True}, clear)
bar = page.js("(() => { const b = document.querySelector('.pan.sel .face .lv').getBoundingClientRect(); return [b.x, b.y + b.height / 2, b.width] })()")
page.click(bar[0] + bar[2] * 0.25, bar[1])
volume = int(page.text(".pan.sel .face output"))
page.drag(bar[0] + bar[2] * 0.25, bar[1], bar[0] + bar[2] * 0.9, bar[1])
check("a level bar is set by a click and by dragging", 20 <= volume <= 30 and 85 <= int(page.text(".pan.sel .face output")) <= 95, volume)
page.js("(() => { const i = document.querySelector('.pan.sel input[data-k=noise]'); i.value = 10; i.dispatchEvent(new Event('input', { bubbles: true })); })()")
time.sleep(0.3)
check("moving one level leaves no Clarity step chosen", page.count(".pan.sel .cl4 [aria-pressed=true]") == 0 and sent(server, lambda m: "spec" in m)[-1]["spec"]["clarity"]["noise"] == 10)
page.shot("controls")

# ---------- the picture in a window ----------
until(settled, 15)  # colors still following the brightness test would change every row
frames = page.js("""Promise.all([import('/receivers.js'), import('/close-up.js')]).then(async ([m, c]) => {
    // Each row must keep the look it had when it appeared: compare the picture with itself one row later.
    const r = m.selected, canvas = r.q('.cu'), strip = () => r.drawing.strip.getContext('2d').getImageData(0, 0, r.drawing.strip.width, r.drawing.strip.height), wait = () => new Promise(requestAnimationFrame);
    let same = 0, all = 0, before = strip(), was = r.drawing.newest, steps = [], at = r.near.shown, clock = performance.now();
    for (let n = 0; n < 90; n++) {
        await wait();
        steps.push((r.near.shown - at) / (performance.now() - clock)); at = r.near.shown; clock = performance.now();
        const moved = r.drawing.newest - was;
        if (!moved) continue;
        const now = strip(), row = now.width * 4;
        for (let y = moved + 4; y < now.height - 4; y++, all++) { let d = 0; for (let x = 0; x < row; x += 16) d += Math.abs(now.data[y * row + x + 1] - before.data[(y - moved) * row + x + 1]); same += d === 0; }
        before = now; was = r.drawing.newest;
    }
    return { same: same / all, all, pace: steps.reduce((a, b) => a + b) / steps.length, columns: r.near.rows[0].levels.length };
})""")
check("the close-up falls evenly and its rows never change", frames["same"] == 1 and frames["all"] > 100 and 0.8 < frames["pace"] < 1.2, frames)
size = "document.querySelector('.pan.sel').offsetHeight"
short, inked = page.js(size), {}
for look in ("landscape", "spectrum", "scope", "ribbons", "orbit", "waterfall"):
    page.press(".pan.sel .lk")
    if look == "landscape":
        time.sleep(0.5)
        page.shot("looks")
        check("beside the picture all looks are shown moving, and all colors", page.count("#looks .thumbs canvas") == 6 and page.count("#looks [data-ramp]") == 12 and page.js("(() => { const b = document.getElementById('looks').getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight && b.right <= innerWidth })()"))
    page.press(f"#looks [data-look={look}]")
    page.key("Escape")
    check(f"{look}: the choice closes and stays", page.js("document.getElementById('looks').hidden") and page.js("import('/receivers.js').then((m) => m.selected.look)") == look)
    time.sleep(0.5)
    inked[look] = page.js("(() => { const c = document.querySelector('.pan.sel .cu'), d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data, n = new Set(); for (let i = 0; i < d.length; i += 4) n.add(d[i] << 16 | d[i + 1] << 8 | d[i + 2]); return n.size })()")
    if look == "landscape":
        check("a picture with depth gets a taller window", page.js(size) > short + 80, page.js(size))
        check("the choice is remembered", bool(until(lambda: page.js("JSON.parse(localStorage.getItem('cqusdr')).look") == "landscape")))
check("every picture draws something", min(inked.values()) > 12, inked)
check("and the waterfall is as small as before", page.js(size) == short, (short, page.js(size)))

# ---------- windows ----------
page.press(".pan.sel .nm")
check("a window rolls up", page.count(".pan.shade") == 1)
page.press(".pan.sel .nm")
head = page.js("(() => { const b = document.querySelector('.pan.sel header s').getBoundingClientRect(); return [b.x + b.width / 2, b.y + 10] })()")
was = page.js("document.querySelector('.pan.sel').offsetLeft")
page.drag(*head, head[0] - 150, head[1] - 60)
check("a window moves", page.js("document.querySelector('.pan.sel').offsetLeft") == was - 150)
page.press(".pan.sel .cl")
check("removing a receiver", bool(until(lambda: page.count(".pan") == 2)))
page.press("#toast button")
check("Undo brings it back where it was", page.count(".pan") == 3 and page.js("document.querySelector('.pan.sel').offsetLeft") == was - 150)

# ---------- sound ----------
page.press("#sound")
playing = until(lambda: page.js("import('/audio.js').then((a) => a.isOn() && [...a.reports.values()].some((r) => r.waiting > 0))"))
check("Listen starts the sound", bool(playing) and page.text("#sound") == "Listening")
time.sleep(3)
dropouts = "import('/audio.js').then((a) => [...a.reports.values()].map((r) => r.dropouts))"
start = page.js(dropouts)
time.sleep(5)
timed("five seconds without a dropout", page.js(dropouts) == start, f"{start} then {page.js(dropouts)}")
session(server).drop_audio = 2
time.sleep(1)
timed("lost frames cause no dropout", page.js(dropouts) == start, page.js(dropouts))
page.press(".pan.sel .so")
levels = page.js("import('/receivers.js').then((m) => m.receivers.map((r) => r.solo))")
check("Solo", levels.count(True) == 1 and page.js("document.querySelector('.pan.sel .so').ariaPressed") == "true")
page.press(".pan.sel .so")
page.press(".pan.sel .ag")
check("Again replays one receiver", bool(until(lambda: "Replaying" in page.text(".pan.sel .st"), 3)), page.text(".pan.sel .st"))
page.press(".pan.sel .ag")
check("and stops when pressed again", bool(until(lambda: "Replaying" not in page.text(".pan.sel .st"), 3)), page.text(".pan.sel .st"))

# The codec and the mixer, measured on a tone: fresh frames, then one lost in the middle.
quality = page.js("""Promise.all([import('/protocol.js')]).then(async ([{ readFrame }]) => {
    const frames = %s.map((h) => readFrame(Uint8Array.from(h.match(/../g), (b) => parseInt(b, 16)).buffer).samples);
    let noise = 0, tone = 0, n = 0;
    for (const f of frames) for (const s of f) { const want = 9000 * Math.sin(2 * Math.PI * 440 * n++ / 12000) / 32768; tone += want ** 2; noise += (s - want) ** 2; }
    const codec = 10 * Math.log10(tone / noise);
    const render = async (lose) => {
        const c = new OfflineAudioContext(2, 48000, 48000);
        await c.audioWorklet.addModule('/mixer-worklet.js');
        const m = new AudioWorkletNode(c, 'mixer', { numberOfInputs: 0, outputChannelCount: [2] });
        m.connect(c.destination);
        m.port.postMessage({ type: 'open', id: 1, rate: 12000 });
        m.port.postMessage({ type: 'level', id: 1, left: 1, right: 0 });
        frames.forEach((f, i) => { if (i !== lose) m.port.postMessage({ type: 'samples', id: 1, samples: f.slice(), lost: i === lose + 1 ? 480 : 0, jump: i === 0 }); });
        await new Promise((r) => setTimeout(r, 100));
        const out = await c.startRendering(), L = out.getChannelData(0), R = out.getChannelData(1);
        let step = 0, power = 0, right = 0;
        for (let i = 4800; i < 36000; i++) { step = Math.max(step, Math.abs(L[i] - L[i - 1])); power += L[i] ** 2; right = Math.max(right, Math.abs(R[i])); }
        // What is left after taking out the tone that fits best; the mixer may play up to half a percent fast.
        const N = 4800, sum = (f) => { let t = 0; for (let i = 0; i < N; i++) t += f(i); return t; }, y = (i) => L[4800 + i], all = sum((i) => y(i) ** 2);
        let left = 1;
        for (let hz = 437; hz <= 443; hz += .02) {
            const w = 2 * Math.PI * hz / 48000, cc = sum((i) => Math.cos(w * i) ** 2), ss = N - cc, cs = sum((i) => Math.cos(w * i) * Math.sin(w * i));
            const yc = sum((i) => y(i) * Math.cos(w * i)), ys = sum((i) => y(i) * Math.sin(w * i));
            left = Math.min(left, 1 - (yc * yc * ss - 2 * yc * ys * cs + ys * ys * cc) / (cc * ss - cs * cs) / all);
        }
        return { step, level: Math.sqrt(power / 31200), right, clean: -10 * Math.log10(left) };
    };
    return { codec, whole: await render(-1), lossy: await render(12) };
})""" % json.dumps(tone_frames(25)))
print(f"     ADPCM {quality['codec']:.0f} dB, after mixing {quality['whole']['clean']:.0f} dB; biggest step {quality['whole']['step']:.4f}, with a lost frame {quality['lossy']['step']:.4f}")
check("ADPCM is decoded faithfully", quality["codec"] > 25, quality["codec"])
check("resampling keeps the tone clean", quality["whole"]["clean"] > 25, quality["whole"])
check("a lost frame makes no click", quality["lossy"]["step"] < quality["whole"]["step"] * 1.6, quality)
check("left and right are kept apart", quality["whole"]["right"] == 0)

receivers = len(session(server).receivers)
page.mouse("mouseMoved", page.x_of(3898.6), 300)
page.key("p", up=False)
check("holding P opens a passing receiver", bool(until(lambda: len(session(server).receivers) == receivers + 1, 2)))
check("and says so", "Release P to leave" in page.text("#tip"), page.text("#tip"))
page.call("Input.dispatchKeyEvent", type="keyUp", key="p", windowsVirtualKeyCode=80)
check("letting go closes it", bool(until(lambda: len(session(server).receivers) == receivers, 2)) and page.count(".pan") == 3)
tuned = "import('/receivers.js').then((m) => m.selected.f)"
voice = page.js(tuned)
page.press("#find")
time.sleep(0.3)
check("Find a voice tunes to another voice", page.js(tuned) != voice and page.js(tuned) in (3700, 3820, 3900) and page.count(".pan") == 3, page.js(tuned))

# ---------- time ----------
line = page.js("(() => { const b = document.getElementById('tl').getBoundingClientRect(); return [b.x, b.y + b.height / 2, b.width] })()")
page.click(line[0] + line[2] * 0.8, line[1])
time.sleep(0.5)
seek = sent(server, lambda m: "seconds_ago" in m)[-1]["seconds_ago"]
check("the timeline goes back", 115 < seek < 125 and page.js("document.documentElement.classList.contains('past')"), seek)
check("and says how far", "min" in page.text("#when"), page.text("#when"))
time.sleep(1.5)
page.shot("past")
page.press("#pz")
time.sleep(0.4)
held = page.text("#when")
stopped = page.js("import('/clock.js').then((c) => [c.isPaused(), c.playhead()])")
time.sleep(1)
check("Pause holds the moment", stopped[0] and page.js("import('/clock.js').then((c) => c.playhead())") == stopped[1], stopped)
page.press("#live")
time.sleep(0.4)
check("Live returns", page.text("#when") == "" and session(server).back == 0)
server.station.playheads_full = True
page.click(line[0] + line[2] * 0.8, line[1])
check("a refused jump shows live, which is what plays", bool(until(lambda: page.text("#when") == "" and session(server).log[-1:] and "seconds_ago" in session(server).log[-1], 2)), page.text("#when"))
server.station.playheads_full = False
page.js("document.getElementById('tl').focus()")
page.key("ArrowLeft")
time.sleep(0.4)
check("arrow keys move along the timeline", "s ago" in page.text("#when"), page.text("#when"))
page.press("#live")

# ---------- grab ----------
page.press(".pan.sel .cl")
time.sleep(4)
page.press("#grab")
x = page.x_of(3818.6)
page.shot("grabbing")
page.drag(x - 25, 170, x + 25, 230)
check("Grab opens a clip with a guess", bool(until(lambda: page.count(".clip") == 1)) and "voice (LSB)" in page.text(".clip p"), page.text(".clip p"))
page.js("[...document.querySelectorAll('.clip button')].find((b) => b.textContent === 'Loop').click()")
looping = until(lambda: page.js("import('/audio.js').then((a) => [...a.reports.values()].some((r) => r.part > 0))"), 8)
check("the piece loops", bool(looping))
time.sleep(0.5)
check("without keeping a receiver at the server", len(session(server).receivers) == 2, len(session(server).receivers))
page.shot("grab")
page.press(".clip .cl")

# ---------- logbook, modes, layout memory, bands ----------
page.js("import('/receivers.js').then((m) => m.receivers[0].q('.lo').click())")
check("the logbook takes a note", page.count(".lr") == 1)
page.press("#lg .cl")
page.press("#kitb")
names, missing = (page.js(f"[...document.querySelectorAll('#kit .grid button{kind} b')].map((b) => b.textContent)") for kind in (":enabled", ":disabled"))
check("the Modes window tells what works here", "LSB" in names and "PSK31" in names and missing == ["DMR", "D-Star", "Fusion", "NXDN", "P25", "M17", "FreeDV", "RADE", "TETRA", "HD Radio", "HD Radio 2", "HD Radio 3", "HD Radio 4", "DRM", "DAB", "FT8"], (names, missing))
check("RADE is on the upper side everywhere", page.js("import('/modes.js').then(({ pass }) => [7174, 14236].map((f) => pass({ mode: 'RADE', f, bw: 2.8 }).map((edge) => Math.round((edge - f) * 10))))") == [[2, 28], [2, 28]])
check("amateurs' older digital voice is on the lower side on the lower bands", page.js("import('/modes.js').then(({ pass }) => [7177, 5366.5, 14236].map((f) => pass({ mode: 'FreeDV', f, bw: 2.8 }).map((edge) => Math.round((edge - f) * 10))))") == [[-28, -2], [2, 28], [2, 28]])
page.shot("modes")
page.press("#kit .cl")
time.sleep(0.5)
places = page.js("import('/receivers.js').then((m) => m.receivers.map((r) => [r.f, r.x, r.y]))")
page.press("#bands button:nth-child(2)")
check("the owner moves the band at once", bool(until(lambda: page.text("#bands [aria-pressed=true]") == "40 m")))
time.sleep(1.5)
page.shot("40m")
page.press("#bands button:nth-child(1)")
until(lambda: page.text("#bands [aria-pressed=true]") == "80 m")
time.sleep(0.3)
check("each band remembers its windows", page.js("import('/receivers.js').then((m) => m.receivers.map((r) => [r.f, r.x, r.y]))") == places)

# ---------- radios and bands ----------
def setting(name, control="input"):
    """A control in the settings, by the words beside it."""
    return f"[...document.querySelectorAll('#set .opt')].find((o) => o.querySelector('b').textContent === {name!r}).querySelector({control!r})"


def put(name, value, control="input"):
    page.js(f"(() => {{ const i = {setting(name, control)}; i.value = {value!r}; i.dispatchEvent(new Event('change')) }})()")


def kept():
    return server.station.setup["radios"][0]


nav = "[...document.querySelectorAll('#set nav>button')].find((b) => b.firstChild.textContent === %r || b.textContent === %r)"
page.press("#more summary")
page.press("#setb")
check("the owner opens the settings on the overview", bool(until(lambda: "All is well." in (page.text("#set h3") or ""))) and page.text("#set [aria-current]") == "Overview", page.text("#set main"))
page.settle_on("80 m")
check("a band's page says that the radio is there", "here now" in page.text("#set .why"), page.text("#set .why"))
put("Name", "Eighty")
page.shot("settings-band")
page.key("Escape")
check("unsaved changes are not thrown away", page.js("!document.getElementById('set').hidden") and "discard" in page.text("#toast span"), page.text("#toast span"))
page.press("#set .go")
check("a saved name is on the button at once", bool(until(lambda: page.text("#bands [aria-pressed=true]") == "Eighty")) and kept()["bands"][0]["name"] == "Eighty", page.text("#bands"))
page.press("#toast button")
check("Undo puts it back", bool(until(lambda: kept()["bands"][0]["name"] == "80 m" and page.text("#bands [aria-pressed=true]") == "80 m")))
until(lambda: page.text("#set h3") == "80 m")
page.js((nav % (("40 m",) * 2)) + ".click()")
put("Sample rate", "2000000", "select")
page.js(setting("FT4", "button") + ".click()")
put("Opens with", "own", "select")
page.js(setting("A frequency to record", "button") + ".click()")
page.js(f"(() => {{ const m = {setting('Record at', 'select')}; m.value = 'am'; m.dispatchEvent(new Event('change')) }})()")
page.js(f"{setting('Record at')}.scrollIntoView()")
page.shot("settings-recorder")
page.js(f"(() => {{ const b = {setting('From and to')}; b.value = '6.9'; b.dispatchEvent(new Event('change')) }})()")
page.press("#set .go")
forty = until(lambda: kept()["bands"][1]["rate"] == 2e6 and kept()["bands"][1]) or {}
check("rate, edges, decoder and opening are kept", forty.get("low_hz") == 6.9e6 and forty.get("high_hz") == 7.95e6 and forty.get("background") == [["ft4", 7047500]] and 6.9e6 < forty.get("opens_with", [0])[0] < 7.95e6, forty)
check("and a recorder with its own frequency and mode", len(forty.get("recorders", [])) == 1 and forty["recorders"][0][1] == "am" and 6.9e6 < forty["recorders"][0][0] < 7.95e6, forty.get("recorders"))
page.js((nav % (("80 m",) * 2)) + ".click()")
page.js(setting("Pictures (SSTV)", "button") + ".click()")
page.press("#set .go")
check("pictures can be decoded all the time", bool(until(lambda: kept()["bands"][0]["background"] == [["sstv", 3845000]])), kept()["bands"][0]["background"])
until(lambda: page.text("#set .go") == "Done")
page.js((nav % (("Test radio",) * 2)) + ".click()")
put("Gain", "own", "select")
page.shot("settings-radio")
page.press("#set .go")
check("gain can be set by hand", bool(until(lambda: kept().get("gain") == 60)), kept().get("gain"))
until(lambda: page.text("#set .go") == "Done")
server.station.revision += 1
page.js((nav % (("Add a band",) * 2)) + ".click()")
page.press("#set .go")
check("a change made elsewhere doesn't keep this one from being saved", bool(until(lambda: "together with" in page.text("#toast span"))) and len(kept()["bands"]) == 3, page.text("#toast span"))
page.js("[...document.querySelectorAll('#set main button')].find((b) => b.textContent === 'Remove this band').click()")
page.press("#set .go")
until(lambda: len(kept()["bands"]) == 2 and page.text("#set .go") == "Done")
page.press("#set .go")
page.press("#more summary")
page.press("#setb")
page.settle_on("80 m")
page.js("[...document.querySelectorAll('#set nav .radio')].find((b) => b.textContent.startsWith('Test radio')).click()")
page.js(setting("When nobody listens", "button") + ".click()")
page.js("(() => { const i = document.querySelector('#set input[type=time]'); i.value = '20:30'; i.dispatchEvent(new Event('change')) })()")
page.shot("resting")
page.press("#set .go")
rest = until(lambda: server.station.setup["radios"][0].get("rest"))
offset = page.js("new Date().getTimezoneOffset()")
check("the radio gets a plan for when nobody listens", rest == [[(20 * 60 + 30 + offset) % 1440, "80m"]], rest)
until(lambda: page.text("#set .go") == "Done")
begins = "[...document.querySelectorAll('#set .opt')].find((o) => o.querySelector('b').textContent === 'From')"
page.js(f"(() => {{ const s = {begins}.querySelector('select'); s.value = 'rise'; s.dispatchEvent(new Event('change')) }})()")
check("a time by the sun needs to know where the station is", "grid square" in page.js(f"{begins}.querySelector('small').textContent"))
page.press("#set .foot button")
server.station.sun = {"day": "usual", "rise": 700, "set": 30}
page.press("#set .go")
page.press("#more summary")
page.press("#setb")
page.settle_on("80 m")
page.js("[...document.querySelectorAll('#set nav .radio')].find((b) => b.textContent.startsWith('Test radio')).click()")
page.js(f"(() => {{ const s = {begins}.querySelector('select'); s.value = 'rise'; s.dispatchEvent(new Event('change')) }})()")
page.js(f"(() => {{ const i = {begins}.querySelector('input'); i.value = '-40'; i.dispatchEvent(new Event('change')) }})()")
sunrise = (660 - offset) % 1440
said = page.js(f"{begins}.querySelector('small').textContent")
check("with it, today's time is shown", said == f"Today at {sunrise // 60:02}:{sunrise % 60:02}. 40 minutes before the sun rises.", said)
page.js(setting("When nobody listens", "button") + ".click()")
page.js(f"{begins}.scrollIntoView()")
page.shot("resting-sun")
page.press("#set .go")
rest = until(lambda: len(server.station.setup["radios"][0].get("rest", [])) == 2 and server.station.setup["radios"][0]["rest"])
check("and both kinds of times are kept", rest == [[720, "80m"], [{"sun": "rise", "offset": -40}, "80m"]], rest)
until(lambda: page.text("#set .go") == "Done")

# ---------- the radio's program, and finding radios ----------
put("Who starts it", "here", "select")
check("only programs that can drive this kind are offered", page.js(setting("Program", "select") + ".length") == 1)
put("Serial number", "ONE")
page.press("#set .go")
check("the owner has the server start the radio's program", bool(until(lambda: kept().get("runs") == {"where": "here", "program": "soapy_connector", "serial": "ONE"})), kept().get("runs"))
check("and sees how it does, as text", bool(until(lambda: "<b>ready</b>" in (page.text("#set .said") or ""))) and page.count("#set .said b") == 0, page.text("#set main"))
page.js(setting("How it is doing", "button") + ".click()")
check("and starts it again", bool(until(lambda: "Started 2 times" in (page.text("#set main") or ""))), server.station.restarts)
page.js(setting("How it is doing", "button") + ".scrollIntoView()")
page.shot("program")
put("Kind", "rtl_sdr", "select")
check("a stick has more programs, with what is missing", page.js(f"[...{setting('Program', 'select')}.options].map((o) => o.textContent)") == ["soapy_connector", "rtl_connector, not installed", "rtl_tcp"])
check("and says it is not tested", "Not tested by us" in page.js(setting("Kind", "small") + ".textContent"))
put("Who starts it", "there", "select")
put("Program", "rtl_tcp", "select")
check("one that runs elsewhere has an address", page.count("#set [aria-label=Computer]") == 1 and page.count("#set [aria-label='Port for commands']") == 0)
page.press("#set .foot button")

page.js("[...document.querySelectorAll('#set nav .radio')].find((b) => b.textContent === 'Find radios').click()")
until(lambda: "Not while Test radio is on" in (page.text("#set main") or ""))
page.js(setting("Look for radios", "button") + ".click()")
check("radios that are plugged in are found, as text", bool(until(lambda: "HackRF <i>One</i>" in (page.text("#set main") or ""), 10)) and "0077" in page.text("#set main") and "not tested by us" in page.text("#set main"), page.text("#set main"))
check("the radio in use was not looked at", server.station.looked == [[]], server.station.looked)
sure = setting("Not while Test radio is on", "button")
page.js(sure + ".click()")
check("before that the owner has to agree in words", "interrupt it" in page.js(sure + ".textContent") and len(server.station.looked) == 1)
page.shot("find-radios")
page.js(sure + ".click()")
check("and then it is", bool(until(lambda: "SDRplay RSP1A" in (page.text("#set main") or ""), 10)) and server.station.looked[-1] == ["radio"], server.station.looked)
page.js("document.querySelector('#set [aria-label^=\"Add HackRF\"]').click()")
check("one that is added opens, switched off, with its first bands", page.text("#set h3") == "HackRF One" and "Switched off" in page.text("#set .why") and page.js(f"!!{nav % (('2 m',) * 2)}"))
page.press("#set .go")
new = until(lambda: len(server.station.setup["radios"]) == 2 and server.station.setup["radios"][1]) or {}
check("nothing has an id twice", [new.get("id")] + [b["id"] for b in new.get("bands", [])] == ["radio-2", "40m", "2m"] or len({r["id"] for r in server.station.setup["radios"]}) == 2, new)
until(lambda: page.text("#set .go") == "Done")
page.js("[...document.querySelectorAll('#set main button')].find((b) => b.textContent === 'Remove this radio').click()")
page.press("#set .go")
until(lambda: len(server.station.setup["radios"]) == 1 and page.text("#set .go") == "Done")
page.js("[...document.querySelectorAll('#set nav .radio')].find((b) => b.textContent === 'Station').click()")
page.js("[...document.querySelectorAll('#set nav .radio')].find((b) => b.textContent === 'Listeners').click()")
check("the owner sees who is listening", bool(until(lambda: "10.0.0.9" in (page.text("#set main") or ""))) and "1 visitor now" in page.text("#set main"), page.text("#set main"))
page.shot("listeners")
page.js("[...document.querySelectorAll('#set main button')].find((b) => b.textContent === 'Block').click()")
check("and can keep someone out", bool(until(lambda: "Kept out for good" in (page.text("#set main") or ""))) and len(server.station.guests["here"]) == 1, page.text("#set main"))
page.js("[...document.querySelectorAll('#set nav .radio')].find((b) => b.textContent === 'Station').click()")
page.js(setting("Report to PSKReporter", "button") + ".click()")
check("reports need a call sign first", bool(until(lambda: "call sign" in page.text("#toast span"))) and not server.station.about["station"]["pskreporter"], page.text("#toast span"))
put("Call sign", "K1ABC")
until(lambda: server.station.about["station"]["call"] == "K1ABC" and page.js(setting("Call sign") + ".value") == "K1ABC")
put("Grid square", "FN42")
until(lambda: server.station.about["station"]["grid"] == "FN42")
time.sleep(0.2)
page.js(setting("Report to PSKReporter", "button") + ".click()")
check("then they are switched on at once", bool(until(lambda: [k for k, v in server.station.about["station"].items() if v is True] == ["pskreporter"])), server.station.about)
time.sleep(0.3)
page.shot("station")
put("Part of the world", "europe_africa", "select")
check("the region can be chosen", bool(until(lambda: server.station.about["station"].get("region") == "europe_africa")), server.station.about["station"])


def station_now(**want):
    return bool(until(lambda: all(server.station.about["station"][k] == v for k, v in want.items())))


def turn(name):
    page.js(setting(name, "button") + ".click()")


def words(name):
    return page.js(setting(name, "small") + ".textContent")


check("APRS and SondeHub say what goes public", "your call sign" in words("Report to APRS-IS") and "public" in words("Report to APRS-IS") and "public map" in words("Report to SondeHub") and "your call sign" in words("Report to SondeHub"))
turn("Report to APRS-IS")
check("the APRS gateway is switched on", station_now(aprs=True) and bool(until(lambda: "APRS passcode" in page.text("#set main"))))
time.sleep(0.2)
put("APRS passcode", "12345")
check("a passcode goes in and is not shown again", bool(until(lambda: server.station.told.get("aprs_passcode") == "12345" and page.js(setting("APRS passcode") + ".placeholder").startswith("Set"))) and page.js(setting("APRS passcode") + ".value") == "")
time.sleep(0.2)
turn("APRS passcode")
check("and can be forgotten", bool(until(lambda: server.station.told["aprs_passcode"] == "")))
time.sleep(0.2)
turn("Send to your MQTT broker")
check("a broker needs an address first", bool(until(lambda: "broker" in page.text("#toast span"))) and not server.station.about["station"]["mqtt"], page.text("#toast span"))
put("Your own MQTT broker", "192.168.1.5")
station_now(mqtt_host="192.168.1.5")
time.sleep(0.2)
turn("Send to your MQTT broker")
check("then it can be switched on, and sends nothing by itself", station_now(mqtt=True, mqtt_topics=[]) and bool(until(lambda: "Send: Aircraft" in page.text("#set main"))))
time.sleep(0.2)
turn("Send: Aircraft")
check("the owner allows each kind", station_now(mqtt_topics=["aircraft"]), server.station.about["station"])
time.sleep(0.2)
put("Port", "1884")
check("and says which port", station_now(mqtt_port=1884), server.station.about["station"])
time.sleep(0.2)
check("speech is not among them", not page.js("[...document.querySelectorAll('#set .opt b')].some((b) => /^Send: .*(speech|captions|talk)/i.test(b.textContent))") and "never sent" in words("Send to your MQTT broker"))
page.js(setting("Report to SondeHub", "b") + ".scrollIntoView()")
page.shot("station-more")
page.press("#set .go")
page.press("#more summary")
page.press("#setb")
page.settle_on("80 m")
page.js((nav % (("Test radio",) * 2)) + ".click()")
page.js("(() => { const d = new DataTransfer(); d.items.add(new File(['{}'], 'settings.json')); const i = document.querySelector('#set input[type=file]'); i.files = d.files; i.dispatchEvent(new Event('change')) })()")
check("an import is shown before it is saved", bool(until(lambda: "16 new bands" in (page.text("#set .keep") or ""))) and page.count("#set .keep b") == 1 and len(kept()["bands"]) == 2, page.text("#set .keep"))
page.press("#set .go")
until(lambda: len(kept()["bands"]) == 18 and page.text("#set .go") == "Done")
page.js((nav % (("Band 15",) * 2)) + ".click()")
page.js(setting("A balloon to listen for", "button") + ".click()")
put("Balloon", "402.1")
page.shot("balloons")
page.press("#set .go")
check("the owner says where the weather balloons are", bool(until(lambda: kept()["bands"][-1]["background"] == [["rs41", 402_100_000]])), kept()["bands"][-1])
until(lambda: page.text("#set .go") == "Done")
page.press("#set .go")
until(lambda: page.count("#bands button") == 18)
check("all bands are behind one button, called by the one that is on", page.text("#bands summary") == "80 m" and page.count("#bands details button") == 18 and page.count("#bands h2") == 2, page.text("#bands"))
page.press("#bands summary")
check("each with where it is", page.js("(() => { const p = document.querySelector('#bands details>div').getBoundingClientRect(); return p.bottom <= innerHeight && p.right <= innerWidth && [...document.querySelectorAll('#bands button')].every((b) => /\\d/.test(getComputedStyle(b, '::after').content)) })()"))
page.shot("many-bands")
page.key("Escape")
check("and Escape closes it", page.count("#bands details[open]") == 0)
server.station.setup["radios"][0]["bands"] = kept()["bands"][:2]
session(server).text("bands", bands=[{**b, "opens_with": None} for b in kept()["bands"]])
until(lambda: page.count("#bands button") == 2)

# ---------- waterfall colors ----------
page.js(SHOWN)
painted = "(() => { const c = shown(), d = c.canvas.getContext('2d').getImageData(c.x, c.y, c.W, 200).data, n = new Set(); for (let i = 0; i < d.length; i += 4) n.add(d[i] << 16 | d[i + 1] << 8 | d[i + 2]); return [...n] })()"
page.press("#more summary")
page.shot("ramps")
looks = {}
for ramp in page.js("[...document.querySelectorAll('#ramps button')].map((b) => b.dataset.ramp)"):
    page.press(f"#ramps [data-ramp={ramp}]")
    time.sleep(0.25)
    looks[ramp] = set(page.js(painted))
    if options.shots and ramp in ("eclipse", "turbo", "gqrx", "websdr"):
        page.shot("ramp-" + ramp)
alike = [(a, b) for a in looks for b in looks if a < b and len(looks[a] & looks[b]) > 4]
check("every color ramp repaints the waterfall in its own colors", len(looks) == 12 and not alike and min(map(len, looks.values())) > 8, (alike, {k: len(v) for k, v in looks.items()}))
page.press("#ramps [data-ramp=eclipse]")
time.sleep(0.6)
check("the choice is marked and remembered", page.count("#ramps [aria-pressed=true]") == 1 and page.js("JSON.parse(localStorage.getItem('cqusdr')).ramp") == "eclipse")
page.press("#ramps [data-ramp=cqusdr]")
page.press("#more summary")

# ---------- closing, in every look ----------
for look in page.js("[...document.getElementById('theme').options].map((o) => o.value)"):
    page.js(f"(() => {{ const t = document.getElementById('theme'); t.value = {look!r}; t.dispatchEvent(new Event('change')) }})()")
    page.widen()
    time.sleep(0.4)
    page.shot("close-" + look)
    if not page.count(".pan.sel"):
        page.press(".pan:not(.side) .nm")
    ways = page.js("[...document.querySelectorAll('.pan.sel button')].filter((b) => b.checkVisibility() && b.getAttribute('aria-label')?.startsWith('Remove')).length")
    check(f"{look}: there is one button to close a receiver", ways == 1, ways)
    # A receiver of the usual size: its arrow is there, whole, and leaves room for the mode.
    room = page.js("""import('/receivers.js').then((m) => { const r = m.selected, was = r.w; if (r.w < 320) { r.w = 320; m.redrawWindows(); }
      const h = r.el.querySelector('header'), b = h.getBoundingClientRect(), z = r.q('.ex').getBoundingClientRect(), o = r.q('.ex').getBoundingClientRect(), out = [Math.round(z.width), o.right <= b.right + .5, Math.round(r.q('header select').getBoundingClientRect().width), Math.round(b.width)];
      r.w = was; m.redrawWindows(); return out; })""")
    check(f"{look}: the title has the arrow and room for the mode", room[0] >= 24 and room[1] and room[2] >= 40, room)
    if look != "plain":
        page.press(".pan.sel .ex")
        time.sleep(0.2)
        check(f"{look}: a small receiver has no frame, but a way to remove it", page.count(".pan.sel.framed, .pan.sel .part") == 0 and page.js("document.querySelector('.pan.sel .cl').checkVisibility()"))
        page.press(".pan.sel .ex")
        time.sleep(0.2)
        check(f"{look}: and opened up it has one", page.count(".pan.sel.framed .part") > 4)
    had = page.count(".pan:not(.side)")
    page.press(".pan.sel .cl" if page.js("document.querySelector('.pan.sel .cl').checkVisibility()") else ".pan.sel .part[aria-label^=Remove]")
    check(f"{look}: which does", bool(until(lambda: page.count(".pan:not(.side)") == had - 1, 2)), had)
    page.press("#toast button")
    until(lambda: page.count(".pan:not(.side)") == had, 2)
    time.sleep(0.3)

# ---------- reconnecting ----------
before = session(server)
server.station.frozen = True
check("a connection that goes silent is noticed", bool(until(lambda: page.js("!document.getElementById('notice').hidden"), 20)), page.text("#notice span"))
server.station.frozen = False
check("and replaced by a new one", bool(until(lambda: server.station.sessions and before is not session(server) and page.js("document.getElementById('notice').hidden"), 20)))
server.stop()
check("a lost connection is said plainly", bool(until(lambda: page.js("!document.getElementById('notice').hidden"))), page.text("#notice span"))
page.shot("lost")
time.sleep(1)
Current.now = Server(PAGE, themes=options.themes, role="owner")
check("it comes back by itself", bool(until(lambda: server.station.sessions and page.js("document.getElementById('notice').hidden"), 15)))
check("with its receivers", bool(until(lambda: len(session(server).receivers) == len(places))), len(places))
check("and its sound", bool(until(lambda: page.js("import('/audio.js').then((a) => [...a.reports.values()].some((r) => r.waiting > 0))"))))
page.js("window.old = true")
server.station.page = "second"
session(server).sock.shutdown(2)
check("an updated station reloads the page by itself", bool(until(lambda: page.js("!window.old && document.querySelectorAll('.pan').length > 0"), 10)), page.text("#notice span"))
page.clean("desktop")

# ---------- visitors ----------
fresh("visitor")
visitor = Page(store=plain)
check("a visitor meets the front door", bool(until(lambda: visitor.count("#hello .go") >= 2)) and visitor.text("#hello h2") == "A test radio", visitor.text("#hello"))
visitor.shot("welcome")
other = Page(store=plain)
until(lambda: other.count("#hello .go") >= 2)
other.press("#hello .skip")
visitor.press("#hello .go")
check("one click opens something and starts the sound", bool(until(lambda: visitor.count(".pan") >= 1 and visitor.text("#sound") == "Listening")))
until(lambda: len(server.station.sessions) >= 2)
visitor.press("#bands button:nth-child(2)")
check("asking to change the band", bool(until(lambda: "Asking the" in (visitor.text("#toast span") or ""))), visitor.text("#toast span"))
check("the others are asked", bool(until(lambda: other.js("!document.getElementById('vote').hidden"))), other.text("#vote span"))
other.shot("vote")
other.press("#vote button")
check("and a yes moves everyone", bool(until(lambda: visitor.text("#bands [aria-pressed=true]") == "40 m" and other.text("#bands [aria-pressed=true]") == "40 m")))
check("the asker hears the result", "1 of 1 agreed" in visitor.text("#toast span"), visitor.text("#toast span"))
visitor.press("#more summary")
visitor.press("#role")
visitor.js("document.querySelector('#own input[type=password]').value = 'wrong'")
visitor.press("#own form button")
check("a wrong key is refused", bool(until(lambda: "not the owner" in visitor.text("#toast span"))), visitor.text("#toast span"))
visitor.js("document.querySelector('#own input[type=password]').value = 'letmein'")
visitor.press("#own form button")
check("the owner can sign in", bool(until(lambda: visitor.js("import('/state.js').then((s) => s.station.role)") == "owner")))
visitor.press("#more summary")
visitor.press("#out")
check("and out", bool(until(lambda: visitor.js("import('/state.js').then((s) => s.station.role)") == "visitor")))
visitor.clean("visitor")
other.clean("voter")

other.js("Object.defineProperty(window, 'AudioWorkletNode', { value: undefined }); Object.defineProperty(window, 'isSecureContext', { value: false })")
other.press("#sound")
check("an insecure page explains why there is no sound", bool(until(lambda: "https://" in other.text("#toast span"))) and other.text("#sound") == "Listen", other.text("#toast span"))

# ---------- what you choose is what you hear ----------
from standin import BANDS, SIGNALS, STEADY
usually = {band: list(all) for band, all in SIGNALS.items()}
opened = "import('/receivers.js').then((m) => m.receivers.map((r) => [r.mode, r.f, r.mute]))"
offered = "[...document.querySelectorAll('#hello .go')].map((b) => b.textContent)"
voice = lambda hz, snr, name=None: (hz, -2700, -200, "lsb", None, name, snr)


def door(band="80m", signals=None, **station):
    """A visitor at the front door of a station on this band."""
    fresh("visitor")
    SIGNALS[band] = usually.get(band, []) if signals is None else signals
    for key, value in station.items():
        setattr(server.station, key, value)
    server.station.radio.go(band)
    page = Page(store=plain)
    until(lambda: page.count("#hello .go"))
    return page


def choose(page, words):
    """Press the choice with these words, and say what it promised."""
    until(lambda: any(words in o for o in page.js(offered)), 10)
    index = next((i for i, o in enumerate(page.js(offered)) if words in o), 0)
    promised = page.js(offered)[index]
    page.press(f"#hello .go:nth-of-type({index + 1})")
    time.sleep(2.6)
    return promised


BANDS.append({"id": "whole", "name": "All of 80 m", "low_hz": 3.5e6, "high_hz": 4e6, "center_hz": 3.75e6, "rate": 500_000, "segments": [[3.5e6, "Morse"], [3.6e6, "Voice"]]})
BANDS.append({"id": "fm", "name": "FM", "low_hz": 92e6, "high_hz": 92.4e6, "center_hz": 92.2e6, "rate": 500_000, "segments": []})
keyed = [(3.504e6, -50, 50, "cw", None, None, 30), (3.53e6, -50, 50, "cw", None, None, 20)]
for band, words, signals, want in (("80m", "Listen to Test", None, ["LSB", 3700, False]), ("80m", "people talking", None, ["LSB", 3820, False]), ("40m", "Listen to Sample", None, ["AM", 7280, False]),
                                   ("40m", "broadcast station", [(7.28e6, -3500, 3500, "am", None, None, 32)], ["AM", 7280, False]), ("whole", "Morse", keyed, ["CW", 3530, False]),
                                   ("fm", "local FM", [(92.1e6, -90e3, 90e3, "wfm", None, None, 30)], ["WFM", 92100, False])):
    guest = door(band, signals)
    until(lambda: any(words in o for o in guest.js(offered)))
    if band != "fm":  # somebody louder starts while the door is open
        SIGNALS[band] = SIGNALS[band] + [voice(7.15e6 if band == "40m" else 3.65e6, 31)]
        time.sleep(1.2)
    choose(guest, words)
    check(f"“{words}” opens that one signal, to be heard", guest.js(opened) == [want] and guest.text("#sound") == "Listening", (guest.js(opened), guest.text("#sound")))
    guest.shot(f"door-{band}-{want[0]}")
    if band == "whole":
        guest.click(guest.js("import('/view.js').then((v) => (v.showAll(), v.at(3504) / 100 * v.width()))"), 300)
        # The stand-in reads everywhere, the real station does not.
        far = until(lambda: guest.js("import('/receivers.js').then((m) => m.receivers.find((r) => r.f === 3504)?.rid)"))
        check("so is Morse that is clicked while no voice is on", guest.js(opened)[1:] == [["CW", 3504, False]], guest.js(opened))
        until(lambda: far in session(server).receivers)
        session(server).receivers[far]["decoder"] = None
        time.sleep(0.2)
        guest.js("import('/receivers.js').then((m) => m.selected.q('.ct').click())")
        session(server).text("error", about=far, message="This mode needs more room than the band has here.")
        check("the window says why Morse at the very edge is not read", bool(until(lambda: "too near the edge" in guest.text(".pan.sel .tx"))) and guest.js("document.getElementById('toast').style.display") != "flex", guest.text(".pan.sel .tx"))
        session(server).text("error", about=far, message="Press play first.")
        check("but nothing else is kept from the listener", bool(until(lambda: guest.text("#toast span") == "Press play first." and guest.js("document.getElementById('toast').style.display") == "flex")), guest.text("#toast span"))
        until(lambda: guest.count("[aria-label='Remove receiver B']"))
        guest.js("import('/receivers.js').then((m) => { m.clearReceivers(); m.add({ shade: false, mode: 'LSB', f: 3900 }); })")
        guest.click(guest.x_of(3504), 300)
        time.sleep(0.3)
        check("but not over a voice", guest.js(opened) == [["LSB", 3900, False], ["CW", 3504, True]], guest.js(opened))
    guest.clean(words)

# Somebody who comes back, with receivers from last time.
def come_back(layout, words, **size):
    server.station.radio.go("80m")
    page = Page(store=json.dumps({"theme": "plain", "layouts": {"80m": layout}}), **size)
    until(lambda: page.count("#hello .go") >= 2)
    page.shot("door-back")
    page.card = page.js("(() => { const b = document.querySelector('#hello > div').getBoundingClientRect(); return [b.top, b.bottom, innerHeight] })()")
    choose(page, words)
    return page


fresh("visitor")
SIGNALS["80m"] = usually["80m"]
mine = [{"shade": False, "mode": "LSB", "f": 3900}, {"shade": False, "mode": "LSB", "f": 3950}]
guest = come_back(mine, "people talking")
check("a choice is the only thing heard over receivers from last time", guest.js(opened) == [["LSB", 3900, True], ["LSB", 3950, True], ["LSB", 3820, False]], guest.js(opened))
check("and says that the others are muted", guest.text("#toast span") == "Your other receivers are muted", guest.text("#toast span"))
guest.press("#toast button")
check("which can be undone", [m for _, _, m in guest.js(opened)] == [False] * 3, guest.js(opened))
guest = come_back([*mine, {"shade": False, "mode": "LSB", "f": 3870, "door": 3870}], "people talking")
check("the next choice takes the receiver of the last one", guest.js(opened) == [["LSB", 3900, True], ["LSB", 3950, True], ["LSB", 3820, False]], guest.js(opened))
guest = come_back([*mine, {"shade": False, "mode": "LSB", "f": 3871, "door": 3870}], "people talking")
check("unless it was tuned since", len(guest.js(opened)) == 4 and [m for _, _, m in guest.js(opened)] == [True] * 3 + [False], guest.js(opened))
guest = come_back([*mine, {"shade": False, "mode": "LSB", "f": 3820}], "people talking")
check("and one that is there already is used", guest.js(opened) == [["LSB", 3900, True], ["LSB", 3950, True], ["LSB", 3820, False]], guest.js(opened))
guest = come_back([*mine, {"shade": False, "mode": "LSB", "f": 3870}, {"shade": False, "mode": "LSB", "f": 3880}], "people talking")
check("with all in use one moves, and is the only one heard", len(guest.js(opened)) == 4 and [f for _, f, m in guest.js(opened) if not m] == [3820], guest.js(opened))
guest.clean("coming back")
guest = come_back([*mine, {"shade": False, "mode": "LSB", "f": 3870}, {"shade": False, "mode": "LSB", "f": 3880}], "people talking", width=390, height=844)
check("on a phone the whole door is in sight", 0 <= guest.card[0] and guest.card[1] <= guest.card[2], guest.card)

guest = door("40m", [(7.355e6, -3500, 3500, "am", None, "Beyond the band", 50), (7.02e6, -50, 50, "cw", None, None, 25)])
until(lambda: len(guest.js(offered)) and "Start" not in guest.js(offered)[0])
check("a station outside the band is not offered", guest.js(offered) and not any("Beyond" in o or "broadcast" in o for o in guest.js(offered)) and guest.js("import('/signals.js').then((m) => m.signals().length)") == 1, guest.js(offered))

guest = door("80m", [])
check("a quiet band is said to be quiet", bool(until(lambda: "quiet right now" in guest.text("#hello p"), 10)), guest.text("#hello p"))
guest.shot("door-quiet")
guest.press("#hello .go")
time.sleep(0.5)
check("and the button claims no sound", guest.js(opened) == [] and guest.text("#sound") == "Sound on", guest.text("#sound"))
SIGNALS["80m"] = [voice(3.82e6, 20)]
check("until somebody starts, and is heard", bool(until(lambda: guest.js(opened) == [["LSB", 3820, False]] and guest.text("#sound") == "Listening")), guest.js(opened))

guest = door("80m", [], usual={"fax": [3_851_500]}, unlisted=[(3.8515e6, 1500, 2300, "fax", None, None, 25)])
check("a weather chart is offered where one is sent", "weather chart" in choose(guest, "weather chart"), guest.js(offered))
check("and opens as one", guest.js(opened) == [["Weather fax", 3851.5, False]], guest.js(opened))

# Hum of a power supply, louder than anybody: at first it can't be told from a voice.
STEADY.add(3.65e6)
humming = [voice(3.65e6, 45), voice(3.7e6, 20), voice(3.82e6, 5), voice(3.9e6, 12)]
guest = door("80m", humming)
at = guest.js("document.querySelector('#hello .go').getBoundingClientRect().y")
check("the door does not lead to hum", bool(until(lambda: "3.7000" in guest.js(offered)[0], 16)) and guest.js("document.querySelector('#hello .go').getBoundingClientRect().y") == at, guest.js(offered))
choose(guest, "people talking")
went = [guest.js(opened)[0][1]]
for _ in range(4):
    guest.press("#find")
    time.sleep(0.2)
    went.append(guest.js(opened)[0][1])
check("Find a voice goes to the clear ones first, then the weak one, and never to hum", went == [3700, 3900, 3820, 3900, 3700] or went == [3700, 3900, 3820, 3700, 3900], went)
guest.js("""import('/receivers.js').then((m) => {
    // Everybody is heard well, except on 3820. Its clock runs ten times as fast.
    const real = performance.now.bind(performance), from = real(); window.stops = [];
    window.scanning = setInterval(() => {
        const now = from + (real() - from) * 10, r = m.selected;
        r.heard = { snr: r.f === 3820 ? 5 : 15, active: true, since: now };
        if (stops.at(-1)?.[0] !== r.f) stops.push([r.f, now]);
        m.tickScan(now);
        r.heard = { snr: 0, active: false, since: 0 }; // for the page's own look, whose clock is slower
    }, 20);
    m.setScan(true); })""")
stops = until(lambda: len(guest.js("stops")) >= 5 and guest.js("stops"), 25) or guest.js("stops")
guest.js("clearInterval(scanning)")
stayed = {f: round((after - since) / 1000) for (f, since), (_, after) in zip(stops[1:], stops[2:])}
check("Scan stays a while with those who are clear, not long with the weak, and never goes to hum", 3650 not in dict(stops) and 7 <= stayed.get(3820, 0) <= 11 and all(43 <= s <= 49 for f, s in stayed.items() if f != 3820) and len(stayed) > 1, (stops, stayed))
STEADY.clear()
SIGNALS.update(usually)
del BANDS[2:]

# ---------- signals say what they are ----------
hear = lambda hz, snr, mode="lsb", decoder=None, name=None: (hz, *((-50, 50) if mode == "cw" else (-2700, -200)), mode, decoder, name, snr)
marks = """[...document.querySelectorAll('.mark:not(.gone)')].map((e) => e.textContent)"""
STEADY.add(3.69e6)
crowded = [hear(3.556e6 + i * 13e3, 12 + i * 7 % 20, "cw" if i % 5 == 0 else "lsb") for i in range(10)] + [hear(3.69e6, 40), hear(3.72e6, 18), hear(3.75e6, 30, name="Test <b>net</b>")] \
    + [hear(3.77e6 + i * 9.5e3, 12 + i * 11 % 20) for i in range(19)]
fresh("owner")
SIGNALS["80m"] = crowded
station_map = Page(store='{"theme":"plain","layouts":{"80m":[]}}')
check("signals get a mark, and the strongest a word", bool(until(lambda: len([w for w in station_map.js(marks) if w]) >= 6, 14)) and 6 <= len([w for w in station_map.js(marks) if w]) <= 8 and "" in station_map.js(marks), station_map.js(marks))
check("a name beats the general word, and stays text", "Test <b>net</b>" in station_map.js(marks) and "Voice" in station_map.js(marks), station_map.js(marks))
check("then nothing has to say where to click", station_map.js("getComputedStyle(document.getElementById('empty')).display") == "none")
hum = "[...document.querySelectorAll('.mark')].some((e) => Math.abs(e.getBoundingClientRect().x + (e.classList.contains('left') ? e.offsetWidth - 8 : 8) - %f) < 6)"
time.sleep(4)
check("hum gets no mark, however strong", not station_map.js(hum % station_map.x_of(3688.55)) and station_map.js(hum % station_map.x_of(3748.55)), station_map.js(marks))
station_map.shot("names")
crowd = [{"freq_hz": 3_861_000, "mode": "lsb", "decoder": None, "count": 3}, {"freq_hz": 3_580_400, "mode": "cw", "decoder": "psk31", "count": 1}, {"freq_hz": 3_752_000, "mode": "lsb", "decoder": None, "count": 2}]
overlaps = """(() => {
    const all = [...document.querySelectorAll('.mark,.probe .hd,#others button,#dial em')].filter((e) => e.checkVisibility()).map((e) => [e.className || e.localName, e.textContent, e.getBoundingClientRect()]), bad = [];
    all.forEach(([a, w, p], i) => all.slice(i + 1).forEach(([b, v, q]) => { if ((a + b).includes('mark') && p.left < q.right && q.left < p.right && p.top < q.bottom && q.top < p.bottom) bad.push([w, v]); }));
    const { width } = document.getElementById('scope').getBoundingClientRect();
    return [bad, all.filter(([a, , b]) => a.includes('mark') && (b.left < 0 || b.right > width)).length, all.filter(([a]) => a.includes('mark')).length]; })()"""
station_map.js("import('/receivers.js').then((m) => { m.add({ shade: false, mode: 'LSB', f: 3720 }); m.add({ shade: false, mode: 'LSB', f: 3808 }); })")
session(server).text("tuned", spots=crowd)
for wide_, tall_ in ((1440, 900), (1024, 560), (820, 900), (390, 844)):
    station_map.call("Emulation.setDeviceMetricsOverride", width=wide_, height=tall_, deviceScaleFactor=1, mobile=False)
    time.sleep(1.2)
    seen = station_map.js(overlaps)
    station_map.shot(f"names-{wide_}")
    check(f"at {wide_} pixels names touch neither each other nor a tag or another listener", seen[:2] == [[], 0] and seen[2] >= 3, seen)
    station_map.js("import('/view.js').then((v) => v.look(3700, 90))")
    time.sleep(0.6)
    near = station_map.js(overlaps)
    check("nor when zoomed in", near[:2] == [[], 0] and near[2] >= 2, near)
    station_map.js("import('/view.js').then((v) => v.showAll())")
station_map.call("Emulation.setDeviceMetricsOverride", width=1440, height=900, deviceScaleFactor=1, mobile=False)
time.sleep(1)
cost = station_map.js("""Promise.all([import('/labels.js'), import('/view.js')]).then(([l, v]) => { const all = [];
    for (let i = 0; i < 60; i++) { v.look(3560 + i, 200); const from = performance.now(); for (let k = 0; k < 5; k++) l.drawMarks(); all.push((performance.now() - from) / 5); }
    v.showAll(); return Math.min(...all); })""")
check("30 names cost next to nothing in a frame", cost < 1, cost)
station_map.clean("names on the band")

# One that wobbles, one that stops, and data between them.
SIGNALS["80m"] = [hear(3.6e6, 25), hear(3.8e6, 22), hear(3.9e6, 28, "cw"), hear(3.65e6, 20, "cw", "psk31")]
fresh("owner")
still = Page(store='{"theme":"plain","layouts":{"80m":[]}}')
until(lambda: len(still.js(marks)) == 4, 12)
check("each kind is called by its name", sorted(still.js(marks)) == ["Morse", "PSK31", "Voice", "Voice"], still.js(marks))
until(lambda: still.count(".mark.talks"))
check("a mark breathes while someone talks", still.js("[...document.querySelectorAll('.mark.talks svg')].map((e) => getComputedStyle(e).animationName)[0]") == "breathe")
still.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}])
check("but not for those who want no motion", bool(until(lambda: still.count(".mark.talks"), 6)) and still.js("[...document.querySelectorAll('.mark svg')].every((e) => getComputedStyle(e).animationName === 'none')"))
still.call("Emulation.setEmulatedMedia", features=[])
still.js("import('/view.js').then((v) => v.look(3580, 60))")
time.sleep(0.6)
still.js("""import('/signals.js').then((m) => { window.spots = new Set(); window.heardAt = new Set();
    window.watching = setInterval(() => { for (const s of m.signals()) if (Math.abs(s.f - 3600) < 1) heardAt.add(Math.round(s.f * 10));
        const e = [...document.querySelectorAll('.mark')].sort((a, b) => a.getBoundingClientRect().x - b.getBoundingClientRect().x)[0]; spots.add(e.getBoundingClientRect().x); }, 50); })""")
for k in range(9):
    SIGNALS["80m"][0] = hear(3.6e6 + (300 if k % 2 else -300), 25)
    time.sleep(1)
held = still.js("(clearInterval(watching), [[...spots], [...heardAt]])")
check("a name stays put while its signal wobbles by 300 Hz", len(held[0]) == 1 and len(held[1]) >= 2, held)
SIGNALS["80m"][0] = hear(3.6008e6, 25)
moved = still.js("window.spots.values().next().value")
check("and follows one that has really moved", bool(until(lambda: still.js("Math.min(...[...document.querySelectorAll('.mark')].map((e) => e.getBoundingClientRect().x))") >= moved + 9, 14)))
still.js("import('/view.js').then((v) => v.showAll())")
time.sleep(0.5)
del SIGNALS["80m"][1]
check("a name fades when its signal is gone", bool(until(lambda: still.count(".mark.gone") == 1, 8)), still.js(marks))
check("and then leaves", bool(until(lambda: still.count(".mark") == 3, 14)), still.count(".mark"))

# By hand and by keyboard.
SIGNALS["80m"] = [hear(3.6e6, 25), hear(3.8e6, 22), hear(3.812e6, 14), hear(3.9e6, 28, "cw")]
until(lambda: sorted(still.js(marks)) == ["", "Morse", "Voice", "Voice"] or sorted(still.js(marks)) == ["Morse", "Voice", "Voice", "Voice"], 16)
word = still.js("(() => { const e = [...document.querySelectorAll('.mark')].sort((a, b) => a.getBoundingClientRect().x - b.getBoundingClientRect().x)[0], b = e.lastChild.getBoundingClientRect(); return [b.right - 4, b.y + 8] })()")
still.mouse("mouseReleased", *word)
still.call("Input.dispatchMouseEvent", type="mouseMoved", x=word[0], y=word[1])
time.sleep(0.2)
column = still.js("(() => { const b = document.getElementById('hover').getBoundingClientRect(); return [b.width > 0, b.left, b.right, document.getElementById('tip').textContent, document.querySelectorAll('.mark.on').length] })()")
check("pointing at a name lights its column", column[0] and column[2] < word[0] and "3.6000" in column[3] and column[4] == 1, (column, word))
still.click(*word)
check("and a click opens it", bool(until(lambda: still.js(opened) == [["LSB", 3600, False]])), still.js(opened))
still.js("import('/receivers.js').then((m) => m.clearReceivers())")
still.press("#sound")  # P is for those who hear something
still.js("document.getElementById('scope').focus()")
time.sleep(0.4)
for _ in range(2):
    still.key("PageDown")
spoken = until(lambda: "3.800" in still.text("#say") and still.text("#say"), 3)
check("Page Down goes from signal to signal and says which", spoken in ("Voice, 3.800 megahertz, strong", "Voice, 3.800 megahertz, clear"), still.text("#say"))
check("politely", still.js("document.getElementById('say').getAttribute('role')") == "status" and still.js("getComputedStyle(document.getElementById('hover')).display") == "block")
still.shot("by-keys")
receivers = len(session(server).receivers)
still.key("p", up=False)
check("P plays it while held", bool(until(lambda: [r["spec"]["freq_hz"] for r in list(session(server).receivers.values())[receivers:]] == [3_800_000], 2)))
still.call("Input.dispatchKeyEvent", type="keyUp", key="p", windowsVirtualKeyCode=80)
until(lambda: len(session(server).receivers) == receivers)
still.key("Enter")
check("Enter opens it", bool(until(lambda: still.js(opened) == [["LSB", 3800, False]])), still.js(opened))
still.key("PageUp")
check("Page Up goes back down the band", bool(until(lambda: "3.600" in still.text("#say"), 3)), still.text("#say"))
still.key("PageUp")
check("and around", bool(until(lambda: "Morse, 3.900" in still.text("#say"), 3)), still.text("#say"))
twice = "(() => { const at = [...document.querySelectorAll('.mark')].map((e) => Math.round(e.getBoundingClientRect().x)); return at.filter((x, n) => at.some((y, m) => m < n && Math.abs(x - y) < 6)).length })()"
placed = still.count(".mark")
for back in (20, 0, 20, 0):
    still.js(f"import('/clock.js').then((m) => m.seek({back}))")
    time.sleep(0.6)
until(lambda: still.count(".mark"))
time.sleep(1)
check("going back and to live again leaves no name behind", still.js(twice) == 0 and still.count(".mark") <= placed, [still.count(".mark"), placed])
still.js("(() => { const until = performance.now() + 5600; while (performance.now() < until); })()")
time.sleep(1.5)
check("nor does a page that stood still", still.js(twice) == 0 and still.count(".mark") <= placed, [still.count(".mark"), placed])
still.js("document.getElementById('words').click()")
check("nothing is drawn with the words switched off", still.count(".mark") == 0)
still.js("import('/receivers.js').then((m) => m.clearReceivers())")
check("and then the help is back", still.js("import('/windows.js').then(() => { document.getElementById('empty').hidden = false; return getComputedStyle(document.getElementById('empty')).display; })") != "none")
still.key("PageUp")
check("the keyboard finds signals all the same", bool(until(lambda: "3.812" in still.text("#say"), 3)), still.text("#say"))
still.js("document.getElementById('words').click()")

# ---------- the one you hear is lit ----------
still.js("import('/receivers.js').then((m) => { m.add({ shade: false, mode: 'LSB', f: 3800 }); return import('/view.js') }).then((v) => v.look(3780, 40))")
tint = "getComputedStyle(document.querySelector('.probe .pb')).backgroundColor"
fresh_tint = still.js("document.querySelector('.probe').classList.contains('fresh')")
clear = until(lambda: still.js(tint) == "rgba(0, 0, 0, 0)", 4)
check("after a moment nothing lies over the voice you hear", fresh_tint and bool(clear), still.js(tint))
edges = still.js("(() => { const q = (s) => document.querySelector(s).getBoundingClientRect(), pb = q('.probe .pb'), br = q('.probe .br'), dial = q('#dial'); return [Math.abs(pb.left - br.left), Math.abs(pb.right - br.right), br.top > dial.top && br.bottom <= dial.bottom, pb.width] })()")
check("a bracket on the scale shows how wide it is", max(edges[:2]) < 1 and edges[2] and 90 < edges[3] < 105, edges)
lit = still.js("""(() => { const s = document.getElementById('stage'), pb = document.querySelector('.probe .pb').getBoundingClientRect(), w = s.getBoundingClientRect().width;
    const stops = getComputedStyle(s).backgroundImage.match(/[\\d.]+%/g).map((v) => parseFloat(v) / 100 * w); return [getComputedStyle(s).opacity, Math.abs(stops[2] - pb.left), Math.abs(stops[3] - pb.right)]; })()""")
check("and the band around it steps back", lit[0] == "1" and max(lit[1:]) < 2, lit)
grip = still.middle(".probe .hd")
still.mouse("mousePressed", *grip)
still.mouse("mouseMoved", grip[0] + 40, grip[1])
time.sleep(0.6)
check("the tint comes back in the hand", still.js(tint) != "rgba(0, 0, 0, 0)", still.js(tint))
still.shot("lit-held")
still.mouse("mouseReleased", grip[0] + 40, grip[1])
rid = still.js("import('/receivers.js').then((m) => m.receivers[0].rid)")
for _ in range(9):  # until the peak of what the page guessed before is over
    session(server).text("levels", levels=[{"id": rid, "snr_db": 16.2, "active": True}])
    time.sleep(0.2)
meter = until(lambda: "16 dB over the noise" == still.js("document.querySelector('.pan header').title") and still.js("document.querySelector('.me i').style.transform"), 2)
session(server).text("levels", levels=[{"id": rid, "snr_db": 4, "active": True}])
time.sleep(0.5)
after = still.js("[...document.querySelector('.me').children].map((e) => e.style.transform)")
check("the line under the title fills with the strength, and its peak lingers", meter == "scaleX(0.405)" and after == ["scaleX(0.1)", "translateX(40.5%)"], (meter, after))
still.shot("lit")
still.js("import('/receivers.js').then((m) => m.receivers[0].q('.cl').click())")
check("with nothing open the whole band is bright again", bool(until(lambda: still.js("getComputedStyle(document.getElementById('stage')).opacity") == "0", 3)))
still.clean("names and light")
STEADY.clear()
SIGNALS.update(usually)

# ---------- the fifth click, and frequencies as people type them ----------
fresh("owner")
desk = Page(store=plain)
until(lambda: desk.count(".pan") == 2)
start = [["LSB", f, False] for f in (3610, 3630, 3650, 3670)]
desk.js("import('/receivers.js').then((m) => { m.clearReceivers(); for (const f of [3610, 3630, 3650, 3670]) m.add({ shade: false, mode: 'LSB', f }); })")
until(lambda: len(session(server).receivers) == 4)
place = desk.js("[...document.querySelectorAll('.pan')].at(-1).offsetLeft")
desk.click(desk.x_of(3580.4), 300)
check("with all receivers in use, a click moves the selected one", bool(until(lambda: desk.js(opened) == start[:3] + [["PSK31", 3580.4, True]])) and desk.text("#toast span") == "Moved receiver D", (desk.js(opened), desk.text("#toast span")))
check("which reads there", bool(until(lambda: any(r["decoder"] == "psk31" for r in session(server).receivers.values()))) and len(session(server).receivers) == 4)
desk.shot("moved")
desk.press("#toast button")
check("and Undo brings it back", bool(until(lambda: desk.js(opened) == start and all(r["decoder"] is None for r in session(server).receivers.values()))) and desk.js("[...document.querySelectorAll('.pan')].at(-1).offsetLeft") == place, desk.js(opened))
desk.js("import('/receivers.js').then((m) => { m.receivers[0].lock = true; m.receivers[3].q('.rc').click(); })")
desk.click(desk.x_of(3818.6), 300)
check("never one that is locked or recording", bool(until(lambda: desk.js(opened) == [start[0], ["LSB", 3820, False], *start[2:]])), desk.js(opened))
desk.js("import('/receivers.js').then((m) => { for (const r of m.receivers) r.lock = true; })")
desk.click(desk.x_of(3898.6), 300)
check("and with none to spare it says so", bool(until(lambda: "Four receivers are running" in desk.text("#toast span"))) and desk.count(".pan") == 4 and ["LSB", 3900, False] not in desk.js(opened), desk.text("#toast span"))

desk.js("import('/receivers.js').then((m) => { m.clearReceivers(); m.add({ shade: false, mode: 'LSB', f: 3820 }); })")


def type_in(words):
    desk.js(f"(() => {{ const i = document.querySelector('.pan .fr'); i.focus(); i.value = {words!r}; i.blur(); i.dispatchEvent(new Event('change')) }})()")
    time.sleep(0.15)
    return desk.js(opened)[0][:2]


wanted = {"3860": ["LSB", 3860], "3,860.5": ["LSB", 3860.5], "3.71": ["LSB", 3710], "3,72": ["LSB", 3720], "3885 am": ["AM", 3885], "3.7 MHz lsb": ["LSB", 3700], "3570 morse": ["CW", 3570], "3900.5khz ssb": ["LSB", 3900.5]}
read = {words: type_in(words) for words in wanted}
check("a receiver's field reads what Go to reads", read == wanted, {w: read[w] for w in wanted if read[w] != wanted[w]})
check("nonsense changes nothing", type_in("hello") == ["LSB", 3900.5] and type_in("12") == ["LSB", 3900.5] and desk.js("document.querySelector('.pan .fr').value") == "3.9005" and "covers" in desk.text("#toast span"), (desk.js(opened), desk.text("#toast span")))
type_in("7030 cw")
ready = desk.text("#goto .hits button")
check("a frequency on another band is ready in Go to, and the radio stays", ready == "7.0300 MHz CWMoves the radio to 40 m" and desk.text("#bands [aria-pressed=true]") == "80 m" and desk.js(opened) == [["LSB", 3900.5, False]], ready)
desk.shot("other-band")
desk.key("Enter")
check("Enter goes there", bool(until(lambda: desk.text("#bands [aria-pressed=true]") == "40 m" and ["CW", 7030, False] in [[m, f, False] for m, f, _ in desk.js(opened)])), desk.js(opened))
desk.js("import('/go-to.js').then((m) => m.openGoTo('80m'))")
check("a band needs no space in its name", desk.text("#goto .hits button") == "80 mMoves the radio to 80 m", desk.text("#goto .hits"))
desk.key("Escape")
desk.clean("the fifth click and typed frequencies")

# ---------- phone and themes ----------
fresh("owner")
phone = Page(width=400, height=850, store=plain)
until(lambda: phone.count(".pan") == 2)
time.sleep(2)
check("nothing sticks out at 400 pixels", phone.js("document.documentElement.scrollWidth <= innerWidth"), phone.js("document.documentElement.scrollWidth"))
phone.shot("phone")
for wide, high in ((2560, 1440), (3840, 2160)):
    phone.call("Emulation.setDeviceMetricsOverride", width=wide, height=high, deviceScaleFactor=1, mobile=False)
    time.sleep(1)
    print(f"     {phone.js(paint_time):.1f} ms for a full redraw at {wide} x {high}")
phone.clean("phone")
if options.themes:
    themed = Page(store='{"theme":"e13"}')
    until(lambda: themed.count(".pan") == 2)
    themed.widen()
    until(lambda: themed.count(".pan.framed") == 2)
    check("the e13 frames load", themed.count(".pan.framed") == 2 and themed.count(".part") > 10)
    time.sleep(2)
    themed.shot("e13")
    stick = themed.js("[...document.querySelectorAll('.pan.sel .part')].find((p) => p.title === 'Lock the frequency').click()")
    themed.press("#find")
    check("a locked receiver stays put", themed.count("[aria-pressed=true].part") == 1)
    themed.widen()  # another receiver may have come up, and a small one has no frame
    themed.js("(() => { const p = [...document.querySelectorAll('.pan.sel .part')].find((p) => p.title.startsWith('Minimize')); p.click(); })()")
    check("minimize puts a window into its tag", themed.count(".probe.icon") == 1)
    tag = themed.middle(".probe.icon .hd")
    themed.click(*tag)
    check("and its tag opens it again", themed.count(".probe.icon") == 0)
    themed.js("(() => { const s = document.getElementById('theme'); s.value = 'olde-black'; s.dispatchEvent(new Event('change')); })()")
    time.sleep(1)
    themed.shot("olde-black")
    themed.clean("themes")

finish()
