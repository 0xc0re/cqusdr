// Level bars: click anywhere, drag, scroll or use the keyboard.
import { clamp, el, sideways, text } from './util.js';

/** Paint a bar from its value; a bar that goes below zero fills outward from the middle. */
export function paintLevel(input) {
  const min = +input.min, max = +input.max, v = (input.value - min) / (max - min) * 100, bar = input.parentElement, centered = min < 0;
  bar.style.setProperty('--a', (centered ? Math.min(50, v) : 0) + '%');
  bar.style.setProperty('--b', (centered ? Math.max(50, v) : v) + '%');
  const n = Math.round(input.value);
  const words = !centered ? String(n) : Math.abs(n) < 3 ? (input.dataset.k === 'pan' ? 'Center' : 'Automatic') : input.dataset.k === 'pan' ? `${Math.abs(n)} ${n < 0 ? 'left' : 'right'}` : `${n > 0 ? '+' : '−'}${Math.abs(n)}`;
  bar.querySelector('output').textContent = words;
  input.setAttribute('aria-valuetext', words);
}
export function levelBar(name, key, min = 0) {
  const bar = el('label', 'lv'), input = el('input');
  Object.assign(input, { type: 'range', min, max: 100 });
  input.dataset.k = key;
  input.setAttribute('aria-label', name);
  const shown = el('output');
  shown.setAttribute('aria-hidden', true); // the slider itself says it
  bar.append(text('span', name), shown, input);
  return bar;
}

// A finger may be scrolling the page. The browser would change the value as soon as it lands, so
// here a bar follows a finger only once that goes sideways, or when it was a tap.
let touch = null; // { input, id, x, y, was, now, held, ended }
function set(input, value) {
  input.value = value;
  touch.now = input.value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
}
function follow(k) {
  const { input } = touch, b = input.getBoundingClientRect(), part = clamp((k.clientX - b.left) / b.width, 0, 1);
  set(input, +input.min + part * (input.max - input.min));
}
document.addEventListener('pointerdown', (k) => {
  if (touch && !touch.ended && !k.isPrimary) return;
  const input = k.pointerType === 'touch' && k.target.closest?.('.lv input');
  touch = input ? { input, id: k.pointerId, x: k.clientX, y: k.clientY, was: input.value, now: input.value, held: null, ended: 0 } : null;
}, true);
document.addEventListener('pointermove', (k) => {
  if (!touch || touch.ended || k.pointerId !== touch.id) return;
  touch.held ??= sideways(k.clientX - touch.x, k.clientY - touch.y);
  if (touch.held) follow(k);
}, true);
document.addEventListener('pointerup', (k) => {
  if (!touch || touch.ended || k.pointerId !== touch.id) return;
  if (touch.held === null) follow(k);
  touch.ended = k.timeStamp;
}, true);
document.addEventListener('pointercancel', (k) => {
  if (!touch || touch.ended || k.pointerId !== touch.id) return;
  if (touch.held) set(touch.input, touch.was);
  touch.ended = k.timeStamp;
}, true);
document.addEventListener('input', (e) => {
  if (!touch || !e.isTrusted || e.target !== touch.input || (touch.ended && e.timeStamp - touch.ended > 500)) return;
  e.stopImmediatePropagation();
  e.target.value = touch.now;
}, true);
document.addEventListener('input', (e) => { if (e.target.matches('.lv input')) paintLevel(e.target); });
document.addEventListener('wheel', (e) => {
  const input = e.target.closest?.('.lv')?.querySelector('input');
  if (!input) return;
  e.preventDefault();
  input.value = +input.value + (e.deltaY < 0 ? 5 : -5);
  input.dispatchEvent(new Event('input', { bubbles: true }));
}, { passive: false });
