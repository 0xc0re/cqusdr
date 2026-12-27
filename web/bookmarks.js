// Saved frequencies: the listener's own, kept in this browser, and those the owner keeps for everyone.
import { ask as askBand } from './bands.js';
import { readings } from './frequencies.js';
import { MODES, available } from './modes.js';
import { goTo, openMark } from './receivers.js';
import { repeaterOffer } from './repeaters.js';
import { openSettings } from './open-settings.js';
import { signals, under } from './signals.js';
import { isOwner, item, mayTidy, onOtherTab, save, station, store } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { el, mhz, svg, text, toast } from './util.js';

const win = side('marks', 'Bookmarks', 96, 330, 300, () => { shutSide(win); clearInterval(looking); offered = null; });
const ask = el('div', 'ask'), box = el('input'), list = el('div', 'hits'), foot = el('div', 'foot');
let guide = [], guideFor = '', guideAt = 0; // shortwave stations on now
let stale = false; // something came while a name was typed
let offered = null; // repeaters from a file, until they are added or not
let shared = [], looking = 0, waiting = null; // a bookmark on a band the radio is still going to
Object.assign(box, { placeholder: 'Find a name or frequency', autocomplete: 'off' });
box.setAttribute('aria-label', 'Find a bookmark');
box.oninput = draw;
ask.append(box);
win.body.append(ask, list, foot);

const here = (f) => f >= station.band.lo && f <= station.band.hi;
// `guide` entries come and go by themselves, so they can't be changed.
const read = (b) => ({ n: b.name, f: b.freq_hz / 1000, mode: b.mode, km: b.km, all: true });
const write = (m) => ({ name: m.n, freq_hz: Math.round(m.f * 1000), mode: m.mode, ...(m.km != null && { km: m.km }) });
const mine = () => store.marks.filter((m) => m && typeof m.n === 'string' && Number.isFinite(m.f) && MODES[m.mode]);

/** Everything saved, by this listener and for everyone. */
export const allMarks = () => [...mine(), ...shared];

export async function loadBookmarks() {
  try {
    const reply = await fetch('/api/bookmarks');
    if (reply.ok) shared = (await reply.json()).map(read).filter((m) => MODES[m.mode]);
  } catch { /* the page works without them */ }
  drawUnlessNaming();
}
/** Stations on this band now, from the owner's shortwave guide. */
async function loadGuide() {
  const { id, lo, hi } = station.band;
  if (id === guideFor && Date.now() - guideAt < 60_000) return;
  guideFor = id;
  guideAt = Date.now();
  let on = [];
  try {
    const reply = await fetch(`/api/guide?low=${lo * 1000}&high=${hi * 1000}`);
    if (reply.ok) on = (await reply.json()).filter((p) => MODES[p.mode]).map((p) => ({ n: p.name, f: p.freq_hz / 1000, mode: p.mode, all: true, guide: true, more: [p.language, p.target && `for ${p.target}`].filter(Boolean).join(', ') }));
  } catch { /* the window works without it */ }
  if (guideFor !== id) return;
  guide = on;
  drawUnlessNaming();
}
/** Not while a name is being typed; it is drawn right after. */
function drawUnlessNaming() { if (list.querySelector('.mk input')) stale = true; else if (win.on) draw(); }
onOtherTab(drawUnlessNaming);
export function toggleBookmarks() {
  if (win.on) return win.close();
  openSide(win);
  draw();
  looking = setInterval(() => { light(); loadGuide(); }, 1000);
  loadGuide();
}

/** After a change of band: go on to the bookmark that asked for it. */
export function bookmarksHere() {
  if (waiting && here(waiting.f)) setTimeout(goToMark, 0, waiting);
  waiting = null;
  if (win.on) draw();
}

/** Save what a receiver is on. */
export function keepThis(r) {
  const known = [...shared, ...mine()].find((m) => m.mode === r.mode && Math.abs(m.f - r.f) < .05);
  if (win.on) openSide(win); else toggleBookmarks();
  if (known) return toast(`${known.n} is saved already.`);
  const m = item({ n: under(r.f)?.name ?? `${mhz(r.f)} ${r.mode}`, f: r.f, mode: r.mode });
  store.marks.push(m);
  save();
  box.value = '';
  draw();
  rename(m);
}
function rename(m) {
  const line = [...list.querySelectorAll('.mk')].find((e) => e.mark === m), input = el('input');
  if (!line) return;
  input.value = m.n;
  input.maxLength = 60;
  input.enterKeyHint = 'done';
  input.setAttribute('aria-label', 'Name');
  let over = false;
  const done = (keep, byKey) => {
    if (over) return;
    over = true;
    const name = input.value.trim();
    if (keep && name && name !== m.n) { m.n = name; save(); }
    // The other rows stay as they are, or a press on one of them would be lost.
    line.replaceWith(rowOf(m));
    if (stale) draw(); else light();
    if (byKey) [...list.querySelectorAll('.mk')].find((e) => e.mark === m)?.querySelector('.rn')?.focus({ preventScroll: true });
  };
  input.onblur = () => done(true);
  input.onkeydown = (e) => {
    if (e.isComposing || e.key !== 'Enter' && e.key !== 'Escape') return;
    e.preventDefault(); // or the button that gets the keyboard would be pressed by the same key
    e.stopPropagation();
    done(e.key === 'Enter', true);
  };
  line.replaceChildren(input);
  input.focus();
  input.select();
}

async function change(body, path = '/api/bookmarks') {
  try {
    const reply = await fetch(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body });
    if (reply.ok) return await reply.json();
    toast(await reply.text() || 'The station did not accept that.');
  } catch { toast('The station can\'t be reached right now.'); }
  return null;
}
const changeShared = async (add, remove) => {
  const all = await change(JSON.stringify({ add: add.map(write), remove: remove.map(write) }));
  if (all) { shared = all.map(read); if (win.on) draw(); }
  return !!all;
};

/** Open a bookmark, or tune to a frequency that has no mode, asking for its band if that is another one. */
export function goToMark(m) {
  if (here(m.f) && !m.mode) return goTo(m.f);
  if (here(m.f)) return available().includes(m.mode) ? openMark(m) : toast(`${m.mode} can't be read on this station.`);
  const band = station.bands.find((b) => m.f >= b.lo && m.f <= b.hi);
  if (!band) return toast(`No band of this station covers ${mhz(m.f)} MHz.`);
  waiting = m;
  askBand(band);
}
function remove(m) {
  if (m.all) return changeShared([], [m]);
  const i = store.marks.indexOf(m);
  if (i < 0) return draw();
  store.marks.splice(i, 1);
  save(); draw();
  toast(`Removed ${m.n}`, () => { store.marks.splice(i, 0, m); save(); draw(); });
}

// ---------- from a file ----------
/** `say` tells what was done, and takes what undoes it. */
export async function importBookmarks(file, say = toast) {
  const got = await change(await file.text(), '/api/bookmarks/import');
  if (!got) return;
  const had = new Set(shared.map((m) => JSON.stringify(write(m)))), all = got.bookmarks.map(read), added = all.filter((m) => !had.has(JSON.stringify(write(m))));
  shared = all;
  if (win.on) draw();
  say(`Added ${got.new} bookmarks.${got.left_out ? ` ${got.left_out} are in modes this station can't receive yet.` : ''}`, added.length ? () => changeShared([], added) : undefined);
}
export async function importGuide(file, say = toast) {
  const got = await change(await file.text(), '/api/guide');
  if (!got) return;
  guideFor = '';
  if (station.band) loadGuide();
  say(`The guide has ${got.programs} programs. Stations get their names on the waterfall.`);
}
/** `show` puts what is in the file where it can be looked at, and `done` takes it away again. */
export async function importRepeaters(file, show, done, say = toast) {
  const got = await change(await file.text(), '/api/bookmarks/repeaters');
  if (!got) return;
  show(repeaterOffer(got, async (chosen) => {
    const all = chosen.map(read), good = await changeShared(all, []);
    if (good) say(chosen.length === 1 ? 'Added 1 repeater.' : `Added ${chosen.length} repeaters.`, () => changeShared([], all));
    return good;
  }, done));
}

const MOST_SHOWN = 200;
function rowOf(m) {
  const e = el('div', 'mk'), go = el('button');
  e.mark = m;
  go.append(text('span', mhz(m.f)), text('span', m.n), text('small', m.km != null ? `${m.mode}, ${m.km} km` : m.mode));
  go.onclick = () => goToMark(m);
  e.append(go);
  if (!m.all) {
    const rn = el('button', 'rn'), pen = svg('svg', { class: 'i', viewBox: '0 0 20 20', 'aria-hidden': 'true' });
    pen.append(svg('path', { d: 'M4 16l.8-3.4L13.4 4 16 6.6 7.4 15.2zM11.5 5.9l2.6 2.6' }));
    rn.append(pen);
    rn.setAttribute('aria-label', `Rename ${m.n}`);
    rn.title = 'Rename';
    rn.onclick = () => rename(m);
    e.append(rn);
  }
  if (!m.guide && (!m.all || mayTidy())) { const rm = text('button', '×', 'rm'); rm.setAttribute('aria-label', `Remove ${m.n}`); rm.onclick = () => remove(m); e.append(rm); }
  return e;
}
function draw() {
  stale = false;
  ask.hidden = !!offered;
  if (offered) {
    if (!offered.isConnected) { list.replaceChildren(offered); foot.hidden = true; }
    return;
  }
  // A frequency is found however it is written.
  const wanted = box.value.trim().toLowerCase(), asked = readings(wanted).map((c) => c.f), fits = (m, more) => `${m.n} ${mhz(m.f)} ${+m.f.toFixed(2)} ${more}`.toLowerCase().includes(wanted) || asked.some((f) => Math.abs(f - m.f) < .05);
  const all = allMarks().filter((m) => fits(m, m.mode)).sort((a, b) => a.f - b.f);
  const near = all.filter((m) => here(m.f)), far = all.filter((m) => !here(m.f)), out = [];
  if (near.length) out.push(text('h3', `On ${station.band.name}`), ...near.slice(0, MOST_SHOWN).map(rowOf));
  const on = guide.filter((m) => here(m.f) && fits(m, m.more));
  if (on.length) out.push(text('h3', 'On shortwave now'), ...on.slice(0, MOST_SHOWN).map(rowOf));
  if (far.length) out.push(text('h3', 'On other bands'), ...far.slice(0, MOST_SHOWN - Math.min(near.length, MOST_SHOWN)).map(rowOf));
  if (all.length > MOST_SHOWN) out.push(text('p', `${all.length - MOST_SHOWN} more. Type part of a name to find them.`));
  if (!out.length) out.push(text('p', asked.length ? `Nothing is saved on ${mhz(asked.find((f) => f >= 1000) ?? asked[0])} MHz.` : wanted ? `Nothing is called “${box.value.trim()}”.` : 'Nothing saved yet. Open a receiver, then All controls and Bookmark.'));
  list.replaceChildren(...out);
  const own = mine();
  foot.replaceChildren();
  if (mayTidy()) {
    if (own.length) {
      const share = text('button', 'Share mine with everyone');
      share.onclick = async () => { if (await changeShared(own, [])) { store.marks = store.marks.filter((m) => !own.includes(m)); save(); draw(); toast('Everyone sees them now.'); } };
      foot.append(share);
    }
    if (isOwner()) {
      const more = text('button', 'Bring some in from a file');
      more.onclick = () => openSettings('files');
      foot.append(more);
    } else {
      // A helper has no such page in the settings.
      const show = (e) => { offered = e; draw(); }, done = () => { offered = null; draw(); };
      for (const [name, accept, take] of [['Import from OpenWebRX+', '.json', (f) => importBookmarks(f)], ['Import a repeater list', '.csv,.txt,text/csv', (f) => importRepeaters(f, show, done)]]) {
        const load = text('button', name), file = el('input');
        Object.assign(file, { type: 'file', accept, hidden: true });
        file.onchange = () => { if (file.files[0]) take(file.files[0]); file.value = ''; };
        load.onclick = () => file.click();
        foot.append(load, file);
      }
    }
  }
  foot.hidden = !foot.children.length;
  light();
}
/** Those with a signal on them right now stand out. */
function light() {
  const now = signals();
  for (const e of list.querySelectorAll('.mk')) {
    const f = e.mark?.f, s = now.some((q) => Math.abs(q.f - f) < .3 || f >= q.lo && f <= q.hi), b = e.querySelector('button');
    if (!b) continue; // its name is being typed
    b.toggleAttribute('data-on', !!s);
    b.title = s ? 'Something is being sent here now' : e.mark.more ?? '';
  }
}
