// What Conversations shows: all signals or one kind, only calls to anyone, or what has some words in it.
import { FAMILIES, MORSE, VOICE } from './families.js';
import { familiesHere } from './on-air.js';
import { save, store } from './state.js';
import { $, el, hit, text, typing } from './util.js';

// All of them are in index.html.
const bar = $('talk').querySelector<HTMLElement>('.kinds')!, kinds = bar.querySelector('div')!, cq = bar.querySelector<HTMLButtonElement>('.cq')!, find = bar.querySelector('input')!;
let calls = false, wanted = '', drawn = '', changed: () => void = () => {};

/** The family that is shown alone, or ''. */
export const only = (): string => FAMILIES.includes(store.only) ? store.only : '';
export const isNarrow = (): boolean => calls || !!wanted;
/** What is left out, in words. */
export const narrowed = (): string => [only() && `Mode: ${only()}.`, calls && 'Only calls to anyone.', wanted && `Find: ${find.value.trim()}.`].filter(Boolean).join(' ');
/** Whether what a row says, given as its last over and as all of it, is what is asked for. */
export const fits = (last: string, all: string): boolean => (!calls || /\bCQ\b/i.test(last)) && (!wanted || all.toUpperCase().includes(wanted));

export function showAll(): void { calls = false; wanted = find.value = ''; choose(''); }
/** Nothing that was looked for stays. */
export function forgetBar(): void { calls = false; wanted = find.value = ''; cq.setAttribute('aria-pressed', false); }
export const isFinding = (): boolean => document.activeElement === find;
function choose(name: string): void {
  store.only = name;
  save();
  tell();
}
function tell(): void { cq.setAttribute('aria-pressed', calls); drawn = ''; changed(); }

/** `there` has how many signals there are of each family. */
export function drawBar(there: Map<string, number>): void {
  const now = only(), here = new Set([VOICE, ...familiesHere(), ...there.keys(), ...now ? [now] : []]), all = FAMILIES.filter((f) => here.has(f));
  const counts = ['', ...all].map((f): [family: string, many: number] => [f, f ? there.get(f) ?? 0 : [...there.values()].reduce((a, n) => a + n, 0)]), state = `${now} ${counts}`;
  if (state === drawn) return;
  drawn = state;
  if (buttons().map((b) => b.value).join() !== counts.map(([f]) => f).join()) {
    // Each keeps its button, or the keyboard would lose it when another comes.
    const old = new Map(buttons().map((b) => [b.value, b])), next = counts.map(([f]) => old.get(f) ?? button(f));
    for (const b of old.values()) if (!next.includes(b)) b.remove();
    next.forEach((b, i) => { if (kinds.children[i] !== b) kinds.insertBefore(b, kinds.children[i] ?? null); });
  }
  const shown = buttons();
  counts.forEach(([f, n], i) => {
    const b = shown[i]!, pressed = String(f === now), many = String(n);
    if (b.ariaPressed !== pressed) b.setAttribute('aria-pressed', pressed);
    if (b.lastChild!.textContent !== many) b.lastChild!.textContent = many; // there is one for each now, made below
  });
}
const buttons = (): HTMLButtonElement[] => [...kinds.querySelectorAll('button')];
function button(family: string): HTMLButtonElement {
  const b = text('button', family || 'All');
  b.value = family;
  b.title = family ? `Only ${family === MORSE || family === VOICE ? family.toLowerCase() : family}` : 'Every kind of signal';
  b.append(' ', el('b'));
  b.onclick = () => choose(family === only() ? '' : family);
  return b;
}

/** `then` is called after each change, and `leave` when somebody is done with looking for words. */
export function setupBar(then: () => void, leave: () => void): void {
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
  const typed = () => { wanted = find.value.trim().toUpperCase(); tell(); };
  find.oninput = typed;
  find.onkeydown = (e) => {
    if (e.key === 'ArrowDown' || e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); return leave(); }
    if (e.key !== 'Escape') return;
    e.preventDefault();
    e.stopPropagation();
    find.value = '';
    typed();
    leave();
  };
}
export const isTyping = (e: Event): boolean => typing(e.target) || !!hit(e)?.closest('textarea,[contenteditable]');
export function goFind(): void { find.focus(); find.select(); }
