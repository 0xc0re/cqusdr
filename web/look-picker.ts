// Choosing a receiver's picture, on the picture itself: every look as a small moving one of what
// this receiver hears, and the colors that they share with the waterfall.
import { LOOKS, lookOf } from './looks.js';
import { about, names, strip } from './ramps.js';
import { save, store } from './state.js';
import { useRamp } from './tones.js';
import { redraw } from './view.js';
import { $, clamp, el, hit, keysOf, small, text } from './util.js';
import type { LookName } from './looks.js';
import type { ReceiverWindow } from './windows.js';

const EDGE = 8; // pixels
/** Draws the picture of a receiver, or of one that is like it but for its look. */
type Draw = (r: ReceiverWindow, canvas: HTMLCanvasElement, now: ClockMs) => void;
let open: { r: ReceiverWindow, by: HTMLElement, minis: ReceiverWindow[], draw: Draw } | null = null;
let shutBy = -1; // the moment of the press that closed it
const box = $('looks'), thumbs = box.querySelector('.thumbs')!, ramps = box.querySelector('.ramps')!; // both are in index.html

export const isChoosing = (): boolean => !!open;
/** Whether this press was only to close the choice. */
export const justShut = (k: Event): boolean => k.timeStamp === shutBy;
/** Buttons for all colors. Wherever there are some, all of them show the choice. `set` takes it, or it counts at once. */
export function rampButtons(short: boolean, set?: (id: string, name: string) => void): HTMLButtonElement[] {
  return names.map((id) => {
    const { name, why } = about(id), b = short ? el('button') : text('button', name), colors = el('i');
    colors.style.background = strip(id);
    b.prepend(colors);
    b.title = short ? name : why;
    if (short) b.setAttribute('aria-label', `Colors: ${name}`);
    b.dataset.ramp = id;
    b.setAttribute('aria-pressed', id === store.ramp);
    b.onclick = () => { if (set) return set(id, name); store.ramp = id; useRamp(); showRamp(); redraw(); save(); };
    return b;
  });
}
export function showRamp(): void { for (const b of document.querySelectorAll<HTMLElement>('[data-ramp]')) b.setAttribute('aria-pressed', b.dataset.ramp === store.ramp); }

/** Open or close the choice for a receiver, beside the button `by`. `set` takes the look, and `draw`
 *  draws a receiver's picture on a canvas. */
export function chooseLook(r: ReceiverWindow, by: HTMLElement, set: (look: LookName) => void, draw: Draw): void {
  if (open) { const same = open.r === r; shutLooks(); if (same) return; }
  open = { r, by, draw, minis: keysOf(LOOKS).map((look) => Object.assign(Object.create(r), { look, drawing: null })) };
  thumbs.replaceChildren(...keysOf(LOOKS).map((id) => {
    const b = el('button'), { name, why } = LOOKS[id];
    b.append(el('canvas'), name);
    b.dataset.look = id;
    b.title = why;
    b.onclick = () => { set(id); mark(); };
    return b;
  }));
  if (!ramps.children.length) ramps.append(...rampButtons(true));
  showRamp();
  mark();
  box.hidden = false;
  by.setAttribute('aria-expanded', true);
  if (small.matches) box.style.left = box.style.top = '';
  else {
    const at = by.getBoundingClientRect(), W = box.offsetWidth, H = box.offsetHeight, above = at.top - H - EDGE;
    box.style.left = clamp(at.right - W, EDGE, innerWidth - W - EDGE) + 'px';
    box.style.top = clamp(above > EDGE ? above : at.bottom + EDGE, EDGE, Math.max(EDGE, innerHeight - H - EDGE)) + 'px';
  }
  if (by.matches(':focus-visible')) thumbs.querySelector<HTMLElement>('[aria-pressed=true]')?.focus();
}
/** Only while they are open. */
function mark(): void { for (const b of thumbs.querySelectorAll('button')) b.setAttribute('aria-pressed', b.dataset.look === lookOf(open!.r)); }
export function shutLooks(): void {
  if (!open) return;
  const { by } = open, inside = box.contains(document.activeElement);
  open = null;
  box.hidden = true;
  thumbs.replaceChildren();
  by.setAttribute('aria-expanded', false);
  if (inside && by.isConnected) by.focus({ preventScroll: true });
}
/** The small pictures move with the large one. */
export function tickLooks(now: ClockMs): void {
  if (!open) return;
  if (!open.r.el.isConnected) return shutLooks();
  const { minis, draw } = open;
  thumbs.querySelectorAll('canvas').forEach((canvas, i) => { const mini = minis[i]; if (mini) draw(mini, canvas, now); });
}
addEventListener('pointerdown', (k) => { const on = hit(k); if (open && !on?.closest('#looks') && !open.by.contains(on)) { shutBy = k.timeStamp; shutLooks(); } }, true);
document.addEventListener('keydown', (k) => { if (open && k.key === 'Escape') { k.stopPropagation(); shutLooks(); } }, true);
