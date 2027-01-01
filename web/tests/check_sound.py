"""The mixer, under a clock of its own: the real web/mixer-worklet.ts is given frames at
exact moments, so that what a lost or late frame does can be told without luck."""
import standin
from browser import *

MIXER = (standin.page() / "mixer-worklet.js").read_text()
TRIAL = """(() => {
    const sampleRate = 48000;
    let Mixer;
    class AudioWorkletProcessor { constructor() { this.port = { postMessage() {} }; } }
    const registerProcessor = (_, found) => { Mixer = found; };
    %s;
    /** Twenty seconds of a tone and a little more, 25 frames a second, each up to `late` ms late. From second ten `lose` frames are lost,
     *  or all come `early` ms sooner. With `lots` they come together, once in so many ms. */
    function run({ lose = 0, late = 0, phase = 0, seed = 1, stall = 0, early = 0, lots = 0 }) {
        const mixer = new Mixer(), say = (m) => mixer.port.onmessage({ data: m });
        const random = () => (seed = seed * 48271 %% 2147483647) / 2147483647;
        say({ type: 'open', id: 1, rate: 12000 });
        say({ type: 'level', id: 1, left: 1, right: 0 });
        const voice = mixer.voices.get(1), L = new Float32Array(128), R = new Float32Array(128);
        const arrivals = []; let last = 0;
        for (let k = 0, lost = 0; k < 540; k++) {
            if (k >= 250 && k < 250 + lose) { lost += 480; continue; }
            const samples = new Float32Array(480).map((_, i) => .5 * Math.sin(2 * Math.PI * 440 * (k * 480 + i) / 12000));
            last = Math.max(last, phase + k * 40 + random() * late + (k >= 250 && k < 260 ? Math.max(0, stall - (k - 250) * 40) : 0));
            if (k >= 250) last = Math.max(arrivals.at(-1)[0], last - early);
            if (lots) last = Math.ceil((k * 40 + phase) / lots) * lots;
            arrivals.push([last, { type: 'samples', id: 1, samples, lost, jump: k === 0 }]);
            lost = 0;
        }
        let quiet = 0, longest = 0, step = 0, was = 0, low = 1, before = 0, loud = 0;
        for (let block = 0; block < 20000 / (128 / 48); block++) {
            const now = block * 128 / 48;
            while (arrivals.length && arrivals[0][0] <= now) say(arrivals.shift()[1]);
            L.fill(0); R.fill(0);
            mixer.process([], [[L, R]]);
            if (now > 5000 && now < 9900) before = voice.dropouts;
            if (now > 8000 && now < 19000) {
                low = Math.min(low, voice.waiting);
                loud = Math.max(...L.map(Math.abs));
                quiet = loud < .1 ? quiet + 128 / 48 : 0; longest = Math.max(longest, quiet);
                for (const s of L) { step = Math.max(step, Math.abs(s - was)); was = s; }
            } else was = L[127];
        }
        return { dropouts: voice.dropouts - before, quiet: longest, step, low: low * 1000, waiting: voice.waiting * 1000 };
    }
    const many = (what) => { const all = []; for (let n = 0; n < 60; n++) all.push(run({ ...what, phase: n * .67, seed: 1 + n * 7919 }));
        const of = (k) => all.map((r) => r[k]); return { dropouts: of('dropouts').filter((d) => d > 0).length, quiet: Math.max(...of('quiet')), step: Math.max(...of('step')), low: Math.min(...of('low')), waiting: Math.max(...of('waiting')) }; };
    return %s;
})()"""


def trial(**what):
    """The worst of 60 runs that differ in when the first frame comes and how uneven the rest are."""
    return page.js(TRIAL % (MIXER, f"many({json.dumps(what)})"))


fresh("owner")
page = Page(store='{"theme":"plain"}')
steady = trial()
print(f"     played without trouble the tone moves by at most {steady['step']:.4f} from sample to sample")
for name, what, quiet in (
    ("frames that come up to 40 ms late are not heard", dict(late=40), 0),
    ("nor is one lost frame", dict(lose=1, late=40), 0),
    ("two lost frames in a row leave only a short hole, and no dropout", dict(lose=2, late=20), 25),
    ("four leave the hole they are", dict(lose=4, late=20), 110),
):
    found = trial(**what)
    # Everything after the loss keeps its place in time, so the wait doesn't grow.
    check(name, found["dropouts"] == 0 and found["quiet"] <= quiet and found["waiting"] < 150, found)
    check("  without a click", found["step"] < steady["step"] * 1.1, found)
for stall, quiet, waiting in ((150, 25, 200), (300, 170, 330)):
    found = trial(stall=stall)
    check(f"after nothing came for {stall} ms the sound goes on, with more held ready", found["dropouts"] == 60 and found["quiet"] < quiet and 150 < found["waiting"] < waiting, found)
    check("  without a click", found["step"] < steady["step"] * 1.1, found)
found = trial(early=600, late=20)
check("when too much sound waits the player catches up to its usual reserve", found["waiting"] < 200 and found["dropouts"] == 0 and found["quiet"] == 0, found)
check("  without a click", found["step"] < steady["step"] * 1.1, found)
found = trial(early=1500, late=20)
check("a second and a half of it is no different", found["waiting"] < 200 and found["dropouts"] == 0 and found["step"] < steady["step"] * 1.1, found)
found = trial(early=200, late=20)
check("a little too much is only played a little faster", 200 < found["waiting"] < 330 and found["dropouts"] == 0 and found["step"] < steady["step"] * 1.1, found)
# One of the 60 runs dry once here even when nothing is ever left out.
found = trial(lots=800)
check("sound that comes in lots is not taken for too much", found["dropouts"] <= 1 and found["quiet"] == 0, found)

STEREO = """(() => {
    const sampleRate = 48000;
    let Mixer;
    class AudioWorkletProcessor { constructor() { this.port = { postMessage() {} }; } }
    const registerProcessor = (_, found) => { Mixer = found; };
    %s;
    /** Six seconds: a tone in the middle and another, with which the left has all of it and the right none. Between the
     *  third and fourth second there is one channel, and one frame is lost near the end. */
    const mixer = new Mixer(), say = (m) => mixer.port.onmessage({ data: m });
    const run = (wide, left, right) => {
        say({ type: 'open', id: 1, rate: 48000 });
        say({ type: 'level', id: 1, left, right, wide });
        const L = new Float32Array(128), R = new Float32Array(128), out = { left: [], right: [] };
        let k = 0, lost = 0;
        for (let block = 0; block < 6 * 375; block++) {
            while (k * 40 <= block * 128 / 48) {
                const both = k < 75 || k >= 100;
                if (k === 130) { lost = 1920; k++; continue; }
                const tone = () => new Float32Array(1920).map((_, i) => .4 * Math.sin(2 * Math.PI * 500 * (k * 1920 + i) / 48000));
                const side = both ? tone() : null;
                if (side && k === 100) side.forEach((s, i) => { side[i] = s * Math.min(1, i / 480); });
                say({ type: 'samples', id: 1, samples: tone(), side, lost, jump: k === 0 });
                k++; lost = 0;
            }
            L.fill(0); R.fill(0);
            mixer.process([], [[L, R]]);
            out.left.push(...L); out.right.push(...R);
        }
        const loud = (x, from, to) => { let most = 0; for (let i = from * 48000 | 0; i < to * 48000; i++) most = Math.max(most, Math.abs(x[i])); return most; };
        const step = (x) => { let most = 0; for (let i = 48000; i < x.length; i++) most = Math.max(most, Math.abs(x[i] - x[i - 1])); return most; };
        return { apart: [loud(out.left, 1.5, 2.5), loud(out.right, 1.5, 2.5)], one: [loud(out.left, 3.4, 3.9), loud(out.right, 3.4, 3.9)], again: [loud(out.left, 4.5, 5), loud(out.right, 4.5, 5)], after: [loud(out.left, 5.6, 5.9), loud(out.right, 5.6, 5.9)], step: step(out.left) };
    };
    return [run(1, 1, 1), run(0, 1, 0)];
})()"""
wide, aside = page.js(STEREO % MIXER)
near = lambda pair, left, right: abs(pair[0] - left) < .02 and abs(pair[1] - right) < .02
check("two channels come out left and right", near(wide["apart"], .8, 0) and near(wide["again"], .8, 0), wide)
check("one comes out of both sides", near(wide["one"], .4, .4), wide)
check("a lost frame doesn't mix them up", near(wide["after"], .8, 0), wide)
# 500 Hz at .8 moves by .0524 from one sample to the next.
check("  all without a click", wide["step"] < .06, wide)
check("a receiver placed at one side has all of it there", near(aside["apart"], .4, 0) and near(aside["one"], .4, 0), aside)
page.clean("the sound trials")

# ---------- what the page gives the mixer ----------
# Every piece of sound on its way there: whether something unrelated went before it, and how much was lost.
given = Page(store='{"theme":"plain","layouts":{"80m":[{"shade":false,"mode":"LSB","f":3700}]}}', before="""window.pieces = [];
    const post = MessagePort.prototype.postMessage;
    MessagePort.prototype.postMessage = function (m, ...more) { if (m?.type === 'samples') pieces.push([m.jump, m.lost]); return post.call(this, m, ...more); };""")
until(lambda: given.count(".pan") == 1)
state = lambda: given.js("document.getElementById('sound').ariaPressed")
coming = lambda: given.js("import('/audio.js').then((a) => import('/receivers.js').then((r) => a.soundOf(r.receivers[0].rid)?.written ?? 0))")
given.press("#sound")
check("the mixer gets the sound", bool(until(lambda: given.js("pieces.length") > 10)), given.js("pieces.length"))
given.press("#sound")
until(lambda: state() == "false")
time.sleep(0.3)
given.js("pieces.length = 0")
before = coming()
time.sleep(2)
check("while it is off nothing piles up there, though more comes", coming() - before > 12000 and given.js("pieces.length") == 0, [coming() - before, given.js("pieces.length")])
given.press("#sound")
check("and what comes after that is not joined to what it had", bool(until(lambda: given.js("pieces.length") > 10)) and given.js("pieces.slice(0, 3)") == [[True, 0], [False, 0], [False, 0]], given.js("pieces.slice(0, 3)"))
given.clean("the sound of the page")
broken = Page(store='{"theme":"plain","volume":60}', before="AudioWorklet.prototype.addModule = () => Promise.reject(new Error('The line broke.'));")
until(lambda: broken.js("document.getElementById('sound').textContent") == "Listen")
broken.press("#sound")
until(lambda: broken.said() == "The line broke.")
time.sleep(0.6)  # or what is saved at the start would take it along
broken.js("(() => { const i = document.getElementById('vol'); i.value = 20; i.dispatchEvent(new Event('input', { bubbles: true })); })()")
check("where the sound could not start, the volume can still be set", bool(until(lambda: broken.js("JSON.parse(localStorage.cqusdr).volume") == 20, 2)), broken.js("localStorage.cqusdr"))
broken.clean("a sound that could not start")
finish()
