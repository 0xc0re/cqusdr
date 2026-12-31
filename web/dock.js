// Docks: places at the left, the right and the bottom of the page for windows that shall not lie over the band, which
// gets narrower or lower beside them. A place holds one window, or several as tabs. What somebody chose is kept in
// `docks`; what is shown is worked out from that and the room there is, so with more room everything comes back.
import { save, store } from './state.js';
import { redraw, setTop, stretching } from './view.js';
import { $, clamp, coarse, drag, el, mhz, small, text } from './util.js';

const WIDE = 360, HIGH = 240;               // pixels: what the band keeps at least
const SLIM = coarse.matches ? 300 : 240;     // the least width of a place, more where its buttons are for fingers
const LEAST = { left: SLIM, right: SLIM, bottom: 150 }, FIRST = { left: 360, right: 400, bottom: 270 }, LOW = 140; // of a dock, and of a place at a side
const BORDER = 4, HEAD = 34, NEAR = 44, DOWN = 28, FAR = 8; // a border, a title, how close to an edge a hand has to come, less at the bottom, where windows may lie over the buttons, and from where on it moves a window
const NUDGE = 16;                           // for a press of an arrow key
const SIDES = ['left', 'right', 'bottom'];
const icon = (d) => `<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><rect x="3" y="4" width="14" height="12" rx="1.5"/>${d}</svg>`;
const WHERE = {
  left: ['Left', icon('<path fill="currentColor" d="M3 4h5v12H3z"/>')], bottom: ['Bottom', icon('<path fill="currentColor" d="M3 11h14v5H3z"/>')],
  right: ['Right', icon('<path fill="currentColor" d="M12 4h5v12h-5z"/>')], float: ['Floating', icon('<rect fill="currentColor" x="6" y="7" width="8" height="6" rx="1"/>')],
};

const box = $('berths'), frame = el('div', 'landing'), menu = el('div', 'where');
frame.hidden = menu.hidden = true;
box.append(frame);
menu.setAttribute('role', 'menu');
document.body.append(menu);
/** For each side its size and its places from the top or the left: { key, pos, share, tabs }. `pos` puts them in order,
 *  also those that come back with another band, and `share` is their part of the room. */
let docks = Object.fromEntries(SIDES.map((side) => [side, { size: sizeOf(side), groups: [] }]));
let shown = null, turns = 0, lifted = null, host = null;
const elements = new Map(), borders = new Map();

/** `it` has what windows.js can do with a window that floats. */
export function connectDocks(it) { host = it; }
export const isDocked = (w) => !!w.berth;

// ---------- what is kept ----------
// A window that is or was docked has a record in `dock`: { side, key, pos, share, tab, on }. That of a receiver is kept
// with the receivers of its band, those of the others by their names in store.docks, with whether they are `open`.
function sizeOf(side) { const px = store.docks?.sizes?.[side]; return Number.isFinite(px) ? clamp(px, LEAST[side], 4000) : FIRST[side]; }
/** Somebody may have changed what is stored, or an older page has written it. */
function read(d) {
  const number = (v, a, b, or) => Number.isFinite(v) ? clamp(v, a, b) : or;
  if (!d || typeof d !== 'object' || !SIDES.includes(d.side) || typeof d.key !== 'string' || !/^\w{1,12}$/.test(d.key)) return null;
  return { side: d.side, key: d.key, pos: number(d.pos, -1e6, 1e6, 0), share: number(d.share, .05, 20, 1), tab: number(d.tab, -1e6, 1e6, 0), on: d.on === true, ...d.open === true && { open: true } };
}
export function knownDock(id) { const all = store.docks?.windows; return all && Object.hasOwn(all, id) ? read(all[id]) : null; }
function remember() {
  if (small.matches) return; // a phone has none, and must not forget those of the computer
  for (const side of SIDES) for (const g of docks[side].groups) for (const w of g.tabs) w.dock = { side, key: g.key, pos: g.pos, share: g.share, tab: w.tab, on: w === top(g.tabs), ...w.side && { open: true } };
  store.docks = { sizes: Object.fromEntries(SIDES.map((side) => [side, Math.round(docks[side].size)])), windows: Object.fromEntries(host.sides.filter((s) => s.el.id && s.dock).map((s) => [s.el.id, s.dock])) };
  save();
}

const top = (tabs) => tabs.reduce((a, b) => b.turn > a.turn ? b : a);
const all = () => SIDES.flatMap((side) => docks[side].groups.flatMap((g) => g.tabs));

// ---------- in and out ----------
function insert(model, w, to) {
  const groups = to.side && model[to.side].groups;
  let g = to.key ? SIDES.flatMap((side) => model[side].groups).find((q) => q.key === to.key) : null;
  if (!g) {
    const i = groups.findIndex((q) => q.key === to.before), n = i < 0 ? groups.length : i, before = groups[n - 1]?.pos, after = groups[n]?.pos;
    g = { key: Math.random().toString(36).slice(2, 10) || 'a', pos: before == null ? (after ?? 1) - 1 : after == null ? before + 1 : (before + after) / 2, share: groups.reduce((sum, q) => sum + q.share, 0) / groups.length || 1, tabs: [] };
    groups.splice(n, 0, g);
  }
  g.tabs.push(w);
  return g;
}
function remove(model, w) {
  for (const side of SIDES) {
    for (const g of model[side].groups) g.tabs = g.tabs.filter((t) => t !== w);
    model[side].groups = model[side].groups.filter((g) => g.tabs.length);
  }
}
/** Dock a window: `to` is { key } of the place it joins, or { side, before } for one of its own. */
function dock(w, to) {
  remove(docks, w);
  w.icon = false;
  w.berth = insert(docks, w, to);
  w.tab = Math.max(-1, ...w.berth.tabs.filter((t) => t !== w).map((t) => t.tab)) + 1;
  w.turn = ++turns;
  settle(w);
}
/** Let it float, where the hand is or where it was before. */
function float(w, hand) {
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
export function dockRight(w) { if (!small.matches && !w.berth) dock(w, { side: 'right' }); }
export function undock(w) { if (w.berth) float(w); }
function settle(w) {
  draw();
  remember();
  host.arranged();
  w.acts?.done();
}
function leave(w) { remove(docks, w); w.berth = null; }
/** Put a window where its record says: beside those it was with, if they are there, or in a place of its own. */
function enter(w) {
  const d = w.dock = read(w.dock);
  if (!d || small.matches || w.berth) return false;
  const { groups } = docks[d.side];
  let g = groups.find((q) => q.key === d.key);
  if (!g) {
    g = { key: d.key, pos: d.pos, share: d.share, tabs: [] };
    const i = groups.findIndex((q) => q.pos > g.pos);
    groups.splice(i < 0 ? groups.length : i, 0, g);
  }
  w.berth = g;
  w.tab = d.tab;
  g.tabs.push(w);
  g.tabs.sort((a, b) => a.tab - b.tab);
  w.turn = d.on ? ++turns : 0;
  return true;
}
/** The open receivers have changed: those that are gone leave their place, which is nobody's then. */
export function dockReceivers(list) {
  const gone = all().filter((w) => !w.side && !list.includes(w)), came = list.filter((w) => w.dock && enter(w));
  gone.forEach(leave);
  if (gone.length || came.length) { draw(); remember(); }
}
/** A side window opens. True if it has a place in a dock. */
export function openDocked(s) {
  if (!enter(s)) return false;
  s.turn = ++turns;
  draw();
  remember();
  return true;
}
export function closeDocked(s) {
  if (s.dock && !small.matches) s.dock = { ...s.dock, open: false };
  if (!s.berth) return;
  leave(s);
  undocked(s);
  draw();
  remember();
}
/** Open the side windows that were docked and open when the page was left, or before it became a phone. */
export function reopenDocked() {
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
    if (document.activeElement !== had) if (had && had !== document.body) had.focus({ preventScroll: true }); else document.activeElement?.blur();
  }
  dockReceivers(host.receivers());
  draw();
  remember();
}
/** A phone has its tray instead. What is kept stays as it is. */
function suspend() {
  for (const w of all()) { leave(w); if (!w.side || w.on) host.home(w); }
  draw();
}
small.addEventListener('change', () => { if (small.matches) { letGo(); suspend(); } });

/** Whether it can be seen, or lies behind another tab. */
export const isInFront = (w) => !w.el.classList.contains('behind');
/** Bring its tab to the front. */
export function toFront(w) {
  if (!w.berth || isInFront(w)) return;
  w.turn = ++turns;
  draw();
  remember();
}

// ---------- how the room is shared ----------
function roomNow() {
  const capt = $('capt'), y = $('desk').offsetTop;
  return { y, W: document.documentElement.clientWidth, H: innerHeight - y - $('time').offsetHeight, strip: capt.hidden || capt.matches('.line') ? 0 : capt.offsetHeight };
}
/** Divide `room` pixels by `shares`, but none gets less than `least`. */
function divide(room, shares, least) {
  const out = [], open = new Set(shares.keys());
  room -= BORDER * (shares.length - 1);
  for (;;) {
    const sum = [...open].reduce((n, i) => n + shares[i], 0), small = [...open].find((i) => room * shares[i] / sum < least - .5);
    if (small == null || open.size === 1) { for (const i of open) out[i] = room * shares[i] / sum; break; }
    out[small] = least; open.delete(small); room -= least;
  }
  let at = 0;
  return out.map((px) => { const from = Math.round(at); at += px; const to = Math.round(at); at += BORDER; return [from, to - from]; });
}
/** The band keeps its least size: first the docks get smaller, then their windows become tabs of another. */
function layOut(model, { W, H, strip }) {
  const slots = Object.fromEntries(SIDES.map((side) => [side, model[side].groups.map((g) => ({ groups: [g] }))])), size = {};
  const join = (from, to) => { const groups = slots[from].splice(0).flatMap((s) => s.groups); if (slots[to].length) slots[to].at(-1).groups.push(...groups); else slots[to].push({ groups }); };
  const few = (list, most) => { while (list.length > Math.max(1, most)) { const { groups } = list.pop(); list.at(-1).groups.push(...groups); } };
  if (slots.bottom.length && H - strip - HIGH < LEAST.bottom) join('bottom', slots.left.length && !slots.right.length ? 'left' : 'right');
  if (slots.left.length && slots.right.length && W - WIDE < LEAST.left + LEAST.right) join('left', 'right');
  for (const side of SIDES) size[side] = slots[side].length ? Math.max(LEAST[side], model[side].size) : 0;
  const over = size.left + size.right - (W - WIDE), spare = ['left', 'right'].map((side) => Math.max(0, size[side] - LEAST[side])), both = spare[0] + spare[1];
  if (over > 0 && both) { const part = Math.min(1, over / both); size.left -= spare[0] * part; size.right -= spare[1] * part; }
  if (size.bottom) size.bottom = Math.min(size.bottom, H - strip - HIGH);
  for (const side of SIDES) size[side] = Math.round(size[side]);
  const middle = W - size.left - size.right;
  for (const side of ['left', 'right']) few(slots[side], Math.floor((H + BORDER) / (LOW + BORDER)));
  few(slots.bottom, Math.floor((middle + BORDER) / (SLIM + BORDER)));
  for (const side of SIDES) {
    if (!slots[side].length) continue;
    const across = side === 'bottom', parts = divide(across ? middle : H, slots[side].map((s) => s.groups[0].share), across ? SLIM : LOW);
    slots[side].forEach((s, i) => {
      const [from, long] = parts[i];
      s.side = side;
      s.key = s.groups[0].key;
      s.tabs = s.groups.flatMap((g) => g.tabs);
      s.box = across ? [size.left + from, H - size.bottom + BORDER, long, size.bottom - BORDER] : [side === 'left' ? 0 : W - size.right + BORDER, from, size[side] - BORDER, long];
    });
  }
  return { W, H, size, slots };
}
const slotsOf = (plan) => SIDES.flatMap((side) => plan.slots[side]);

// ---------- on the page ----------
const lay = (e, [x, y, w, h]) => Object.assign(e.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
const LOOSE = ['position', 'left', 'top', 'right', 'bottom', 'width', 'height', 'translate'];
/** Gives what brings back the keyboard and what was scrolled in a part of the page, after it was moved or had another size. */
function noted(e) {
  const on = e.contains(document.activeElement) ? document.activeElement : null, far = [...e.querySelectorAll('*')].filter((x) => x.scrollTop).map((x) => [x, x.scrollTop]);
  return () => {
    for (const [x, y] of far) x.scrollTop = y;
    on?.focus({ preventScroll: true });
  };
}
/** Move a part of the page without taking either from it. */
function carry(e, act) { const back = noted(e); act(); back(); }
/** Let `parent` have exactly these children in this order, and leave alone what is right already. */
function arrange(parent, children) {
  for (const e of [...parent.children]) if (!children.includes(e)) e.remove();
  children.forEach((e, i) => { if (parent.children[i] !== e) carry(e, () => parent.insertBefore(e, parent.children[i] ?? null)); });
}
function cover({ y, H }) { box.style.top = `${y}px`; box.style.height = `${H}px`; }
function draw() {
  const room = roomNow(), plan = layOut(docks, room), list = slotsOf(plan), { size } = plan, was = shown?.size ?? {};
  if (!list.length && !shown) return;
  shown = list.length ? plan : null;
  cover(room);
  const lines = list.length ? linesOf(plan) : [], used = list.map(({ key }) => { if (!elements.has(key)) elements.set(key, makeSlot()); return elements.get(key); });
  const came = list.flatMap((s) => s.tabs).filter((w) => !w.berthed).map((w) => {
    const back = noted(w.el); // before it is dressed, as that stretches it over the band until it has its place
    w.berthed = true;
    host.dress(w);
    return back;
  });
  // A place is on the page before it is filled, as nothing in it could be scrolled or have the keyboard before.
  for (const e of used) if (!e.isConnected) box.append(e);
  // What moves into a place goes first, or it would lose the keyboard with the place it leaves.
  list.forEach((s, i) => fillSlot(used[i], s));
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
function makeSlot() {
  const e = el('div', 'pier'), strip = el('div', 'berthtabs');
  strip.setAttribute('role', 'tablist');
  strip.onkeydown = (k) => {
    const by = { ArrowRight: 1, ArrowLeft: -1 }[k.key], tabs = [...strip.children], n = tabs.indexOf(k.target);
    if (!by || n < 0) return;
    k.preventDefault();
    k.stopPropagation();
    const next = tabs.at((n + by) % tabs.length);
    next.click();
    next.focus();
  };
  return Object.assign(e, { strip });
}
function fillSlot(e, { tabs, box: place, side }) {
  const front = top(tabs), several = tabs.length > 1;
  lay(e, place);
  e.dataset.side = side;
  e.classList.toggle('several', several);
  e.classList.toggle('aside', !!front.side);
  if (several) arrange(e.strip, tabs.map((w) => { const b = w.tabButton ??= makeTab(w); b.setAttribute('aria-selected', w === front); b.tabIndex = w === front ? 0 : -1; name(w); return b; }));
  arrange(e, [...several ? [e.strip] : [], ...tabs.filter((w) => !w.whole).map((w) => w.el)]);
  for (const w of tabs) { w.el.classList.toggle('behind', w !== front); showPin(w, side); }
}
const titleOf = (w) => w.side ? w.title : `Receiver ${w.id}`;
function makeTab(w) {
  const b = el('button', 'berthtab');
  b.setAttribute('role', 'tab');
  b.onclick = () => { if (b.dragged) { b.dragged = false; return; } toFront(w); w.acts?.pick(); };
  if (!w.side) b.style.setProperty('--c', w.color);
  movable(b, w);
  return b;
}
function name(w) {
  const words = w.side ? w.title : `${mhz(w.f)} ${w.mode}`, b = w.tabButton;
  if (!b || b.words === words) return;
  b.words = words;
  b.replaceChildren(...w.side ? [words] : [text('i', w.id), words]);
  b.title = words;
}
/** A window that doesn't fit into its place scrolls inside. */
function tighten() {
  const seen = all().filter((w) => isInFront(w) && !w.whole && w !== lifted?.w), inner = seen.map((w) => w.el.querySelector('.in'));
  for (const w of seen) w.el.classList.remove('tight');
  const over = inner.map((e) => e.scrollHeight > e.clientHeight + 1);
  seen.forEach((w, i) => w.el.classList.toggle('tight', over[i]));
}
/** Something in a docked window has changed, or it comes back from the whole screen. */
export function refreshDocked(w) { if (w.berth && !w.el.closest('.pier')) draw(); name(w); tighten(); }

// ---------- the borders ----------
function linesOf({ W, H, size, slots }) {
  const out = [];
  const line = (key, place, down, label, now, start, move) => {
    if (!borders.has(key)) borders.set(key, makeBorder());
    const e = borders.get(key);
    lay(e, place);
    Object.assign(e, { start, move, down });
    e.classList.toggle('down', down);
    e.setAttribute('aria-orientation', down ? 'horizontal' : 'vertical');
    e.setAttribute('aria-label', label);
    e.setAttribute('aria-valuenow', now);
    out.push(e);
  };
  for (const side of SIDES) {
    if (!slots[side].length) continue;
    const down = side === 'bottom', from = { left: size.left - BORDER, right: W - size.right, bottom: H - size.bottom }[side], sign = side === 'left' ? 1 : -1;
    line(side, down ? [size.left, from, W - size.left - size.right, BORDER] : [from, 0, BORDER, H], down, `${down ? 'Height' : 'Width'} of the windows at the ${side}`, size[side], () => shown.size[side], (px, by) => {
      const { strip } = roomNow(), most = down ? H - strip - HIGH : W - WIDE - shown.size[side === 'left' ? 'right' : 'left'];
      docks[side].size = clamp(px + sign * by, LEAST[side], Math.max(LEAST[side], most));
      stretching();
    });
    slots[side].slice(1).forEach((b, i) => {
      const a = slots[side][i], at = down ? 0 : 1, long = down ? 2 : 3, least = down ? SLIM : LOW;
      line(`${side} ${i}`, down ? [b.box[0] - BORDER, b.box[1], BORDER, b.box[3]] : [b.box[0], b.box[1] - BORDER, b.box[2], BORDER], !down, 'Border between two windows', a.box[long], () => {
        // From here on the shares are what is seen, also where one had less than its least.
        for (const s of shown.slots[side]) s.groups[0].share = s.box[long] / 200;
        return shown.slots[side][i].box[long];
      }, (px, by) => {
        const [p, q] = shown.slots[side].slice(i, i + 2), both = p.box[long] + q.box[long], now = clamp(px + by, least, Math.max(least, both - least));
        p.groups[0].share = now / 200;
        q.groups[0].share = (both - now) / 200;
      });
    });
  }
  return out;
}
function makeBorder() {
  const e = el('div', 'border');
  e.setAttribute('role', 'separator');
  e.tabIndex = 0;
  const change = (from, by) => { e.move(from, by); draw(); };
  drag(e, () => {
    const kept = SIDES.map((side) => [docks[side].size, docks[side].groups.map((g) => [g, g.share])]), from = e.start();
    e.classList.add('on');
    watch(() => { SIDES.forEach((side, i) => { docks[side].size = kept[i][0]; for (const [g, share] of kept[i][1]) g.share = share; }); draw(); e.classList.remove('on'); });
    return { from, id: stop };
  }, (s, dx, dy, k) => {
    if (stop !== s.id) return;
    if (k.type === 'pointercancel') return letGo();
    change(s.from, e.down ? dy : dx);
  }, () => { stop = null; e.classList.remove('on'); remember(); });
  e.onkeydown = (k) => {
    const by = (e.down ? { ArrowUp: -NUDGE, ArrowDown: NUDGE } : { ArrowLeft: -NUDGE, ArrowRight: NUDGE })[k.key];
    if (!by) return;
    k.preventDefault();
    k.stopPropagation();
    change(e.start(), by);
    remember();
  };
  return e;
}

// ---------- what a hand holds ----------
let stop = null; // puts back what the hand has moved until now
function watch(undo) { stop = undo; }
/** Leave everything as it was before the hand came. */
function letGo() { const undo = stop; stop = null; undo?.(); }
addEventListener('keydown', (k) => { if (k.key === 'Escape' && stop) { k.preventDefault(); k.stopImmediatePropagation(); letGo(); } }, true);

/** Let a window be moved by `e`, its title: over the band, to an edge, onto another docked window or out of a dock. */
export function movable(e, w, begin = () => {}) {
  let held = null;
  const other = (k) => { const b = k.target.closest('button,input,select'); return b && b !== e; };
  drag(e, (k) => { begin(); return small.matches || w.whole || other(k) ? null : (held = lift(w, k, e)); }, move, () => drop(held));
  e.addEventListener('dblclick', (k) => {
    if (small.matches || w.whole || other(k)) return;
    if (host.isRolled(w)) return host.open(w);
    if (w.berth) float(w); else dock(w, { side: w.last ?? 'right' });
  });
}
function lift(w, k, by) {
  const b = w.el.getBoundingClientRect(), back = w.berth ? null : host.hold(w);
  const held = { w, by, back, x: w.x, y: w.y, moved: false, to: null, grip: null, at: null, wide: b.width, dx: k.clientX - b.left };
  watch(() => { finish(held); if (w.berth) draw(); else back(); });
  return Object.assign(held, { id: stop });
}
function begin(held) {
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
function finish({ w }) {
  lifted = null;
  frame.hidden = true;
  document.documentElement.classList.remove('lifting');
  w.el.classList.remove('lifted');
  for (const k of w.berth ? LOOSE : ['translate']) w.el.style[k] = '';
}
function move(held, dx, dy, k) {
  const { w } = held, far = Math.hypot(dx, dy) >= FAR;
  if (stop !== held.id) return;
  if (k.type === 'pointercancel') return letGo();
  if (!held.moved) { if (w.berth && !far) return; begin(held); }
  if (w.berth) {
    held.at = { x: k.clientX - held.grip[0], y: k.clientY - held.grip[1] };
    w.el.style.left = `${held.at.x - held.off[0]}px`; w.el.style.top = `${held.at.y - held.off[1]}px`;
  } else {
    w.x = held.x + dx; w.y = held.y + dy;
    const want = [w.x, w.y];
    host.place(w, true);
    // It can't stay beyond the band, but the hand takes it there on its way to a dock.
    w.el.style.translate = `${want[0] - w.x}px ${want[1] - w.y}px`;
  }
  held.to = far ? target(k.clientX, k.clientY, w) : null;
  frame.hidden = !held.to;
  if (held.to) lay(frame, held.to.box);
}
function drop(held) {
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
function target(clientX, clientY, w) {
  const room = roomNow();
  cover(room);
  const x = clientX, y = clientY - room.y, slot = shown && slotsOf(shown).find(({ box: [a, b, c, d] }) => x >= a && x < a + c && y >= b && y < b + d);
  let to = null;
  if (slot) {
    const [a, b, c, d] = slot.box, part = slot.side === 'bottom' ? (x - a) / c : (y - b) / d, mine = slot.tabs.includes(w);
    if (mine && slot.tabs.length === 1) return { stays: true, box: slot.box };
    if (y < b + HEAD || part > .3 && part < .7) { if (mine) return { stays: true, box: slot.box }; to = { key: slot.key }; }
    else {
      const next = shown.slots[slot.side][shown.slots[slot.side].indexOf(slot) + 1];
      to = { side: slot.side, before: part < .5 ? slot.key : next?.key };
    }
  } else if (x < NEAR) to = { side: 'left' }; else if (x > room.W - NEAR) to = { side: 'right' }; else if (y > room.H - DOWN) to = { side: 'bottom' };
  if (!to) return null;
  // What is shown is what comes of it, also where there is only room for a tab.
  const model = Object.fromEntries(SIDES.map((side) => [side, { size: docks[side].size, groups: docks[side].groups.map((g) => ({ ...g, tabs: [...g.tabs] })) }]));
  remove(model, w);
  if (to.before && !SIDES.some((side) => model[side].groups.some((g) => g.key === to.before))) to.before = undefined;
  insert(model, w, to);
  return { ...to, box: slotsOf(layOut(model, room)).find((s) => s.tabs.includes(w)).box };
}

// ---------- the button in the title ----------
/** Give a window its button, and let its title be what it is moved by. */
export function dockable(w, begin) {
  const b = w.pin = el('button', 'pn'), head = w.el.querySelector('header');
  b.setAttribute('aria-haspopup', 'menu');
  b.title = 'Dock or float';
  b.setAttribute('aria-label', `Dock or float ${titleOf(w)}`);
  b.onclick = () => choose(w);
  head.querySelector('.ex,.cl').before(b);
  showPin(w, 'float');
  movable(head, w, begin);
}
function showPin(w, side) { if (w.pin.dataset.at !== side) { w.pin.dataset.at = side; w.pin.innerHTML = WHERE[side][1]; } }
export function undocked(w) { w.berthed = false; w.el.classList.remove('docked', 'behind'); showPin(w, 'float'); }

let asks = null;
function choose(w) {
  if (asks === w) return shut(true);
  asks = w;
  const now = w.berth?.tabs && slotsOf(shown).find((s) => s.tabs.includes(w))?.side || 'float';
  menu.setAttribute('aria-label', `Where ${titleOf(w)} goes`);
  menu.replaceChildren(...Object.entries(WHERE).map(([side, [words, picture]]) => {
    const b = el('button', '', picture);
    b.append(words);
    b.setAttribute('role', 'menuitemradio');
    b.setAttribute('aria-checked', side === now);
    b.tabIndex = -1;
    b.onclick = () => { if (side !== now) { if (side === 'float') float(w); else dock(w, { side }); } shut(true); };
    return b;
  }));
  menu.hidden = false;
  w.pin.setAttribute('aria-expanded', true);
  const at = w.pin.getBoundingClientRect(), H = menu.offsetHeight;
  menu.style.left = `${clamp(at.right - menu.offsetWidth, 8, innerWidth - menu.offsetWidth - 8)}px`;
  menu.style.top = `${at.bottom + 4 + H > innerHeight - 8 ? at.top - H - 4 : at.bottom + 4}px`;
  (menu.querySelector('[aria-checked=true]') ?? menu.firstChild).focus({ preventScroll: true, focusVisible: w.pin.matches(':focus-visible') });
}
function shut(back) {
  if (!asks) return;
  const { pin } = asks;
  asks = null;
  menu.hidden = true;
  pin.setAttribute('aria-expanded', false);
  if (back) pin.focus({ preventScroll: true });
}
menu.onkeydown = (k) => {
  const items = [...menu.children], n = items.indexOf(document.activeElement), to = { ArrowRight: n + 1, ArrowDown: n + 1, ArrowLeft: n - 1, ArrowUp: n - 1, Home: 0, End: items.length - 1 }[k.key];
  if (to != null) items.at(to % items.length).focus(); else if (k.key === 'Escape') shut(true); else if (k.key === 'Tab') return shut(true); else return;
  k.preventDefault();
  k.stopPropagation();
};
addEventListener('pointerdown', (k) => { if (asks && !k.target.closest('.where') && !asks.pin.contains(k.target)) shut(); }, true);
addEventListener('resize', () => { shut(); draw(); });
new ResizeObserver(() => { if (shown) draw(); }).observe($('capt'));
