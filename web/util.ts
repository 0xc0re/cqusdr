// Small helpers shared by every module.
/** An element of index.html. What the page makes later isn't in the table, web/types/elements.d.ts. */
export const $ = <K extends keyof PageElements>(id: K) => document.getElementById(id) as PageElements[K]; // tools/types.sh compares the table with the page
export const clamp = (x: number, a: number, b: number): number => Math.min(b, Math.max(a, x));
export const calm = matchMedia('(prefers-reduced-motion: reduce)');
/** Whether the page has its phone layout, whether that phone lies on its side, and whether fingers
 *  are used, on screens of any size. style.css asks the same. */
export const small = matchMedia('(max-width:760px),(max-height:499px) and (pointer:coarse)');
export const lying = matchMedia('(max-height:499px) and (min-width:560px) and (max-width:760px),(max-height:499px) and (min-width:560px) and (pointer:coarse)');
export const coarse = matchMedia('(pointer:coarse)');
/** Words that tell somebody to click, for whom has only fingers. */
export const tap = (words: string): string => coarse.matches ? words.replace(/\bClick\b/g, 'Tap').replace(/\bclick\b/g, 'tap') : words;
export const FONT = '"Hanken Grotesk","Avenir Next","Segoe UI Variable Text","Segoe UI",Inter,"Noto Sans",system-ui,sans-serif';

/** Make an element. `markup` is only ever a constant from this program: text
 *  from the server or from people goes through `text` or `textContent`. */
export function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls?: string, markup?: string): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (markup) e.innerHTML = markup;
  return e;
}

export function text<K extends keyof HTMLElementTagNameMap>(tag: K, words: string, cls?: string): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  e.textContent = words;
  return e;
}

export function svg<K extends keyof SVGElementTagNameMap>(tag: K, attributes: Record<string, string | number>): SVGElementTagNameMap[K] {
  const e = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [k, v] of Object.entries(attributes)) e.setAttribute(k, v);
  return e;
}

export const ICON = {
  play: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M6 4l10 6-10 6z"/></svg>',
  pause: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M5 4h3v12H5zM12 4h3v12h-3z"/></svg>',
};

/** Follow a pointer from press to release. `start` returns null to refuse. If the browser or
 *  another gesture takes the pointer away, `move` is called with no distance, to undo it all.
 *  Where the style lets the page scroll up and down, a finger has to go sideways first. */
export function drag<T extends object>(e: HTMLElement, start: (k: PointerEvent) => T | null, move: (from: T, dx: number, dy: number, k: PointerEvent) => void, end: (k: PointerEvent) => void): void {
  let from: T | null = null, x = 0, y = 0, id = 0, waits = false, moved = false;
  e.addEventListener('pointerdown', (k) => {
    if (k.button || (from && !k.isPrimary)) return;
    from = start(k);
    if (!from) return;
    k.stopPropagation();
    id = k.pointerId; moved = false;
    waits = k.pointerType === 'touch' && getComputedStyle(e).touchAction === 'pan-y';
    x = k.clientX; y = k.clientY;
    e.setPointerCapture(k.pointerId);
  });
  e.addEventListener('pointermove', (k) => {
    if (!from || k.pointerId !== id) return;
    const dx = k.clientX - x, dy = k.clientY - y;
    if (waits) {
      const way = sideways(dx, dy);
      if (way === false) from = null;
      if (!way || !from) return;
      waits = false;
    }
    moved = true;
    move(from, dx, dy, k);
  });
  e.addEventListener('pointerup', (k) => { if (from && k.pointerId === id) { from = null; end(k); } });
  e.addEventListener('pointercancel', (k) => {
    if (!from || k.pointerId !== id) return;
    if (moved) move(from, 0, 0, k);
    from = null;
  });
}
/** Whether a finger goes sideways; null while it can't be told. */
export const sideways = (dx: number, dy: number): boolean | null => Math.hypot(dx, dy) < 7 ? null : Math.abs(dx) > Math.abs(dy);
/** Another gesture takes over from the one that a pointer began on `target`. */
export function handOver(target: EventTarget, pointerId: number): void { target.dispatchEvent(new PointerEvent('pointercancel', { bubbles: true, pointerId, pointerType: 'touch' })); }

/** Megahertz with four or five decimals, from kilohertz. */
export const mhz = (khz: Khz): string => (khz / 1000).toFixed(5).replace(/0$/, '');
export const utc = (ms: SignalMs): string => new Date(ms).toISOString().slice(11, 16);
export const utcSeconds = (ms: SignalMs): string => new Date(ms).toISOString().slice(11, 19);
export const day = (ms: SignalMs): string => new Date(ms).toISOString().slice(0, 10);
export function ago(seconds: number): string {
  return seconds < 60 ? `${Math.max(1, Math.round(seconds))} s ago` : seconds < 5400 ? `${Math.round(seconds / 60)} min ago` : `${Math.round(seconds / 3600)} hours ago`;
}
/** The element something happened on, or null where that is the page as a whole. */
export const hit = (e: Event): Element | null => e.target instanceof Element ? e.target : null;
export const typing = (target: EventTarget | null): boolean => target instanceof Element && target.matches('input:not([type=range]),select');
/** Whether something from outside has fields at all, or places, so that each can be looked at. */
export const isThing = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object';
/** The names of what is in a table of ours. */
export const keysOf = <T extends object>(table: T) => Object.keys(table) as (keyof T & string)[]; // it has nothing besides what its type says

/** What this tab remembers through a reload. Some browsers are told to keep nothing: then there is nothing to read, and writing returns false. */
export function readTab(key: string): string | null { try { return sessionStorage.getItem(key); } catch { return null; } }
export function writeTab(key: string, value: string | number): boolean { try { sessionStorage.setItem(key, String(value)); return true; } catch { return false; } }

let sayer = 0;
/** Tell those who listen to the page instead of looking at it. Waits a moment, so that while
 *  something keeps changing only the last of it is said. */
export function say(words: string): void {
  clearTimeout(sayer);
  sayer = setTimeout(() => { $('say').textContent = words; }, 700);
}

let toaster = 0;
/** `act` is what the button called `name` does. */
export function toast(words: string, act?: (() => void) | null, ms = 7000, name = 'Undo'): void {
  const e = $('toast'), b = e.querySelector('button')!; // index.html has both in it
  e.querySelector('span')!.textContent = words;
  e.style.paddingRight = act ? '' : '16px';
  b.hidden = !act;
  b.textContent = name;
  b.onclick = act ? () => { hideToast(); act(); } : null;
  e.style.display = 'flex';
  clearTimeout(toaster);
  toaster = setTimeout(hideToast, ms);
}
/** What could be undone is forgotten with it. The keyboard goes back to where it was. */
export function hideToast(): void {
  const e = $('toast'), b = e.querySelector('button')!, // as above
    had = document.activeElement === b;
  e.style.display = 'none';
  b.onclick = null;
  if (had) giveBack(cameFrom?.isConnected ? cameFrom : document.querySelector<HTMLElement>('#set:not([hidden]) h3'));
}
/** The keyboard goes back to `to`. Where that can't take it, a receiver on the whole screen does, as nothing else can be reached. */
export function giveBack(to?: HTMLElement | null): void {
  to?.focus({ preventScroll: true });
  const whole = $('whole');
  if (!whole.hidden && (!to || to === document.body || document.activeElement !== to)) whole.focus({ preventScroll: true });
}
export const canUndo = () => { const b = $('toast').querySelector<HTMLButtonElement>('button:not([hidden])'); return !!b?.onclick && b.textContent === 'Undo'; };
let cameFrom: HTMLElement | null = null; // what had the keyboard before Undo
$('toast').addEventListener('focusin', (e) => { cameFrom = e.relatedTarget instanceof HTMLElement ? e.relatedTarget : null; });
