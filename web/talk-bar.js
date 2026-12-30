// What Conversations shows: all signals or one kind, only calls to anyone, or what has some words in it.
import { FAMILIES, MORSE, VOICE } from './families.js';
import { familiesHere } from './on-air.js';
import { save, store } from './state.js';
import { $, el, text, typing } from './util.js';

const bar = $('talk').querySelector('.kinds'), kinds = bar.querySelector('div'), cq = bar.querySelector('.cq'), find = bar.querySelector('input');
let calls = false, wanted = '', drawn = '', changed = () => {};

/** The family that is shown alone, or ''. */
export const only = () => FAMILIES.includes(store.only) ? store.only : '';
export const isNarrow = () => calls || !!wanted;
/** What is left out, in words. */
export const narrowed = () => [only() && `Mode: ${only()}.`, calls && 'Only calls to anyone.', wanted && `Find: ${find.value.trim()}.`].filter(Boolean).join(' ');
/** Whether what a row says, given as its last over and as all of it, is what is asked for. */
export const fits = (last, all) => (!calls || /\bCQ\b/i.test(last)) && (!wanted || all.toUpperCase().includes(wanted));

export function showAll() { calls = false; wanted = find.value = ''; choose(''); }
/** Nothing that was looked for stays. */
export function forgetBar() { calls = false; wanted = find.value = ''; cq.setAttribute('aria-pressed', false); }
export const isFinding = () => document.activeElement === find;
function choose(name) {
  store.only = name;
  save();
  tell();
}
function tell() { cq.setAttribute('aria-pressed', calls); drawn = ''; changed(); }

/** `there` has how many signals there are of each family. */
export function drawBar(there) {
  const now = only(), here = new Set([VOICE, ...familiesHere(), ...there.keys(), ...now ? [now] : []]), all = FAMILIES.filter((f) => here.has(f));
  const counts = ['', ...all].map((f) => [f, f ? there.get(f) ?? 0 : [...there.values()].reduce((a, n) => a + n, 0)]), state = `${now} ${counts}`;
  if (state === drawn) return;
  drawn = state;
  if ([...kinds.children].map((b) => b.value).join() !== counts.map(([f]) => f).join()) {
    // Each keeps its button, or the keyboard would lose it when another comes.
    const old = new Map([...kinds.children].map((b) => [b.value, b])), next = counts.map(([f]) => old.get(f) ?? button(f));
    for (const b of kinds.children) if (!next.includes(b)) b.remove();
    next.forEach((b, i) => { if (kinds.children[i] !== b) kinds.insertBefore(b, kinds.children[i] ?? null); });
  }
  counts.forEach(([f, n], i) => {
    const b = kinds.children[i], pressed = String(f === now), many = String(n);
    if (b.ariaPressed !== pressed) b.setAttribute('aria-pressed', pressed);
    if (b.lastChild.textContent !== many) b.lastChild.textContent = many;
  });
}
function button(family) {
  const b = text('button', family || 'All');
  b.value = family;
  b.title = family ? `Only ${family === MORSE || family === VOICE ? family.toLowerCase() : family}` : 'Every kind of signal';
  b.append(' ', el('b'));
  b.onclick = () => choose(family === only() ? '' : family);
  return b;
}

/** `then` is called after each change, and `leave` when somebody is done with looking for words. */
export function setupBar(then, leave) {
  changed = then;
  cq.onclick = () => { calls = !calls; tell(); };
  // Most wheels turn only up and down, and there may be more kinds than fit.
  bar.addEventListener('wheel', (e) => {
    const box = [kinds, bar].find((b) => b.scrollWidth > b.clientWidth + 1);
    e.stopPropagation();
    if (e.ctrlKey || !box || !e.deltaY || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
    e.preventDefault();
    box.scrollLeft += e.deltaY * (e.deltaMode === 1 ? 30 : 1);
  }, { passive: false });
  find.oninput = () => { wanted = find.value.trim().toUpperCase(); tell(); };
  find.onkeydown = (e) => {
    if (e.key === 'ArrowDown' || e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); return leave(); }
    if (e.key !== 'Escape') return;
    e.preventDefault();
    e.stopPropagation();
    find.value = '';
    find.oninput();
    leave();
  };
}
export const isTyping = (e) => typing(e.target) || !!e.target.closest?.('textarea,[contenteditable]');
export function goFind() { find.focus(); find.select(); }
