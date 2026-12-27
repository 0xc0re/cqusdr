// Windows floating over the waterfall: where they open, move and grow. A window is a
// receiver or a side window such as the logbook.
import { save } from './state.js';
import { TOP, at } from './view.js';
import { frame, roll, skin } from './themes.js';
import { lay, letGo, setSheet } from './sheet.js';
import { leaveWhole } from './whole.js';
import { $, clamp, coarse, drag, el, small, svg, text } from './util.js';

export const sides = [];
let receivers = [], z = 1;
const DOCK = coarse.matches ? 76 : 68; // kept clear at the bottom, for the buttons
const LINE = 44;                       // and for the line of captions above them, where there is one
const dock = () => DOCK + (document.querySelector('#capt.line:not([hidden])') ? LINE : 0);
const DAY = coarse.matches ? 50 : 34; // and in World above them, for the line about the day
const STEP = 28; // two windows are at least this far apart, one way or the other
const ROOMY = 300; // with less height than this, windows may cover the line about the day, and then the buttons
/** How much of a height `all` is kept clear at the bottom. */
const clearOf = (all) => ($('daybar')?.offsetParent ? [dock() + DAY, dock(), DOCK] : [dock(), DOCK]).find((px) => all - px >= ROOMY) ?? 0;

/** The list of open receivers, replaced whenever it changes. */
export function setReceivers(list) { receivers = list; setSheet(list); showEmpty(); if (inWorld()) lineUp(); else wires(); }
export function raise(w) {
  w.el.style.zIndex = ++z;
  if (tucked.delete(w) || out.has(w)) { w.unrolled = performance.now(); lineUp(); }
}
function showEmpty() { $('empty').hidden = receivers.length > 0 || sides.some((s) => s.on); }

// The layout stores the plain window size; a theme's frame is added around it.
const SMALL = { w: coarse.matches ? 336 : 278, h: coarse.matches ? 46 : 34 };
export function wide(w) { const t = skin(); if (!w.side && isRolled(w)) return SMALL.w; return t && !isRolled(w) ? Math.max(304, w.w + t.borders.left + t.borders.right) : w.w; }
export function tall(w, rolled = isRolled(w)) {
  const t = skin();
  if (rolled) return SMALL.h;
  if (!t) return w.h;
  return Math.max(t.minHeight, w.h - 30 + t.borders.top + t.borders.bottom);
}

/** The height a window gets here, and how far up and down it can go. */
function fit(tall) {
  // Windows open on the waterfall but may be put over everything above it, too.
  const b = $('bench'), above = b.offsetTop, all = b.clientHeight + above - 8;
  const clear = clearOf(all), H = Math.min(tall, all - clear), top = 4 - above;
  return { H, top, bottom: Math.max(top, b.clientHeight - H - (clear || 4)) };
}
/** `byHand` says that somebody moves it. */
export function place(w, byHand) {
  // The tray of a phone has places of its own, and those of a computer stay as they are.
  if (w.whole) return;
  if (small.matches) return lay(w);
  if (inWorld() && !w.side) {
    if (byHand && away.has(w)) away.get(w).moved = true;
    return lineUp();
  }
  put(w);
  wires();
}
function put(w, most = Infinity) {
  if (w.whole) return; // it has the whole screen
  if (w.x == null) Object.assign(w, spot(wide(w), tall(w), w, w.f));
  const opens = w.el.classList.contains('shade') && !isRolled(w);
  w.el.classList.toggle('shade', isRolled(w));
  const b = $('bench'), { H, top, bottom } = fit(Math.min(most, tall(w)));
  w.x = clamp(w.x, 0, Math.max(0, b.clientWidth - wide(w)));
  w.y = clamp(w.y, top, bottom);
  Object.assign(w.el.style, { left: w.x + 'px', top: w.y + 'px', width: wide(w) + 'px', height: H + 'px', display: w.icon || out.has(w) ? 'none' : '' });
  // With the window gone, its tag is the way back to it, also for the keyboard.
  const tag = w.probe?.querySelector('.hd'), gone = !!w.icon || out.has(w);
  if (tag) { tag.tabIndex = gone ? 0 : -1; if (gone) tag.setAttribute('aria-label', `Show receiver ${w.id} again`); else tag.removeAttribute('aria-label'); }
  w.el.classList.toggle('tight', H < tall(w));
  frame(w, wide(w), H);
  // What isn't shown forgets how far it was scrolled.
  if (opens && !w.side) { const text = w.q('.tx'); text.scrollTop = text.scrollHeight; }
}
export function grow(w, from, dx, dy) {
  const b = $('bench'), t = skin();
  const across = t ? t.borders.left + t.borders.right : 0, down = t ? t.borders.top + t.borders.bottom - 30 : 0;
  w.w = clamp(from.w + dx, 230, Math.max(230, b.clientWidth - w.x - across));
  w.h = Math.max(92 + (w.extra ?? 0), Math.min(from.h + dy, b.clientHeight - w.y - DOCK - down));
  place(w);
}

// ---------- in World ----------
const GAP = 8, LOW = 6; // pixels: between two of them, and from the waterfall's end to the first
const away = new WeakMap(); // receiver -> where it stands on the waterfall, and whether somebody moved it in World
const tucked = new Set();   // rolled up for now, as there isn't room for all
const out = new Set();      // not even room for that: only their tags are left
let beside = 0;
export const inWorld = () => !small.matches && document.documentElement.classList.contains('world');
/** Whether only its title is to be seen. */
export const isRolled = (w) => !!w.shade || tucked.has(w);
/** Where a window stands on the waterfall, which is what is kept. */
export function homeOf(w) { const a = away.get(w); return a ? { x: a.x, y: a.y } : {}; }
/** How much of the globe's left side lies under windows. */
export const besideWindows = () => inWorld() ? beside : 0;
/** Receivers stand in a column at the left edge, so that the globe has the rest. Where they don't all
 *  fit, those used least lately are rolled up. What is still too much goes up over the waterfall, but
 *  never over the frequencies, and then only tags are left of some. One that somebody moved stays. */
function lineUp() {
  for (const w of receivers) if (!away.has(w)) away.set(w, { x: w.x, y: w.y, moved: false });
  const all = receivers.filter((w) => !w.icon && !away.get(w).moved), b = $('bench');
  const bottom = b.clientHeight - dock() - ($('daybar')?.offsetParent ? DAY : 0), highest = Math.min(LOW, TOP + 4 - b.offsetTop), room = bottom - LOW;
  out.clear();
  for (const w of receivers) if (!all.includes(w)) { w.x ??= 12; w.y ??= LOW; put(w); }
  for (const w of tucked) if (!all.includes(w)) tucked.delete(w);
  const heights = () => all.reduce((sum, w) => out.has(w) ? sum : sum + tall(w) + GAP, -GAP);
  const lately = [...all].sort((a, b) => a.el.style.zIndex - b.el.style.zIndex);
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
    Object.assign(w, { x: 12, y });
    put(w, high);
    y += high + GAP;
    beside = Math.max(beside, w.x + wide(w));
  }
  wires();
}

/** Where a window opens: a receiver low on the waterfall, where the signals are oldest, and close to
 *  its own line; a side window at the edge farthest from the receivers. With no free place left it
 *  covers as little as it can, title bars last of all, and never lies exactly on another. */
export function spot(W, full, skip, f) {
  const b = $('bench'), room = b.clientWidth, { H, bottom } = fit(full), lowest = Math.min(bottom, Math.max(4, b.clientHeight - H - dock() - 2)), last = Math.max(12, room - W - 12);
  const others = [...receivers, ...sides.filter((s) => s.on)].filter((o) => o !== skip && o.x != null && !o.icon && !out.has(o))
    .map((o) => ({ x: o.x, y: o.y, w: wide(o), h: fit(tall(o)).H, side: o.side }));
  const near = others.filter((o) => !o.side), middle = near.reduce((sum, o) => sum + o.x + o.w / 2, 0) / near.length;
  const want = f != null ? at(f) / 100 * room + 16 : middle > room / 2 ? 12 : last;
  const bar = skin()?.borders.top ?? 32, shared = (a, A, o, O) => Math.max(0, Math.min(a + A, o + O) - Math.max(a, o));
  let best = null, cost = Infinity;
  const consider = (x, y) => {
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
  return best;
}

/** A thin leader joins each window to its line on the waterfall, unless the window already sits on it. */
export function wires() {
  if (small.matches) return;
  const b = $('bench'), W = b.clientWidth, parts = [], world = inWorld();
  const under = skin() ? 60 : 0; // a theme's title is narrower than its window, so the leader goes on beneath
  let n = 0;
  $('wires').setAttribute('width', W);
  $('wires').setAttribute('height', b.clientHeight);
  for (const r of receivers) {
    if (r.x == null || r.icon || out.has(r)) continue;
    const u = at(r.f), x = clamp(u, 0, 100) / 100 * W, y = r.y + 15, end = x < r.x ? r.x : r.x + wide(r) - under, outside = u < 0 || u > 100;
    if (x >= r.x && x <= r.x + wide(r) || world && outside) continue;
    const d = !world ? `M${x} ${y}H${end}` : around(x, y, end, away.get(r)?.moved ? null : Math.min(8, n++));
    parts.push(svg('path', { d, fill: 'none', stroke: '#08101c', 'stroke-width': 4, 'stroke-opacity': world ? .4 : 1 }), svg('path', { d, fill: 'none', stroke: r.color, 'stroke-width': 1.5, 'stroke-dasharray': outside ? '3 5' : 'none', 'stroke-opacity': world ? .6 : 1 }));
    if (!outside && !world) parts.push(svg('circle', { cx: x, cy: y, r: 4, fill: r.color, stroke: '#08101c', 'stroke-width': 1.5 }));
  }
  $('wires').replaceChildren(...parts);
}

/** In World the lines on the waterfall end where the globe begins. From there a leader keeps to its
 *  edges: along the top, and down beside the column. `n` is null for a window that isn't in it. */
function around(x, y, end, n) {
  const top = n == null ? y : 3 + n * 4, down = n == null ? end : beside + 8 + n * 4, bend = Math.min(6, Math.abs(down - x) / 2), way = Math.sign(down - x);
  if (y <= top + bend || n != null && x < down) return `M${x} ${y}H${end}`;
  const along = `M${x} 0V${Math.max(0, top - bend)}Q${x} ${top} ${x + way * bend} ${top}`;
  return n == null ? `${along}H${end}` : `${along}H${down + bend}Q${down} ${top} ${down} ${top + bend}V${y - bend}Q${down} ${y} ${down - bend} ${y}H${end}`;
}

/** Fonts differ between computers, so a theme's title piece is made to fit the words. */
function widthOf(title) {
  const c = document.createElement('canvas').getContext('2d');
  c.font = `600 14px ${getComputedStyle(document.body).fontFamily}`;
  return Math.ceil(c.measureText(title).width) + 42; // and the button to close it
}
/** Make a side window. `titleWidth` is the least width for the title piece of a theme. */
export function side(id, title, titleWidth, w, h, close) {
  const s = { side: true, titleWidth: Math.max(titleWidth, widthOf(title)), on: false, w, h, x: null, y: null, close: () => close() };
  s.el = el('section', 'pan side', '<header></header><div class="in"></div><div class="gr"></div>');
  s.el.id = id;
  s.el.setAttribute('aria-label', title);
  s.el.tabIndex = -1;
  s.el.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.stopPropagation(); s.close(); } });
  s.body = s.el.querySelector('.in');
  const shut = text('button', '×', 'cl'), head = s.el.querySelector('header');
  shut.setAttribute('aria-label', `Close ${title}`);
  shut.onclick = s.close;
  head.append(text('span', title), shut);
  head.ondblclick = () => { if (s.shade) roll(s); };
  s.el.addEventListener('pointerdown', () => raise(s), true);
  drag(head, (k) => k.target.closest('button') || small.matches ? null : { x: s.x, y: s.y }, (from, dx, dy) => { s.x = from.x + dx; s.y = from.y + dy; place(s); }, () => {});
  drag(s.el.querySelector('.gr'), () => ({ w: s.w, h: s.h }), (from, dx, dy) => grow(s, from, dx, dy), () => {});
  sides.push(s);
  return s;
}
function showButton(s) { s.button?.setAttribute('aria-pressed', s.on); }
/** Whether some of an open window lies under another. */
function isBehind(s) {
  if (small.matches) return false;
  const a = s.el.getBoundingClientRect();
  return [...receivers, ...sides.filter((o) => o.on)].some((o) => {
    if (o === s || o.icon || out.has(o) || +o.el.style.zIndex < +s.el.style.zIndex) return false;
    const b = o.el.getBoundingClientRect();
    return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
  });
}
/** The button `button` shows whether window `id` is open. Pressed, it brings the window to the
 *  front if it is open but behind, and otherwise opens or closes it with `toggle`. */
export function opens(button, id, toggle) {
  const s = sides.find((o) => o.el.id === id);
  s.button = $(button);
  s.button.dataset.opens = id;
  showButton(s);
  s.button.onclick = () => s.on && isBehind(s) ? openSide(s) : toggle();
}
export function openSide(s, f) {
  const keyboard = document.activeElement?.matches('button:focus-visible,summary:focus-visible');
  leaveWhole(); // or it would open behind it
  const from = document.activeElement;
  if (!s.el.contains(from)) s.opener = from;
  if (s.on) return raise(s);
  if (small.matches) {
    for (const o of sides.filter((q) => q.on)) o.close(); // the tray holds one thing at a time
    s.x = s.y = null;
  } else Object.assign(s, spot(wide(s), tall(s), s, f));
  s.on = true;
  showButton(s);
  $('bench').append(s.el);
  place(s);
  raise(s);
  showEmpty();
  // Opened with the keyboard, the keyboard goes on inside.
  if (keyboard) s.el.focus({ preventScroll: true });
}
export function shutSide(s) {
  const inside = s.el.contains(document.activeElement);
  s.on = false;
  showButton(s);
  s.el.remove();
  letGo(s);
  showEmpty();
  if (inside) (s.opener?.isConnected && s.opener !== document.body ? s.opener : $('scope')).focus({ preventScroll: true });
  s.opener = null;
}

/** Put every window back where it would have opened. `reset` gives receivers their first size. */
export function tidy(reset) {
  const all = [...[...receivers].sort((a, b) => a.f - b.f), ...sides.filter((s) => s.on)];
  for (const w of all) w.x = null;
  for (const w of all) {
    if (!w.side) reset(w);
    if (!w.side && inWorld()) { away.set(w, { x: null, y: null, moved: false }); continue; }
    Object.assign(w, spot(wide(w), tall(w), w, w.f));
    place(w);
  }
  placeAll();
  save();
}
/** The window came to a phone, or left it. */
export function refit() {
  const open = sides.filter((s) => s.on).sort((a, b) => b.el.style.zIndex - a.el.style.zIndex);
  if (small.matches) for (const s of open.slice(1)) s.close();
  setSheet(receivers);
  placeAll();
}
let homes = new Map(); // where side windows stood before World made less room for them
/** Do what moves the desk, as going to World does. Receivers go back to where they stood on the
 *  waterfall when World is left. Side windows stay where they are on the screen, and go back unless
 *  somebody moved them meanwhile. */
export function whileMoving(change) {
  const was = document.documentElement.classList.contains('world'), from = $('bench').offsetTop, back = homes, all = small.matches ? [] : sides.filter((s) => s.on && s.y != null);
  const old = new Map(all.map((w) => [w, { x: w.x, y: w.y }]));
  change();
  const is = document.documentElement.classList.contains('world'), by = from - $('bench').offsetTop;
  if (was && !is) comeHome();
  if (small.matches || !by) return placeAll();
  homes = new Map();
  for (const w of all) {
    const b = back.get(w), stays = b && b.left.x === w.x && b.left.y === w.y;
    if (stays) Object.assign(w, b.home); else w.y += by;
  }
  placeAll();
  for (const w of all) homes.set(w, { home: old.get(w), left: { x: w.x, y: w.y } });
}
function comeHome() {
  tucked.clear();
  out.clear();
  const strays = receivers.filter((w) => away.has(w));
  for (const w of strays) { Object.assign(w, homeOf(w)); away.delete(w); }
  if (small.matches) return;
  // One that was opened in World has no place here yet.
  for (const w of strays) if (w.x == null) Object.assign(w, spot(wide(w), tall(w), w, w.f));
}
export function placeAll() {
  const world = inWorld();
  for (const w of [...world ? [] : receivers, ...sides.filter((s) => s.on)]) place(w);
  if (world) lineUp();
}
