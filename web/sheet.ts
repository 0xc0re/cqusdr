// The tray at the bottom of a phone: one receiver, or one side window, under the thumb. The waterfall
// stays where it is and the tray slides over its lower end. Held sideways it is a column at the right.
import { endHold } from './hold.js';
import { $, calm, clamp, el, hit, lying, sideways, small } from './util.js';
import type { AnyWindow, ReceiverWindow, SideWindow } from './windows.js';

const LOW = 66;          // pixels: a receiver's frequency, mode and level. The same in style.css
const FLICK = .35;       // pixels a millisecond, from which the way a finger goes counts and not where it is
const KEYBOARD = 120;    // pixels. What covers less than this is a browser's own bar
const bench = $('bench'), root = document.documentElement, dots = el('div');
dots.id = 'dots';
dots.setAttribute('aria-hidden', true);
let receivers: ReceiverWindow[] = [], shown: ReceiverWindow | null = null, side: SideWindow | null = null; // what lies in it: a side window goes before the receiver
/** A finger on a title: where it came down, how high the tray was when it began to move it, or null before, and where it was lately. */
type Hand = { id: number, x: number, y: number, from: number | null, trail: { at: number, y: number }[] };
let hand: Hand | null = null, aim: { left: number } | null = null, due = 0, idle = 0, raised = 0, touched = false, byHand = false, drawn = '', pick: (r: ReceiverWindow) => void = () => {}, whole: (r: ReceiverWindow) => void = () => {};

/** `choose` makes a receiver the selected one, and `enlarge` shows it on the whole screen, with its controls. */
export function setupSheet(choose: (r: ReceiverWindow) => void, enlarge: (r: ReceiverWindow) => void): void { pick = choose; whole = enlarge; }
/** How far the tray has risen over the waterfall and the map, in pixels. */
export const lifted = (): number => raised;
const stands = () => small.matches && !lying.matches;
const base = () => receivers.length ? LOW : 0;

// ---------- what lies in it ----------
/** The open receivers, whenever that changes. */
export function setSheet(list: ReceiverWindow[]): void {
  receivers = list;
  if (!shown || !list.includes(shown)) shown = list[0] ?? null;
  soon();
}
/** Give a window its place in the tray. */
export function lay(w: AnyWindow): void {
  Object.assign(w.el.style, { left: '', top: '', width: '', height: '', display: '' });
  w.el.classList.remove('shade', 'tight');
  // At once, or nothing in it could take the keyboard yet.
  if (w.side) { side = w; bench.classList.remove('low'); }
  soon();
}
/** A side window was closed. */
export function letGo(s: SideWindow): void {
  if (side !== s) return;
  side = null;
  bench.classList.remove('aside'); // at once, as the keyboard may go back into it
  soon();
}
/** Show a receiver, and close what lies over it, unless it's done `quietly`. */
export function bring(r: ReceiverWindow, quietly?: boolean): void {
  shown = r;
  if (!small.matches || quietly && side) return;
  endHold(); // or what Help took the place of would come back over it
  if (side) side.close(); else slide(true);
  soon();
}

function soon(): void { due ||= requestAnimationFrame(() => { due = 0; settle(); }); }
/** Bring everything to where it belongs now. What moves already goes on from where it is. */
function settle(): void {
  if (hand?.from != null) return;
  root.classList.toggle('idle', small.matches && !receivers.length && !side);
  bench.classList.toggle('aside', small.matches && !!side);
  if (!small.matches) {
    side = null;
    dots.remove();
    drawn = '';
    bench.scrollLeft = 0;
    return move(null);
  }
  root.style.setProperty('--low', `${lying.matches ? 0 : base()}px`);
  if (!dots.isConnected) bench.prepend(dots);
  slide(false);
  drawDots();
  bench.classList.toggle('low', stands() && !side);
  move(stands() ? rest() : null);
}
const PULL = 90; // pixels a receiver follows the hand up, before it takes the whole screen
const highest = () => side ? bench.clientHeight : base() + PULL;
const rest = () => side ? highest() : base();

/** Let `px` of it be seen, above the actions. Null leaves it all to the style. */
function move(px: number | null): void {
  raised = px == null ? 0 : px - base();
  const over = px == null ? 0 : keyboard();
  bench.style.translate = px == null ? '' : `0 ${bench.clientHeight - px - over}px`;
  $('capt').style.translate = raised ? `0 ${-raised}px` : '';
  $('desk').style.setProperty('--lift', `${raised}px`);
  $('desk').classList.toggle('raised', raised > LOW);
}
const now = () => bench.clientHeight - parseFloat(getComputedStyle(bench).translate.split(' ')[1] ?? '0');
/** What the keyboard on the screen covers, beyond the actions and the time. */
function keyboard(): number {
  const v = window.visualViewport, covered = v && bench.contains(document.activeElement) ? innerHeight - v.height * v.scale - v.offsetTop : 0;
  return covered > KEYBOARD ? Math.max(0, covered - (innerHeight - bench.offsetTop - bench.offsetHeight)) : 0;
}
window.visualViewport?.addEventListener('resize', () => { if (stands()) soon(); });

// ---------- one receiver beside the other ----------
function slide(gently: boolean): void {
  if (side || !shown) return;
  const left = receivers.indexOf(shown) * bench.clientWidth;
  if (aim ? aim.left === left : Math.abs(bench.scrollLeft - left) < 2 || idle) return;
  aim = { left };
  bench.scrollTo({ left, behavior: gently && !calm.matches ? 'smooth' : 'instant' });
  arrive();
}
const nearest = () => receivers[clamp(Math.round(bench.scrollLeft / Math.max(1, bench.clientWidth)), 0, receivers.length - 1)];
function arrive(): void {
  clearTimeout(idle);
  idle = setTimeout(() => {
    if (touched) return; // a finger still holds it between two
    const r = nearest(), mine = byHand;
    idle = 0; aim = null; byHand = false;
    if (!small.matches || side || !r || r === shown) return;
    // The browser may have scrolled by itself, as when the phone was turned.
    if (mine) { shown = r; pick(r); soon(); } else slide(false);
  }, 140);
}
bench.addEventListener('scroll', () => { if (small.matches && !side) { arrive(); drawDots(); } });
bench.addEventListener('touchstart', () => { aim = null; touched = byHand = true; }, { passive: true });
bench.addEventListener('wheel', () => { byHand = true; }, { passive: true });
for (const kind of ['touchend', 'touchcancel']) bench.addEventListener(kind, () => { touched = false; if (idle) arrive(); }, { passive: true });

/** A dot in the color of each receiver. The one that is shown is a bar, which is also what the hand takes hold of. */
function drawDots(): void {
  const at = side ? null : aim ? shown : nearest(), key = side ? 'side' : receivers.map((r) => r.color + (r === at)).join();
  if (key === drawn) return;
  drawn = key;
  const list: (ReceiverWindow | null)[] = side ? [null] : receivers;
  while (dots.children.length > list.length) dots.lastChild!.remove(); // there are some
  while (dots.children.length < list.length) dots.append(el('i'));
  list.forEach((r, i) => {
    const dot = dots.children[i] as HTMLElement; // made just above, one for each
    dot.style.setProperty('--c', r?.color ?? 'var(--soft)');
    dot.classList.toggle('on', r === at);
  });
}

// ---------- the hand ----------
/** A receiver leaves the tray or comes back to it: what scrolls now is no hand's doing. */
export function steady(): void { byHand = false; aim = null; }
bench.addEventListener('pointerdown', (k) => {
  if (hand || k.button || !k.isPrimary || !stands()) return;
  if (hit(k)?.closest('header')) hand = { id: k.pointerId, x: k.clientX, y: k.clientY, from: null, trail: [] };
}, true);
addEventListener('pointermove', (k) => {
  if (!hand || k.pointerId !== hand.id) return;
  if (hand.from == null) {
    const way = sideways(k.clientX - hand.x, k.clientY - hand.y);
    if (way) hand = null; // the browser goes to the receiver beside it
    if (way !== false || !hand) return;
    hand.from = now();
    hand.y = k.clientY;
    bench.setPointerCapture(k.pointerId); // so that nothing under the finger is pressed
    root.classList.add('held');
    bench.classList.remove('low');
  }
  hand.trail = [...hand.trail.filter((t) => k.timeStamp - t.at < 80), { at: k.timeStamp, y: k.clientY }];
  move(clamp(hand.from + hand.y - k.clientY, base(), highest()));
}, true);
function lift(k: PointerEvent): void {
  if (!hand || k.pointerId !== hand.id) return;
  const { from, trail } = hand;
  hand = null;
  if (from == null) return;
  // What sets `from` adds the first place to the trail.
  const px = now(), first = trail[0]!, last = trail.at(-1)!, speed = k.type === 'pointerup' && k.timeStamp - last.at < 80 ? (first.y - last.y) / Math.max(1, last.at - first.at) : 0;
  const up = Math.abs(speed) > FLICK ? speed > 0 : px > (base() + highest()) / 2;
  root.classList.remove('held');
  if (side && !up) return side.close();
  settle();
  if (!side && up && shown) whole(shown);
}
for (const kind of ['pointerup', 'pointercancel'] as const) addEventListener(kind, lift, true);
bench.addEventListener('click', (k) => { const on = hit(k); if (stands() && !side && shown && on?.closest('header') && !on.closest('button,input,select')) whole(shown); });
