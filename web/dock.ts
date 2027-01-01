// Docks: places at the left, the right and the bottom of the page for windows that shall not lie over the band, which
// gets narrower or lower beside them. A place holds one window, or several as tabs. What somebody chose is kept in
// `docks`; what is shown is worked out from that and the room there is, so with more room everything comes back.
import { save, store } from './state.js';
import { redraw, setTop, stretching } from './view.js';
import { $, clamp, coarse, drag, el, hit, keysOf, mhz, small, text } from './util.js';
import type { AnyWindow, ReceiverWindow, SideWindow } from './windows.js';

export type Side = 'left' | 'right' | 'bottom';
/** Where a window is docked, or was, as it is kept: the side, the place there, its order and its part of the room, its order
 *  among the tabs, whether it is the one in front, and of a side window whether it is `open`. */
export type Docked = { side: Side, key: string, pos: number, share: number, tab: number, on: boolean, open?: boolean };
/** A place in a dock and the windows in it, one or more. */
export type Berth = { key: string, pos: number, share: number, tabs: AnyWindow[] };
/** What a window has while it is docked, or after it was. */
export type Dockable = {
  /** Its record. What the browser kept is looked at before it counts. */
  dock?: Docked | null,
  /** Its place while it is docked. Whatever has one also has `nth`, its order among the tabs there, and `turn`: the highest is
   *  in front. A receiver has a `tab` of its own, which is the kind of controls that shows. */
  berth?: Berth | null, nth?: number, turn?: number,
  /** Where it was before it floated, and whether it looks like a docked one. */
  last?: Side | undefined, berthed?: boolean,
  /** The button in its title, and its tab. */
  pin?: HTMLButtonElement, tabButton?: TabButton,
};
/** `words` are those on it, and `dragged` says that the click that follows is none. */
type TabButton = HTMLButtonElement & { words?: string, dragged?: boolean };
/** Where a window can go: into a place by its key, or into one of its own at a side, in front of another. */
type To = { key: string, side?: undefined, before?: undefined } | { side: Side, before?: string | undefined, key?: undefined };
/** From the left, from the top, width and height. */
type Box = [number, number, number, number];
type Docks = Record<Side, { size: number, groups: Berth[] }>;
/** What is shown at a side: one or more places whose windows are the tabs of one slot, which has the key of the first. */
type Slot = { groups: Berth[], side: Side, key: string, tabs: AnyWindow[], box: Box };
type Room = { W: number, H: number, strip: number };
type Plan = { W: number, H: number, size: Record<Side, number>, slots: Record<Side, Slot[]> };
type Pier = HTMLDivElement & { strip: HTMLDivElement };
/** `start` tells what it changes in pixels, and `move` sets that by so many more. `down`: it goes up and down. */
type Border = HTMLDivElement & { start: () => number, move: (from: number, by: number) => void, down: boolean };
/** What windows.ts can do with a window that floats. */
export type Host = {
  sides: SideWindow[], receivers: () => ReceiverWindow[],
  wide: (w: AnyWindow) => number, tall: (w: AnyWindow) => number,
  place: (w: AnyWindow, byHand?: boolean) => void, home: (w: AnyWindow) => void, isRolled: (w: AnyWindow) => boolean,
  open: (w: AnyWindow) => void, arranged: () => void, dress: (w: AnyWindow) => void, hold: (w: AnyWindow) => () => void,
};

const WIDE = 360, HIGH = 240;               // pixels: what the band keeps at least
const SLIM = coarse.matches ? 300 : 240;     // the least width of a place, more where its buttons are for fingers
const LEAST = { left: SLIM, right: SLIM, bottom: 150 }, FIRST = { left: 360, right: 400, bottom: 270 }, LOW = 140; // of a dock, and of a place at a side
const BORDER = 4, HEAD = 34, NEAR = 44, DOWN = 28, FAR = 8; // a border, a title, how close to an edge a hand has to come, less at the bottom, where windows may lie over the buttons, and from where on it moves a window
const NUDGE = 16;                           // for a press of an arrow key
const SIDES: Side[] = ['left', 'right', 'bottom'];
/** The same for each side. */
const bySide = <T>(make: (side: Side) => T): Record<Side, T> => ({ left: make('left'), right: make('right'), bottom: make('bottom') });
const icon = (d: string) => `<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><rect x="3" y="4" width="14" height="12" rx="1.5"/>${d}</svg>`;
const WHERE: Record<Side | 'float', [name: string, icon: string]> = {
  left: ['Left', icon('<path fill="currentColor" d="M3 4h5v12H3z"/>')], bottom: ['Bottom', icon('<path fill="currentColor" d="M3 11h14v5H3z"/>')],
  right: ['Right', icon('<path fill="currentColor" d="M12 4h5v12h-5z"/>')], float: ['Floating', icon('<rect fill="currentColor" x="6" y="7" width="8" height="6" rx="1"/>')],
};

const box = $('berths'), frame = el('div', 'landing'), menu = el('div', 'where');
frame.hidden = menu.hidden = true;
box.append(frame);
menu.setAttribute('role', 'menu');
document.body.append(menu);
/** For each side its size and its places from the top or the left. `pos` puts them in order,
 *  also those that come back with another band, and `share` is their part of the room. */
let docks: Docks = bySide((side) => ({ size: sizeOf(side), groups: [] }));
let shown: Plan | null = null, turns = 0, lifted: Held | null = null, host: Host; // which windows.ts gives as soon as it is loaded
const elements = new Map<string, Pier>(), borders = new Map<string, Border>();

/** `it` has what windows.ts can do with a window that floats. */
export function connectDocks(it: Host): void { host = it; }
export const isDocked = (w: AnyWindow): boolean => !!w.berth;

// ---------- what is kept ----------
// A window that is or was docked has a record in `dock`. That of a receiver is kept
// with the receivers of its band, those of the others by their names in store.docks, with whether they are `open`.
function sizeOf(side: Side): number { const px = store.docks?.sizes?.[side]; return isNumber(px) ? clamp(px, LEAST[side], 4000) : FIRST[side]; }
function isNumber(v: unknown): v is number { return typeof v === 'number' && Number.isFinite(v); }
const isSide = (v: unknown): v is Side => SIDES.some((side) => side === v);
const isTable = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object';
/** Somebody may have changed what is stored, or an older page has written it. */
function read(d: unknown): Docked | null {
  const number = (v: unknown, a: number, b: number, or: number) => isNumber(v) ? clamp(v, a, b) : or;
  if (!isTable(d) || !isSide(d.side) || typeof d.key !== 'string' || !/^\w{1,12}$/.test(d.key)) return null;
  return { side: d.side, key: d.key, pos: number(d.pos, -1e6, 1e6, 0), share: number(d.share, .05, 20, 1), tab: number(d.tab, -1e6, 1e6, 0), on: d.on === true, ...d.open === true && { open: true } };
}
export function knownDock(id: string): Docked | null { const all = store.docks?.windows; return all && Object.hasOwn(all, id) ? read(all[id]) : null; }
function remember(): void {
  if (small.matches) return; // a phone has none, and must not forget those of the computer
  for (const side of SIDES) for (const g of docks[side].groups) for (const w of g.tabs) w.dock = { side, key: g.key, pos: g.pos, share: g.share, tab: w.nth!, on: w === top(g.tabs), ...w.side && { open: true } };
  store.docks = { sizes: bySide((side) => Math.round(docks[side].size)), windows: Object.fromEntries(host.sides.filter((s) => s.el.id && s.dock).map((s) => [s.el.id, s.dock])) };
  save();
}

const top = (tabs: AnyWindow[]) => tabs.reduce((a, b) => b.turn! > a.turn! ? b : a); // they have a place
const all = () => SIDES.flatMap((side) => docks[side].groups.flatMap((g) => g.tabs));

// ---------- in and out ----------
function insert(model: Docks, w: AnyWindow, to: To): Berth {
  let g = to.key ? SIDES.flatMap((side) => model[side].groups).find((q) => q.key === to.key) : null;
  if (!g) {
    const { groups } = model[to.side ?? 'right'], i = groups.findIndex((q) => q.key === to.before), n = i < 0 ? groups.length : i, before = groups[n - 1]?.pos, after = groups[n]?.pos;
    g = { key: Math.random().toString(36).slice(2, 10) || 'a', pos: before == null ? (after ?? 1) - 1 : after == null ? before + 1 : (before + after) / 2, share: groups.reduce((sum, q) => sum + q.share, 0) / groups.length || 1, tabs: [] };
    groups.splice(n, 0, g);
  }
  g.tabs.push(w);
  return g;
}
function remove(model: Docks, w: AnyWindow): void {
  for (const side of SIDES) {
    for (const g of model[side].groups) g.tabs = g.tabs.filter((t) => t !== w);
    model[side].groups = model[side].groups.filter((g) => g.tabs.length);
  }
}
function dock(w: AnyWindow, to: To): void {
  remove(docks, w);
  w.icon = false;
  w.berth = insert(docks, w, to);
  w.nth = Math.max(-1, ...w.berth.tabs.filter((t) => t !== w).map((t) => t.nth!)) + 1;
  w.turn = ++turns;
  settle(w);
}
/** Let it float, where the hand is or where it was before. */
function float(w: AnyWindow, hand?: { x: number, y: number } | null): void {
  leave(w);
  w.last = w.dock?.side;
  w.dock = null;
  carry(w.el, () => {
    draw();
    if (hand) { const b = $('bench').getBoundingClientRect(); w.x = hand.x - b.left; w.y = hand.y - b.top; }
    host.home(w);
    host.place(w, !!hand);
  });
  settle(w);
}
/** Give a window a place at the right, or take one there out again. A phone has none. */
export function dockRight(w: AnyWindow): void { if (!small.matches && !w.berth) dock(w, { side: 'right' }); }
export function undock(w: AnyWindow): void { if (w.berth) float(w); }
function settle(w: AnyWindow): void {
  draw();
  remember();
  host.arranged();
  w.acts?.done();
}
function leave(w: AnyWindow): void { remove(docks, w); w.berth = null; }
/** Put a window where its record says: beside those it was with, if they are there, or in a place of its own. */
function enter(w: AnyWindow): boolean {
  const d = w.dock = read(w.dock);
  if (!d || small.matches || w.berth) return false;
  const { groups } = docks[d.side];
  let g = groups.find((q) => q.key === d.key);
  if (!g) {
    g = { key: d.key, pos: d.pos, share: d.share, tabs: [] };
    const i = groups.findIndex((q) => q.pos > d.pos);
    groups.splice(i < 0 ? groups.length : i, 0, g);
  }
  w.berth = g;
  w.nth = d.tab;
  g.tabs.push(w);
  g.tabs.sort((a, b) => a.nth! - b.nth!);
  w.turn = d.on ? ++turns : 0;
  return true;
}
/** The open receivers have changed: those that are gone leave their place, which is nobody's then. */
export function dockReceivers(list: ReceiverWindow[]): void {
  const gone = all().filter((w) => !w.side && !list.includes(w)), came = list.filter((w) => w.dock && enter(w));
  gone.forEach(leave);
  if (gone.length || came.length) { draw(); remember(); }
}
/** A side window opens. True if it has a place in a dock. */
export function openDocked(s: SideWindow): boolean {
  if (!enter(s)) return false;
  s.turn = ++turns;
  draw();
  remember();
  return true;
}
export function closeDocked(s: SideWindow): void {
  if (s.dock && !small.matches) s.dock = { ...s.dock, open: false };
  if (!s.berth) return;
  leave(s);
  undocked(s);
  draw();
  remember();
}
/** Open the side windows that were docked and open when the page was left, or before it became a phone. */
export function reopenDocked(): void {
  if (small.matches) return;
  for (const s of host.sides) {
    if (s.berth || !s.dock?.open) continue;
    const had = document.activeElement;
    if (s.on) openDocked(s); else if (s.again && !s.button?.hidden) {
      const { on } = s.dock;
      s.again();
      if (!on) s.turn = 0;
    }
    // Some take the keyboard when they open, but nobody asked for that now.
    const now = document.activeElement;
    if (now !== had) if (had instanceof HTMLElement && had !== document.body) had.focus({ preventScroll: true }); else if (now instanceof HTMLElement) now.blur();
  }
  dockReceivers(host.receivers());
  draw();
  remember();
}
/** A phone has its tray instead. What is kept stays as it is. */
function suspend(): void {
  for (const w of all()) { leave(w); if (!w.side || w.on) host.home(w); }
  draw();
}
small.addEventListener('change', () => { if (small.matches) { letGo(); suspend(); } });

/** Whether it can be seen, or lies behind another tab. */
export const isInFront = (w: AnyWindow): boolean => !w.el.classList.contains('behind');
/** Bring its tab to the front. */
export function toFront(w: AnyWindow): void {
  if (!w.berth || isInFront(w)) return;
  w.turn = ++turns;
  draw();
  remember();
}

// ---------- how the room is shared ----------
function roomNow(): Room & { y: number } {
  const capt = $('capt'), y = $('desk').offsetTop;
  return { y, W: document.documentElement.clientWidth, H: innerHeight - y - $('time').offsetHeight, strip: capt.hidden || capt.matches('.line') ? 0 : capt.offsetHeight };
}
/** Divide `room` pixels by `shares`, but none gets less than `least`. */
function divide(room: number, shares: number[], least: number): [from: number, long: number][] {
  const out: number[] = [], open = new Set(shares.keys());
  room -= BORDER * (shares.length - 1);
  for (;;) {
    const sum = [...open].reduce((n, i) => n + shares[i]!, 0), small = [...open].find((i) => room * shares[i]! / sum < least - .5); // `open` has places of `shares`
    if (small == null || open.size === 1) { for (const i of open) out[i] = room * shares[i]! / sum; break; }
    out[small] = least; open.delete(small); room -= least;
  }
  let at = 0;
  return out.map((px) => { const from = Math.round(at); at += px; const to = Math.round(at); at += BORDER; return [from, to - from]; });
}
/** The band keeps its least size: first the docks get smaller, then their windows become tabs of another. */
function layOut(model: Docks, { W, H, strip }: Room): Plan {
  const slots = bySide((side): Slot[] => model[side].groups.map((g) => ({ groups: [g], side, key: g.key, tabs: g.tabs, box: [0, 0, 0, 0] }))), size = bySide(() => 0);
  const join = (from: Side, to: Side) => { const [first, ...more] = slots[from].splice(0), groups = more.flatMap((s) => s.groups), last = slots[to].at(-1); if (!first) return; if (last) last.groups.push(...first.groups, ...groups); else { first.groups.push(...groups); slots[to].push(first); } };
  const few = (list: Slot[], most: number) => { while (list.length > Math.max(1, most)) { const { groups } = list.pop()!; list.at(-1)!.groups.push(...groups); } }; // there are two at least
  if (slots.bottom.length && H - strip - HIGH < LEAST.bottom) join('bottom', slots.left.length && !slots.right.length ? 'left' : 'right');
  if (slots.left.length && slots.right.length && W - WIDE < LEAST.left + LEAST.right) join('left', 'right');
  for (const side of SIDES) size[side] = slots[side].length ? Math.max(LEAST[side], model[side].size) : 0;
  const over = size.left + size.right - (W - WIDE), spare = bySide((side) => Math.max(0, size[side] - LEAST[side])), both = spare.left + spare.right;
  if (over > 0 && both) { const part = Math.min(1, over / both); size.left -= spare.left * part; size.right -= spare.right * part; }
  if (size.bottom) size.bottom = Math.min(size.bottom, H - strip - HIGH);
  for (const side of SIDES) size[side] = Math.round(size[side]);
  const middle = W - size.left - size.right;
  for (const side of ['left', 'right'] as const) few(slots[side], Math.floor((H + BORDER) / (LOW + BORDER)));
  few(slots.bottom, Math.floor((middle + BORDER) / (SLIM + BORDER)));
  for (const side of SIDES) {
    if (!slots[side].length) continue;
    const across = side === 'bottom', parts = divide(across ? middle : H, slots[side].map((s) => s.groups[0]!.share), across ? SLIM : LOW);
    slots[side].forEach((s, i) => {
      const [from, long] = parts[i]!; // one for each
      s.side = side;
      s.key = s.groups[0]!.key;
      s.tabs = s.groups.flatMap((g) => g.tabs);
      s.box = across ? [size.left + from, H - size.bottom + BORDER, long, size.bottom - BORDER] : [side === 'left' ? 0 : W - size.right + BORDER, from, size[side] - BORDER, long];
    });
  }
  return { W, H, size, slots };
}
const slotsOf = (plan: Plan) => SIDES.flatMap((side) => plan.slots[side]);

// ---------- on the page ----------
const lay = (e: HTMLElement, [x, y, w, h]: Box) => Object.assign(e.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
const LOOSE = ['position', 'left', 'top', 'right', 'bottom', 'width', 'height', 'translate'] as const;
/** Gives what brings back the keyboard and what was scrolled in a part of the page, after it was moved or had another size. */
function noted(e: Element): () => void {
  const at = document.activeElement, on = at instanceof HTMLElement && e.contains(at) ? at : null, far = [...e.querySelectorAll('*')].filter((x) => x.scrollTop).map((x): [Element, number] => [x, x.scrollTop]);
  return () => {
    for (const [x, y] of far) x.scrollTop = y;
    on?.focus({ preventScroll: true });
  };
}
/** Move a part of the page without taking either from it. */
function carry(e: Element, act: () => void): void { const back = noted(e); act(); back(); }
/** Let `parent` have exactly these children in this order, and leave alone what is right already. */
function arrange(parent: Element, children: Element[]): void {
  for (const e of [...parent.children]) if (!children.includes(e)) e.remove();
  children.forEach((e, i) => { if (parent.children[i] !== e) carry(e, () => parent.insertBefore(e, parent.children[i] ?? null)); });
}
function cover({ y, H }: { y: number, H: number }): void { box.style.top = `${y}px`; box.style.height = `${H}px`; }
function draw(): void {
  const room = roomNow(), plan = layOut(docks, room), list = slotsOf(plan), { size } = plan, was: Partial<Plan['size']> = shown?.size ?? {};
  if (!list.length && !shown) return;
  shown = list.length ? plan : null;
  cover(room);
  const lines = list.length ? linesOf(plan) : [], used = list.map(({ key }) => { if (!elements.has(key)) elements.set(key, makeSlot()); return elements.get(key)!; });
  const came = list.flatMap((s) => s.tabs).filter((w) => !w.berthed).map((w) => {
    const back = noted(w.el); // before it is dressed, as that stretches it over the band until it has its place
    w.berthed = true;
    host.dress(w);
    return back;
  });
  // A place is on the page before it is filled, as nothing in it could be scrolled or have the keyboard before.
  for (const e of used) if (!e.isConnected) box.append(e);
  // What moves into a place goes first, or it would lose the keyboard with the place it leaves.
  list.forEach((s, i) => fillSlot(used[i]!, s)); // one for each
  arrange(box, [...used, ...lines, frame]);
  for (const [key, e] of elements) if (!used.includes(e)) elements.delete(key);
  for (const side of SIDES) {
    if (size[side] === was[side]) continue;
    document.documentElement.style.setProperty(`--${side}`, `${size[side]}px`);
  }
  if (SIDES.some((side) => size[side] !== (was[side] ?? 0))) { setTop(size.bottom); redraw(); }
  tighten();
  for (const back of came) back();
}
function makeSlot(): Pier {
  const e = el('div', 'pier'), strip = el('div', 'berthtabs');
  strip.setAttribute('role', 'tablist');
  strip.onkeydown = (k) => {
    const ways: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1 }, by = ways[k.key], tabs = [...strip.querySelectorAll('button')], n = tabs.findIndex((b) => b === k.target);
    if (!by || n < 0) return;
    k.preventDefault();
    k.stopPropagation();
    const next = tabs.at((n + by) % tabs.length)!; // it goes round
    next.click();
    next.focus();
  };
  return Object.assign(e, { strip });
}
function fillSlot(e: Pier, { tabs, box: place, side }: Slot): void {
  const front = top(tabs), several = tabs.length > 1;
  lay(e, place);
  e.dataset.side = side;
  e.classList.toggle('several', several);
  e.classList.toggle('aside', !!front.side);
  if (several) arrange(e.strip, tabs.map((w) => { const b = w.tabButton ??= makeTab(w); b.setAttribute('aria-selected', w === front); b.tabIndex = w === front ? 0 : -1; name(w); return b; }));
  arrange(e, [...several ? [e.strip] : [], ...tabs.filter((w) => !w.whole).map((w) => w.el)]);
  for (const w of tabs) { w.el.classList.toggle('behind', w !== front); showPin(w, side); }
}
const titleOf = (w: AnyWindow) => w.side ? w.title : `Receiver ${w.id}`;
function makeTab(w: AnyWindow): TabButton {
  const b: TabButton = el('button', 'berthtab');
  b.setAttribute('role', 'tab');
  b.onclick = () => { if (b.dragged) { b.dragged = false; return; } toFront(w); w.acts?.pick(); };
  if (!w.side) b.style.setProperty('--c', w.color);
  movable(b, w);
  return b;
}
function name(w: AnyWindow): void {
  const words = w.side ? w.title : `${mhz(w.f)} ${w.mode}`, b = w.tabButton;
  if (!b || b.words === words) return;
  b.words = words;
  b.replaceChildren(...w.side ? [words] : [text('i', w.id), words]);
  b.title = words;
}
/** A window that doesn't fit into its place scrolls inside. */
function tighten(): void {
  const seen = all().filter((w) => isInFront(w) && !w.whole && w !== lifted?.w), inner = seen.map((w) => w.el.querySelector('.in')!); // every window has one
  for (const w of seen) w.el.classList.remove('tight');
  const over = inner.map((e) => e.scrollHeight > e.clientHeight + 1);
  seen.forEach((w, i) => w.el.classList.toggle('tight', over[i]!));
}
/** Something in a docked window has changed, or it comes back from the whole screen. */
export function refreshDocked(w: AnyWindow): void { if (w.berth && !w.el.closest('.pier')) draw(); name(w); tighten(); }

// ---------- the borders ----------
// All of these can only be moved while something is `shown`, and each slot has a group.
function linesOf({ W, H, size, slots }: Plan): Border[] {
  const out: Border[] = [];
  const line = (key: string, place: Box, down: boolean, label: string, now: number, start: Border['start'], move: Border['move']) => {
    if (!borders.has(key)) borders.set(key, makeBorder());
    const e = borders.get(key)!;
    lay(e, place);
    Object.assign(e, { start, move, down } satisfies Partial<typeof e>);
    e.classList.toggle('down', down);
    e.setAttribute('aria-orientation', down ? 'horizontal' : 'vertical');
    e.setAttribute('aria-label', label);
    e.setAttribute('aria-valuenow', now);
    out.push(e);
  };
  for (const side of SIDES) {
    if (!slots[side].length) continue;
    const down = side === 'bottom', from = { left: size.left - BORDER, right: W - size.right, bottom: H - size.bottom }[side], sign = side === 'left' ? 1 : -1;
    line(side, down ? [size.left, from, W - size.left - size.right, BORDER] : [from, 0, BORDER, H], down, `${down ? 'Height' : 'Width'} of the windows at the ${side}`, size[side], () => shown!.size[side], (px, by) => {
      const { strip } = roomNow(), most = down ? H - strip - HIGH : W - WIDE - shown!.size[side === 'left' ? 'right' : 'left'];
      docks[side].size = clamp(px + sign * by, LEAST[side], Math.max(LEAST[side], most));
      stretching();
    });
    slots[side].slice(1).forEach((b, i) => {
      const a = slots[side][i]!, at = down ? 0 : 1, long = down ? 2 : 3, least = down ? SLIM : LOW;
      line(`${side} ${i}`, down ? [b.box[0] - BORDER, b.box[1], BORDER, b.box[3]] : [b.box[0], b.box[1] - BORDER, b.box[2], BORDER], !down, 'Border between two windows', a.box[long], () => {
        // From here on the shares are what is seen, also where one had less than its least.
        for (const s of shown!.slots[side]) s.groups[0]!.share = s.box[long] / 200;
        return shown!.slots[side][i]!.box[long];
      }, (px, by) => {
        const [p, q] = shown!.slots[side].slice(i, i + 2) as [Slot, Slot], both = p.box[long] + q.box[long], now = clamp(px + by, least, Math.max(least, both - least));
        p.groups[0]!.share = now / 200;
        q.groups[0]!.share = (both - now) / 200;
      });
    });
  }
  return out;
}
function makeBorder(): Border {
  const e = el('div', 'border') as Border; // linesOf() gives it the rest right after this
  e.setAttribute('role', 'separator');
  e.tabIndex = 0;
  const change = (from: number, by: number) => { e.move(from, by); draw(); };
  drag(e, () => {
    const kept = SIDES.map((side): [size: number, shares: [Berth, number][]] => [docks[side].size, docks[side].groups.map((g): [Berth, number] => [g, g.share])]), from = e.start();
    e.classList.add('on');
    watch(() => { SIDES.forEach((side, i) => { docks[side].size = kept[i]![0]; for (const [g, share] of kept[i]![1]) g.share = share; }); draw(); e.classList.remove('on'); });
    return { from, id: stop };
  }, (s, dx, dy, k) => {
    if (stop !== s.id) return;
    if (k.type === 'pointercancel') return letGo();
    change(s.from, e.down ? dy : dx);
  }, () => { stop = null; e.classList.remove('on'); remember(); });
  e.onkeydown = (k) => {
    const ways: Record<string, number> = e.down ? { ArrowUp: -NUDGE, ArrowDown: NUDGE } : { ArrowLeft: -NUDGE, ArrowRight: NUDGE }, by = ways[k.key];
    if (!by) return;
    k.preventDefault();
    k.stopPropagation();
    change(e.start(), by);
    remember();
  };
  return e;
}

// ---------- what a hand holds ----------
let stop: (() => void) | null = null; // puts back what the hand has moved until now
function watch(undo: () => void): void { stop = undo; }
/** Leave everything as it was before the hand came. */
function letGo(): void { const undo = stop; stop = null; undo?.(); }
addEventListener('keydown', (k) => { if (k.key === 'Escape' && stop) { k.preventDefault(); k.stopImmediatePropagation(); letGo(); } }, true);

/** A window in the hand, held by `by`: where it was, whether it has moved, and where it would go now. `back` puts one that
 *  floats back. The rest is for one that comes out of a dock: the point of it that is held, where it is, and what older browsers count from. */
type Held = {
  w: AnyWindow, by: HTMLElement & { dragged?: boolean }, back: (() => void) | null, x: number | null | undefined, y: number | null | undefined, moved: boolean,
  to: Target | null, grip: [number, number] | null, at: { x: number, y: number } | null, off?: [number, number], wide: number, dx: number, id?: (() => void) | null,
};
/** What would come of it, and what room that takes. `stays`: it is there already. */
type Target = ({ stays: true, key?: undefined } | To & { stays?: undefined }) & { box: Box };
/** Let a window be moved by `e`, its title: over the band, to an edge, onto another docked window or out of a dock. */
export function movable(e: HTMLElement, w: AnyWindow, begin: () => void = () => {}): void {
  let held: Held | null = null;
  const other = (k: Event) => { const b = hit(k)?.closest('button,input,select'); return b && b !== e; };
  drag(e, (k) => { begin(); return small.matches || w.whole || other(k) ? null : (held = lift(w, k, e)); }, move, () => drop(held!)); // which is what began it
  e.addEventListener('dblclick', (k) => {
    if (small.matches || w.whole || other(k)) return;
    if (host.isRolled(w)) return host.open(w);
    if (w.berth) float(w); else dock(w, { side: w.last ?? 'right' });
  });
}
function lift(w: AnyWindow, k: PointerEvent, by: HTMLElement): Held {
  const b = w.el.getBoundingClientRect(), back = w.berth ? null : host.hold(w);
  const held: Held = { w, by, back, x: w.x, y: w.y, moved: false, to: null, grip: null, at: null, wide: b.width, dx: k.clientX - b.left };
  watch(() => { finish(held); if (w.berth) draw(); else back?.(); });
  return Object.assign(held, { id: stop } satisfies Partial<typeof held>);
}
function begin(held: Held): void {
  const { w } = held;
  held.moved = true;
  lifted = held;
  document.documentElement.classList.add('lifting');
  w.el.classList.add('lifted');
  if (!w.berth) return;
  // The band stays as it is until the window is let go of, so out of a dock it only follows the hand.
  const W = host.wide(w);
  held.grip = [clamp(held.dx / held.wide * W, 20, W - 20), 16];
  Object.assign(w.el.style, { position: 'fixed', right: 'auto', bottom: 'auto', left: 0, top: 0, width: `${W}px`, height: `${host.tall(w)}px` });
  // Older browsers count from the place and not from the screen.
  const b = w.el.getBoundingClientRect();
  held.off = [b.x, b.y];
}
function finish({ w }: Held): void {
  lifted = null;
  frame.hidden = true;
  document.documentElement.classList.remove('lifting');
  w.el.classList.remove('lifted');
  for (const k of w.berth ? LOOSE : ['translate'] as const) w.el.style[k] = '';
}
function move(held: Held, dx: number, dy: number, k: PointerEvent): void {
  const { w } = held, far = Math.hypot(dx, dy) >= FAR;
  if (stop !== held.id) return;
  if (k.type === 'pointercancel') return letGo();
  if (!held.moved) { if (w.berth && !far) return; begin(held); }
  if (w.berth) { // begin() has set where it is held
    held.at = { x: k.clientX - held.grip![0], y: k.clientY - held.grip![1] };
    w.el.style.left = `${held.at.x - held.off![0]}px`; w.el.style.top = `${held.at.y - held.off![1]}px`;
  } else {
    w.x = held.x! + dx; w.y = held.y! + dy; // one that floats is somewhere
    const want: [number, number] = [w.x, w.y];
    host.place(w, true);
    // It can't stay beyond the band, but the hand takes it there on its way to a dock.
    w.el.style.translate = `${want[0] - w.x}px ${want[1] - w.y}px`;
  }
  held.to = far ? target(k.clientX, k.clientY, w) : null;
  frame.hidden = !held.to;
  if (held.to) lay(frame, held.to.box);
}
function drop(held: Held): void {
  if (stop !== held.id) return;
  stop = null;
  const { w, to, by, moved, at } = held;
  if (!moved) return w.acts?.done();
  by.dragged = by === w.tabButton;
  if (by.dragged) setTimeout(() => { by.dragged = false; }); // a click may follow or not
  finish(held);
  if (to && !to.stays) dock(w, to); else if (!w.berth) { host.place(w, true); w.acts?.done(); save(); } else if (to) draw(); else float(w, at);
}
/** Where a window would go if it were let go of here, and what it would take then. Null for the band. */
function target(clientX: number, clientY: number, w: AnyWindow): Target | null {
  const room = roomNow();
  cover(room);
  const x = clientX, y = clientY - room.y, slot = shown && slotsOf(shown).find(({ box: [a, b, c, d] }) => x >= a && x < a + c && y >= b && y < b + d);
  let to: To | null = null;
  if (slot) { // so something is shown
    const [a, b, c, d] = slot.box, part = slot.side === 'bottom' ? (x - a) / c : (y - b) / d, mine = slot.tabs.includes(w);
    if (mine && slot.tabs.length === 1) return { stays: true, box: slot.box };
    if (y < b + HEAD || part > .3 && part < .7) { if (mine) return { stays: true, box: slot.box }; to = { key: slot.key }; }
    else {
      const next = shown!.slots[slot.side][shown!.slots[slot.side].indexOf(slot) + 1];
      to = { side: slot.side, before: part < .5 ? slot.key : next?.key };
    }
  } else if (x < NEAR) to = { side: 'left' }; else if (x > room.W - NEAR) to = { side: 'right' }; else if (y > room.H - DOWN) to = { side: 'bottom' };
  if (!to) return null;
  // What is shown is what comes of it, also where there is only room for a tab.
  const model = bySide((side) => ({ size: docks[side].size, groups: docks[side].groups.map((g) => ({ ...g, tabs: [...g.tabs] })) }));
  remove(model, w);
  if (to.before && !SIDES.some((side) => model[side].groups.some((g) => g.key === to!.before))) to.before = undefined;
  insert(model, w, to);
  return { ...to, box: slotsOf(layOut(model, room)).find((s) => s.tabs.includes(w))!.box }; // it was just put there
}

// ---------- the button in the title ----------
/** Give a window its button, and let its title be what it is moved by. */
export function dockable(w: AnyWindow, begin?: () => void): void {
  const b = w.pin = el('button', 'pn'), head = w.el.querySelector('header')!; // with a button to close it or for the whole screen
  b.setAttribute('aria-haspopup', 'menu');
  b.title = 'Dock or float';
  b.setAttribute('aria-label', `Dock or float ${titleOf(w)}`);
  b.onclick = () => choose(w);
  head.querySelector('.ex,.cl')!.before(b);
  showPin(w, 'float');
  movable(head, w, begin);
}
function showPin({ pin }: AnyWindow, side: Side | 'float'): void { if (pin && pin.dataset.at !== side) { pin.dataset.at = side; pin.innerHTML = WHERE[side][1]; } }
export function undocked(w: AnyWindow): void { w.berthed = false; w.el.classList.remove('docked', 'behind'); showPin(w, 'float'); }

let asks: AnyWindow | null = null;
function choose(w: AnyWindow): void {
  const { pin } = w;
  if (asks === w || !pin) return shut(true);
  asks = w;
  const now = w.berth?.tabs && shown && slotsOf(shown).find((s) => s.tabs.includes(w))?.side || 'float';
  menu.setAttribute('aria-label', `Where ${titleOf(w)} goes`);
  menu.replaceChildren(...keysOf(WHERE).map((side) => {
    const [words, picture] = WHERE[side], b = el('button', '', picture);
    b.append(words);
    b.setAttribute('role', 'menuitemradio');
    b.setAttribute('aria-checked', side === now);
    b.tabIndex = -1;
    b.onclick = () => { if (side !== now) { if (side === 'float') float(w); else dock(w, { side }); } shut(true); };
    return b;
  }));
  menu.hidden = false;
  pin.setAttribute('aria-expanded', true);
  const at = pin.getBoundingClientRect(), H = menu.offsetHeight;
  menu.style.left = `${clamp(at.right - menu.offsetWidth, 8, innerWidth - menu.offsetWidth - 8)}px`;
  menu.style.top = `${at.bottom + 4 + H > innerHeight - 8 ? at.top - H - 4 : at.bottom + 4}px`;
  (menu.querySelector<HTMLElement>('[aria-checked=true]') ?? menu.querySelector('button')!).focus({ preventScroll: true, focusVisible: pin.matches(':focus-visible') });
}
function shut(back?: boolean): void {
  if (!asks) return;
  const { pin } = asks;
  asks = null;
  menu.hidden = true;
  pin?.setAttribute('aria-expanded', false);
  if (back) pin?.focus({ preventScroll: true });
}
menu.onkeydown = (k) => {
  const items = [...menu.querySelectorAll('button')], n = items.findIndex((b) => b === document.activeElement), ways: Record<string, number> = { ArrowRight: n + 1, ArrowDown: n + 1, ArrowLeft: n - 1, ArrowUp: n - 1, Home: 0, End: items.length - 1 }, to = ways[k.key];
  if (to != null) items.at(to % items.length)!.focus(); else if (k.key === 'Escape') shut(true); else if (k.key === 'Tab') return shut(true); else return;
  k.preventDefault();
  k.stopPropagation();
};
addEventListener('pointerdown', (k) => { const on = hit(k); if (asks && !on?.closest('.where') && !asks.pin?.contains(on)) shut(); }, true);
addEventListener('resize', () => { shut(); draw(); });
new ResizeObserver(() => { if (shown) draw(); }).observe($('capt'));
