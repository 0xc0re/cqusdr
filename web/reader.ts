// What a receiver reads, in its window. There are three kinds, and each is laid out in its own way: messages in
// time slots under a line for each slot, running text joined by signal, and reports with who sent them.
// `r.list` is what was read, oldest first; what is shown of it, and how, is in `r.reader`.
import { live } from './clock.js';
import { nameOf } from './heard.js';
import { askAbout, station as home } from './map-data.js';
import { whereFrom } from './map-panel.js';
import { MODES } from './modes.js';
import { callsIn, isCQ } from './rows.js';
import { copy } from './share.js';
import { saveAsTable, saveAsText, stamp } from './table.js';
import { ICON, coarse, el, hit, mhz, say, text, toast } from './util.js';
import type { Entry } from './heard.js';
import type { ModeName } from './modes.js';
import type { Receiver } from './receivers.js';

type Kind = 'slots' | 'text' | 'reports';
/** A way to arrange them. */
type Way = 'Time' | 'Frequency' | 'Sender';
/** A row of the list: the entries in it, and what it was filled for. The line of a time slot has no entries. */
type Row = HTMLDivElement & { state?: string | number, entries?: Entry[] };
/** An entry in running text, and the version of it that is written there. */
type Piece = HTMLSpanElement & { state?: number };
/** Running text of one signal, from `first` to `last`. `was`: from before the window was opened. */
type Paragraph = { key: string, f: Khz, first: SignalMs, last: SignalMs, size: number, was: boolean, entries: Entry[] };
/** What is known about an entry: its words, who sent it, and where in the words which call signs are. */
type About = { version: number, words: string, from: string | null, marks: [at: number, call: string][], calls: Set<string> };
/** What a receiver's window shows of its list, and how. */
export type Reader = {
  root: HTMLElement, q: <E extends HTMLElement = HTMLElement>(selector: string) => E,
  list: HTMLElement, find: HTMLInputElement, more: HTMLElement,
  /** How it is arranged, if somebody chose that, and only calls to anyone. */
  way: Way | '', cq: boolean,
  /** The call sign that is followed, without what is added to it, or '', the same as it was sent, and whether all others are left out. */
  follow: string, name: string, only: boolean,
  /** The list as it was when somebody held it. */
  held: Entry[] | null,
  /** Whether it stays at its end, and whether a pointer is on it. */
  end: boolean, pointing: boolean,
  /** The newest version that could be seen. */
  mark: number,
  /** Something is to be drawn, or all of it. */
  dirty: boolean, whole: boolean,
  /** When it was looked at last for what is too old. */
  tidied: SignalMs,
  /** Its rows by what they are for, those of the last picture, and the entries in running text. */
  nodes: Map<Entry | string, Row>, used: Set<Entry | string>, rows: WeakMap<Entry, Piece>,
  /** What is listed now. */
  shown: Entry[], overs: Paragraph[],
  /** What it says until something was read. */
  waiting?: string | undefined,
  /** For what it was drawn last: the mode, the height and where the list was then, why it holds still, the frequency, our own place, and the ways to choose from. */
  mode?: ModeName, room?: number, place?: ParentNode | null, busy?: string, at?: Khz, grid?: string | null, ways?: string,
  /** The words above what is left out, and those of an empty list. */
  early?: HTMLElement, none?: HTMLElement,
};
/** Whether something has what is looked for. */
type Sieve = (e: Entry) => boolean;

const KEEP = 2000, OLD = 3600_000;  // what a window keeps: so many entries, for so many milliseconds
const MOST = 600;                   // rows on the page at once
const WAITING = 1200;               // and with those that came while the pointer was on them
const LONGEST = 1000;               // letters of one entry
const SAME_LINE = 5000, SAME_OVER = 60_000, FULL = 2000; // milliseconds without a letter that end a line and a paragraph, and the letters in one
const NEAR = .03;                   // kilohertz between what counts as one signal
const SILENT = 4;                   // slots after which a signal steps back

/** Seconds of a time slot. */
const SLOTS: Partial<Record<ModeName, number>> = { FT8: 15, FT4: 7.5, JS8: 15, MSK144: 15, JT65: 60, JT9: 60, FST4: 60, Q65: 60, WSPR: 120, FST4W: 120 };
const BEGINS = 500;                 // milliseconds into its slot that FT8 begins; the others are less exact than their slots are long
const TEXT = new Set<ModeName>(['CW', 'Morse, all', 'PSK31', 'PSK63', 'PSK125', 'PSK31, all', 'PSK63, all', 'RTTY', 'RTTY 450', 'RTTY 85', 'RTTY, all', 'MFSK16', 'MFSK32', 'DominoEX 8', 'DominoEX 11', 'DominoEX 16', 'DominoEX 22', 'THOR 16', 'QPSK31', 'QPSK63', 'QPSK125', 'MT63-500', 'MT63-1000', 'MT63-2000', 'Throb 1', 'Throb 2', 'Throb 4', 'ThrobX 1', 'ThrobX 2', 'ThrobX 4', 'Olivia 8/250', 'Olivia 8/500', 'Olivia 16/500', 'Olivia 16/1000', 'Olivia 32/1000', 'Contestia 8/250', 'Contestia 8/500', 'Contestia 16/500', 'Contestia 16/1000', 'Contestia 32/1000', 'NAVTEX', 'SITOR-B']);
/** Those that say the same over and over, where who is there matters more than when. */
const ROLL = new Set<ModeName>(['ADS-B', 'UAT', 'Ships', 'FANET', 'Sensors', 'Meters', 'Balloon RS41', 'Balloon DFM', 'Balloon M10', 'Balloon M20', 'Balloon MTS01']);
const NO_CQ = new Set<ModeName>(['WSPR', 'FST4W', 'NAVTEX', 'SITOR-B']);
const kindOf = (r: Receiver): Kind => SLOTS[r.mode] ? 'slots' : TEXT.has(r.mode) ? 'text' : 'reports';
/** The ways to arrange each kind, the usual one first. */
function waysOf(r: Receiver): [Way, ...Way[]] {
  const kind = kindOf(r);
  if (kind === 'slots') return ['Time', 'Frequency'];
  if (kind === 'text') return MODES[r.mode].wide ? ['Time', 'Frequency'] : ['Time'];
  return ROLL.has(r.mode) ? ['Sender', 'Time'] : ['Time', 'Sender'];
}

export const READER = `<div class="rd"><div class="rb"><button class="cq" title="Only calls to anyone">CQ</button><input class="fi" placeholder="Find" aria-label="Find in this list" autocomplete="off" maxlength="40"><button class="nw" title="Show what is new" hidden></button><button class="ho"></button><button class="mr" aria-expanded="false" title="Arrange, copy and save">More</button></div>
<div class="rb rm2" hidden><div class="seg" role="group" aria-label="Arrange by"></div><button class="cy">Copy</button><button class="sv">Save</button></div>
<div class="tx" tabindex="0" role="log" aria-live="off" aria-label="Decoded text"></div>
<div class="fo" hidden><b></b><span></span><button class="on" title="Leave out everything else">Only these</button><button class="sp" aria-label="Stop following">×</button></div></div>`;

export function buildReader(r: Receiver): void {
  const root = r.el.querySelector<HTMLElement>('.rd')!, q = <E extends HTMLElement = HTMLElement>(s: string): E => root.querySelector<E>(s)!; // all of it is in READER
  const s: Reader = r.reader = { root, q, list: q('.tx'), find: q('.fi'), more: q('.rm2'), way: '', cq: false, follow: '', only: false, held: null, end: true, pointing: false, mark: 0, dirty: true, whole: false, name: '', tidied: -Infinity, nodes: new Map(), used: new Set(), rows: new WeakMap(), shown: [], overs: [] };
  const again = () => { s.dirty = s.whole = true; tickReader(r); };
  q('.cq').onclick = () => { s.cq = !s.cq; again(); };
  s.find.oninput = again;
  q('.ho').onclick = () => { s.held = s.held ? null : [...r.list]; if (!s.held) s.end = true; again(); };
  q('.nw').onclick = () => { s.held = null; s.end = true; s.pointing = false; again(); s.list.focus({ preventScroll: true, focusVisible: false }); };
  q('.mr').onclick = () => { s.more.hidden = !s.more.hidden; q('.mr').setAttribute('aria-expanded', !s.more.hidden); again(); };
  q('.cy').onclick = async () => {
    if (!s.shown.length) return toast('There is nothing to copy yet.');
    const words = asText(r, s), what = counted(s.shown.length, r);
    toast(await copy(words) ? `Copied ${what}.` : 'This browser did not allow copying.');
  };
  q('.sv').onclick = () => {
    if (!s.shown.length) return toast('There is nothing to save yet.');
    const name = `${r.mode} ${mhz(r.f)}`.replaceAll(',', '');
    if (kindOf(r) === 'text') saveAsText(name, asText(r, s)); else saveAsTable(name, asTable(r, s));
    toast(`Saved ${counted(s.shown.length, r)}.`);
  };
  q('.on').onclick = () => { s.only = !s.only; again(); };
  q('.sp').onclick = () => { follow(r, ''); s.list.focus({ preventScroll: true, focusVisible: false }); };
  // Rows must not move under a pointer. A finger is only there while it presses.
  s.list.onpointerenter = (k) => { if (k.pointerType !== 'touch') s.pointing = true; };
  s.list.onpointerleave = () => { if (s.pointing) { s.pointing = false; again(); } };
  // Moved to the whole screen, or made larger, a list scrolls by itself. That is nobody's wish.
  s.list.addEventListener('scroll', () => { if (s.list.clientHeight && s.room === s.list.clientHeight && s.place === s.root.parentNode) s.end = atEnd(s.list); });
  s.list.onclick = (k) => {
    if (isSelecting(s)) return;
    const at = hit(k), call = at?.closest<HTMLElement>('[data-call]')?.dataset.call ?? (coarse.matches ? at?.closest<HTMLElement>('[data-from]')?.dataset.from : null);
    if (call) follow(r, bare(call) === s.follow ? '' : call);
  };
  // From call sign to call sign, as there can be hundreds of them.
  s.list.onkeydown = (k) => {
    const step = k.key === 'ArrowDown' ? 1 : k.key === 'ArrowUp' ? -1 : 0, at = k.target;
    if (k.key === 'Enter' || k.key === ' ') { if (at instanceof HTMLElement && at.dataset.call) { k.preventDefault(); at.click(); } return; }
    if (!step) return;
    const all = [...s.list.querySelectorAll<HTMLElement>('[data-call]')];
    if (!all.length) return;
    k.preventDefault();
    const i = all.findIndex((b) => b === at);
    (i < 0 ? all.at(step < 0 ? -1 : 0) : all[i + step])?.focus();
  };
  s.list.addEventListener('focusout', () => { s.dirty = true; });
}

const atEnd = (list: HTMLElement): boolean => list.scrollHeight - list.scrollTop - list.clientHeight < 40;
function isSelecting(s: Reader): boolean { const now = getSelection(); return !!now && !now.isCollapsed && s.list.contains(now.anchorNode); }
/** A call sign without what is added to it, as in K1ABC/P. */
const bare = (call: string): string => call.split('/').reduce((a, b) => b.length > a.length ? b : a, '').toUpperCase();
const counted = (n: number, r: Receiver): string => { const word = { slots: 'message', text: 'line', reports: 'report' }[kindOf(r)]; return `${n} ${word}${n === 1 ? '' : 's'}`; };
const clock = (ms: SignalMs): string => new Date(ms).toISOString().slice(11, 19);
const decibels = (e: Entry): string => e.snr == null ? '' : `${Math.round(e.snr)} dB`.replace('-', '−');

/** What was sent, without what would only disturb. New lines stay in running text. */
function wordsOf(e: Entry): string {
  const words = e.text.slice(0, LONGEST);
  return e.stream ? words.replace(/\r\n?/g, '\n').replace(/\n[\s]*\n/g, '\n').replace(/[\0-\x08\x0b-\x1f\x7f-\x9f]/g, '').trim() : words.replace(/[\0-\x1f\x7f-\x9f]+/g, ' ');
}
/** Six letters of a place, such as FN42AB, have the form of a call sign. */
const isPlace = (words: string): boolean => /^[A-R]{2}\d\d[A-X]{2}$/.test(words);
/** What is known about an entry: its words, and who sent it or is named in it. */
const known = new WeakMap<Entry, About>();
function about(e: Entry): About {
  let k = known.get(e);
  if (!k || k.version !== e.version) {
    const words = wordsOf(e), from = e.from?.slice(0, 40) ?? null, marks: About['marks'] = [], at = from ? words.indexOf(from) : -1;
    if (from && at >= 0) marks.push([at, from]);
    for (const [i, call] of callsIn(words)) if (!isPlace(call) && (!from || at < 0 || i >= at + from.length || i + call.length <= at)) marks.push([i, call]);
    marks.sort((a, b) => a[0] - b[0]);
    k = { version: e.version, words, from, marks, calls: new Set([...marks.map(([, call]) => bare(call)), ...from ? [bare(from)] : []]) };
    known.set(e, k);
  }
  return k;
}

// ---------- what is kept ----------
/** Something decoded: a new entry, or more of one that is there. Without an entry the whole list is new. */
export function addRow(r: Receiver, entry?: Entry): void {
  if (r.pic) return;
  if (entry && r.list.at(-1) !== entry && !r.list.includes(entry)) r.list = [...r.list, entry].slice(-KEEP);
  r.reader.dirty = true;
  if (!entry && r.list.length) { r.reader.end = true; tickReader(r); }
}
/** Its text goes, and what was chosen stays: for another list, or none. */
export function wipe(r: Receiver): void {
  const s = r.reader;
  Object.assign(s, { held: null, end: true, pointing: false, dirty: true, whole: true, mark: 0, shown: [], overs: [] } satisfies Partial<typeof s>);
  s.nodes.clear();
  s.rows = new WeakMap();
  s.list.replaceChildren();
}
/** Everything goes, also whom it followed and what was looked for. */
export function forgetReader(r: Receiver): void {
  Object.assign(r.reader, { way: '', cq: false, follow: '', only: false } satisfies Partial<typeof r.reader>);
  r.reader.find.value = r.reader.name = '';
  for (const e of r.reader.q('.fo').children) if (e.tagName !== 'BUTTON') e.textContent = '';
  wipe(r);
}
/** Mark what one station sent and what was sent to it. Without a call sign that ends. */
export function follow(r: Receiver, call: string): void {
  const s = r.reader;
  s.follow = call ? bare(call) : '';
  s.name = call.slice(0, 40);
  if (!s.follow) s.only = false;
  for (const b of s.list.querySelectorAll<HTMLElement>('[data-call]')) mark(b, s);
  s.dirty = true;
  if (s.only || !s.follow) s.whole = true; else dim(r, s);
  tickReader(r);
  say(s.follow ? `Following ${s.name}, ${s.q('.fo span').textContent}` : 'Not following anyone');
}
const mark = (b: HTMLElement, s: Reader): void => b.setAttribute('aria-pressed', !!s.follow && bare(b.dataset.call ?? '') === s.follow);

// ---------- the parts of a row ----------
/** The words, with each call sign to click. Always text, never markup. */
function speak(box: Element, e: Entry, s: Reader, from = 0): void {
  const { words, marks, from: sender } = about(e), out: (string | HTMLElement)[] = [];
  for (const [at, call] of marks) {
    if (at < from) continue;
    if (at > from) out.push(words.slice(from, at));
    const b = text('b', call);
    b.dataset.call = call;
    b.tabIndex = -1;
    b.setAttribute('role', 'button');
    b.title = `Follow ${call}`;
    b.classList.toggle('by', !e.stream && call === sender);
    mark(b, s);
    out.push(b);
    from = at + call.length;
  }
  if (from < words.length) out.push(words.slice(from));
  box.replaceChildren(...out);
}
const unit = (cls: string, number: string, name: string): HTMLElement => { const e = text('span', number, cls); if (number) e.append(text('i', ` ${name}`)); return e; };
/** The audio frequency, or where it was if the receiver isn't there any more. */
function pitch(r: Receiver, e: Entry): HTMLElement {
  const hz = Math.round((e.f - r.f) * 1000);
  return hz >= 0 && hz <= MODES[r.mode].max * 1000 ? unit('hz', String(hz), 'Hz') : text('span', mhz(e.f), 'hz');
}
const loud = (e: Entry): HTMLElement => unit('db', decibels(e).replace(' dB', ''), 'dB');

/** The row called `key`, filled by `fill` when `state` changed. With `still` it only fills what is new or at the end. */
function row(s: Reader, key: Entry | string, cls: string, state: string | number, fill: (e: Row) => void, still?: boolean): Row {
  let e = s.nodes.get(key);
  if (!e) { e = el('div', cls); s.nodes.set(key, e); } else if (still && e !== s.list.lastChild) { s.used.add(key); return e; }
  s.used.add(key);
  if (e.state !== state) { e.state = state; fill(e); }
  return e;
}
const stand = (s: Reader, e: Row, entry: Entry, { was, off, call }: { was: boolean, off: unknown, call?: boolean }, all = [entry]): Row => { e.entries = all; e.classList.toggle('was', !!was); e.classList.toggle('off', !!off); e.classList.toggle('call', !!call); const { from } = about(entry); if (from) e.dataset.from = from; return e; };

// ---------- the three kinds ----------
/** Whether something has what is looked for. */
function sieve(r: Receiver, s: Reader): Sieve {
  const wanted = s.find.value.trim().toLowerCase();
  return (e) => (!s.cq || /\bCQ\b/.test(e.text)) && (!wanted || `${e.text} ${e.from ?? ''}`.toLowerCase().includes(wanted));
}
/** Whether an entry is from the station that is followed, or to it. Names other than call signs are only found by their letters. */
const names = (r: Receiver, s: Reader, e: Entry): boolean => about(e).calls.has(s.follow) || kindOf(r) === 'reports' && e.text.toUpperCase().includes(s.follow);
/** Who isn't followed steps back. */
function dim(r: Receiver, s: Reader): void {
  for (const row of s.list.children as HTMLCollectionOf<Row>) if (row.entries) row.classList.toggle('off', !!s.follow && !row.entries.some((e) => names(r, s, e)));
}

function slots(r: Receiver, s: Reader, all: Entry[], still: boolean): HTMLElement[] {
  const long = SLOTS[r.mode]! * 1000, /* only those with slots come here: see kindOf() */ slotOf = (e: Entry) => Math.round((e.ms - BEGINS) / long), old = (e: Entry) => !!r.old?.has(e), fits = sieve(r, s);
  const order = [...all].sort((a, b) => Number(old(b)) - Number(old(a)) || a.ms - b.ms);
  const found = order.filter((e) => fits(e) && (!s.only || names(r, s, e)));
  s.shown = found;
  if (way(r, s) === 'Frequency') return spread(r, s, found, slotOf);
  const shown = found.slice(-MOST), many = new Map<string, number>(), nodes: HTMLElement[] = [];
  const keyOf = (e: Entry) => `${old(e) ? 'o' : 's'}${slotOf(e)}`;
  for (const e of shown) many.set(keyOf(e), (many.get(keyOf(e)) ?? 0) + 1);
  let last: string | null = null, before: Entry | null = null;
  for (const e of shown) {
    const key = keyOf(e), n = many.get(key) ?? 0;
    if (before && old(before) && !old(e)) nodes.push(cutHere(r));
    if (key !== last) {
      const slot = row(s, key, 'slot', n, (d) => d.replaceChildren(text('time', clock(slotOf(e) * long)), text('small', counted(n, r))), still);
      slot.classList.toggle('was', old(e));
      nodes.push(slot);
    }
    last = key;
    before = e;
    nodes.push(stand(s, row(s, e, 'rr', `${e.version} ${r.f}`, (d) => {
      const w = el('span', 'ws');
      speak(w, e, s);
      if (e.times > 1) w.append(text('small', ` ${e.times} times`));
      d.replaceChildren(w, pitch(r, e), loud(e));
    }, still), e, { was: old(e), off: s.follow && !names(r, s, e), call: isCQ(e) }));
  }
  if (before && old(before)) nodes.push(cutHere(r));
  return nodes;
}
/** One row for each signal, from the lowest to the highest. */
function spread(r: Receiver, s: Reader, found: Entry[], slotOf: (e: Entry) => number): HTMLElement[] {
  const all = new Map<string, { key: string, e: Entry, n: number }>();
  for (const e of found) { const key = `f${e.from ?? Math.round(e.f * 50)}`, g = all.get(key); all.set(key, { key, e, n: (g?.n ?? 0) + e.times }); }
  const latest = Math.max(...found.map(slotOf));
  return [...all.values()].sort((a, b) => a.e.f - b.e.f || (a.key < b.key ? -1 : 1)).slice(0, MOST).map(({ key, e, n }) => stand(s, row(s, key, 'rr fr1', `${e.version} ${n} ${r.f}`, (d) => {
    const w = el('span', 'ws');
    speak(w, e, s);
    d.replaceChildren(pitch(r, e), w, text('small', n > 1 ? `${n}×` : ''), loud(e), text('time', clock(e.ms)));
  }), e, { was: latest - slotOf(e) >= SILENT, off: s.follow && !names(r, s, e), call: isCQ(e) }));
}

/** Letters that belong together: a paragraph for as long as a signal goes on, with a line for each time it paused. */
function paragraphs(r: Receiver, all: Entry[], joined: boolean): Paragraph[] {
  const out: Paragraph[] = [], open = new Map<number, Paragraph>();
  for (const e of all) {
    const at = Math.round(e.f / NEAR), was = !!r.old?.has(e);
    let p: Paragraph | null | undefined = [at, at - 1, at + 1].map((n) => open.get(n)).find((o) => o && Math.abs(o.f - e.f) <= NEAR);
    if (p && !joined && (e.ms - p.last > SAME_OVER || e.ms < p.first || p.size > FULL || p.was !== was)) p = null;
    if (!p) out.push(p = { first: e.ms, last: e.last, f: e.f, size: 0, was, entries: [], key: `p${e.n}` });
    p.entries.push(e);
    p.last = e.last;
    p.size += e.text.length;
    p.was &&= was;
    open.set(Math.round(p.f / NEAR), p);
  }
  return out;
}
function running(r: Receiver, s: Reader, all: Entry[], still: boolean): HTMLElement[] {
  const fits = sieve(r, s), byPlace = way(r, s) === 'Frequency';
  let found = paragraphs(r, all, byPlace).filter((p) => p.entries.some(fits) && (!s.only || p.entries.some((e) => names(r, s, e))));
  if (byPlace) found.sort((a, b) => a.f - b.f);
  s.shown = found.flatMap((p) => p.entries);
  s.overs = found;
  if (!byPlace) {
    let first = found.length, room = MOST;
    while (first > 0 && room > 0) room -= found[--first]!.entries.length;
    found = found.slice(first);
  }
  const nodes: HTMLElement[] = [];
  // Here and below a place before another one is there, and a paragraph has an entry.
  found.forEach((p, i) => {
    if (i && found[i - 1]!.was && !p.was && !byPlace) nodes.push(cutHere(r));
    const e = p.entries.at(-1)!, off = s.follow && !p.entries.some((q) => names(r, s, q));
    const over = stand(s, row(s, p.key, 'over', `${e.version} ${p.entries.length}`, (d) => {
      if (!d.firstChild) d.append(el('div', 'ov'), el('div', 'ws'));
      d.firstElementChild!.replaceChildren(text('time', clock(p.first)), text('span', `${mhz(p.f)} MHz`, 'hz'), loud(p.entries.findLast((q) => q.snr != null) ?? e));
      lines(d.lastElementChild!, p.entries, s);
    }, still), e, { was: p.was, off }, p.entries);
    delete over.dataset.from;
    nodes.push(over);
  });
  if (found.at(-1)?.was && !byPlace) nodes.push(cutHere(r));
  return nodes;
}
/** Between two entries of a signal: nothing where only the length of the first ended it, or a new line. */
const gap = (before: Entry, e: Entry): string => e.ms - before.last >= SAME_LINE || /[\r\n]\s*$/.test(before.text) ? '\n' : /\s$/.test(before.text) ? ' ' : '';
/** Only the lines that changed are written again, so that the others can be read, clicked and marked in peace. */
function lines(box: Element, entries: Entry[], s: Reader): void {
  const wanted = entries.map((e): Piece => { let line = s.rows.get(e); if (!line) s.rows.set(e, line = el('span', 'li')); return line; });
  const at = box.children;
  if ([...at].some((line, i) => line !== wanted[i])) box.replaceChildren();
  entries.forEach((e, i) => {
    const line = wanted[i]!, before = entries[i - 1];
    if (line.state !== e.version) {
      line.state = e.version;
      speak(line, e, s);
      line.title = clock(e.ms);
    }
    if (line.parentNode === box) return;
    if (before) box.append(gap(before, e));
    box.append(line);
  });
}

let asked = false;
function placeOf(e: Entry): string {
  if (!e.position) return '';
  if (!home.grid && !asked) { asked = true; askAbout(); }
  return whereFrom(e.position);
}
function reports(r: Receiver, s: Reader, all: Entry[], still: boolean): HTMLElement[] {
  const fits = sieve(r, s), old = (e: Entry) => !!r.old?.has(e), named = (e: Entry) => names(r, s, e);
  const found = all.filter((e) => fits(e) && (!s.only || named(e)));
  s.shown = found;
  if (way(r, s) === 'Sender') {
    // Who came first stays first, so nobody changes places.
    const by = new Map<string, { key: string, e: Entry, n: number }>();
    for (const e of found) { const key = `r${e.from ?? e.text}`, g = by.get(key); by.set(key, { key, e, n: (g?.n ?? 0) + e.times }); }
    return [...by.values()].slice(-MOST).map(({ key, e, n }) => stand(s, row(s, key, 'who1', `${e.version} ${n} ${home.grid}`, (d) => {
      const { words, from, marks } = about(e), name = el('span', 'nm1'), w = el('span', 'ws'), starts = from && words.startsWith(from);
      if (from) { speak(name, { ...e, text: from, version: -1 }, s); }
      if (starts && !marks.some(([at]) => at >= from.length)) w.textContent = words.slice(from.length).replace(/^[\s:,]+/, ''); else speak(w, e, s, starts ? from.length : 0);
      w.title = words;
      d.replaceChildren(name, text('small', [n > 1 && `${n} times`, placeOf(e)].filter(Boolean).join(', ')), loud(e), text('time', clock(e.last)), w);
    }), e, { was: old(e), off: s.follow && !named(e) }));
  }
  const nodes: HTMLElement[] = [];
  let before: Entry | null = null, time = '';
  for (const e of found.slice(-MOST)) {
    if (before && old(before) && !old(e)) { nodes.push(cutHere(r)); time = ''; }
    before = e;
    const d = stand(s, row(s, e, 'rp', `${e.version} ${home.grid}`, (d) => {
      const w = el('span', 'ws');
      speak(w, e, s);
      const more = [e.times > 1 && `${e.times} times`, placeOf(e)].filter(Boolean).join(', ');
      if (more) w.append(text('small', more));
      d.replaceChildren(text('time', clock(e.ms)), w, loud(e));
    }, still), e, { was: old(e), off: s.follow && !named(e) });
    d.classList.toggle('same', time === clock(e.ms));
    time = clock(e.ms);
    nodes.push(d);
  }
  if (before && old(before)) nodes.push(cutHere(r));
  return nodes;
}
const cutHere = (r: Receiver): HTMLElement => r.cut ??= text('p', 'Before you came', 'cut');
const way = (r: Receiver, s: Reader): Way => waysOf(r).find((name) => name === s.way) ?? waysOf(r)[0];

// ---------- drawing ----------
/** Several times a second, and at once after a click. `waiting` is what it says until something was read. */
export function tickReader(r: Receiver, waiting = r.reader.waiting): void {
  const s = r.reader, now = live();
  if (s.waiting !== waiting) { s.waiting = waiting; s.dirty = true; }
  if (s.mode !== r.mode) { if (s.mode) forgetReader(r); s.mode = r.mode; }
  s.root.toggleAttribute('data-pic', !!r.pic);
  if (r.pic) return;
  if (!(now - s.tidied < 5000)) {
    s.tidied = now;
    const left = r.list.filter((e) => now - Math.max(e.since, e.last) < OLD);
    if (left.length !== r.list.length) { r.list = left; s.dirty = true; }
  }
  // What somebody holds, points at, marks or reached with the keyboard stays where it is.
  const at = document.activeElement, reached = !!at && at !== s.list && s.list.contains(at) && at.matches(':focus-visible');
  s.pointing &&= s.list.matches(':hover');
  const busy = s.held ? 'held' : isSelecting(s) ? 'marked' : s.pointing || reached ? 'pointing' : '';
  if (s.room !== s.list.clientHeight || s.place !== s.root.parentNode) requestAnimationFrame(() => { s.room = s.list.clientHeight; s.place = s.root.parentNode; });
  if (busy !== s.busy) { s.dirty = true; s.busy = busy; }
  if (s.dirty || s.at !== r.f || s.grid !== home.grid) draw(r, s, busy);
  else if (s.end && !busy && way(r, s) === 'Time') toEnd(s.list);
}
function toEnd(list: HTMLElement): void { if (list.clientHeight && list.scrollHeight - list.scrollTop - list.clientHeight > 1) list.scrollTop = list.scrollHeight; }

function draw(r: Receiver, s: Reader, busy: string): void {
  s.dirty = false;
  s.at = r.f;
  s.grid = home.grid;
  const whole = s.whole;
  s.whole = false;
  const all = s.held ?? r.list, kind = kindOf(r), ordered = way(r, s) !== 'Time';
  const frozen = !whole && (busy === 'held' || busy === 'marked' || busy && way(r, s) === 'Frequency') && s.list.firstChild;
  if (!frozen) {
    const still = !whole && !!busy && s.list.childElementCount > 0;
    s.used = new Set();
    let nodes = !all.length ? [] : { slots, text: running, reports }[kind](r, s, all, still);
    if (!all.length) s.shown = [];
    if (still) append(s.list, nodes); else {
      const left = kind !== 'text' && way(r, s) === 'Time' ? s.shown.length - MOST : 0;
      if (left > 0) nodes = [earlier(s, left), ...nodes];
      if (!nodes.length) nodes = [empty(r, s, all)];
      put(s.list, nodes);
      for (const key of s.nodes.keys()) if (!s.used.has(key)) s.nodes.delete(key);
      if (s.end && !ordered && !s.held) toEnd(s.list);
    }
  }
  if (!frozen && !busy && (s.end || ordered)) s.mark = r.list.reduce((n, e) => Math.max(n, e.version), s.mark);
  controls(r, s, kind);
}
/** Exactly these rows, touching only what changed. */
function put(list: HTMLElement, nodes: HTMLElement[]): void {
  const wanted = new Set<Node>(nodes);
  for (const old of [...list.childNodes]) if (!wanted.has(old)) old.remove();
  let at = list.firstChild;
  for (const n of nodes) if (n === at) at = at.nextSibling; else list.insertBefore(n, at);
}
/** Only what goes below the last row, so that none of the others moves. */
function append(list: HTMLElement, nodes: HTMLElement[]): void {
  const i = nodes.findIndex((n) => n === list.lastChild);
  if (i >= 0 && list.childElementCount < WAITING) list.append(...nodes.slice(i + 1));
}
function earlier(s: Reader, n: number): HTMLElement {
  s.early ??= text('p', '', 'cut');
  s.early.textContent = `${n.toLocaleString('en')} earlier ones are left out here. Find, Copy and Save have them.`;
  return s.early;
}
function empty(r: Receiver, s: Reader, all: Entry[]): HTMLElement {
  s.none ??= text('p', '', 'idle');
  const wanted = s.find.value.trim();
  const words = !all.length ? s.waiting ?? '' : wanted ? `Nothing here has “${wanted}” in it.` : s.only ? `Nothing here is from or to ${s.name}.` : 'No CQ here yet.';
  if (s.none.textContent !== words) s.none.textContent = words;
  return s.none;
}
const set = (e: HTMLElement, words: string): void => { if (e.textContent !== words) e.textContent = words; };
function controls(r: Receiver, s: Reader, kind: Kind): void {
  const { q } = s, fits = sieve(r, s), press = (e: Element, on: unknown) => e.setAttribute('aria-pressed', !!on);
  q('.cq').hidden = kind === 'reports' || NO_CQ.has(r.mode);
  press(q('.cq'), s.cq);
  const hold = q('.ho');
  if (hold.getAttribute('aria-pressed') !== String(!!s.held)) {
    press(hold, s.held);
    hold.innerHTML = s.held ? ICON.play : ICON.pause;
    hold.title = s.held ? 'Let the list go on' : 'Hold the list still';
    hold.setAttribute('aria-label', 'Hold the list still');
  }
  // What came and can't be seen yet.
  const below = s.held || s.busy || !s.end && way(r, s) === 'Time';
  const fresh = below && (s.held || way(r, s) !== 'Time' || !s.list.clientHeight || s.list.scrollHeight - s.list.scrollTop - s.list.clientHeight > 4 || s.busy === 'marked')
    ? r.list.filter((e) => e.version > s.mark && fits(e) && (!s.only || names(r, s, e))).length : 0;
  q('.nw').hidden = !fresh;
  set(q('.nw'), `${fresh} new`);
  const ways = waysOf(r), seg = q('.rm2 .seg');
  if (s.ways !== ways.join()) {
    s.ways = ways.join();
    seg.replaceChildren(...ways.map((name) => { const b = text('button', name); b.onclick = () => { s.way = name; s.end = true; s.dirty = s.whole = true; tickReader(r); }; return b; }));
    seg.hidden = ways.length < 2;
  }
  for (const b of seg.children) press(b, b.textContent === way(r, s));
  q('.cy').title = `Copy what is listed: ${counted(s.shown.length, r)}`;
  q('.sv').title = kind === 'text' ? 'Save it as a text file' : 'Save it as a table';
  q('.fo').hidden = !s.follow;
  if (!s.follow) return;
  const theirs = (s.held ?? r.list).filter((e) => names(r, s, e)), at = theirs.findLast((e) => e.position && e.from && bare(e.from) === s.follow);
  set(q('.fo b'), s.name);
  set(q('.fo span'), [counted(theirs.length, r), at && placeOf(at)].filter(Boolean).join(', '));
  press(q('.on'), s.only);
}

// ---------- to take along ----------
const hertz = (r: Receiver, e: Entry): number | '' => { const hz = Math.round((e.f - r.f) * 1000); return hz >= 0 && hz <= MODES[r.mode].max * 1000 ? hz : ''; };
function asText(r: Receiver, s: Reader): string {
  if (kindOf(r) === 'text') return s.overs.map((p) => `${stamp(p.first)} UTC  ${mhz(p.f)} MHz\n${p.entries.map((e, i) => (i ? gap(p.entries[i - 1]!, e) : '') + about(e).words).join('')}`).join('\n\n');
  const slot = kindOf(r) === 'slots';
  return s.shown.map((e) => [clock(e.ms), decibels(e).padStart(6), ...slot ? [`${hertz(r, e)} Hz`.padStart(7)] : [], about(e).words].join('  ')).join('\n');
}
function asTable(r: Receiver, s: Reader): unknown[][] {
  const slot = kindOf(r) === 'slots';
  return [['Time (UTC)', 'MHz', ...slot ? ['Audio Hz'] : [], 'Mode', 'From', 'Message', 'dB', 'Latitude', 'Longitude'],
    ...s.shown.map((e) => [stamp(e.ms), mhz(e.f), ...slot ? [hertz(r, e)] : [], nameOf(e.decoder), e.from, about(e).words, e.snr == null ? '' : Math.round(e.snr), e.position?.lat, e.position?.lon])];
}
