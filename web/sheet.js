// The tray at the bottom of a phone: one receiver, or one side window, under the thumb. The waterfall
// stays where it is and the tray slides over its lower end. Held sideways it is a column at the right.
import { $, calm, clamp, el, lying, sideways, small } from './util.js';

const LOW = 76;          // pixels: a receiver's frequency, mode and level. The same in style.css
const FLICK = .35;       // pixels a millisecond, from which the way a finger goes counts and not where it is
const KEYBOARD = 120;    // pixels. What covers less than this is a browser's own bar
const bench = $('bench'), root = document.documentElement, dots = el('div');
dots.id = 'dots';
dots.setAttribute('aria-hidden', true);
let receivers = [], shown = null, side = null; // what lies in it: a side window goes before the receiver
let open = false, hand = null, aim = null, due = 0, idle = 0, raised = 0, touched = false, byHand = false, drawn = '', pick = () => {};

/** `choose` makes a receiver the selected one. */
export function setupSheet(choose) { pick = choose; }
/** How far the tray has risen over the waterfall and the map, in pixels. */
export const lifted = () => raised;
const stands = () => small.matches && !lying.matches;
const base = () => receivers.length ? LOW : 0;

// ---------- what lies in it ----------
/** The open receivers, whenever that changes. */
export function setSheet(list) {
  receivers = list;
  if (!list.includes(shown)) shown = list[0] ?? null;
  soon();
}
/** Give a window its place in the tray. */
export function lay(w) {
  Object.assign(w.el.style, { left: '', top: '', width: '', height: '', display: '' });
  w.el.classList.remove('shade', 'tight');
  if (w.side) side = w;
  soon();
}
/** A side window was closed. */
export function letGo(s) {
  if (side !== s) return;
  side = null;
  bench.classList.remove('aside'); // at once, as the keyboard may go back into it
  soon();
}
/** Show a receiver, and close what lies over it, unless it's done `quietly`. */
export function bring(r, quietly) {
  shown = r;
  if (!small.matches || quietly && side) return;
  if (side) side.close(); else slide(true);
  soon();
}
/** Raise the tray with the controls of a receiver, or lower it again. */
export function toggleSheet(on = !open) { open = on; settle(); }

function soon() { due ||= requestAnimationFrame(() => { due = 0; settle(); }); }
/** Bring everything to where it belongs now. What moves already goes on from where it is. */
function settle() {
  if (hand?.from != null) return;
  root.classList.toggle('idle', small.matches && !receivers.length && !side);
  bench.classList.toggle('aside', small.matches && !!side);
  for (const r of receivers) {
    const name = r.el.querySelector('.nm');
    if (stands()) name.setAttribute('aria-expanded', open); else name.removeAttribute('aria-expanded');
  }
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
  const inner = shown?.el.querySelector('.in');
  // Where nothing scrolls, the tray can be pulled down by all of it.
  for (const r of receivers) r.el.classList.toggle('fits', stands() && r === shown && inner.scrollHeight <= inner.clientHeight + 1 && LOW + inner.offsetHeight <= bench.clientHeight);
  bench.classList.toggle('low', stands() && !open && !side);
  move(stands() ? rest() : null);
}
const highest = () => side ? bench.clientHeight : Math.min(bench.clientHeight, LOW + shown.el.querySelector('.in').offsetHeight);
const rest = () => side || shown && open ? highest() : base();

/** Let `px` of it be seen, above the actions. Null leaves it all to the style. */
function move(px) {
  raised = px == null ? 0 : px - base();
  const over = px == null ? 0 : keyboard();
  bench.style.translate = px == null ? '' : `0 ${bench.clientHeight - px - over}px`;
  $('capt').style.translate = raised ? `0 ${-raised}px` : '';
  $('desk').style.setProperty('--lift', `${raised}px`);
  $('desk').classList.toggle('raised', raised > LOW);
}
const now = () => bench.clientHeight - parseFloat(getComputedStyle(bench).translate.split(' ')[1] ?? 0);
/** What the keyboard on the screen covers, beyond the actions and the time. */
function keyboard() {
  const v = window.visualViewport, covered = v && bench.contains(document.activeElement) ? innerHeight - v.height * v.scale - v.offsetTop : 0;
  return covered > KEYBOARD ? Math.max(0, covered - (innerHeight - bench.offsetTop - bench.offsetHeight)) : 0;
}
window.visualViewport?.addEventListener('resize', () => { if (stands()) soon(); });

// ---------- one receiver beside the other ----------
function slide(gently) {
  if (side || !shown) return;
  const left = receivers.indexOf(shown) * bench.clientWidth;
  if (aim ? aim.left === left : Math.abs(bench.scrollLeft - left) < 2 || idle) return;
  aim = { left };
  bench.scrollTo({ left, behavior: gently && !calm.matches ? 'smooth' : 'instant' });
  arrive();
}
const nearest = () => receivers[clamp(Math.round(bench.scrollLeft / Math.max(1, bench.clientWidth)), 0, receivers.length - 1)];
function arrive() {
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
function drawDots() {
  const at = side ? null : aim ? shown : nearest(), key = side ? 'side' : receivers.map((r) => r.color + (r === at)).join();
  if (key === drawn) return;
  drawn = key;
  const list = side ? [null] : receivers;
  while (dots.children.length > list.length) dots.lastChild.remove();
  while (dots.children.length < list.length) dots.append(el('i'));
  list.forEach((r, i) => {
    dots.children[i].style.setProperty('--c', r?.color ?? 'var(--soft)');
    dots.children[i].classList.toggle('on', r === at);
  });
}

// ---------- the hand ----------
bench.addEventListener('pointerdown', (k) => {
  if (hand || k.button || !k.isPrimary || !stands()) return;
  if (k.target.closest('header') || k.pointerType === 'touch' && k.target.closest('.fits .in')) hand = { id: k.pointerId, x: k.clientX, y: k.clientY, from: null, trail: [] };
}, true);
addEventListener('pointermove', (k) => {
  if (k.pointerId !== hand?.id) return;
  if (hand.from == null) {
    const way = sideways(k.clientX - hand.x, k.clientY - hand.y);
    if (way) hand = null; // the browser goes to the receiver beside it
    if (way !== false) return;
    Object.assign(hand, { from: now(), y: k.clientY });
    bench.setPointerCapture(k.pointerId); // so that nothing under the finger is pressed
    root.classList.add('held');
    bench.classList.remove('low');
  }
  hand.trail = [...hand.trail.filter((t) => k.timeStamp - t.at < 80), { at: k.timeStamp, y: k.clientY }];
  move(clamp(hand.from + hand.y - k.clientY, base(), highest()));
}, true);
function lift(k) {
  if (k.pointerId !== hand?.id) return;
  const { from, trail } = hand;
  hand = null;
  if (from == null) return;
  const px = now(), first = trail[0], last = trail.at(-1), speed = k.type === 'pointerup' && k.timeStamp - last.at < 80 ? (first.y - last.y) / Math.max(1, last.at - first.at) : 0;
  const up = Math.abs(speed) > FLICK ? speed > 0 : px > (base() + highest()) / 2;
  root.classList.remove('held');
  if (side && !up) return side.close();
  if (!side) open = up;
  settle();
}
for (const kind of ['pointerup', 'pointercancel']) addEventListener(kind, lift, true);
bench.addEventListener('click', (k) => { if (stands() && !side && k.target.closest('header') && !k.target.closest('button,input,select')) toggleSheet(); });
