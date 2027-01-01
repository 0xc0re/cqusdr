// Marks on the signal line that say what each signal is, as on a good map: the strongest get a word, too.
// They hold still while the measured frequency wobbles, and fade once a signal is gone.
import { playhead } from './clock.js';
import { MODES, modeFor, isVoice } from './modes.js';
import { isOpenAt, receivers } from './receivers.js';
import { canTell, isNobody, lately, signals, worth } from './signals.js';
import { store } from './state.js';
import { at, land, TOP, view, width } from './view.js';
import { aboveNoise, levelsNow } from './waterfall.js';
import { $, FONT, clamp, el, mhz, svg } from './util.js';
import type { Signal } from './signals.js';

type Face = 'voice' | 'morse' | 'data' | 'mast';
/** Where a mark is, in pixels from `a` to `b`: to the left of its picture or not, and with its word or not. */
type Place = { a: number, b: number, left: boolean, word: boolean };
/** A signal seen lately and its mark. */
export type Label = {
  s: Signal,
  /** Its picture and its word, whether that is a name of its own, and where on the band it stands. */
  face: Face, word: string, named: boolean, middle: Khz,
  /** When it was in the list last, when something was sent there last, and since when its word has shown. */
  seen: SignalMs, last: SignalMs, since: SignalMs,
  worth: number, mean: number, rank: number,
  /** Since when it has been taken for something else, and stood somewhere else. */
  other: SignalMs | null, away: SignalMs | null,
  /** Of a voice: decibels over the noise, when it was loud last, and whether it talks now. */
  level: number, heard: ClockMs, talks: boolean,
  /** Where it is, and what draws it there, while it shows. */
  box: Place | null, e: HTMLElement | null, icon: SVGPathElement, label: HTMLElement,
  /** What was written into that last. */
  drawn: Face | null, move: string | null, wide: number | null,
};
/** From the left, to the right, from the top, to the bottom, in pixels. */
type Room = [number, number, number, number];

const HOLD = 5000;               // milliseconds that a name stays, and that a change has to last before it shows
const GRACE = 3000, FADE = 10_000; // people pause between two sentences, so fading begins a little later
const TALL = 18, FACE = 16, GAP = 5, AIR = 7; // pixels: a mark's height, its picture, from there to the word, and between two marks
const LONGEST = 170, A_WORD = 170; // pixels for one word, and of screen for each word that is shown
const TALKING = 10;              // dB over the noise, as in a receiver's window

const FACES: Record<Face, string> = {
  voice: 'M1.500 8h1.200M5 5.500v5M8 2.500v11M11 5v6M14 7v2',
  morse: 'M1.500 8h.01M5.500 8h4M13.500 8h.01',
  data: 'M3 3h3v3H3zM10 3h3v3h-3zM3 10h3v3H3zM10 10h3v3h-3z',
  mast: 'M8 7v7.500M5.500 14.500L8 7l2.500 7.500M5 6a3.600 3.600 0 0 1 0-4M11 6a3.600 3.600 0 0 0 0-4M2.500 7.500a7 7 0 0 1 0-7M13.500 7.500a7 7 0 0 0 0-7',
};
const box = el('div'), ruler = document.createElement('canvas').getContext('2d')!, /* every browser has it */ widths = new Map<string, number>();
box.id = 'names';
box.setAttribute('aria-hidden', 'true'); // Page Up and Page Down tell the same in words
$('scope').insertBefore(box, $('hover'));

let known: Label[] = [];   // every signal seen lately: what it is, where its mark stands and since when
let told: Signal[] | null = null, toldAt: SignalMs = 0, placedFor = '', pointedAt: Label | null = null;

/** Just above the numbers, clear of the noise. A low signal line has no room for that, so then they stand below the numbers, as they do in 3D. */
const height = (): number => land.on ? land.front + 38 : TOP - 32 < TALL + 2 ? TOP + 4 : Math.max(1, TOP - 32 - TALL - 6);
const middle = (s: Signal): Khz => (s.lo + s.hi) / 2;
/** Which picture suits a way to listen, and the one word for it. */
function kind(s: Signal): [Face, string] {
  const mode = modeFor(s)!, /* follow() takes no others */ { f } = s, { mode: sound, decoder, heard } = MODES[mode];
  if (sound === 'wfm') return ['mast', 'FM'];
  if ((sound === 'am' || sound === 'sam') && !decoder) return f < 30_000 ? ['mast', 'Broadcast'] : ['voice', 'Voice']; // higher up it is aircraft
  if (/^(hd|drm|dab)/.test(sound)) return ['mast', mode.replace(/ \d$/, '')];
  if (sound === 'cw' && (!decoder || decoder === 'morse' || decoder === 'cwskim')) return ['morse', 'Morse'];
  if (isVoice(mode) || heard) return ['voice', 'Voice'];
  return ['data', mode];
}

/** Go along with the list of signals: which of them were there before, and what is new. */
function follow(now: SignalMs): void {
  const list = signals();
  if (Math.abs(now - toldAt) > HOLD) forgetMarks(); // somewhere else in time
  toldAt = now;
  if (list !== told) {
    told = list;
    const free = new Set(list.filter(modeFor)), left = new Set(known);
    // The same kind first: a signal may be taken for another now and then.
    for (const strict of [true, false]) {
      for (const k of left) {
        let next: Signal | null = null, away = Math.max(.1, (k.s.hi - k.s.lo) * .4);
        for (const s of free) {
          const d = Math.abs(middle(s) - middle(k.s));
          if (d <= away && (!strict || s.mode === k.s.mode && s.decoder === k.s.decoder)) { next = s; away = d; }
        }
        if (!next) continue;
        free.delete(next);
        left.delete(k);
        see(k, next, now);
      }
    }
    for (const s of free) {
      const [face, word] = kind(s), k: Label = {
        s, face, word: s.name ?? word, named: !!s.name, middle: middle(s), seen: now, last: -Infinity, since: -Infinity, worth: 0, mean: 0, rank: 0, other: null, away: null, level: 0, heard: -Infinity, talks: false,
        box: null, e: null, icon: svg('path', {}), label: el('span'), drawn: null, move: null, wide: null,
      };
      see(k, s, now);
      known.push(k);
    }
  }
  known = known.filter((k) => {
    const stays = now - Math.max(k.last, k.seen) < GRACE + FADE;
    if (!stays) k.e?.remove();
    return stays;
  });
}
function see(k: Label, s: Signal, now: SignalMs): void {
  k.s = s;
  k.seen = now;
  const l = lately(s), [face, general] = kind(s), word = s.name ?? general, f = middle(s);
  if (canTell(s, l) && !isNobody(s, l)) k.last = now;
  k.worth = worth(s);
  k.mean = l.mean;
  // A name that comes in is news. Anything else has to last before it changes what people read.
  if (word === k.word) k.other = null; else if (now - (k.other ??= now) >= HOLD || s.name && !k.named) Object.assign(k, { face, word, named: !!s.name, other: null } satisfies Partial<typeof k>);
  if (Math.abs(f - k.middle) <= Math.max(.03, (s.hi - s.lo) * .16)) k.away = null; else if (now - (k.away ??= now) >= HOLD) Object.assign(k, { middle: f, away: null } satisfies Partial<typeof k>);
}
const isThere = (k: Label, now: SignalMs): boolean => now - k.last < GRACE;
/** What is on the band now and has a name for itself, going up the band. */
export const named = (): Label[] => { const now = playhead(); return known.filter((k) => isThere(k, now)).sort((a, b) => a.middle - b.middle); };

const measured = new Map<string, Room>();
function wide(word: string): number {
  if (!widths.has(word)) {
    if (widths.size > 500) widths.clear();
    ruler.font = `500 13px ${FONT}`;
    widths.set(word, Math.min(LONGEST, Math.ceil(ruler.measureText(word).width) + 1));
  }
  return widths.get(word)!; // it was put there at the latest just now
}

/** What was there first: receiver tags with their lines, the marks of other listeners, and the names of the band's parts. */
function taken(W: number): Room[] {
  const out: Room[] = [];
  let scope: DOMRect | null = null;
  for (const e of $('scope').querySelectorAll<HTMLElement>('.probe .hd,#others button,#dial em')) {
    // Each hangs on something with a place on the band. While that moves, how it lies beside it stays the same,
    // so it is measured only now and then: asking the browser in every frame would make it lay out the page twice.
    const on = e.style.left ? e : e.parentElement;
    if (!on || on.style.display === 'none') continue;
    const x = parseFloat(on.style.left) / 100 * W, key = `${on.className} ${e.style.top} ${e.dataset.with ?? ''} ${e.textContent}`;
    let m = measured.get(key);
    if (!m) {
      scope ??= $('scope').getBoundingClientRect();
      const b = e.getBoundingClientRect();
      measured.set(key, m = [b.left - scope.left - x, b.right - scope.left - x, b.top - scope.top, b.bottom - scope.top]);
    }
    out.push([x + m[0], x + m[1], m[2], m[3]]);
  }
  for (const r of receivers) { const x = at(r.f) / 100 * W; out.push([x - 1, x + 1, 0, land.on ? Infinity : TOP]); }
  return out;
}

/** Put the marks where they belong, the strongest first. What would touch another one stays away. */
export function drawMarks(): void {
  const now = playhead();
  follow(now);
  const W = width(), place = `${view.lo} ${view.w} ${W} ${height()}`, still = place === placedFor;
  placedFor = place;
  box.classList.toggle('still', still);
  const top = height();
  const shown = store.words ? known.filter((k) => k.last > -Infinity && k.middle >= view.lo && k.middle <= view.lo + view.w) : [];
  // Who is there already keeps the place, also through a pause between two sentences, unless somebody much stronger needs it.
  for (const k of shown) k.rank = k.worth + (k.box ? 4 : 0) + (k.box?.word ? 6 : 0) + (still && k.box?.word && now - k.since < HOLD ? 1000 : 0);
  shown.sort((a, b) => b.rank - a.rank);
  const used = shown.length ? taken(W) : [], fits = (a: number, b: number) => a >= 2 && b <= W - 2 && !used.some((u) => a - AIR < u[1] && b + AIR > u[0] && top < u[3] && top + TALL > u[2]);
  let words = clamp(Math.round(W / A_WORD), 2, 8);
  const put = new Set<Label>();
  for (const k of shown) {
    const x = at(k.middle) / 100 * W, open = receivers.find((r) => Math.abs(r.f - k.s.f) < Math.max(.08, (k.s.hi - k.s.lo) * .2)), full = FACE + GAP + wide(k.word);
    // An open one says what it is in its own tag, so only a name of its own goes beside its line.
    const beside = (from: number, by: number) => [from + by + FACE / 2, from - by - FACE / 2];
    const where = open ? (k.named ? beside(at(open.f) / 100 * W, AIR + 2) : []) : k.named ? [x, ...beside(x, 20), ...beside(x, 34)] : [x];
    const sides = k.box?.left && still ? [true, false] : [false, true];
    let found: Place | null = null;
    if (words > 0) for (const m of where) for (const left of sides) { const a = left ? m + FACE / 2 - full : m - FACE / 2; if (!found && fits(a, a + full)) found = { a, b: a + full, left, word: true }; }
    if (!found && !open && fits(x - FACE / 2, x + FACE / 2)) found = { a: x - FACE / 2, b: x + FACE / 2, left: false, word: false };
    if (!found) continue;
    if (found.word) { words--; if (!k.box?.word) k.since = now; }
    used.push([found.a, found.b, top, top + TALL]);
    k.box = found;
    put.add(k);
  }
  for (const k of known) if (k.box && put.has(k)) show(k, k.box, isThere(k, now), top); else { k.box = null; k.e?.remove(); k.e = null; }
  // Names on the band explain themselves.
  $('scope').toggleAttribute('data-named', shown.some((k) => k.box?.word));
}
function show(k: Label, { a, b, left, word }: Place, there: boolean, top: number): void {
  if (!k.e) {
    k.e = el('div');
    k.drawn = k.move = k.wide = null;
    const face = svg('svg', { viewBox: '0 0 16 16' });
    face.append(k.icon);
    k.e.append(face, k.label);
    box.append(k.e);
  }
  const name = `mark${left ? ' left' : ''}${word ? '' : ' bare'}${there ? '' : ' gone'}${k.talks && there ? ' talks' : ''}${k === pointedAt ? ' on' : ''}`;
  if (k.e.className !== name) k.e.className = name;
  if (k.drawn !== k.face) { k.drawn = k.face; k.icon.setAttribute('d', FACES[k.face]); k.icon.setAttribute('stroke-width', k.face === 'morse' ? 2.2 : 1.5); }
  const words = word ? k.word : '';
  if (k.label.textContent !== words) k.label.textContent = words;
  const move = `translate(${Math.round(a)}px,${top}px)`;
  if (k.move !== move) { k.move = move; k.e.style.transform = move; }
  if (k.wide !== b - a) { k.wide = b - a; k.e.style.width = `${b - a}px`; }
}

const sample = new Float32Array(16);
/** A few times a second: see who is talking, and what came or went. */
export function tickMarks(): void {
  measured.clear();
  for (const k of known) {
    if (k.face !== 'voice' || !k.box) { k.level = 0; k.talks = false; continue; }
    levelsNow(k.s.lo, k.s.hi - k.s.lo, sample);
    const loud = Math.max(...sample);
    k.level = loud < 0 ? 0 : k.level * .7 + aboveNoise(loud) * .3;
    if (k.level > TALKING) k.heard = performance.now();
    k.talks = performance.now() - k.heard < 1500;
  }
  drawMarks();
}

/** The signal whose mark is at a place on the screen, forgiving `more` pixels around it. */
export function markAt(clientX: number, clientY: number, more = 2): Signal | null {
  const scope = $('scope').getBoundingClientRect(), x = clientX - scope.left, y = clientY - scope.top;
  const top = height();
  if (!store.words || y < top - more || y > top + TALL + more) return null;
  return known.find((k) => k.box && x >= k.box.a - more && x <= k.box.b + more)?.s ?? null;
}
/** Bring out the mark of the signal that is pointed at. */
export function lightMark(s: Signal | null): void {
  const k = (s && known.find((q) => q.s === s || q.s.mode === s.mode && Math.abs(q.s.f - s.f) < .05)) ?? null;
  if (k === pointedAt) return;
  pointedAt?.e?.classList.remove('on');
  pointedAt = k;
  k?.e?.classList.add('on');
}
/** A signal in words, to be read aloud. */
export function inWords(k: Label): string {
  const [, general] = kind(k.s), strong = k.mean >= 20 ? 'strong' : k.mean >= 10 ? 'clear' : 'weak';
  return `${k.named ? `${k.word}, ${general === 'Voice' ? 'voice' : general}` : k.word}, ${(k.s.f / 1000).toFixed(3)} megahertz, ${strong}${isOpenAt(k.s.f) ? ', open' : ''}`;
}
export const onScreen = (k: Label): string => `${k.word}, ${mhz(k.s.f)}. ${isOpenAt(k.s.f) ? 'Open' : 'Enter opens it'}`;
export function forgetMarks(): void { for (const k of known) k.e?.remove(); known = []; told = pointedAt = null; $('scope').removeAttribute('data-named'); }
