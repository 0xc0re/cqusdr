"""The quiet background: noise that differs along the band is leveled, stations are not taken for noise, and signals keep their colors."""
from browser import *

fresh("owner")
page = Page(store='{"theme":"plain","captions":false,"layouts":{"80m":[]}}', width=1100, height=700)
until(lambda: page.count("#dial span"))
page.js("""Promise.all(['ground', 'state', 'tones', 'history', 'waterfall'].map((p) => import(document.querySelector('script[type=module]').src.replace('/main.js', `/${p}.js`))))
    .then(([g, s, o, h, w]) => { Object.assign(window, { g, s, o, h, w }); })""")
# Rows of a band from 1000 to 2000 kHz with 1000 columns, whose noise rises by 14 levels towards one end, and a station 150 kHz wide.
LEARN = """(slope, station) => { g.forgetGround(); let seed = 1; const rnd = () => (seed = seed * 16807 % 2147483647) / 2147483647;
    window.row = () => { const levels = new Uint8Array(1000); for (let x = 0; x < 1000; x++) levels[x] = 60 + slope * x / 1000 + (rnd() + rnd() + rnd() - 1.5) * 8 + (station && x > 400 && x < 550 ? 45 : 0); return { lo: 1000, hi: 2000, levels, shift: 0 }; };
    let again = 0; for (let n = 0; n < 1000; n++) again += g.learnGround(row());
    const out = new Float32Array(1000).fill(0), sums = new Float32Array(1000);
    for (let n = 0; n < 40; n++) { out.set(row().levels); g.level(out, 1000, 1); for (let x = 0; x < 1000; x++) sums[x] += out[x] / 40; }
    const mean = (a, b) => { let t = 0; for (let x = a; x < b; x++) t += sums[x]; return +(t / (b - a)).toFixed(1); };
    return [mean(0, 100), mean(300, 390), mean(420, 530), mean(600, 700), mean(900, 1000), again]; }"""
flat = page.js(f"({LEARN})(0, false)")
check("even noise stays as it is", max(flat[:5]) - min(flat[:5]) < 2.5, flat)
slope = page.js(f"({LEARN})(14, false)")
check("noise that rises along the band is brought to one level", max(slope[:5]) - min(slope[:5]) < 5, slope)
check("and that is no reason to draw again and again", slope[5] <= 3, slope)
wide = page.js(f"({LEARN})(14, true)")
check("a broad station is not taken for noise", wide[2] - wide[1] > 38, wide)
part = page.js("(() => { const a = new Float32Array(100).fill(80), b = new Float32Array(1000).fill(80); g.level(a, 1900, 1); g.level(b, 1000, 1); return Math.max(...a.map((v, x) => Math.abs(v - b[900 + x]))); })()")
check("a part of the band is leveled as all of it is", part < 0.01, part)
page.js("g.forgetGround()")
until(lambda: page.js("o.floorNow() > 0"))
tone = "(on) => { s.store.ground = on; o.useRamp(); const f = o.floorNow(); return [3, 8, 60, 90].map((d) => +o.strength(f + d).toFixed(3)); }"
quiet, plain = page.js(f"({tone})(true)"), page.js(f"({tone})(false)")
check("static gets darker", quiet[0] < plain[0] * .6 and quiet[1] < plain[1] * .75, (quiet, plain))
check("signals keep their color, within a shade", plain[2] - quiet[2] < .06 and plain[3] - quiet[3] < .06, (quiet, plain))
check("and nothing stronger gets darker than something weaker", page.js("(() => { s.store.ground = true; o.useRamp(); let last = -1; for (let v = 0; v < 256; v++) { const n = o.strength(v); if (n < last) return false; last = n; } return true; })()"))
page.settings("look")
until(lambda: page.count("#set [role=switch][aria-label='Quiet background']"))
page.turn("Quiet background")
check("it can be switched off, and that is remembered", bool(until(lambda: page.js("JSON.parse(localStorage.getItem('cqusdr')).ground") is False)))
page.clean("the quiet background")
finish()
