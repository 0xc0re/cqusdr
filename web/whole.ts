// One receiver on the whole screen: its picture, and under the thumb a strip to tune with. After a
// few seconds only the frequency stays. On a phone this is where a receiver's controls are, too.
import { LOOKS, lookOf } from './looks.js';
import { isChoosing, justShut, shutLooks } from './look-picker.js';
import { MODES } from './modes.js';
import { station } from './state.js';
import { spacing } from './signals.js';
import { steady } from './sheet.js';
import { endHold } from './hold.js';
import { offWayBack, onWayBack } from './way-back.js';
import { $, FONT, clamp, coarse, el, hit, keysOf, mhz, small } from './util.js';
import type { Held } from './hold.js';
import type { ReceiverWindow } from './windows.js';

const REST = 4000;                       // milliseconds until all but the frequency steps back
const FAR = 110, ASIDE = 50, UP = 50, STILL = 8; // pixels a hand has to go: to leave, for another look, for the controls, and for none of them
// `!` here and below is for what index.html has inside of `box` and `dial`, and receiver-window.ts inside of a window.
const box = $('whole'), sheet = box.querySelector('.sheet')!, dial = $('tune'), band = dial.querySelector('canvas')!, who = box.querySelector('.who')!;
/** A hand on the strip: where it came down, the frequency then, and which way it goes, once that is known. */
type Dragging = { x: number, y: number, f: Khz, way: '' | 'x' | 'y' };
let r: ReceiverWindow | null = null, home: ChildNode | null = null, restAt: ClockMs = 0, shown: Khz = 0, dragging: Dragging | null = null, exits = 0; // `exits`: how often we left the browser's full screen ourselves and may still be told of it

export const wholeOne = (): ReceiverWindow | null => r;
export function goWhole(q: ReceiverWindow): void {
  if (r === q) return;
  endHold();
  if (r) putBack(); else open();
  r = q;
  shown = r.f;
  home = r.el.nextSibling;
  steady();
  sheet.append(r.el);
  box.prepend(r.el.querySelector('.pic')!);
  if (r.reads) box.append(r.el.querySelector('.rd')!);
  r.whole = true;
  r.el.classList.remove('shade', 'framed', 'tight');
  for (const x of [r.el, ...r.el.querySelectorAll<HTMLElement>(':scope>*'), r.el.querySelector<HTMLElement>('.in')!]) x.style.cssText = x === r.el ? `--c:${r.color}` : '';
  r.el.querySelectorAll('.part').forEach((x) => x.remove());
  r.skinned = '';
  box.classList.toggle('reads', r.reads);
  box.style.setProperty('--c', r.color);
  who.querySelector('b')!.textContent = r.id;
  who.querySelector('.rm')!.setAttribute('aria-label', `Remove receiver ${r.id}`);
  sheet.classList.remove('up');
  r.acts.pick();
  wake();
  if (!box.contains(document.activeElement)) who.querySelector<HTMLElement>('.back')!.focus({ preventScroll: true, focusVisible: false });
}
/** What lies behind it can't be reached meanwhile. The captions lie over it. */
function cover(on: boolean): void { for (const s of ['.bar', '#desk', '#time', '#berths']) document.querySelector<HTMLElement>(s)!.inert = on; }
function open(): void {
  box.hidden = false;
  cover(true);
  document.documentElement.classList.add('wholly');
  // So that the way back of a phone or a browser leads back to the band.
  onWayBack('whole', leaveWhole);
  if (small.matches && coarse.matches) document.documentElement.requestFullscreen?.({ navigationUI: 'hide' }).catch(() => {});
}
/** Give the receiver its own window back. */
function putBack(): void {
  const q = r, text = box.querySelector(':scope>.rd');
  if (!q) return;
  r = null;
  q.whole = false;
  q.el.querySelector('.in')!.prepend(box.querySelector(':scope>.pic')!, ...(text ? [text] : []));
  if (q.gone) return;
  $('bench').insertBefore(q.el, home?.parentNode === $('bench') ? home : null);
  steady();
  q.drawing = null;
  q.acts.home();
}
export function leaveWhole(): void {
  if (!r) return;
  const q = r;
  shutLooks();
  cover(false);
  putBack();
  box.hidden = true;
  box.style.translate = '';
  document.documentElement.classList.remove('wholly');
  if (document.fullscreenElement) {
    exits++;
    // The news of it comes with the picture after that, when Help may have given the receiver back already.
    const told = () => { exits--; };
    document.exitFullscreen().catch(() => {}).finally(() => requestAnimationFrame(() => requestAnimationFrame(told)));
  }
  offWayBack('whole');
  if (!q.gone) q.q(small.matches ? '.nm' : '.ex').focus({ preventScroll: true, focusVisible: false });
}
/** Help takes its place. Null if nothing is on the whole screen. */
export function setWholeAside(): Held | null {
  if (!r) return null;
  const q = r, up = isUp(), inner = q.el.querySelector('.in')!, { scrollTop } = inner;
  leaveWhole();
  return { of: q, end: () => {}, back: () => {
    if (q.gone || !q.el.isConnected) return; // removed meanwhile, or of another band
    goWhole(q);
    raise(up);
    inner.scrollTop = scrollTop;
  } };
}
document.addEventListener('fullscreenchange', () => { if (!exits && !document.fullscreenElement && r && small.matches) leaveWhole(); });

/** Show everything again, for a while. */
function wake(): void { restAt = performance.now() + REST; box.classList.remove('quiet'); }
const isUp = () => sheet.classList.contains('up');
function raise(on: boolean): void { sheet.classList.toggle('up', on); wake(); }

// ---------- the strip ----------
/** Kilohertz for a pixel: a voice is about as wide as a thumb's way. */
const perPixel = (r: ReceiverWindow): Khz => clamp(MODES[r.mode].bw / 90, .004, 3);
function draw(r: ReceiverWindow): void {
  const dense = Math.min(2, devicePixelRatio || 1), W = band.clientWidth, H = band.clientHeight, c = band.getContext('2d')!;
  if (W < 20) return;
  if (band.width !== Math.round(W * dense) || band.height !== Math.round(H * dense)) { band.width = Math.round(W * dense); band.height = Math.round(H * dense); }
  c.setTransform(dense, 0, 0, dense, 0, 0);
  c.clearRect(0, 0, W, H);
  const per = perPixel(r), off = r.f - shown, quiet = box.classList.contains('quiet'), middle = W / 2, y = H - 18;
  shown = dragging || Math.abs(off) > 300 * per || Math.abs(off) < per / 4 ? r.f : shown + off * .3;
  c.textAlign = 'center';
  c.shadowColor = '#000';
  c.shadowBlur = 7;
  c.fillStyle = '#fff';
  c.font = `600 27px ${FONT}`;
  c.fillText(mhz(r.f), middle, quiet ? H - 24 : 28);
  if (quiet) return;
  // A pixel is 3 kHz at most, so the last of these is always enough.
  const step = [.01, .05, .1, .5, 1, 5, 10, 50, 100].find((s) => s / per >= 8)!, half = middle * per;
  c.font = `12px ${FONT}`;
  for (let n = Math.ceil((shown - half) / step); n * step < shown + half; n++) {
    const x = middle + (n * step - shown) / per, tall = n % 10 === 0 ? 18 : n % 2 === 0 ? 11 : 6, side = Math.abs(x - middle);
    c.globalAlpha = clamp(1.25 - side / middle, 0, 1) * (side > middle - 66 ? .25 : 1);
    c.fillStyle = '#e8efea';
    c.fillRect(x - .5, y - tall, 1, tall);
    if (n % 10 === 0 && side < middle - 76) c.fillText((n * step / 1000).toFixed(step < .1 ? 4 : 3), x, y + 14);
  }
  c.globalAlpha = 1;
  c.fillStyle = r.color;
  c.fillRect(middle - 1, y - 24, 2, 26);
}
/** Once in each frame, after its picture was drawn. */
export function tickWhole(now: ClockMs): void {
  if (!r) return;
  who.querySelector('span')!.textContent = `${r.mode}, ${station.band?.name ?? ''}`;
  if (restAt && now > restAt && !isUp() && $('goto').hidden && !dragging && !isChoosing() && !box.querySelector(':focus-visible')) { restAt = 0; box.classList.add('quiet'); }
  draw(r);
}
const round = (r: ReceiverWindow, f: Khz): Khz => { const wide = spacing(r.mode, f) || MODES[r.mode].step; return Math.round(f / wide) * wide; };
dial.addEventListener('pointerdown', (k) => {
  if (!r || k.button || hit(k)?.closest('button')) return;
  dial.setPointerCapture(k.pointerId);
  dragging = { x: k.clientX, y: k.clientY, f: r.f, way: '' };
  wake();
});
dial.addEventListener('pointermove', (k) => {
  if (!dragging || !r) return;
  wake();
  const dx = k.clientX - dragging.x, dy = k.clientY - dragging.y;
  if (!dragging.way && Math.hypot(dx, dy) > STILL) dragging.way = Math.abs(dx) > Math.abs(dy) ? 'x' : 'y';
  if (dragging.way === 'x') r.acts.tune(dragging.f - dx * perPixel(r));
});
const release = (k: PointerEvent) => {
  if (!dragging) return;
  const { way, y, f } = dragging;
  dragging = null;
  if (!r) return;
  if (way === 'x') r.acts.tune(k.type === 'pointerup' ? round(r, r.f) : f); else if (way === 'y') raise(k.clientY < y);
};
for (const kind of ['pointerup', 'pointercancel'] as const) dial.addEventListener(kind, release);
dial.querySelectorAll('button').forEach((b, i) => {
  b.onclick = () => { if (!r) return; const { step } = MODES[r.mode]; r.acts.tune(Math.round(r.f / step + (i ? 1 : -1)) * step); wake(); };
});
sheet.querySelector<HTMLElement>('.grip')!.onclick = () => raise(!isUp());
who.querySelector<HTMLElement>('.back')!.onclick = leaveWhole;
who.querySelector<HTMLElement>('.rm')!.onclick = () => r?.acts.remove();

// ---------- the picture under a hand ----------
/** Where it came down, whether all but the frequency had stepped back then, and whether that press closed the choice of looks. */
let hand: { x: number, y: number, id: number, calm: boolean, choosing: boolean } | null = null;
const onPicture = (k: Event) => r && !hit(k)?.closest('button') && hit(k)?.closest('.pic');
// Ahead of what the picture does in a window, where dragging it tunes.
box.addEventListener('pointerdown', (k) => {
  if (!onPicture(k)) return;
  k.stopPropagation();
  if (k.button || !k.isPrimary) return;
  hand = { x: k.clientX, y: k.clientY, id: k.pointerId, calm: box.classList.contains('quiet'), choosing: justShut(k) };
  box.setPointerCapture(k.pointerId);
}, true);
box.addEventListener('pointermove', (k) => {
  if (!hand || hand.id !== k.pointerId) return;
  k.stopPropagation();
  const dx = k.clientX - hand.x, dy = k.clientY - hand.y;
  box.style.translate = dy > 30 && Math.abs(dx) < dy ? `0 ${dy - 30}px` : '';
}, true);
function lift(k: PointerEvent): void {
  if (!hand || hand.id !== k.pointerId) return;
  k.stopPropagation();
  const { x, y, calm, choosing } = hand, dx = k.clientX - x, dy = k.clientY - y;
  hand = null;
  box.style.translate = '';
  if (k.type !== 'pointerup' || !r) return;
  if (choosing) return wake();
  if (dy > FAR && dy > Math.abs(dx)) return leaveWhole();
  if (Math.abs(dx) > ASIDE && Math.abs(dx) > Math.abs(dy)) {
    const all = keysOf(LOOKS), i = all.indexOf(lookOf(r)) + (dx < 0 ? 1 : -1);
    r.acts.look(all.at(i % all.length)!); // from the end, too
    return wake();
  }
  if (dy < -UP) return raise(true);
  if (Math.hypot(dx, dy) > STILL) return wake();
  if (isUp()) return raise(false);
  if (calm) wake(); else { restAt = 0; box.classList.add('quiet'); }
}
for (const kind of ['pointerup', 'pointercancel'] as const) box.addEventListener(kind, lift, true);
for (const kind of ['click', 'dblclick']) box.addEventListener(kind, (k) => { if (onPicture(k)) k.stopPropagation(); }, true);
document.addEventListener('keydown', (k) => {
  const on = hit(k);
  if (!r || isChoosing() || on?.closest('#goto') || on?.matches('input,select') && k.key !== 'Escape') return;
  const ways: Record<string, () => void> = { Escape: leaveWhole, ArrowLeft: () => dial.querySelector('button')!.click(), ArrowRight: () => dial.querySelectorAll('button')[1]!.click() }, act = ways[k.key];
  if (!act) return;
  k.preventDefault();
  k.stopPropagation();
  act();
}, true);
box.addEventListener('focusin', wake);
