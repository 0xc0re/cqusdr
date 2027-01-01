// Windows floating over the waterfall: where they open, move and grow. A window is a
// receiver or a side window such as the logbook.
import { save } from './state.js';
import { TOP, at, land } from './view.js';
import { frame, roll, skin } from './themes.js';
import { lay, letGo, setSheet } from './sheet.js';
import { leaveWhole } from './whole.js';
import { helpButton } from './ask-help.js';
import { endHold, forgetHeld } from './hold.js';
import { closeDocked, connectDocks, dockReceivers, dockable, isDocked, isInFront, knownDock, openDocked, refreshDocked, reopenDocked, toFront, undocked } from './dock.js';
import { $, clamp, coarse, drag, el, small, svg, text } from './util.js';
import type { Dockable } from './dock.js';
import type { Held } from './hold.js';
import type { Listener } from './link.js';
import type { LookName, Looked } from './looks.js';

/** Where a window stands, in pixels from the corner of #bench. Before it has got a place there is none. `low`: a hand has
 *  put it over the buttons or the captions, and there it may stay. */
export type Stand = { x?: number | null | undefined, y?: number | null | undefined, low?: boolean | undefined };
/** What every window has, a receiver's and a side window. */
type Pane = Stand & Dockable & {
  el: HTMLElement,
  /** The size without the frame of a theme, and how much of the height is for the controls that are open. */
  w: number, h: number, extra?: number,
  /** Rolled up to its title. `icon`: only its tag is left. */
  shade?: boolean, icon?: boolean,
  /** The size before it was enlarged, and where it was before it had to move up to have room. */
  big?: [w: number, h: number] | null, raised?: { from: Stand['y'], to: Stand['y'] } | null,
  /** When it was shown again last, because it was clicked. */
  unrolled?: ClockMs,
  /** The version of the theme it wears, or '', and the pieces of its frame. */
  skinned?: string, parts?: HTMLElement[],
  close: () => void,
};
/** A side window, such as the logbook. side() makes one, and openSide() and shutSide() open and close it. */
export type SideWindow = Pane & { [K in 'acts' | 'q' | 'id' | 'f' | 'mode' | 'color' | 'whole' | 'probe' | 'lock']?: undefined } & {
  side: true, title: string,
  /** The least width for the title piece of a theme. */
  titleWidth: number,
  on: boolean, body: HTMLElement,
  /** The button in the bar that shows whether it is open, and what opens it where it was docked. */
  button?: HTMLElement | undefined, again?: () => void,
  /** What had the keyboard before. */
  opener?: HTMLElement | null,
  /** Draws what it didn't while it was put aside. */
  news?: () => void,
};
/** What the docks, the whole screen and the frame of a theme can do with a receiver. receivers.ts has more of them. */
export type WindowActs = {
  pick: () => void, done: () => void, roll: () => void, home: () => void, remove: () => void,
  tune: (f: Khz) => void, look: (look: LookName) => void,
};
/** The window of a receiver, as far as the windows go: receivers.ts, which makes them, adds to it. An `interface`, as that
 *  is an error where two of these have a field of the same name for different things. `&` makes it `never` and says nothing. */
export interface ReceiverWindow extends Listener, Looked, Pane {
  side?: undefined, el: HTMLElement,
  /** Its letter, and the color of its line. */
  id: string, color: string,
  acts: WindowActs,
  /** A part of it, also while that is on the whole screen. To say what it is, is a claim as with querySelector(). */
  q: <E extends HTMLElement = HTMLElement>(selector: string) => E,
  /** Its tag on the waterfall. */
  probe: HTMLElement,
  lock?: boolean, whole?: boolean,
}
/** `side` tells which. */
export type AnyWindow = SideWindow | ReceiverWindow;
/** The ids of the buttons in index.html. */
type ButtonId = { [K in keyof PageElements]: PageElements[K] extends HTMLButtonElement ? K : never }[keyof PageElements];

export const sides: SideWindow[] = [];
let receivers: ReceiverWindow[] = [], z = 1;
const DOCK = coarse.matches ? 76 : 68; // kept clear at the bottom, for the buttons
const LINE = 44;                       // and for the line of captions above them, where there is one
const below = () => DOCK + (document.querySelector('#capt.line:not([hidden])') ? LINE : 0);
/** The same, with what somebody new is told, wherever the style has put it. */
const dock = () => { const told = $('first'); return told.checkVisibility() ? Math.max(below(), $('desk').getBoundingClientRect().bottom - told.getBoundingClientRect().top + 6) : below(); };
const DAY = coarse.matches ? 50 : 34; // and in World above them, for the line about the day
const STEP = 28; // two windows are at least this far apart, one way or the other
const ROOMY = 300; // with less height than this, windows may cover the line about the day, and then the buttons
/** How much of a height `all` is kept clear at the bottom. */
const day = () => DAY + Math.max(0, (document.getElementById('rxline')?.offsetHeight ?? 0) - 28); // that about receivers elsewhere is taller
const clearOf = (all: number): number => (document.getElementById('daybar')?.offsetParent ? [dock() + day(), dock(), DOCK] : [dock(), DOCK]).find((px) => all - px >= ROOMY) ?? 0;

/** The list of open receivers, replaced whenever it changes. */
export function setReceivers(list: ReceiverWindow[]): void { receivers = list; dockReceivers(list); setSheet(list); showEmpty(); if (inOrder()) lineUp(); else wires(); }
/** Those that have no place in a dock. */
const loose = () => receivers.filter((r) => !isDocked(r));
/** `quietly` leaves a tab where it is. */
export function raise(w: AnyWindow, quietly?: boolean): void {
  if (!quietly) toFront(w);
  w.el.style.zIndex = String(++z);
  if (tucked.delete(w) || out.has(w)) { w.unrolled = performance.now(); lineUp(); }
}
function showEmpty(): void { $('empty').hidden = receivers.length > 0 || sides.some((s) => s.on && !isDocked(s)); }

// The layout stores the plain window size; a theme's frame is added around it.
const SMALL = { w: coarse.matches ? 336 : 278, h: coarse.matches ? 46 : 34 };
export function wide(w: AnyWindow): number { const t = skin(); if (!w.side && isRolled(w)) return SMALL.w; return t && !isRolled(w) ? Math.max(304, w.w + t.borders.left + t.borders.right) : w.w; }
export function tall(w: AnyWindow, rolled = isRolled(w)): number {
  const t = skin();
  if (rolled) return SMALL.h;
  if (!t) return w.h;
  return Math.max(t.minHeight, w.h - 30 + t.borders.top + t.borders.bottom);
}

/** The height a window gets here, and how far up and down it can go. By itself it keeps clear of the buttons and the
 *  captions below. One that a hand has put over them, which is `low`, may go down to the end. */
function fit(tall: number, low?: boolean): { H: number, top: number, bottom: number } {
  // Windows open on the waterfall but may be put over everything above it, too.
  const b = $('bench'), above = b.offsetTop, all = b.clientHeight + above - 8;
  const clear = low ? 0 : clearOf(all), H = Math.min(tall, all - clear), top = 4 - above;
  return { H, top, bottom: Math.max(top, b.clientHeight - H - (clear || 4)) };
}
// `!` after a place says that the window has one, as put() gives it to every window that is shown and has none yet.
/** Whether a hand has just put a window where the buttons or the captions are. */
function reach(w: AnyWindow): void {
  const b = $('bench'), all = b.clientHeight + b.offsetTop - 8;
  w.low = w.y! + fit(tall(w), true).H > b.clientHeight - clearOf(all) + .5;
}
/** `byHand` says that somebody moves it. */
export function place(w: AnyWindow, byHand?: boolean): void {
  // The tray of a phone has places of its own, and those of a computer stay as they are.
  if (w.whole) return;
  if (small.matches) return lay(w);
  if (isDocked(w)) return refreshDocked(w);
  if (byHand) reach(w);
  if (inOrder() && !w.side) {
    if (byHand && away.has(w)) away.get(w)!.moved = true;
    return lineUp();
  }
  put(w);
  wires();
}

// ---------- in 3D ----------
// The frequencies are at the bottom then, and what is oldest is at the top. So a window low on the flat waterfall
// hangs as far from them at the top, and the other way round. Its place on the flat one is what is kept.
let hung = false;
const flatY = new WeakMap<AnyWindow, { y: number, to: number }>(); // window -> its height on the flat waterfall, and the one it was given for that
const turned = (y: number, high: number, low?: boolean) => { const { top, bottom } = fit(high, low); return top + bottom - y; };
/** Give a window whose place is the one on the flat waterfall the one it has now. */
export function hang(w: AnyWindow): void {
  if (!hung || w.y == null) return;
  const y = turned(w.y, tall(w), w.low);
  flatY.set(w, { y: w.y, to: y });
  w.y = y;
}
/** Its height on the flat waterfall. */
const unhung = (w: AnyWindow) => { const f = flatY.get(w); return !hung || w.y == null ? w.y : f?.to === w.y ? f.y : turned(w.y, tall(w), w.low); };
export function hangWindows(on: boolean): void {
  if (on === hung) return;
  const all = [...receivers, ...sides.filter((s) => s.on)], old = all.map(unhung);
  hung = on;
  all.forEach((w, i) => { w.y = old[i]!; if (on) hang(w); });
  placeAll();
}

function put(w: AnyWindow, most = Infinity): void {
  if (w.whole || isDocked(w)) return; // it has the whole screen, or a place of its own
  if (w.x == null) Object.assign(w, spot(wide(w), tall(w), w, w.f));
  const opens = w.el.classList.contains('shade') && !isRolled(w);
  w.el.classList.toggle('shade', isRolled(w));
  const b = $('bench'), { H, top, bottom } = fit(Math.min(most, tall(w)), w.low);
  w.x = clamp(w.x!, 0, Math.max(0, b.clientWidth - wide(w)));
  w.y = clamp(w.y!, top, bottom);
  Object.assign(w.el.style, { left: w.x + 'px', top: w.y + 'px', width: wide(w) + 'px', height: H + 'px', display: w.icon || out.has(w) ? 'none' : '' });
  // With the window gone, its tag is the way back to it, also for the keyboard.
  const tag = w.probe?.querySelector<HTMLElement>('.hd'), gone = !!w.icon || out.has(w);
  if (tag) { tag.tabIndex = gone ? 0 : -1; if (gone) tag.setAttribute('aria-label', `Show receiver ${w.id} again`); else tag.removeAttribute('aria-label'); }
  w.el.classList.toggle('tight', H < tall(w));
  frame(w, wide(w), H);
  // What isn't shown forgets how far it was scrolled.
  if (opens && !w.side) { const text = w.q('.tx'); text.scrollTop = text.scrollHeight; }
}
export function grow(w: AnyWindow, from: { w: number, h: number }, dx: number, dy: number): void {
  const b = $('bench'), t = skin();
  const across = t ? t.borders.left + t.borders.right : 0, down = t ? t.borders.top + t.borders.bottom - 30 : 0;
  w.w = clamp(from.w + dx, 230, Math.max(230, b.clientWidth - w.x! - across));
  const ordered = inOrder() && !w.side && !away.get(w)?.moved;
  w.h = Math.max(92 + (w.extra ?? 0), Math.min(from.h + dy, b.clientHeight - w.y! - (ordered ? DOCK : 4) - down));
  if (!ordered) reach(w);
  place(w);
}

// ---------- in World ----------
const GAP = 8, LOW = 6; // pixels: between two of them, and from the waterfall's end to the first
const away = new WeakMap<AnyWindow, Stand & { moved: boolean }>(); // receiver -> where it stands on the waterfall, and whether somebody moved it in World
const tucked = new Set<AnyWindow>(); // rolled up for now, as there isn't room for all
const out = new Set<AnyWindow>(); // not even room for that: only their tags are left
let beside = 0;
export const inWorld = (): boolean => !small.matches && document.documentElement.classList.contains('world');
/** Conversations is shown, on a screen of any size. */
export const inTalk = (): boolean => document.documentElement.classList.contains('talk');
/** Whether receivers have places of their own instead of those on the waterfall. */
export const inOrder = (): boolean => inWorld() || !small.matches && inTalk();
/** Whether only its title is to be seen. */
export const isRolled = (w: AnyWindow): boolean => isDocked(w) ? false : !w.side && !small.matches && inTalk() ? !unrolled.has(w) : !!w.shade || tucked.has(w);
/** Where a window stands on the waterfall, which is what is kept. */
export function homeOf(w: AnyWindow): Stand { const a = away.get(w); return a ? { x: a.x, y: a.y, low: a.low } : hung ? { y: unhung(w) } : {}; }
/** How much of the globe's left side lies under windows. */
export const besideWindows = (): number => inWorld() ? beside : 0;
/** Receivers stand in a column at the left edge, so that the globe has the rest. Where they don't all
 *  fit, those used least lately are rolled up. What is still too much goes up over the waterfall, but
 *  never over the frequencies, and then only tags are left of some. One that somebody moved stays. */
function lineUp(): void {
  for (const w of receivers) if (!away.has(w)) { away.set(w, { x: w.x, y: w.y, low: w.low, moved: false }); w.low = false; }
  if (inTalk()) return shelve();
  const all: AnyWindow[] = loose().filter((w) => !w.icon && !away.get(w)!.moved), b = $('bench'); // each has been put there just now
  const bottom = b.clientHeight - dock() - (document.getElementById('daybar')?.offsetParent ? day() : 0), highest = Math.min(LOW, TOP + 4 - b.offsetTop), room = bottom - LOW;
  out.clear();
  for (const w of loose()) if (!all.includes(w)) { w.x ??= 12; w.y ??= LOW; put(w); }
  for (const w of tucked) if (!all.includes(w)) tucked.delete(w);
  const heights = () => all.reduce((sum, w) => out.has(w) ? sum : sum + tall(w) + GAP, -GAP);
  const lately = [...all].sort((a, b) => +a.el.style.zIndex - +b.el.style.zIndex);
  // The last one opened comes back first when there is room again.
  for (const w of [...lately].reverse()) if (tucked.delete(w) && heights() > room) tucked.add(w);
  for (const w of lately.slice(0, -1)) if (heights() > room) { if (!w.shade) tucked.add(w); }
  for (const w of lately.slice(0, -1)) if (heights() > bottom - highest) out.add(w);
  const over = Math.max(0, heights() - (bottom - highest));
  let y = clamp(bottom - heights(), highest, LOW);
  beside = 0;
  for (const w of all) {
    if (out.has(w)) { w.x ??= 12; w.y ??= y; put(w); continue; }
    const high = w === lately.at(-1) ? Math.max(tall(w, true), tall(w) - over) : tall(w);
    Object.assign(w, { x: 12, y } satisfies Partial<typeof w>);
    put(w, high);
    y += high + GAP;
    beside = Math.max(beside, w.x! + wide(w));
  }
  wires();
}

// ---------- in Conversations ----------
const unrolled = new Set<ReceiverWindow>(); // those somebody opened up there
/** There the lanes stand for the receivers, so their windows are only titles, in rows just above the
 *  buttons. One that is opened up grows from there, and rows that don't fit go on above. */
function shelve(): void {
  const b = $('bench'), most = b.clientWidth - 24;
  out.clear(); tucked.clear();
  for (const w of unrolled) if (!receivers.includes(w)) unrolled.delete(w);
  const all = loose().filter((w) => !w.icon && !away.get(w)!.moved); // lineUp() has put each there
  for (const w of loose()) if (!all.includes(w)) { w.x ??= 12; w.y ??= LOW; put(w); }
  // The tall ones go in the row at the top, or they would hide others.
  if (all.reduce((sum, w) => sum + wide(w) + GAP, -GAP) > most) all.sort((p, q) => +isRolled(q) - +isRolled(p));
  const rows: ReceiverWindow[][] = [[]];
  let x = 0;
  for (const w of all) {
    if (x && x + wide(w) > most) { rows.push([]); x = 0; }
    rows.at(-1)!.push(w);
    x += wide(w) + GAP;
  }
  rows.forEach((row, n) => {
    let left = Math.max(12, (b.clientWidth - row.reduce((sum, w) => sum + wide(w) + GAP, -GAP)) / 2);
    for (const w of row) {
      Object.assign(w, { x: left, y: b.clientHeight - dock() - n * (SMALL.h + GAP) - tall(w) } satisfies Partial<typeof w>);
      put(w);
      left += wide(w) + GAP;
    }
  });
  $('talk').style.setProperty('--shelf', `${all.length ? rows.length * (SMALL.h + GAP) : 0}px`);
  wires();
}
/** Open one up there, or roll it up again. */
export function unroll(w: ReceiverWindow): void {
  if (!unrolled.delete(w)) unrolled.add(w);
  lineUp();
}

/** Where a window opens: a receiver low on the waterfall, where the signals are oldest, and close to
 *  its own line; a side window at the edge farthest from the receivers. With no free place left it
 *  covers as little as it can, title bars last of all, and never lies exactly on another. */
export function spot(W: number, full: number, skip: AnyWindow | null, f?: Khz): { x: number, y: number, low: boolean } {
  const b = $('bench'), room = b.clientWidth, { H, bottom } = fit(full), lowest = Math.min(bottom, Math.max(4, b.clientHeight - H - dock() - 2)), last = Math.max(12, room - W - 12);
  const others = [...receivers, ...sides.filter((s) => s.on)].filter((o) => o !== skip && !isDocked(o) && o.x != null && !o.icon && !out.has(o))
    .map((o) => ({ x: o.x!, y: unhung(o)!, w: wide(o), h: fit(tall(o), o.low).H, side: o.side }));
  const near = others.filter((o) => !o.side), middle = near.reduce((sum, o) => sum + o.x + o.w / 2, 0) / near.length;
  const want = f != null ? at(f) / 100 * room + 16 : middle > room / 2 ? 12 : last;
  const t = skin(), bar = t?.borders.top ?? 32, shared = (a: number, A: number, o: number, O: number) => Math.max(0, Math.min(a + A, o + O) - Math.max(a, o));
  let best = { x: last, y: lowest }, cost = Infinity;
  const consider = (x: number, y: number) => {
    let c = Math.abs(x - want) + (lowest - y) * 1.5;
    for (const o of others) {
      if (c >= cost) return;
      const across = shared(x, W, o.x, o.w);
      if (!shared(x - 10, W + 20, o.x, o.w) || !shared(y - 12, H + 24, o.y, o.h)) continue;
      c += 5000 + across * (shared(y, H, o.y, o.h) * .05 + shared(y, H, o.y, bar) * 2);
      if (Math.abs(x - o.x) < STEP && Math.abs(y - o.y) < STEP) c += 1e6;
    }
    if (c < cost) { cost = c; best = { x, y }; }
  };
  for (let y = lowest; y >= Math.min(4, lowest); y -= 10) {
    for (let x = 12; x < last; x += 10) consider(x, y);
    consider(last, y);
  }
  return { x: best.x, y: hung ? turned(best.y, full) : best.y, low: false };
}

/** A thin leader joins each window to its line on the waterfall, unless the window already sits on it. */
export function wires(): void {
  if (small.matches) return;
  const b = $('bench'), W = b.clientWidth, parts: SVGElement[] = [], world = inWorld();
  const under = skin() ? 60 : 0; // a theme's title is narrower than its window, so the leader goes on beneath
  let n = 0;
  if (inTalk()) return $('wires').replaceChildren(); // no waterfall to lead to
  $('wires').setAttribute('width', W);
  $('wires').setAttribute('height', b.clientHeight);
  if (land.on && !world) { $('wires').replaceChildren(...loose().flatMap(drop)); return; }
  for (const r of loose()) {
    if (r.x == null || r.icon || out.has(r)) continue;
    const u = at(r.f), x = clamp(u, 0, 100) / 100 * W, y = r.y! + 15, end = x < r.x ? r.x : r.x + wide(r) - under, outside = u < 0 || u > 100;
    if (x >= r.x && x <= r.x + wide(r) || world && outside) continue;
    const d = !world ? `M${x} ${y}H${end}` : around(x, y, end, away.get(r)?.moved ? null : Math.min(8, n++));
    parts.push(svg('path', { d, fill: 'none', stroke: '#08101c', 'stroke-width': 4, 'stroke-opacity': world ? .4 : 1 }), svg('path', { d, fill: 'none', stroke: r.color, 'stroke-width': 1.5, 'stroke-dasharray': outside ? '3 5' : 'none', 'stroke-opacity': world ? .6 : 1 }));
    if (!outside && !world) parts.push(svg('circle', { cx: x, cy: y, r: 4, fill: r.color, stroke: '#08101c', 'stroke-width': 1.5 }));
  }
  $('wires').replaceChildren(...parts);
}

/** In 3D the lines are on the ground, so a leader goes down to the front edge, where its frequency is. */
function drop(r: ReceiverWindow): SVGElement[] {
  const u = at(r.f), b = $('bench'), end = land.front - b.offsetTop;
  if (r.x == null || r.icon || u < 0 || u > 100) return [];
  const x = u / 100 * b.clientWidth, W = wide(r), over = x >= r.x && x <= r.x + W, y = r.y! + (over ? r.el.offsetHeight : 15), under = skin() ? 60 : 0;
  if (y >= end) return [];
  const d = over ? `M${x} ${y}V${end}` : `M${x < r.x ? r.x : r.x + W - under} ${y}H${x}V${end}`;
  return [svg('path', { d, fill: 'none', stroke: '#08101c', 'stroke-width': 4, 'stroke-opacity': .4 }), svg('path', { d, fill: 'none', stroke: r.color, 'stroke-width': 1.5, 'stroke-opacity': .7 }), svg('circle', { cx: x, cy: end, r: 4, fill: r.color, stroke: '#08101c', 'stroke-width': 1.5 })];
}

/** In World the lines on the waterfall end where the globe begins. From there a leader keeps to its
 *  edges: along the top, and down beside the column. `n` is null for a window that isn't in it. */
function around(x: number, y: number, end: number, n: number | null): string {
  const top = n == null ? y : 3 + n * 4, down = n == null ? end : beside + 8 + n * 4, bend = Math.min(6, Math.abs(down - x) / 2), way = Math.sign(down - x);
  if (y <= top + bend || n != null && x < down) return `M${x} ${y}H${end}`;
  const along = `M${x} 0V${Math.max(0, top - bend)}Q${x} ${top} ${x + way * bend} ${top}`;
  return n == null ? `${along}H${end}` : `${along}H${down + bend}Q${down} ${top} ${down} ${top + bend}V${y - bend}Q${down} ${y} ${down - bend} ${y}H${end}`;
}

/** Fonts differ between computers, so a theme's title piece is made to fit the words. */
function widthOf(title: string): number {
  const c = document.createElement('canvas').getContext('2d')!;
  c.font = `600 14px ${getComputedStyle(document.body).fontFamily}`;
  return Math.ceil(c.measureText(title).width) + 93; // and the buttons for help, to dock and to close it
}
/** Make a side window. `titleWidth` is the least width for the title piece of a theme. */
export function side(id: string, title: string, titleWidth: number, w: number, h: number, close: () => void): SideWindow {
  const e = el('section', 'pan side', '<header></header><div class="in"></div><div class="gr"></div>');
  const s: SideWindow = { side: true, title, titleWidth: Math.max(titleWidth, widthOf(title)), on: false, dock: knownDock(id), w, h, x: null, y: null, close: () => close(), el: e, body: e.querySelector<HTMLElement>('.in')! }; // made just above, as what is asked for below
  s.el.id = id;
  s.el.setAttribute('aria-label', title);
  s.el.tabIndex = -1;
  s.el.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !isDocked(s)) { e.stopPropagation(); s.close(); } });

  const shut = text('button', '×', 'cl'), head = s.el.querySelector('header')!;
  shut.setAttribute('aria-label', `Close ${title}`);
  shut.onclick = s.close;
  head.append(text('span', title), ...id === 'help' ? [] : [helpButton(id, title)], shut);
  s.el.addEventListener('pointerdown', () => raise(s), true);
  dockable(s);
  drag(s.el.querySelector<HTMLElement>('.gr')!, () => ({ w: s.w, h: s.h }), (from, dx, dy) => grow(s, from, dx, dy), () => {});
  sides.push(s);
  return s;
}
function showButton(s: SideWindow): void { s.button?.setAttribute('aria-pressed', s.on); }
/** Whether some of an open window lies under another. */
function isBehind(s: SideWindow): boolean {
  if (small.matches) return false;
  if (isDocked(s)) return !isInFront(s);
  const a = s.el.getBoundingClientRect();
  return [...receivers, ...sides.filter((o) => o.on)].some((o) => {
    if (o === s || isDocked(o) || o.icon || out.has(o) || +o.el.style.zIndex < +s.el.style.zIndex) return false;
    const b = o.el.getBoundingClientRect();
    return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
  });
}
/** The button `button` shows whether window `id` is open. Pressed, it brings the window to the
 *  front if it is open but behind, and otherwise opens or closes it with `toggle`. */
export function opens(button: ButtonId, id: string, toggle: () => void): void {
  const s = sides.find((o) => o.el.id === id)!; // main.ts only names those there are, here and below
  s.button = $(button);
  s.again = toggle;
  s.button.dataset.opens = id;
  showButton(s);
  s.button.onclick = () => s.on && isBehind(s) ? openSide(s) : toggle();
}
/** How a window without such a button is opened again after the page was loaded, if it was docked. */
export function opensAgain(id: string, open: () => void, button?: ButtonId): void { Object.assign(sides.find((o) => o.el.id === id)!, { again: open, button: button && $(button) }); }
export function openSide(s: SideWindow, f?: Khz): void {
  const keyboard = document.activeElement?.matches('button:focus-visible,summary:focus-visible');
  leaveWhole(); // or it would open behind it
  if (s.el.id !== 'help') endHold();
  const from = document.activeElement;
  if (!s.el.contains(from)) s.opener = from instanceof HTMLElement ? from : null;
  if (s.on) return raise(s);
  if (small.matches) {
    for (const o of sides.filter((q) => q.on)) o.close(); // the tray holds one thing at a time
    s.x = s.y = null;
  }
  s.on = true;
  showButton(s);
  if (!openDocked(s)) {
    if (!small.matches) Object.assign(s, spot(wide(s), tall(s), s, f));
    $('bench').append(s.el);
  }
  place(s);
  raise(s);
  showEmpty();
  // Opened with the keyboard, the keyboard goes on inside.
  if (keyboard) s.el.focus({ preventScroll: true });
}
export function shutSide(s: SideWindow): void {
  forgetHeld(s);
  const inside = s.el.contains(document.activeElement);
  s.on = false;
  showButton(s);
  closeDocked(s);
  s.el.remove();
  letGo(s);
  showEmpty();
  if (inside) (s.opener?.isConnected && s.opener !== document.body ? s.opener : $('scope')).focus({ preventScroll: true });
  s.opener = null;
}

const parked = el('div');
parked.hidden = true;
document.body.append(parked);
/** Side windows on a phone, which Help takes the place of. They stay on the page, or their sound would end, and
 *  aren't closed, so nothing typed in them is lost. */
export function setSidesAside(): Held[] {
  if (!small.matches) return [];
  return sides.filter((s) => s.on && s.el.id !== 'help').map((s) => {
    const far = [...s.el.querySelectorAll('*')].filter((e) => e.scrollTop).map((e): [Element, number] => [e, e.scrollTop]);
    s.on = false;
    showButton(s);
    parked.append(s.el);
    letGo(s);
    showEmpty();
    return { of: s, end: s.close, back: () => {
      if (s.button?.hidden) return s.close(); // the station no longer has it
      s.on = true;
      showButton(s);
      if (!openDocked(s)) $('bench').append(s.el);
      place(s);
      raise(s);
      showEmpty();
      s.news?.(); // what it didn't draw meanwhile
      for (const [e, y] of far) e.scrollTop = y;
    } };
  });
}

/** Put every window that floats back where it would have opened. `reset` gives receivers their first size. */
export function tidy(reset: (r: ReceiverWindow) => void): void {
  const all = [...loose().sort((a, b) => a.f - b.f), ...sides.filter((s) => s.on && !isDocked(s))];
  for (const w of all) w.x = null;
  for (const w of all) {
    if (!w.side) reset(w);
    if (!w.side && inOrder()) { away.set(w, { x: null, y: null, moved: false }); continue; }
    Object.assign(w, spot(wide(w), tall(w), w, w.f));
    place(w);
  }
  placeAll();
  save();
}
/** The window came to a phone, or left it. */
export function refit(): void {
  const open = sides.filter((s) => s.on).sort((a, b) => +b.el.style.zIndex - +a.el.style.zIndex);
  if (small.matches) for (const s of open.slice(1)) s.close();
  setSheet(receivers);
  reopenDocked();
  placeAll();
}
const elsewhere = () => ['world', 'talk'].some((c) => document.documentElement.classList.contains(c)); // in another view than the waterfall
let homes = new Map<SideWindow, { home: Stand | undefined, left: Stand }>(); // where side windows stood before World made less room for them
/** Do what moves the desk, as going to World does. Receivers go back to where they stood on the
 *  waterfall when World is left. Side windows stay where they are on the screen, and go back unless
 *  somebody moved them meanwhile. */
export function whileMoving(change: () => void): void {
  hangWindows(false);
  const was = elsewhere(), from = $('bench').offsetTop, back = homes, all = small.matches ? [] : sides.filter((s) => s.on && s.y != null);
  const old = new Map(all.map((w) => [w, { x: w.x, y: w.y }]));
  change();
  const is = elsewhere(), by = from - $('bench').offsetTop;
  if (was && !is) comeHome();
  if (small.matches || !by) return placeAll();
  homes = new Map();
  for (const w of all) {
    const b = back.get(w), stays = b && b.left.x === w.x && b.left.y === w.y;
    if (stays) Object.assign(w, b.home); else w.y! += by;
  }
  placeAll();
  for (const w of all) homes.set(w, { home: old.get(w), left: { x: w.x, y: w.y } });
}
function comeHome(): void {
  tucked.clear();
  out.clear();
  unrolled.clear();
  const strays = receivers.filter((w) => away.has(w));
  for (const w of strays) { Object.assign(w, homeOf(w)); away.delete(w); }
  if (small.matches) return;
  // One that was opened in World has no place here yet.
  for (const w of strays) if (w.x == null) Object.assign(w, spot(wide(w), tall(w), w, w.f));
}
export function placeAll(): void {
  const ordered = inOrder();
  for (const w of [...ordered ? [] : receivers, ...sides.filter((s) => s.on)]) place(w);
  if (ordered) lineUp();
}

const pushed = new WeakMap<AnyWindow, { from: Stand, to: Stand }>(); // window -> where it stood before the band got too small for that, and where it went
/** The band has another size. A window that has to move for that goes back once there is room again. */
export function bandChanged(): void {
  const all = small.matches ? [] : [...inOrder() ? [] : loose(), ...sides.filter((s) => s.on && !isDocked(s))].filter((w) => w.x != null);
  for (const w of all) { const p = pushed.get(w); if (p && p.to.x === w.x && p.to.y === w.y) Object.assign(w, p.from); }
  const from = all.map(({ x, y }) => ({ x, y }));
  placeAll();
  all.forEach((w, i) => { const was = from[i]!; if (w.x !== was.x || w.y !== was.y) pushed.set(w, { from: was, to: { x: w.x, y: w.y } }); else pushed.delete(w); });
}

/** Back in the band, a receiver stands before the next one of the list, as the tray of a phone goes by that. */
function home(w: AnyWindow): void {
  undocked(w);
  const b = $('bench'), next = w.side ? null : receivers.slice(receivers.indexOf(w) + 1).find((r) => r.el.parentNode === b);
  b.insertBefore(w.el, next?.el ?? null);
}
connectDocks({
  sides, wide, tall, place, home, isRolled, receivers: () => receivers,
  open: (w) => { if (w.side) roll(w); else w.acts.roll(); },
  arranged: () => { showEmpty(); if (inOrder()) lineUp(); else wires(); },
  dress: (w) => { w.el.classList.add('docked'); w.el.classList.remove('shade'); for (const k of ['left', 'top', 'width', 'height', 'display'] as const) w.el.style[k] = ''; frame(w); },
  /** Returns what puts a window back where it is now. */
  hold: (w) => {
    const { x, y, low } = w, a = away.get(w), moved = !!a?.moved;
    return () => { Object.assign(w, { x, y, low } satisfies Partial<typeof w>); if (a && inOrder()) a.moved = moved; if (w.side && w.x == null) return; place(w); };
  },
});
