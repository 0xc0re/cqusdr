// The rows of Conversations: every signal on the band with its trace at the left and the last two lines of its text at
// the right, without anything being open. They stay where they are, and only those in sight are drawn.
import { playhead } from './clock.js';
import { learnDay, placeOf } from './day.js';
import { VOICE, familyOf, middleOf, modeName, slotOf, wideOf } from './families.js';
import { followed, follower, openRow } from './follow-along.js';
import { squareOf } from './grid.js';
import { FAR } from './lanes.js';
import { FULL, LOW, LOUD, STEP, earFor, forgetLoud, lastLoud, loudAt, loudest } from './loud.js';
import { askAbout, station as home } from './map-data.js';
import { kilometers } from './map-items.js';
import { howFar } from './map-panel.js';
import { MODES } from './modes.js';
import { GONE, isReal, onAir } from './on-air.js';
import { canRead, receivers } from './receivers.js';
import { callsIn } from './rows.js';
import { saidNear, whyNoWords } from './said.js';
import { station } from './state.js';
import { fits, isNarrow, only } from './talk-bar.js';
import { trace } from './tones.js';
import { drawTrace, wantTraces } from './traces.js';
import { $, FONT, calm, clamp, coarse, el, small, tap, text } from './util.js';
import type { Receiver } from './receivers.js';
import type { Entry } from './heard.js';
import type { Ear } from './loud.js';
import type { Row, TextRow } from './on-air.js';
import type { Spot } from './traces.js';

/** What is on the screen for a row. */
type View = {
  r: Row, li: HTMLLIElement, e: HTMLButtonElement & { view?: View }, canvas: HTMLCanvasElement,
  f: HTMLElement, db: HTMLElement, who: HTMLElement, about: HTMLElement,
  /** The last two lines, in `text`. */
  before: HTMLElement, last: HTMLElement, text: HTMLElement,
  /** How loud it was, for voices. */
  ear: Ear | null,
  /** Whether it is in sight. */
  seen: boolean,
  /** What it shows now: the lines, the color of its receiver, the frequency, and when its decibels were written. */
  drawn: string, color: string, at: string, dbAt: SignalMs,
};
/** The rows of one family, and `all` that there would be. */
type Section = { family: string, at: number, all: number, e: HTMLElement, about: HTMLElement, button: HTMLButtonElement, rows: HTMLElement };

const PAINT = 125, WRITE = 250;             // milliseconds between pictures of the traces, and between looks for new words
const PIXEL = 125, PIXEL_SMALL = 250;       // milliseconds that one pixel of a trace shows
const BAR = 4;                              // pixels, with the gap
const FEW = 4;                              // rows of FT8, until all are asked for
const QUIET = 8000, HANG = 1500;            // milliseconds after which a voice steps back, and through which somebody is still talking
const READ_LATE = 15_000;                   // and for text, which comes up to 8 seconds late and with pauses of 4
const SETTLES = 6000;                       // milliseconds after it opened in which rows come at once, also under a pointer
const UNDER_HAND = 1500;                    // and after a finger, while none comes or goes
const BUDGET = 5;                           // milliseconds of a frame for working out how loud voices were
const SAME_LINE = 5000;                     // milliseconds between letters of one line
const LONG = 1000, MOST_WIDTHS = 4000;      // letters that are wrapped at once, and words whose width is remembered
const NEAR_PLACE = 150;                     // kilometers: what is known no better has no grid square
const CLOSE = 80;                           // and nearer than this no distance can be told
const GOES_ALONG = 250;                     // milliseconds on a row, before a receiver follows the arrow keys there

const list = $('talk').querySelector<HTMLElement>('.rows')!, fresh = $('talk').querySelector<HTMLButtonElement>('.fresh')!; // both are in index.html
const views = new Map<Row, View>(), sections = new Map<string, Section>(); // row -> what is on the screen for it; family -> its part of the list
let known = new Set<Row>(), four = new Set<Row>(), all = false, waiting = 0;
let on = false, stale = true, since: ClockMs = 0, paintAt: ClockMs = 0, writeAt: ClockMs = 0, pointing = false, handAt: ClockMs = -Infinity, strip = 0, high = 0, room = 0, roving: View | null = null, along = 0;

export const isEmpty = (): boolean => !views.size;
export function showList(want: boolean): void {
  if (want === on) return;
  on = want;
  list.hidden = !on;
  if (on) { stale = true; since = performance.now(); return; }
  forgetList();
}
/** Nothing of it is left on the page. */
export function forgetList(): void {
  clearTimeout(along);
  for (const v of views.values()) watcher.unobserve(v.e);
  views.clear(); sections.clear(); known = new Set(); four = new Set();
  list.replaceChildren();
  fresh.hidden = true;
  roving = null;
  waiting = 0;
  since = performance.now();
  wantTraces([]);
}
export function rowsAreStale(): void { stale = true; }
const viewOf = (e: Element & { view?: View }): View | undefined => e.view;
const watcher = new IntersectionObserver((seen) => { for (const { target, isIntersecting } of seen) { const v = viewOf(target); if (v) { v.seen = isIntersecting; v.drawn = ''; } } }, { root: list, rootMargin: '60px 0px' });

// ---------- once in each frame ----------
/** `released` is true when all rows of the waterfall came anew, and `touched` the first that did. */
export function drawList(now: ClockMs, released: boolean, touched: number): void {
  if (released || touched >= 0) for (const v of views.values()) if (v.ear) forgetLoud(v.ear, released ? -Infinity : Math.floor(touched / 2));
  if (stale) measure();
  if (now - writeAt > WRITE) { writeAt = now; for (const v of views.values()) if (v.seen) write(v); }
  if (now - paintAt < (calm.matches ? 1000 : PAINT)) return;
  paintAt = now;
  const to = playhead(), end = performance.now() + BUDGET;
  for (const v of views.values()) if (v.seen) paint(v, to, end);
}
/** Sizes are read here and nowhere else, once after each change of them. */
function measure(): void {
  const v = views.values().next().value;
  if (!v || !list.clientWidth) return;
  strip = v.canvas.clientWidth;
  high = v.canvas.clientHeight;
  room = v.text.clientWidth - 2;
  stale = !strip;
  for (const q of views.values()) { fit(q); q.drawn = ''; }
}
function fit({ canvas }: View): void {
  const dense = Math.min(2, devicePixelRatio || 1), w = Math.round(strip * dense), h = Math.round(high * dense);
  if (w && (canvas.width !== w || canvas.height !== h)) { canvas.width = w; canvas.height = h; }
}

// ---------- which rows there are ----------
/** Whether somebody's hand or keyboard is on them, so that nothing may move away under it. */
const isHeld = (now: ClockMs): boolean => now - since > SETTLES && (pointing || now - handAt < UNDER_HAND || !!list.querySelector(':focus-visible'));

/** Twice a second. Gives how many signals there are of each family. */
export function tendList(now: ClockMs, isDeaf: boolean): Map<string, number> {
  learnDay();
  if (!home.grid && !asked) { asked = true; askAbout(); }
  const there = onAir().filter(isReal), held = isHeld(now), mine = followed(), counts = new Map<string, number>();
  const alive = new Set(there);
  for (const r of known) if (!alive.has(r) && !held) known.delete(r);
  waiting = 0;
  for (const r of there) {
    if (known.has(r)) continue;
    if (held && known.size && r !== mine && !r.lane?.r) { if (!only() || r.family === only()) waiting++; } else known.add(r);
  }
  for (const r of there) counts.set(r.family, (counts.get(r.family) ?? 0) + 1);
  const shown = [...known].filter((r) => (!only() || r.family === only()) && (!isNarrow() || r === mine || fits(...saidOf(r))));
  arrange(strongest(shown, held, mine), shown, held);
  for (const v of views.values()) tell(v, isDeaf);
  for (const s of sections.values()) s.button.hidden = s.family !== 'FT8' || !!only() || isNarrow() || s.all <= FEW;
  put(fresh, `${waiting} new ${waiting === 1 ? 'signal' : 'signals'}`);
  fresh.hidden = !waiting;
  wantTraces([...views.values()].flatMap(({ seen, r }) => seen && !r.lane ? [{ key: r.id, ...spotOf(r) }] : []));
  return counts;
}
let asked = false;
/** What its trace shows. As long as nobody in a time slot was read, that is all of them together. */
function spotOf(r: TextRow): Omit<Spot, 'key'> {
  if (r.said.length || r.announced) return { f: r.f + middleOf(r.family), wide: wideOf(r.decoder) };
  return slotOf(r.family) && r.signal ? { f: (r.signal.lo + r.signal.hi) / 2, wide: (r.signal.hi - r.signal.lo) * 1000 } : { f: r.f, wide: wideOf(r.decoder) };
}
/** The last over of a row, and all that is known of it. */
function saidOf(r: Row): [last: string, all: string] {
  const words = oversOf(r);
  return [words.at(-1) ?? '', `${r.call} ${words.join(' ')}`];
}
/** FT8 has dozens on a band. Those that were the strongest stay until they are quiet, or the rows would change all the time. */
function strongest(rows: Row[], held: boolean, mine: Row | null): Row[] {
  if (all || only() || isNarrow()) return rows;
  const those = rows.filter((r) => r.family === 'FT8');
  four = new Set([...four].filter((r) => those.includes(r) && (held || !isQuiet(r))));
  if (!held || !four.size) for (const r of those.filter((q) => !four.has(q)).sort((a, b) => Number(isQuiet(a)) - Number(isQuiet(b)) || (b.snr ?? -99) - (a.snr ?? -99))) if (four.size < FEW) four.add(r);
  return rows.filter((r) => r.family !== 'FT8' || four.has(r) || r === mine);
}
const quietAfter = (r: Row): number => slotOf(r.family) ? Math.max(slotOf(r.family) * 3000, QUIET) : r.lane ? QUIET : READ_LATE;
const isQuiet = (r: Row): boolean => playhead() - r.last > quietAfter(r);

/** Put them on the page: in sections, voices first, and within each going up the band. */
function arrange(rows: Row[], every: Row[], held: boolean): void {
  const wanted = new Set(rows), focus = list.contains(document.activeElement) ? document.activeElement : null, order = [...views.keys()];
  for (const [r, v] of views) if (!wanted.has(r)) {
    if (focus === v.e) { const i = order.indexOf(r), next = order.slice(i + 1).concat(order.slice(0, i).reverse()).find((q) => wanted.has(q)); if (next) views.get(next)?.e.focus({ preventScroll: true, focusVisible: v.e.matches(':focus-visible') }); }
    watcher.unobserve(v.e);
    v.li.remove();
    views.delete(r);
    if (roving === v) roving = null;
  }
  for (const r of rows) {
    if (!views.has(r)) views.set(r, build(r));
    if (!sections.has(r.family)) sections.set(r.family, section(r));
  }
  for (const [family, s] of sections) {
    const mine = rows.filter((r) => r.family === family).sort((a, b) => a.place - b.place || a.id - b.id), of = every.filter((r) => r.family === family);
    if (!mine.length) { s.e.remove(); sections.delete(family); continue; }
    s.all = of.length;
    const lo = Math.min(...of.map((r) => r.f)), hi = Math.max(...of.map((r) => r.f)), at = (f: Khz) => (f / 1000).toFixed(3);
    put(s.about, `${at(lo) === at(hi) ? at(lo) : `${at(lo)} to ${at(hi)}`} MHz, ${of.length} ${of.length === 1 ? 'signal' : 'signals'}`);
    put(s.button, all ? `Show the strongest ${FEW}` : `Show all ${of.length}`);
    // Only one that is new or was tuned elsewhere goes to another place.
    mine.forEach((r, i) => { const li = views.get(r)?.li; if (li && s.rows.children[i] !== li) s.rows.insertBefore(li, s.rows.children[i] ?? null); });
  }
  [...sections.values()].sort((a, b) => a.at - b.at).forEach((s, i) => { if (list.children[i] !== s.e) list.insertBefore(s.e, list.children[i] ?? null); });
  const open = followed();
  if (!roving) rove(open && views.get(open) || inOrder()[0]);
}
function section(r: Row): Section {
  const s: Section = { family: r.family, at: r.family === VOICE ? -1 : r.place, all: 0, e: el('section'), about: el('span'), button: el('button'), rows: el('ul') }, head = text('h3', r.family);
  s.button.onclick = () => { all = !all; changed(); };
  head.append(s.about);
  const top = el('div', 'h');
  top.append(head, s.button);
  s.e.setAttribute('aria-label', r.family);
  s.rows.setAttribute('role', 'list');
  s.e.append(top, s.rows);
  return s;
}
let changed: () => void = () => {};
const put = (e: HTMLElement, words: string): void => { if (e.textContent !== words) e.textContent = words; };

function build(r: Row): View {
  const v: View = { r, li: el('li'), e: el('button', 'r'), canvas: el('canvas'), f: el('b'), db: el('small'), who: el('b'), about: el('small'), before: el('span'), last: el('span'), text: el('span', 't'), ear: r.lane && earFor(r.lane), seen: false, drawn: '', color: '', at: '', dbAt: 0 };
  const where = el('span', 'f'), who = el('span', 'c');
  where.append(v.f, v.db);
  who.append(v.who, v.about);
  v.text.append(v.before, v.last);
  v.canvas.setAttribute('aria-hidden', true);
  v.e.append(v.canvas, where, who, v.text);
  v.e.tabIndex = -1;
  v.e.view = v;
  v.e.onclick = () => { rove(v); open(v); };
  v.li.append(v.e);
  if (strip) fit(v); else stale = true;
  watcher.observe(v.e);
  return v;
}
function open(v: View): void { clearTimeout(along); openRow(v.r); changed(); }

/** The receiver that is on a row. In a time slot it hears everybody, and so it is on the one that was chosen. */
function receiverOn(r: Row): Receiver | null | undefined {
  if (r.lane) return r.lane.r;
  if (followed() === r) return follower();
  return receivers.find((q) => q.reads && familyOf(MODES[q.mode].decoder) === r.family && !slotOf(r.family) && Math.abs(q.f - r.f) < Math.max(.03, q.bw / 3));
}
const decibels = (snr: number | null): string => snr == null ? '' : `${Math.round(snr)} dB`.replace('-', '−');
/** Where somebody is, as far as they said. */
function whereIs(r: Row): string {
  const p = r.call && (placeOf(r.call) ?? r.position);
  if (!p) return '';
  const km = home.grid ? kilometers(home, p) : null;
  return [('radius' in p ? p.radius : p.radius_km) <= NEAR_PLACE ? squareOf(p) : '', km == null ? '' : km < CLOSE ? 'near' : howFar(km).slice(6)].filter(Boolean).join(', ');
}
function tell(v: View, isDeaf: boolean): void {
  const { r } = v, now = playhead(), rx = receiverOn(r), mode = r.lane ? r.lane.mode : modeName(r.decoder);
  const exact = (r.f / 1000).toFixed(5), f = exact.slice(0, -2), more = exact.slice(-2);
  if (v.at !== f + more) { v.at = f + more; v.f.replaceChildren(f, text('i', more)); }
  // Decibels wobble, and nobody reads them that fast.
  if (!v.dbAt || now - v.dbAt > 2000 || now < v.dbAt) { v.dbAt = now; put(v.db, decibels(r.snr)); }
  const heard = v.ear ? Math.max(lastLoud(v.ear, now), 0) || r.last : r.last, quiet = now - heard, dim = !isDeaf && quiet > quietAfter(r);
  put(v.who, r.call ? clean(r.call) : r.lane ? VOICE : mode);
  const still = `quiet ${quiet < 60_000 ? `${Math.floor(quiet / 1000)} s` : `${Math.floor(quiet / 60_000)} min`}`;
  let about;
  if (isDeaf) about = 'no signal'; else if (r.lane) about = `${mode}, ${quiet < HANG ? 'talking' : quiet < 1000 ? 'quiet' : still}${rx?.mute ? ', muted' : ''}`;
  else about = dim && !slotOf(r.family) ? still : [r.call && mode !== r.family && mode !== 'PSK31' && mode, whereIs(r)].filter(Boolean).join(', ');
  put(v.about, about);
  v.e.classList.toggle('q', dim);
  v.e.classList.toggle('on', !!rx);
  const color = rx?.color ?? '';
  if (v.color !== color) { v.color = color; v.e.style.setProperty('--c', color || 'transparent'); }
  const current = followed() === r;
  if (v.e.hasAttribute('aria-current') !== current) if (current) v.e.setAttribute('aria-current', true); else v.e.removeAttribute('aria-current');
  const title = `${mode} on ${(r.f / 1000).toFixed(5)} MHz${rx ? `, receiver ${rx.id} is here` : ''}`;
  if (v.e.title !== title) v.e.title = title;
}

// ---------- the words ----------
/** The overs of a row, the latest at the end, as plain text. */
function oversOf(r: Row): string[] {
  const now = playhead();
  if (r.lane) return saidNear(r.f, FAR).filter((o) => o.start <= now && o.end > now - GONE).map((o) => o.words.filter((w) => w.ms <= now).map((w) => w.text).join(' '));
  const out: string[] = [];
  let before: Entry | null = null;
  for (const e of r.said) {
    if (e.ms > now + 500) break;
    // In running text a new line is a new over, and a word that was cut in two belongs together.
    const [first = '', ...more] = e.stream ? e.text.split(/[\r\n]+/) : [e.text];
    if (before?.stream && e.stream && e.ms - before.last < SAME_LINE && !/\s$/.test(before.text)) out.push((out.pop() ?? '') + first); else out.push(first);
    out.push(...more);
    before = e;
  }
  return out.map(clean).filter((o) => o.trim());
}
// Also without what is invisible or turns the direction of writing, which would let a station make its row read otherwise.
const clean = (words: string): string => words.replace(/[\p{Cc}\s\u200B-\u200F\u2028-\u202E\u2060-\u2069\uFEFF]+/gu, ' ').trimStart();
const pen = el('canvas').getContext('2d')!, widths = new Map<string, number>(); // every browser of today has it, here and below
const isCall = (words: string): boolean => callsIn(words).length > 0;
function wide(word: string): number {
  let w = widths.get(word);
  if (w == null) {
    pen.font = `${word === 'CQ' || isCall(word) ? 600 : 400} 15px ${FONT}`;
    w = pen.measureText(word).width;
    if (widths.size > MOST_WIDTHS) widths.clear();
    widths.set(word, w);
  }
  return w;
}
/** Break words into lines. Only the last one grows, so what is read already never moves. */
function wrap(words: string): string[] {
  const lines = [''], space = wide(' ');
  let x = 0;
  // Of a very long one only the end matters, cut where it stays the same while more comes.
  for (let word of words.slice(Math.floor(Math.max(0, words.length - 1) / LONG) * LONG).split(' ')) {
    while (word && wide(word) > room) { // longer than a line
      const n = clamp(Math.floor(word.length * room / wide(word)) - 1, 1, word.length);
      if (x) lines.push('');
      lines[lines.length - 1] = word.slice(0, n);
      word = word.slice(n);
      x = room;
    }
    if (x && x + wide(word) > room) { lines.push(''); x = 0; }
    lines.push(`${lines.pop() ?? ''}${word} `);
    x += wide(word) + space;
  }
  if (lines.length > 1 && !lines.at(-1)?.trim()) lines.pop();
  return lines;
}
/** The last two lines of what was read, the one before in a softer color. */
function write(v: View): void {
  if (room < 20) return;
  const { r } = v, overs = oversOf(r), now = wrap(overs.at(-1) ?? '');
  const last = now.at(-1) ?? '', before = (now.length > 1 ? now.at(-2) : overs.length > 1 ? wrap(overs.at(-2) ?? '').at(-1) : '') ?? '', none = overs.length ? '' : whyNone(r), state = `${before}\n${last}\n${none}`;
  if (v.drawn === state) return;
  v.drawn = state;
  v.last.classList.toggle('no', !!none);
  v.before.replaceChildren(...marked(before));
  v.last.replaceChildren(...none ? [none] : marked(last));
}
/** What stands there while nothing was read. */
function whyNone(r: Row): string {
  const rx = receiverOn(r);
  if (!r.lane && r.announced && !rx) return canRead(r.decoder) ? tap('Announced by RSID. Click to read it') : 'Announced by RSID, but this station can’t read it';
  if (!r.lane) return rx || r.sources.size ? 'Nothing read yet' : tap(!r.signal ? '' : canRead(r.decoder) ? 'Click to listen and read' : 'Click to listen');
  if (!station.features.has('captions')) return rx ? 'This station has no captions now' : tap('Click to listen');
  if (!rx) return tap('Click to listen and read captions');
  if (rx.nocc) return `Captions are off for receiver ${rx.id}`;
  return whyNoWords(rx) || 'Captions appear a few seconds after someone speaks';
}
/** Always text, never markup. Call signs stand out, and calls to anyone even more. */
function marked(words: string): (string | Node)[] {
  const marks = [...callsIn(words).filter(([, call]) => !/^[A-R]{2}\d\d[A-X]{2}$/.test(call)).map(([at, call]): [number, HTMLElement] => [at, text('b', call)]), ...[...words.matchAll(/\bCQ\b/g)].map((m): [number, HTMLElement] => [m.index, text('em', 'CQ')])].sort((a, b) => a[0] - b[0]), out: (string | Node)[] = [];
  let from = 0;
  for (const [at, e] of marks) {
    if (at < from) continue;
    if (at > from) out.push(words.slice(from, at));
    out.push(e);
    from = at + e.textContent.length;
  }
  if (from < words.length) out.push(words.slice(from));
  return out;
}

// ---------- the traces ----------
function paint(v: View, to: SignalMs, end: ClockMs): void {
  const dense = Math.min(2, devicePixelRatio || 1), each = small.matches ? PIXEL_SMALL : PIXEL;
  if (!strip) return;
  if (!v.ear) return void drawTrace(v.canvas, v.r.id, to - strip * each, to);
  // Bars belong to moments and not to places, or they would flicker while they move.
  const c = v.canvas.getContext('2d')!, many = Math.max(1, Math.round(BAR * each / STEP)), long = many * STEP, tall = high - 8;
  c.setTransform(dense, 0, 0, dense, 0, 0);
  c.clearRect(0, 0, strip, high);
  c.fillStyle = v.color || `rgb(${trace})`;
  for (let n = Math.floor(to / long) - 1; n * long > to - strip * each - long; n--) {
    if (performance.now() > end && Number.isNaN(loudAt(v.ear, n * many))) break;
    const db = loudest(v.ear, n * many, many), x = strip - (to - n * long) / each, h = db > LOW ? 3 + clamp((db - LOW) / FULL, 0, 1) * (tall - 3) : 2;
    c.globalAlpha = db > LOUD ? 1 : db > LOW ? .6 : .25;
    c.fillRect(x, (high - h) / 2, long / each - 1, h);
  }
}

// ---------- hands and keys ----------
/** In the order of the page. */
const inOrder = (): View[] => [...list.querySelectorAll('.r')].flatMap((e) => viewOf(e) ?? []);
/** One row can be reached with Tab, and the arrow keys go on from there. */
function rove(v: View | undefined): void {
  if (!v || roving === v) return;
  if (roving) roving.e.tabIndex = -1;
  roving = v;
  v.e.tabIndex = 0;
}
export const focusList = (): boolean => { roving?.e.focus({ preventScroll: true }); return !!roving; };
/** Go to another row with a key, and take the receiver along if there is one. False when that key does nothing here. */
export function stepList(key: string): boolean {
  const rows = inOrder(), i = rows.findIndex((v) => v === roving), here = list.contains(document.activeElement);
  const to = key === 'ArrowDown' ? here ? i + 1 : i : key === 'ArrowUp' ? here ? i - 1 : i : key === 'Home' ? 0 : key === 'End' ? rows.length - 1 : null;
  const v = to == null ? null : rows[clamp(to, 0, rows.length - 1)];
  if (!v) return false;
  rove(v);
  v.e.focus({ preventScroll: true, focusVisible: true });
  reveal(v);
  clearTimeout(along);
  if (followed() && followed() !== v.r) along = setTimeout(() => { if (on && views.get(v.r) === v) open(v); }, GOES_ALONG);
  return true;
}
/** Scroll the list, and nothing around it, until a row is in sight below the name of its section. */
function reveal(v: View): void {
  const row = v.e.getBoundingClientRect(), b = list.getBoundingClientRect(), top = b.top + 34;
  if (row.top < top) list.scrollTop -= top - row.top; else if (row.bottom > b.bottom) list.scrollTop += row.bottom - b.bottom;
}
/** `then` is called when something else is to be shown. */
export function setupList(then: () => void): void {
  changed = then;
  new ResizeObserver(() => { stale = true; }).observe(list);
  for (const size of [small, coarse]) size.addEventListener('change', () => { stale = true; for (const v of views.values()) v.drawn = ''; });
  list.addEventListener('pointerenter', (e) => { pointing = e.pointerType !== 'touch'; });
  list.addEventListener('pointerleave', () => { pointing = false; changed(); });
  for (const kind of ['pointerdown', 'touchmove']) list.addEventListener(kind, () => { if (!pointing) handAt = performance.now(); }, { passive: true });
  fresh.onclick = () => { for (const r of onAir()) if (isReal(r)) known.add(r); changed(); if (fresh.matches(':focus-visible')) focusList(); };
}
