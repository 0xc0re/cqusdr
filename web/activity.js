// The Activity window: everything decoded on this band, by our receivers and by the station itself.
import { DAY, learnDay, placeOf, stations as heardStations, version as dayVersion } from './day.js';
import { everything, heard, nameOf, rollOff, version } from './heard.js';
import { openGallery } from './gallery.js';
import { askAbout, station as home } from './map-data.js';
import { whereFrom } from './map-panel.js';
import { openHeard } from './receivers.js';
import { isCQ, rowFor, show } from './rows.js';
import { openSettings } from './open-settings.js';
import { isOwner, save, station, store } from './state.js';
import { live } from './clock.js';
import { openSide, shutSide, side } from './windows.js';
import { ago, el, mhz, text, toast } from './util.js';

const MOST = 250;
const win = side('act', 'Activity', 80, 560, 380, () => { shutSide(win); clearInterval(ticking); list.replaceChildren(); stations.clear(); dayRows.clear(); day = []; dayState = drawn = ''; });
const top = el('div', 'atop'), chips = el('div', 'chips'), views = el('div', 'seg'), ask = el('div', 'ask'), find = el('input');
const list = el('div', 'log'), foot = el('div', 'afoot'), note = el('span'), change = text('button', 'Change'), keep = text('button', 'Save as a table');
let always = [], alwaysFor = '', askedAt = 0; // what the station decodes by itself here
const only = new Set(); // the modes to show, or all when empty
let byStation = false, drawn = '', ticking = 0, pointing = false;
/** To where an entry came from: its signal, or for a finished picture the gallery. */
const go = (e) => e.decoder === 'gallery' ? openGallery() : openHeard(e);
const rows = new WeakMap(), stations = new Map();

chips.setAttribute('role', 'group');
chips.setAttribute('aria-label', 'Show only');
views.setAttribute('role', 'group');
views.setAttribute('aria-label', 'Arrange by');
for (const [name, value] of [['Messages', false], ['Stations', true]]) {
  const b = text('button', name);
  b.onclick = () => { byStation = value; list.replaceChildren(); draw(true); };
  b.value = value ? '1' : '';
  views.append(b);
}
Object.assign(find, { placeholder: 'Call sign or word', autocomplete: 'off', oninput: () => draw(true) });
/** What to show, whatever the mode. */
const KINDS = {
  '': ['Everything', () => true],
  cq: ['CQ', (e) => isCQ(e) || e.stream && /\bCQ\b/.test(e.text)],
  from: ['With a call sign', (e) => !!e.from],
  strong: ['Strong signals', (e) => e.snr >= 0 && e.snr != null],
};
const AGES = { 5: '5 minutes', 15: '15 minutes', 30: '30 minutes', 60: 'hour' };
const sift = el('div', 'sift');
/** A choice that is remembered. `then` runs after it was changed. */
function choice(label, options, value, then) {
  const s = el('select');
  s.append(...Object.entries(options).map(([v, name]) => new Option(name, v)));
  s.value = value in options ? value : Object.keys(options)[0];
  s.setAttribute('aria-label', label);
  s.onchange = () => { then(s.value); save(); draw(true); };
  return s;
}
sift.append(choice('What to show', Object.fromEntries(Object.entries(KINDS).map(([k, [name]]) => [k, name])), store.sift, (v) => { store.sift = v; }), text('span', 'from the last'),
  choice('How long messages stay', AGES, store.rollOff in AGES ? store.rollOff : 15, (v) => { store.rollOff = +v; rollOff(true); }));
find.setAttribute('aria-label', 'Find in the activity');
change.onclick = () => openSettings('decode');
keep.onclick = saveTable;
ask.append(find, views);
top.append(chips, ask, sift);
foot.append(note, change, keep);
win.body.append(top, list, foot);
// Rows must not change places under the pointer.
list.onpointerenter = () => { pointing = true; };
list.onpointerleave = () => { pointing = false; };

export function toggleActivity() {
  if (win.on) return win.close();
  openSide(win);
  askedAt = 0;
  draw(true);
  ticking = setInterval(draw, 500);
}

export function openActivity() { if (win.on) openSide(win); else toggleActivity(); }

async function learnAlways() {
  const band = station.band.id;
  if (band === alwaysFor && performance.now() - askedAt < 30_000) return;
  if (band !== alwaysFor) always = [];
  alwaysFor = band;
  askedAt = performance.now();
  try {
    const reply = await fetch(`/api/always?band=${encodeURIComponent(band)}`);
    if (reply.ok && station.band.id === band) { always = await reply.json(); draw(true); }
  } catch { /* the log works without it */ }
}

/** The same said again by the same sender is one row, at its latest time. Gives entry and how often. */
function gathered(entries) {
  const all = new Map();
  for (const e of entries) {
    const key = e.stream ? e : `${e.decoder} ${e.from ?? ''} ${e.text}`, times = (all.get(key)?.[1] ?? 0) + e.times;
    all.delete(key); // so that it moves to the end
    all.set(key, [e, times]);
  }
  return [...all.values()];
}

function draw(all) {
  if (!station.band || !win.on) return;
  rollOff();
  learnAlways();
  const state = `${version} ${station.band.id} ${isOwner()}`;
  if (all !== true && state === drawn && !byStation) return;
  drawn = state;
  const wanted = find.value.trim().toLowerCase();
  const kind = KINDS[store.sift] ?? KINDS[''];
  const ofKind = gathered(heard()).filter(([e]) => kind[1](e) && (!wanted || `${e.text} ${e.from ?? ''} ${nameOf(e.decoder)}`.toLowerCase().includes(wanted)));
  drawChips(ofKind);
  const found = ofKind.filter(([e]) => !only.size || only.has(e.decoder));
  const before = byStation && (kind === KINDS[''] || kind === KINDS.from) ? earlier(wanted) : [];
  if (!found.length && !before.length) {
    list.replaceChildren(text('p', wanted ? `Nothing here has “${find.value.trim()}” in it.` : kind !== KINDS[''] || only.size ? 'Nothing like that lately.' : always.length ? 'Nothing decoded yet. It appears here as soon as something is.' : 'Nothing is decoded on this band by itself. Open a digital signal and it is logged here.'));
  } else if (byStation) drawStations(found, before); else show(list, found.slice(-MOST).map(([e, n]) => rowFor(rows, e, go, n)));
  for (const b of views.children) b.setAttribute('aria-pressed', !!b.value === byStation);
  const names = [...new Set(always.map((a) => nameOf(a.decoder)))];
  note.textContent = names.length ? `Always decoding ${names.join(', ')}` : 'Only what you open';
  note.title = always.map((a) => `${nameOf(a.decoder)} at ${mhz(a.freq_hz / 1000)}`).join('\n');
  change.hidden = !isOwner();
}

/** One for each mode that runs or found something. Several can be on. */
function drawChips(entries) {
  const found = new Map();
  for (const [e] of entries) found.set(e.decoder, (found.get(e.decoder) ?? 0) + 1);
  const running = new Set(always.map((a) => a.decoder)), ids = [...new Set([...running, ...found.keys(), ...only])].sort((a, b) => running.has(b) - running.has(a) || nameOf(a).localeCompare(nameOf(b)));
  const wanted = ['', ...ids];
  if ([...chips.children].map((b) => b.value).join() !== wanted.join()) {
    chips.replaceChildren(...wanted.map((id) => {
      const b = text('button', id ? nameOf(id) : 'All');
      b.value = id;
      b.append(el('small'));
      b.onclick = () => { if (!id) only.clear(); else if (!only.delete(id)) only.add(id); draw(true); };
      return b;
    }));
  }
  for (const b of chips.children) {
    b.setAttribute('aria-pressed', b.value ? only.has(b.value) : !only.size);
    b.toggleAttribute('data-on', running.has(b.value));
    b.title = running.has(b.value) ? 'The station always decodes this' : '';
    b.querySelector('small').textContent = b.value ? found.get(b.value) ?? 0 : [...found.values()].reduce((a, n) => a + n, 0);
  }
}

/** Everyone heard, the latest first. */
function drawStations(found, before) {
  const all = new Map();
  for (const [e, times] of found) {
    if (!e.from) continue;
    const key = `${e.decoder} ${e.from}`, s = all.get(key) ?? { key, n: 0 };
    all.set(key, Object.assign(s, { e, n: s.n + times }));
  }
  let order = [...all.values()].sort((a, b) => b.e.last - a.e.last).slice(0, MOST);
  if (pointing) {
    const place = new Map([...list.children].map((c, i) => [c.dataset.key, i]));
    order.sort((a, b) => (place.get(a.key) ?? 1e6) - (place.get(b.key) ?? 1e6));
  }
  for (const key of stations.keys()) if (!all.has(key)) stations.delete(key);
  const follow = list.scrollTop;
  show(list, order.map(({ key, e, n }) => {
    let row = stations.get(key);
    if (!row) {
      row = el('button', 'hs');
      row.dataset.key = key;
      row.title = 'Listen there';
      row.append(el('b'), el('span', 'md'), el('span', 'ws'), el('span', 'fq'), el('small'), el('span', 'far'));
      stations.set(key, row);
    }
    row.onclick = () => openHeard(e);
    const [name, mode, words, freq, when, far] = row.children;
    name.textContent = e.from;
    mode.textContent = nameOf(e.decoder);
    words.textContent = e.text;
    freq.textContent = mhz(e.f);
    when.textContent = `${ago((live() - e.last) / 1000)}${n > 1 ? `, ${n} times` : ''}`;
    far.textContent = whereFrom(e.position ?? placeOf(e.from));
    return row;
  }).concat(earlierRows(before.filter((s) => !all.has(s.key)))));
  list.scrollTop = follow;
  if (!list.children.length) list.replaceChildren(text('p', 'Nobody has given a call sign or name yet.'));
}

/** Who else the station heard in the last day, on any band. */
function earlier(wanted) {
  learnDay();
  if (!home.grid && !askedWhere) { askedWhere = true; askAbout(); }
  const state = `${dayVersion} ${wanted} ${[...only]} ${Math.floor(live() / 30_000)}`;
  if (state !== dayState) {
    dayState = state;
    day = heardStations(live() - DAY).filter((s) => (!only.size || only.has(s.decoder)) && (!wanted || `${s.call} ${nameOf(s.decoder)} ${s.band}`.toLowerCase().includes(wanted)));
  }
  return day;
}
let day = [], dayState = '', askedWhere = false;
const cut = text('p', 'Earlier today', 'cut'), rest = text('p', '');
const dayRows = new Map();
/** Their sound is gone, so there is nothing to press. */
function earlierRows(others) {
  const shown = others.slice(0, MOST), keys = new Set(shown.map((s) => s.key));
  for (const key of dayRows.keys()) if (!keys.has(key)) dayRows.delete(key);
  if (!shown.length) return [];
  const rows = shown.map((s) => {
    let row = dayRows.get(s.key);
    if (!row) {
      row = el('div', 'hs was');
      row.append(text('b', s.call), text('span', nameOf(s.decoder), 'md'), el('small'), el('span', 'ws'));
      dayRows.set(s.key, row);
    }
    const [, , when, words] = row.children;
    when.textContent = ago((live() - s.last) / 1000);
    words.textContent = [s.band, s.times > 1 && `${s.times} times`, whereFrom(s.place ?? placeOf(s.call))].filter(Boolean).join(', ');
    return row;
  });
  rest.textContent = `And ${others.length - shown.length} more. Look for a call sign above to find them.`;
  return [cut, ...rows, ...others.length > shown.length ? [rest] : []];
}

/** For a spreadsheet. A cell that begins like a formula gets a mark in front, since anyone can send one by radio. */
function saveTable() {
  const cell = (v) => { const s = String(v ?? '').replace(/\s+/g, ' ').trim(); return `"${(/^[=+\-@]/.test(s) && !/^-?[\d.]+$/.test(s) ? `'${s}` : s).replaceAll('"', '""')}"`; };
  const all = everything();
  if (!all.length) return toast('Nothing has been decoded yet.');
  const lines = [['Time (UTC)', 'MHz', 'Mode', 'From', 'Message', 'dB', 'Latitude', 'Longitude'], ...all.map((e) => [new Date(e.ms).toISOString().slice(0, 19).replace('T', ' '), mhz(e.f), nameOf(e.decoder), e.from, e.text, e.snr == null ? '' : Math.round(e.snr), e.position?.lat, e.position?.lon])];
  const link = el('a');
  link.href = URL.createObjectURL(new Blob([lines.map((l) => l.map(cell).join(',')).join('\r\n')], { type: 'text/csv' }));
  link.download = `Activity ${new Date().toISOString().slice(0, 16).replace('T', ' ').replace(':', '')} UTC.csv`;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
}
