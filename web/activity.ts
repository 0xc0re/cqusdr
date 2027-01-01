// The Activity window: everything decoded on this band, by our receivers and by the station itself.
import { DAY, heardOn, HOUR, learnDay, newness, placeOf, stations as heardStations, version as dayVersion } from './day.js';
import { squareOf } from './grid.js';
import { everything, heard, isAlways, nameOf, rollOff, version } from './heard.js';
import { openGallery } from './gallery.js';
import { askAbout, station as home } from './map-data.js';
import { kilometers } from './map-items.js';
import { whereFrom } from './map-panel.js';
import { canNotify, notifyOf } from './notify.js';
import { openHeard } from './receivers.js';
import { isCQ, rowFor, show, tagOf, tagRow } from './rows.js';
import { card, cardIsOpen, drawCard, forgetCard, newTag, openCard, setupCard } from './station-card.js';
import { openSettings } from './open-settings.js';
import { isOwner, save, station, store, theBand } from './state.js';
import { live } from './clock.js';
import { saveAsTable, stamp } from './table.js';
import { openSide, shutSide, side } from './windows.js';
import { changes, findCall, isWatched, MOST as MOST_WATCHED, readCall, watch, watched } from './watch.js';
import { ago, coarse, el, mhz, text, toast } from './util.js';
import type { Heard } from './day.js';
import type { Entry } from './heard.js';
import type { LatLon } from './map-view.js';
import type { AlwaysOn } from './protocol-types.js';
import type { EntryRow, Tag } from './rows.js';

type Kind = '' | 'cq' | 'from' | 'strong' | 'new' | 'far' | 'watch';
type Order = '' | 'far' | 'strong';
/** Somebody who was heard earlier in the last day, and how far away in kilometers. */
type Earlier = Heard & { key: string, km?: number };
/** Somebody in the list: `e` and `n` for who was heard lately, their latest message and how many there were, and the last
 *  three for who was heard earlier. */
type Someone = Pick<Earlier, 'key' | 'call' | 'decoder' | 'snr' | 'last' | 'km'> & { e?: Entry, n?: number } & Partial<Pick<Heard, 'band' | 'times' | 'place'>>;

const MOST = 250, MOST_HELD = 200; // rows, and how many more while the pointer rests on them
const FAR = 5000; // kilometers
const win = side('act', 'Activity', 80, 560, 380, () => { shutSide(win); clearInterval(ticking); empty(); });
const top = el('div', 'atop'), chips = el('div', 'chips'), views = el('div', 'seg'), ask = el('div', 'ask'), find = el('input'), fold = text('button', 'Filter', 'fold'), waits: HTMLElement & { state?: string } = el('div', 'waits');
const tally = el('div', 'tally'), count = el('span'), list = el('div', 'log'), below = el('div', 'beneath'), more = text('button', ''), foot = el('div', 'afoot'), note = el('span'), change = text('button', 'Change'), keep = text('button', 'Save as a table');
let always: AlwaysOn[] = [], alwaysFor = '', askedAt = 0; // what the station decodes by itself here
const only = new Set<string>(); // the modes to show, or all when empty
let byStation = false, drawn = '', ticking = 0, pointing = false, atEnd = true, fresh = 0;
/** To what an entry is about: who sent it, its signal, or for a finished picture the gallery. */
const go = (e: Entry): void => e.decoder === 'gallery' ? openGallery() : e.from ? openStation(e.from) : openHeard(e);
const rows = new WeakMap<Entry, EntryRow>(), stations = new Map<string, HTMLElement>();

chips.setAttribute('role', 'group');
chips.setAttribute('aria-label', 'Show only');
views.setAttribute('role', 'group');
views.setAttribute('aria-label', 'Arrange by');
for (const [name, value] of [['Messages', false], ['Stations', true]] as const) {
  const b = text('button', name);
  b.onclick = () => { byStation = value; list.replaceChildren(); draw(true); list.scrollTop = value ? 0 : list.scrollHeight; };
  b.value = value ? '1' : '';
  views.append(b);
}
Object.assign(find, { placeholder: 'Call sign or word', autocomplete: 'off', oninput: () => draw(true) });
/** What to show, whatever the mode. */
const KINDS: Record<Kind, [name: string, fits: (e: Entry) => boolean]> = {
  '': ['Everything', () => true],
  cq: ['CQ', (e) => isCQ(e) || e.stream && /\bCQ\b/.test(e.text)],
  from: ['With a call sign', (e) => !!e.from],
  strong: ['Strong signals', (e) => e.snr != null && e.snr >= 0],
  new: ['New stations', (e) => !!newOf(e.from)],
  far: [`Over ${FAR.toLocaleString('en')} km away`, (e) => farOf(e) > FAR],
  watch: ['Call signs I watch for', (e) => !!hitOf(e)],
};
/** What is left of those who were heard earlier, whose messages are gone. */
const EARLIER: Partial<Record<Kind, (s: Earlier) => boolean>> = { '': () => true, from: () => true, new: (s) => !!newOf(s.call), strong: (s) => s.snr != null && s.snr >= 0, far: (s) => farOf({ from: s.call, position: s.place }) > FAR, watch: (s) => !!findCall(s.call, wanted()) };
const ORDERS: Record<Order, string> = { '': 'Latest first', far: 'Farthest first', strong: 'Strongest first' };
/** Whether a table of ours has something by that name, which may come from the store. */
const isIn = <T extends object>(table: T, name: string): name is keyof T & string => Object.hasOwn(table, name);
const newOf = (call: string | null) => call && station.band ? newness(call, station.band.name) : null;
/** How far away the sender is, in kilometers, or -1 if that isn't known. */
function farOf(e: { from: string | null, position: LatLon | null }): number { const p = home.grid && (e.position ?? (e.from && placeOf(e.from))); return p ? kilometers(home, p) : -1; }
let hits = new WeakMap<Entry, { version: number, call: string }>(), hitsOf = '', waited: string[] = [];
/** Those that are watched for, and one's own. */
function wanted(): string[] {
  const of = `${changes} ${store.call}`;
  if (of !== hitsOf) { hitsOf = of; hits = new WeakMap(); waited = store.call ? [...watched(), store.call] : watched(); }
  return waited;
}
/** Which call sign that is watched for an entry has in it, or ''. */
function hitOf(e: Entry): string {
  const calls = wanted();
  let hit = hits.get(e);
  if (hit?.version !== e.version) hits.set(e, hit = { version: e.version, call: findCall(`${e.from ?? ''} ${e.text}`, calls) });
  return hit.call;
}
/** The small words behind a message or a station. */
function tagsOf(call: string | null, hit: string): Tag[] {
  const news = newOf(call), mine = hit && hit === store.call;
  return [...hit ? [{ kind: 'mine', words: mine ? 'my call' : 'watched', title: mine ? 'Your call sign is in it' : `You watch for ${hit}` }] : [], ...news && call ? [newTag(call, news)] : []];
}
const AGES = { 5: '5 minutes', 15: '15 minutes', 30: '30 minutes', 60: 'hour' };
const sift = el('div', 'sift');
/** A choice that is remembered. `then` runs after it was changed. */
function choice(label: string, options: Record<string, string>, value: string, then: (v: string) => void): HTMLSelectElement {
  const s = el('select');
  s.append(...Object.entries(options).map(([v, name]) => new Option(name, v)));
  s.value = isIn(options, value) ? value : Object.keys(options)[0] ?? '';
  s.setAttribute('aria-label', label);
  s.onchange = () => { then(s.value); save(); draw(true); };
  return s;
}
const kinds = choice('What to show', Object.fromEntries(Object.entries(KINDS).map(([k, [name]]) => [k, name])), store.sift, (v) => { store.sift = v; });
const orders = choice('Order', ORDERS, store.order, (v) => { store.order = v; });
sift.append(kinds, text('span', 'from the last'), choice('How long messages stay', AGES, isIn(AGES, String(store.rollOff)) ? String(store.rollOff) : '15', (v) => { store.rollOff = +v; rollOff(true); }));
find.setAttribute('aria-label', 'Find in the activity');
change.onclick = () => openSettings('decode');
keep.onclick = saveTable;
fold.setAttribute('aria-expanded', 'false');
fold.onclick = () => fold.setAttribute('aria-expanded', win.body.classList.toggle('sifting'));
waits.setAttribute('role', 'group');
waits.setAttribute('aria-label', 'Call signs I watch for');
more.onclick = () => { fresh = 0; atEnd = true; draw(true); };
ask.append(find, fold, views);
top.append(chips, ask, waits, sift);
tally.append(count, orders);
below.append(more);
foot.append(note, change, keep);
win.body.append(top, tally, list, below, foot, card);
// Rows must not change places under the pointer or the keyboard. What is new meanwhile waits below, or is only counted.
const holds = (): boolean => pointing || !!list.querySelector(':focus-visible');
list.onpointerenter = () => { pointing = true; };
list.onpointerleave = () => { pointing = false; if (!holds()) letGo(); };
list.addEventListener('focusout', (e) => { if (!pointing && !(e.relatedTarget instanceof Node && list.contains(e.relatedTarget))) setTimeout(letGo); });
list.onscroll = () => { atEnd = list.scrollHeight - list.scrollTop - list.clientHeight < 40; if (atEnd && !byStation) { fresh = 0; drawMore(); } };
function letGo(): void { if (!win.on || cardIsOpen()) return; draw(true); }
function drawMore(): void { more.hidden = !fresh; more.textContent = `${fresh} new`; more.title = byStation ? 'Put them in their places' : 'Go to the latest'; }

let cameFrom: { row: HTMLElement | null, top: number, end: boolean } | null = null; // where in the list somebody was before a station was opened
function openStation(call: string): void {
  const row = document.activeElement;
  cameFrom = { row: row instanceof HTMLElement && list.contains(row) ? row : null, top: list.scrollTop, end: atEnd && !byStation };
  openCard(call, readCall(call.toUpperCase()) != null);
  showParts();
  card.querySelector('button')!.focus({ preventScroll: true }); // the way back
}
function leaveStation(): void {
  const from = cameFrom, inside = card.contains(document.activeElement);
  forgetCard();
  showParts();
  pointing = false;
  draw(true);
  if (from) list.scrollTop = from.end ? list.scrollHeight : from.top;
  if (inside) (from?.row?.isConnected ? from.row : win.el).focus({ preventScroll: true });
}
function showParts(): void { for (const e of [top, list, below, foot]) e.hidden = cardIsOpen(); if (cardIsOpen()) tally.hidden = true; }
setupCard({ gone: leaveStation, turned: turnWatch });
/** Watch for a call sign, or no longer. */
function turnWatch(call: string, on: boolean): void {
  if (!watch(call, on)) return toast(`You watch for ${MOST_WATCHED} call signs, and that is the most. Take one off first.`);
  if (!on) toast(`No longer watching for ${call}`, () => { watch(call); draw(true); });
  else if (canNotify('watch')) toast(`Watching for ${call}. It is marked in Activity.`, () => notifyOf('watch'), 9000, 'Notify me, too');
  else toast(`Watching for ${call}`);
  draw(true);
}
/** The list of them where they are asked for, and a button for one that was just typed. */
function drawWaits(typed: string | null): void {
  const all = store.sift === 'watch' ? watched() : [], add = typed && !isWatched(typed) ? typed : '', state = `${all} ${add}`;
  waits.hidden = !all.length && !add;
  if (waits.state === state) return;
  waits.state = state;
  waits.replaceChildren(...add ? [button(`Watch for ${add}`, '', () => { find.value = ''; turnWatch(add, true); find.focus(); })] : [], ...all.map((c) => button(`${c} ×`, `Stop watching for ${c}`, () => { turnWatch(c, false); if (!coarse.matches) find.focus(); })));
}
function button(words: string, name: string, act: () => void): HTMLButtonElement { const b = text('button', words); if (name) { b.setAttribute('aria-label', name); b.title = name; } b.onclick = act; return b; }

/** Nothing that was heard stays in the window. */
function empty(): void {
  list.replaceChildren();
  stations.clear();
  day = [];
  dayState = drawn = '';
  fresh = 0;
  atEnd = true;
  pointing = false;
  forgetCard();
  showParts();
}
/** For forget.ts: also what was looked for goes. */
export function forgetActivity(): void { find.value = ''; cameFrom = null; empty(); draw(true); }

export function toggleActivity(): void {
  if (win.on) return win.close();
  openSide(win);
  askedAt = 0;
  if (!home.grid) askAbout();
  draw(true);
  ticking = setInterval(draw, 500);
}

export function openActivity(): void { if (win.on) openSide(win); else toggleActivity(); }

async function learnAlways(): Promise<void> {
  const band = theBand().id;
  if (band === alwaysFor && performance.now() - askedAt < 30_000) return;
  if (band !== alwaysFor) always = [];
  alwaysFor = band;
  askedAt = performance.now();
  try {
    const reply = await fetch(`/api/always?band=${encodeURIComponent(band)}`);
    if (reply.ok && station.band?.id === band) { const told = await reply.json(); always = Array.isArray(told) ? told.filter(isAlways) : []; draw(true); }
  } catch { /* the log works without it */ }
}

/** The same said again by the same sender is one row, at its latest time. Gives entry and how often. */
function gathered(entries: Entry[]): [Entry, number][] {
  const all = new Map<Entry | string, [Entry, number]>();
  for (const e of entries) {
    const key = e.stream ? e : `${e.decoder} ${e.from ?? ''} ${e.text}`, times = (all.get(key)?.[1] ?? 0) + e.times;
    all.delete(key); // so that it moves to the end
    all.set(key, [e, times]);
  }
  return [...all.values()];
}

function draw(all?: boolean): void {
  if (!station.band || !win.on) return;
  rollOff();
  learnAlways();
  learnDay();
  if (cardIsOpen()) return drawCard(all);
  // Every ten seconds also without news, as nobody stays new.
  const state = `${version} ${dayVersion} ${changes} ${station.band.id} ${isOwner()} ${home.grid} ${Math.floor(live() / 10_000)}`;
  if (all !== true && state === drawn && !byStation) return;
  if (bandDrawn !== station.band.id) { bandDrawn = station.band.id; all = true; }
  drawn = state;
  const typed = find.value.trim(), words = typed.toLowerCase(), call = readCall(typed);
  const id = isIn(KINDS, store.sift) && (store.sift !== 'far' || home.grid) ? store.sift : '', kind = KINDS[id];
  kinds.querySelector<HTMLElement>('[value=far]')!.hidden = orders.querySelector<HTMLElement>('[value=far]')!.hidden = !home.grid; // both have it
  const order = isIn(ORDERS, store.order) && (store.order !== 'far' || home.grid) ? store.order : '';
  // Not while nothing changes, as one of them may be open.
  if (kinds.value !== id) kinds.value = id;
  if (orders.value !== order) orders.value = order;
  const ofKind = gathered(heard()).filter(([e]) => kind[1](e) && (!words || `${e.text} ${e.from ?? ''} ${nameOf(e.decoder)}`.toLowerCase().includes(words)));
  fold.textContent = words || id || only.size ? 'Filter, on' : 'Filter';
  drawChips(ofKind);
  drawWaits(call);
  drawTally();
  const found = ofKind.filter(([e]) => !only.size || only.has(e.decoder));
  const before = byStation && EARLIER[id] ? earlier(words).filter(EARLIER[id]) : [], held = all !== true && holds();
  if (!held) fresh = 0;
  if (!found.length && !before.length) {
    if (!held || !list.querySelector('button')) list.replaceChildren(text('p', typed ? `Nothing here has “${typed}” in it.` : id === 'watch' && !wanted().length ? 'You watch for no call sign yet. Type one above, such as K1ABC, or VK9* for all that begin so.' : id || only.size ? 'Nothing like that lately.' : always.length ? 'Nothing decoded yet. It appears here as soon as something is.' : 'Nothing is decoded on this band by itself. Open a digital signal and it is logged here.'));
  } else if (byStation) drawStations(found, before, held); else drawMessages(found, held);
  drawMore();
  for (const b of views.querySelectorAll('button')) b.setAttribute('aria-pressed', !!b.value === byStation);
  const names = [...new Set(always.map((a) => nameOf(a.decoder)))];
  note.textContent = names.length ? `Always decoding ${names.join(', ')}` : 'Only what you open';
  note.title = always.map((a) => `${nameOf(a.decoder)} at ${mhz(a.freq_hz / 1000)}`).join('\n');
  change.hidden = !isOwner();
}
let bandDrawn = '';

/** How busy the band is with stations that say who they are. */
let tallied = '';
function drawTally(): void {
  const { name } = theBand(), state = `${dayVersion} ${name} ${Math.floor(live() / 10_000)}`;
  if (state !== tallied) {
    tallied = state;
    const { calls, places } = heardOn(name, live() - HOUR), grids = new Set(places.map(squareOf)).size;
    count.textContent = calls ? `${calls.toLocaleString('en')} ${calls === 1 ? 'station' : 'stations'}${grids ? `, ${grids.toLocaleString('en')} ${grids === 1 ? 'grid' : 'grids'}` : ''} on ${name} in the last hour` : '';
  }
  orders.hidden = !byStation;
  tally.hidden = !byStation && !count.textContent;
}

function drawMessages(found: [Entry, number][], held: boolean): void {
  const news = found.slice(-MOST).map(([e, n]) => {
    const row = rowFor(rows, e, go, n), hit = hitOf(e);
    if (e.from && e.decoder !== 'gallery') row.title = `About ${e.from.slice(0, 40)}`;
    row.classList.toggle('mine', !!hit);
    tagRow(row, tagsOf(e.from, hit));
    return row;
  });
  const old = held ? [...list.querySelectorAll<HTMLElement>('.hr')] : [];
  if (!old.length || old.length > MOST + MOST_HELD) { const end = atEnd; show(list, news); if (end) list.scrollTop = list.scrollHeight; return; }
  const there = new Set(old), added = news.filter((row) => !there.has(row));
  if (!added.length) return;
  const at = list.scrollTop;
  show(list, [...old, ...added], true);
  list.scrollTop = at;
  if (list.scrollHeight - at - list.clientHeight >= 40) fresh += added.length;
}

/** One for each mode that runs or found something. Several can be on. */
function drawChips(entries: [Entry, number][]): void {
  const found = new Map<string, number>();
  for (const [e] of entries) found.set(e.decoder, (found.get(e.decoder) ?? 0) + 1);
  const running = new Set(always.map((a) => a.decoder)), ids = [...new Set([...running, ...found.keys(), ...only])].sort((a, b) => +running.has(b) - +running.has(a) || nameOf(a).localeCompare(nameOf(b)));
  const wanted = ['', ...ids];
  if ([...chips.querySelectorAll('button')].map((b) => b.value).join() !== wanted.join()) {
    chips.replaceChildren(...wanted.map((id) => {
      const b = text('button', id ? nameOf(id) : 'All');
      b.value = id;
      b.append(el('small'));
      b.onclick = () => { if (!id) only.clear(); else if (!only.delete(id)) only.add(id); draw(true); };
      return b;
    }));
  }
  for (const b of chips.querySelectorAll('button')) {
    b.setAttribute('aria-pressed', b.value ? only.has(b.value) : !only.size);
    b.toggleAttribute('data-on', running.has(b.value));
    b.title = running.has(b.value) ? 'The station always decodes this' : '';
    b.querySelector('small')!.textContent = String(b.value ? found.get(b.value) ?? 0 : [...found.values()].reduce((a, n) => a + n, 0));
  }
}

/** What the rows are put in order by. Of two that are alike, and with nothing known, the latest goes first. */
const by: Record<Order, (s: Someone) => number> = { '': () => 0, far: (s) => s.km ?? -1, strong: (s) => s.snr ?? -Infinity };
const inOrder = <T extends Someone>(all: T[]): T[] => { const of = by[orders.value as Order]; /* its options are ORDERS */ return all.map((s): [number, T] => [of(s), s]).sort(([a, p], [b, q]) => b > a ? 1 : b < a ? -1 : q.last - p.last).map(([, s]) => s); };
/** Everyone heard lately, and then who was heard earlier today. */
function drawStations(found: [Entry, number][], before: Earlier[], held: boolean): void {
  const all = new Map<string, Someone>();
  for (const [e, times] of found) {
    if (!e.from) continue;
    const key = `${e.decoder} ${e.from}`, was = all.get(key);
    all.set(key, { key, e, call: e.from, decoder: e.decoder, snr: e.snr, last: Math.max(e.last, was?.last ?? 0), n: (was?.n ?? 0) + times, km: farOf(e) });
  }
  const earlierOnes = before.filter((s) => !all.has(s.key));
  if (store.order === 'far') for (const s of earlierOnes) s.km = farOf({ from: s.call, position: s.place });
  const now: Someone[] = inOrder([...all.values()]).slice(0, MOST), past: Someone[] = inOrder(earlierOnes).slice(0, MOST);
  if (held && list.querySelector('.hs')) {
    // Whoever is there stays there, with the time going on, and whoever is new is counted.
    fresh = 0;
    for (const s of [...now, ...past]) {
      const row = stations.get(s.key);
      if (row?.isConnected && row.classList.contains('was') === !s.e) row.querySelector('small')!.textContent = whenOf(s); else fresh++;
    }
    return;
  }
  const keys = new Set([...now, ...past].map((s) => s.key)), follow = list.scrollTop;
  for (const key of stations.keys()) if (!keys.has(key)) stations.delete(key);
  rest.textContent = `And ${earlierOnes.length - past.length} more. Look for a call sign above to find them.`;
  show(list, [...now.map(stationRow), ...past.length ? [cut, ...past.map(stationRow)] : [], ...earlierOnes.length > past.length ? [rest] : []], true);
  list.scrollTop = follow;
  if (!list.children.length) list.replaceChildren(text('p', 'Nobody has given a call sign or name yet.'));
}
const whenOf = (s: Someone): string => `${ago((live() - s.last) / 1000)}${(s.n ?? 0) > 1 ? `, ${s.n} times` : ''}`;
/** One station. `s.e` is its latest message, if that is still here. */
function stationRow(s: Someone): HTMLElement {
  let row = stations.get(s.key);
  if (!row) {
    row = el('button', 'hs');
    row.dataset.key = s.key;
    row.onclick = () => openStation(s.call);
    row.append(text('b', s.call.slice(0, 40)), el('span', 'tags'), text('span', nameOf(s.decoder), 'md'), el('span', 'db'), el('small'), el('span', 'ws'), el('span', 'far'));
    stations.set(s.key, row);
  }
  const [, tags, , db, when, words, far] = row.children as unknown as [Element, Element & { about?: string }, Element, Element, Element, Element, Element], hit = s.e ? hitOf(s.e) : findCall(s.call, wanted()), mine = tagsOf(s.call, hit);
  const put = (e: Element, words: string): void => { if (e.textContent !== words) e.textContent = words; };
  row.classList.toggle('was', !s.e);
  row.classList.toggle('mine', !!hit);
  const about = mine.map((t) => t.title).join();
  if (tags.about !== about) { tags.about = about; tags.replaceChildren(...mine.map(tagOf)); }
  put(db, s.snr == null ? '' : `${Math.round(s.snr)} dB`.replace('-', '−'));
  put(when, whenOf(s));
  const place = whereFrom(s.e?.position ?? s.place ?? placeOf(s.call));
  put(words, s.e ? s.e.text.slice(0, 300) : [s.band, (s.times ?? 0) > 1 && `${s.times} times`, place].filter(Boolean).join(', '));
  put(far, s.e ? place : '');
  return row;
}

/** Who else the station heard in the last day, on any band. */
function earlier(wanted: string): Earlier[] {
  const state = `${dayVersion} ${wanted} ${[...only]} ${Math.floor(live() / 30_000)}`;
  if (state !== dayState) {
    dayState = state;
    day = heardStations(live() - DAY).filter((s) => (!only.size || only.has(s.decoder)) && (!wanted || `${s.call} ${nameOf(s.decoder)} ${s.band}`.toLowerCase().includes(wanted)));
  }
  return day;
}
let day: Earlier[] = [], dayState = '';
const cut = text('p', 'Earlier today', 'cut'), rest = text('p', '');

function saveTable(): void {
  const all = everything();
  if (!all.length) return toast('Nothing has been decoded yet.');
  saveAsTable('Activity', [['Time (UTC)', 'MHz', 'Mode', 'From', 'Message', 'dB', 'Latitude', 'Longitude'], ...all.map((e) => [stamp(e.ms), mhz(e.f), nameOf(e.decoder), e.from, e.text, e.snr == null ? '' : Math.round(e.snr), e.position?.lat, e.position?.lon])]);
}
