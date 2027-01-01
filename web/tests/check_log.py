"""Taking the logbook along: an ADI file that is read back by the rules of ADIF, a table, and what is left out and why."""
import re

from browser import *

# From https://adif.org, version 3.1.8: the modes used here, with those of their submodes that are.
MODES = {"AM": "", "CONTESTI": "", "CW": "", "DIGITALVOICE": "C4FM,DMR,DSTAR,FREEDV,M17", "DOMINO": "DOM8,DOM11,DOM16,DOM22", "FAX": "", "FM": "", "FT8": "", "HELL": "FSKH105,FSKH245,HELL80",
         "JT65": "", "JT9": "", "MFSK": "FST4,FST4W,FT4,JS8,MFSK16,MFSK32,Q65", "MSK144": "", "MT63": "", "OLIVIA": "OLIVIA 8/250,OLIVIA 8/500,OLIVIA 16/500,OLIVIA 16/1000,OLIVIA 32/1000", "PKT": "",
         "PSK": "PSK31,PSK63,PSK125,QPSK31,QPSK63,QPSK125", "RTTY": "", "SSB": "LSB,USB", "SSTV": "", "THOR": "THOR16", "THRB": "THRBX1,THRBX2,THRBX4,THROB1,THROB2,THROB4", "TOR": "NAVTEX,SITORB", "WSPR": ""}


def read(words):
    """As a logging program does it: whatever a length covers is a value, whatever it says. Gives the header and the records."""
    parts, now, at = [], {}, words.index("<")
    while (at := words.find("<", at)) >= 0:
        end = words.index(">", at)
        name, _, length = words[at + 1:end].partition(":")
        at = end + 1
        if name in ("EOH", "EOR"):
            parts.append(now)
            now = {}
            continue
        assert name not in now, f"{name} twice"
        now[name] = words[at:at + int(length)]
        at += int(length)
        assert words[at:at + 1] in (" ", "\r"), f"{name} is longer than it says"
    assert not now, "something after the last record"
    return parts[0], parts[1:]


def start(log, **more):
    fresh("visitor", features=["world"])  # or what the tab before still has would be brought in
    page = Page(store=json.dumps({"theme": "plain", "layouts": {"80m": []}, "log": log}), **more)
    until(lambda: page.count("#dial span"))
    page.js("Promise.all(['adif', 'modes', 'heard', 'state', 'clock', 'util', 'receivers'].map((n) => import(`/${n}.js`))).then(([a, o, h, s, c, u, m]) => { Object.assign(window, { a, o, h, s, c, u, m }); })")
    page.js("window.files = []; const make = URL.createObjectURL; URL.createObjectURL = (b) => { b.text().then((t) => files.push({ text: t })); return make.call(URL, b); }; HTMLAnchorElement.prototype.click = function () { files.push({ name: this.download }); }; 0")
    page.js("document.querySelector('#hello .go')?.click()")
    page.js("document.getElementById('log').click()")
    return page


def saved(page, button):
    """Press it, and give the name and the text of the file."""
    page.js("files.length = 0; document.getElementById('toast').style.display = 'none'")
    page.press(f"#lg .sorts button:nth-child({button})")
    until(lambda: page.js("files.length") == 2, 1)
    files = page.js("files")
    return next((f["name"] for f in files if "name" in f), None), next((f["text"] for f in files if "text" in f), None)


written = lambda page, entry: read(page.js(f"a.adif([{json.dumps(entry)}]).text"))[1]
BASE = {"d": "2026-01-31", "t": "12:00", "f": "3.7000", "m": "LSB", "n": "N0CALL"}

page = start([])

# ---------- modes ----------
names = page.js("[...new Set([...Object.keys(o.MODES), ...h.NAMES.values()])]")
exact, kind, none = page.js("[a.EXACT, a.KIND, a.NONE]")
check("every mode has one of ADIF, or is among those that have none", all((n in exact) + (n in kind) + (n in none) == 1 for n in names), [n for n in names if (n in exact) + (n in kind) + (n in none) != 1])
check("and no other is named", not ({*exact, *kind, *none} - {*names}), {*exact, *kind, *none} - {*names})
for name in names:
    record = written(page, {**BASE, "m": name})[0]
    mode, submode, told = record.get("MODE"), record.get("SUBMODE"), record["NOTES"] == f"Mode: {name}. N0CALL"
    good = mode is None and submode is None if name in none else mode in MODES and (submode is None or submode in MODES[mode].split(","))
    check(f"{name} is {submode or mode or 'only in the notes'}", good and told == (name not in exact), record)
check("a mode nobody knows is told in the notes", written(page, {**BASE, "m": "constructor"})[0]["NOTES"] == "Mode: constructor. N0CALL" and "MODE" not in written(page, {**BASE, "m": "constructor"})[0])

# ---------- what is a call sign ----------
for words, call in (("K1ABC", "K1ABC"), ("k1abc loud", "K1ABC"), ("N0CALL, very weak", "N0CALL"), ("N0CALL.", "N0CALL"), ("F/K1ABC/P 59", "F/K1ABC/P"), ("3DA0XX", "3DA0XX"), ("4X1XX", "4X1XX"), ("K1ABC-9", "K1ABC"),
                    ("NØCALL loud", "N0CALL"), ("nøcall", "N0CALL"), ("K1ABC!", "K1ABC"), ("K1ABC(59)", "K1ABC"), ("K1ABC?", ""), ("C4FM noise", ""), ("J3E", ""), ("JT65A", ""), ("RS41SG", ""),
                    ("FN42aa", ""), ("FN42", ""), ("heard K1ABC", ""), ("7200 LSB", ""), ("5NN", ""), ("K1ABC=1", ""), ("", ""), ("<EOR>", "")):
    check(f"“{words}” begins with {call or 'no call sign'}", page.js(f"a.callOf({{ n: {json.dumps(words)} }})") == call, page.js(f"a.callOf({{ n: {json.dumps(words)} }})"))
check("one from a station's card counts when the note has none", page.js("a.callOf({ c: 'K1ABC', n: 'FN42aa' })") == "K1ABC")
check("but what somebody wrote over it counts more", page.js("a.callOf({ c: 'K1ABC', n: 'W9XYZ, not K1ABC' })") == "W9XYZ")
check("and a damaged one is none", page.js("[7, null, {}, '<EOR>', 'K1ABC>', 'É1ABC', '123', ['K1ABC']].every((c) => a.callOf({ c, n: '' }) === '')"))

# ---------- a record ----------
header, records = read(page.js(f"a.adif([{json.dumps({**BASE, 't': '12:00:59'})}], Date.UTC(2026, 0, 31, 13, 5, 9)).text"))
check("the file says what it is", header == {"ADIF_VER": "3.1.5", "CREATED_TIMESTAMP": "20260131 130509", "PROGRAMID": "cqusdr"}, header)
check("a record has all that is known, as heard by a listener", records == [{"CALL": "N0CALL", "QSO_DATE": "20260131", "TIME_ON": "120059", "FREQ": "3.7000", "BAND": "80m", "MODE": "SSB", "SUBMODE": "LSB", "NOTES": "N0CALL", "SWL": "Y"}], records)
check("entries of before have no seconds", written(page, BASE)[0]["TIME_ON"] == "1200")
for f, band in (("0.13600", "2190m"), ("3.5000", "80m"), ("4.0000", "80m"), ("7.3001", None), ("14.0740", "20m"), ("50.3130", "6m"), ("54.0000", "6m"), ("70.2000", "4m"), ("98.1000", None), ("146.5200", "2m"), ("432.1000", "70cm"), ("1296.1000", "23cm")):
    check(f"{f} MHz is {'on ' + band if band else 'on no amateur band'}", written(page, {**BASE, "f": f})[0].get("BAND") == band, written(page, {**BASE, "f": f}))
NOTES = (("N0CALL, \"quoted\"; a=b", None), ("N0CALL =1+1", None), ("N0CALL <EOR> <CALL:5>K1ABC <EOH>", None), ("N0CALL Zoë Åse Łódź", "N0CALL Zoe Ase Lodz"), ("N0CALL Straße – “ja”…", "N0CALL Strasse - \"ja\"..."),
         ("N0CALL 👍🏽👨‍👩‍👧 ok", "N0CALL ? ok"), ("N0CALL 日本", "N0CALL ?"), ("N0CALL\r\none\n\ttwo\0", "N0CALL one two?"), ("N0CALL ½ µ", "N0CALL 1/2 ?"), ("N0CALL \u00a0\u2028x ", "N0CALL x"))
for note, wanted in NOTES:
    text = page.js(f"a.adif([{json.dumps({**BASE, 'n': note})}, {json.dumps(BASE)}]).text")
    records = read(text)[1]
    check(f"the note {note!r} arrives {'as ' + repr(wanted) if wanted else 'as it is'}", len(records) == 2 and records[0]["NOTES"] == (wanted or note) and records[0]["CALL"] == "N0CALL", records)
    check("and the file has nothing but ASCII", re.fullmatch(r"[ -~\r\n]+", text), text)
check("half a letter breaks nothing", read(page.js("a.adif([{ d: '2026-01-31', n: 'N0CALL \\ud83d x' }]).text"))[1][0]["NOTES"] == "N0CALL ? x")
odd = page.js("a.adif([{ d: '2026-02-30', n: 'N0CALL' }, { d: '1200-01-01', n: 'N0CALL' }, { d: ['2026-01-31'], n: 'N0CALL' }, { n: 'N0CALL' }, { d: '2026-01-31', n: 5 }, {}, { n: null, c: null }, { d: '2026-01-31', t: '25:00', f: 'x', m: {}, n: 'N0CALL' }, { d: '2026-01-31', t: ['12:00'], f: '-3', m: null, n: 'N0CALL' }])")
check("without a real date or a call sign it is left out and counted", odd["left"] == {"call": 1, "date": 4, "both": 2}, odd["left"])
check("and what is damaged is only missing", [sorted(r) for r in read(odd["text"])[1]] == [["CALL", "NOTES", "QSO_DATE", "SWL"]] * 2, odd["text"])

# ---------- the window ----------
check("without entries there is nothing to save", page.js("document.querySelector('#lg .sorts').checkVisibility()") is False and "Nothing logged yet" in page.text("#lg .in"), page.text("#lg .in"))
page.js("m.add({ shade: false, mode: 'LSB', f: 3700 }).q('.lo').click()")
check("with the first one there is", bool(until(lambda: page.js("document.querySelector('#lg .sorts').checkVisibility()"))))
entry = page.js("s.store.log[0]")
check("a new entry has its seconds", re.fullmatch(r"\d\d:\d\d:\d\d", entry["t"]), entry)
check("which the window leaves out", page.text("#lg .lr span") == entry["t"][:5], page.text("#lg .lr"))
past = page.js("(() => { c.seek(75); const ms = c.playhead(); m.receivers[0].q('.lo').click(); const e = s.store.log.shift(); c.seek(0); return [Math.abs(Date.parse(`${e.d}T${e.t}Z`) - ms), c.live() - ms]; })()")
check("back in time it is the second that is heard", past[0] <= 1500 and past[1] > 60_000, past)
behind = page.js("""import('/audio.js').then((a) => {
    const r = m.receivers.find((r) => a.soundOf(r.rid)), s = a.soundOf(r.rid), logged = (back, on) => {
        const now = c.playhead(), was = [s.ms, r.replaying];
        s.ms = now - back; r.replaying = on; r.q('.lo').click(); [s.ms, r.replaying] = was;
        const e = window.s.store.log.shift(); return Math.round((now - Date.parse(`${e.d}T${e.t}Z`)) / 1000); };
    return [logged(8000, performance.now()), logged(8000, 0), logged(600_000, performance.now())]; })""")
check("in a replay it is what the replay plays, and no more than it goes back", behind and 7 <= behind[0] <= 10 and behind[1] <= 1 and 9 <= behind[2] <= 12, behind)
name, text = saved(page, 1)
check("an entry without a call sign is left out of ADIF, and it says why", name is None and page.said() == "Nothing was saved. Left out 1: 1 without a call sign. A call sign counts if the note begins with it.", (name, page.said()))
page.js("(() => { const e = document.querySelector('#lg .lr:last-child input'); e.value = 'k1abc calling'; e.dispatchEvent(new Event('input')); })()")
name, text = saved(page, 1)
check("with one it is saved", bool(re.fullmatch(r"Logbook \d{4}-\d\d-\d\d \d{4} UTC\.adi", name or "")) and page.said() == "Saved 1 entry as ADIF." and [r["CALL"] for r in read(text)[1]] == ["K1ABC"], (name, text, page.said()))
page.clean("one entry")

page = start([{**BASE, "t": "12:00:30", "n": "=1+1"}, {**BASE, "m": "NXDN", "n": 'N0CALL "Zoë", 59'}, {**BASE, "c": "W9XYZ", "n": "FN42aa"}, {"t": "11:11", "f": "3.7000", "m": "LSB", "n": "K1ABC"}, {"t": "11:12", "f": "3.7000", "m": "LSB", "n": ""}])
name, text = saved(page, 1)
check("it says how many were left out for each reason", page.said() == "Saved 2 entries as ADIF. Left out 3: 1 without a call sign, 1 without a date, 1 with neither a call sign nor a date. A call sign counts if the note begins with it." and [r["CALL"] for r in read(text)[1]] == ["N0CALL", "W9XYZ"], (page.said(), text))
page.shot("logbook-saved")
name, text = saved(page, 2)
check("the table has every entry, and no formula", (text or "").split("\r\n") == ['"Date (UTC)","Time (UTC)","MHz","Mode","Call sign","Note"', '"2026-01-31","12:00:30","3.7000","LSB","","\'=1+1"', '"2026-01-31","12:00","3.7000","NXDN","N0CALL","N0CALL ""Zoë"", 59"',
      '"2026-01-31","12:00","3.7000","LSB","W9XYZ","FN42aa"', '"","11:11","3.7000","LSB","K1ABC","K1ABC"', '"","11:12","3.7000","LSB","",""'], text)
check("and says so", bool(re.fullmatch(r"Logbook .* UTC\.csv", name or "")) and page.said() == "Saved 5 entries as CSV.", (name, page.said()))
page.js("document.querySelector('#lg .sorts button').focus()")
page.js("import('/logbook.js').then((l) => l.addLogEntry({ d: '2026-02-01', t: '10:00:00', f: '3.7000', m: 'LSB', n: '' }))")
check("a new entry leaves the keyboard on the button", page.js("document.activeElement.textContent") == "Save as ADIF" and page.count("#lg .lr") == 6, page.js("document.activeElement.outerHTML"))
page.js("import('/heard.js').then((h) => { h.hear({ decoder: 'ft8', freq_hz: 3574500, snr_db: -5, topic: 'ham_contact', payload: { type: 'message', text: 'CQ K1ABC FN42', from: 'K1ABC', to: null, position: null } }, c.live() - 5000); return import('/activity.js').then((a) => a.openActivity()); })")
until(lambda: page.count("#act"))
page.js("import('/station-card.js').then((k) => { k.openCard('K1ABC', true); [...k.card.querySelectorAll('.acts button')].find((b) => b.textContent === 'Add to logbook').click(); })")
entry = until(lambda: page.js("s.store.log[0].c") and page.js("s.store.log[0]"))
check("a station's card gives its call sign, with seconds", entry and entry["c"] == "K1ABC" and len(entry["t"]) == 8, entry)
page.clean("the logbook")

page = start([{"t": "12:00", "f": 3.7}, {"d": 7, "t": None, "m": {}, "n": 5}])
until(lambda: page.count("#lg .lr") == 2)
check("an entry without a note has an empty one", page.js("[...document.querySelectorAll('#lg .lr input')].map((i) => i.value)") == ["", "5"], page.js("[...document.querySelectorAll('#lg .lr input')].map((i) => i.value)"))
page.clean("entries that lack something")

for width, height in ((390, 800), (320, 568)):
    page = start([{**BASE, "n": f"N0CALL {n}"} for n in range(40)], width=width, height=height)
    until(lambda: page.count("#lg .lr") == 40)
    boxes = page.js("[...document.querySelectorAll('#lg .sorts button')].map((b) => { const r = b.getBoundingClientRect(), i = b.closest('.in').getBoundingClientRect(); return [r.left >= i.left && r.right <= i.right, b.scrollWidth <= b.clientWidth + 1, r.height]; })")
    check(f"on a phone {width} wide both buttons are whole", len(boxes) == 2 and all(inside and whole and tall >= 24 for inside, whole, tall in boxes), boxes)
    check("and the entries can be scrolled", page.js("(() => { const i = document.querySelector('#lg .in'); return i.scrollHeight > i.clientHeight && document.querySelector('#lg .lr').offsetHeight >= 30 && i.scrollWidth <= i.clientWidth + 1; })()"))
    page.shot(f"logbook-{width}")
    page.clean(f"a phone {width} wide")
finish()
