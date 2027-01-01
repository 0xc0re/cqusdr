// What all pages of the settings are made of: rows with a switch, a choice, a field or a way on,
// and things the server keeps, which are changed at once and can be put back.
import { meant } from './frequencies.js';
import { el, svg, text, toast } from './util.js';
import { save, store } from './state.js';
import { likewise } from './together.js';
import type { Rules } from './frequencies.js';
import type { Store } from './state.js';
import type { Api, PartChange } from './protocol-types.js';

/** What the window of the settings does for its pages: `draw` shows the page anew, `open` goes a level deeper. */
type Shell = { draw: () => void, open: (page: string, arg?: string | number) => void, back: () => void };
let shell: Shell = { draw() {}, open() {}, back() {} };
export function connectShell(hooks: Shell): void { shell = hooks; }
export const redraw = (): void => shell.draw();
export const openPage = (...where: [page: string, arg?: string | number]): void => shell.open(...where);
export const leavePage = (): void => shell.back();

// ---------- the server ----------
/** It may have come through, and only the answer got lost. */
const NO_ANSWER = 'The server didn\'t answer, so this may not be saved.';
const NOT_SENT = 'The server didn\'t answer, so this wasn\'t saved.';
const PATIENCE = 15_000, UPLOAD = 120_000; // milliseconds: a dead line may not hold up what is changed after it
let leaving = false; // what is asked now has to outlive the page
/** Why there is no answer: the status, or 0 if there was none at all. */
export type Failed = { failed: number };
/** A path as `Api` has it: without what follows a `?`, and with {slug} for the name of a theme. */
type Bare<P extends string> = P extends `${infer Before}?${string}` ? Before : P extends `/api/themes/${string}` ? '/api/themes/{slug}' : P;
/** What a route takes and answers: `Route<'GET', '/api/radios'>['answer']`. Of one that `Api` doesn't have nothing is known. */
type Route<M extends string, P extends string> = `${M} ${Bare<P>}` extends keyof Api ? Api[`${M} ${Bare<P>}`] : { body: unknown, answer: unknown };
/** What ask() gives when all went well. An answer without words is `{}`. */
export type Answer<M extends string, P extends string> = (Route<M, P>['answer'] extends null ? object : Route<M, P>['answer']) & { failed?: undefined };
/** The path itself if there is such a route, which `Api` knows for all below /api/. */
type Known<M extends string, P extends string> = `${M} ${Bare<P>}` extends keyof Api ? P : P extends `/api/${string}` ? { 'there is no route': `${M} ${P}` } : P;
/** Nothing where a route takes nothing, and otherwise it can't be left out. */
type Body<M extends string, P extends string> = Route<M, P>['body'] extends null ? [] : undefined extends Route<M, P>['body'] ? [body?: unknown] : [body: Route<M, P>['body']];
/** The answer, or `{ failed }` with the status after having said why. 409 is for the caller to deal with, and a page that only looks again and again says nothing. */
export async function ask<const M extends string, const P extends string>(method: M, path: P & Known<M, P>, ...body: Body<M, P>): Promise<Answer<M, P> | Failed>;
export async function ask<M extends string, P extends string>(method: M, path: P, body?: unknown): Promise<Answer<M, P> | Failed> {
  try {
    const plain = body !== undefined && typeof body !== 'string' && !(body instanceof Blob);
    const reply = await fetch(path, { method, keepalive: leaving, signal: AbortSignal.timeout(plain || body === undefined ? PATIENCE : UPLOAD), ...(plain && { headers: { 'Content-Type': 'application/json' } }), body: plain ? JSON.stringify(body) : body as string | Blob | undefined ?? null }); // that is all that isn't `plain`
    if (reply.ok) { const words = await reply.text(), answer = words ? JSON.parse(words) : {}; return answer as Answer<M, P>; } // the types are made from the server's own
    const why = await reply.text();
    if (reply.status !== 409 && method !== 'GET') toast(why || 'That did not work. Try again.');
    return { failed: reply.status };
  } catch { if (method !== 'GET') toast(NO_ANSWER); return { failed: 0 }; }
}

const SOON = 5000; // milliseconds in which something can be put back
/** Say what was changed. `undo` puts it back. */
export function tell(words: string, undo?: (() => void) | null): void { toast(words, undo, SOON); }

let coming: { words: string, run: () => void, timer: number, stays: boolean } | null = null; // what can't be put back afterwards, and so waits a moment
/** Do something that can't be undone in a moment, unless Undo is pressed. What `stays` is no use without
 *  this page, so it isn't done when the page is left. */
export function presently(words: string, run: () => void, stays = false): void {
  if (coming?.words === words) { coming.run = run; return; } // pressed twice, or typed anew
  doNow();
  const mine: typeof coming = coming = { words, run, stays, timer: setTimeout(() => { if (coming === mine) doNow(); }, SOON) };
  tell(words, () => { if (coming !== mine) return toast('It is done already.'); clearTimeout(mine.timer); coming = null; toast('As it was.'); redraw(); });
}
function doNow(): void {
  if (!coming) return;
  const { run, timer } = coming;
  clearTimeout(timer);
  coming = null;
  run();
}
addEventListener('pagehide', () => { leaving = true; if (coming?.stays) { clearTimeout(coming.timer); coming = null; } doNow(); });
addEventListener('pageshow', () => { leaving = false; });

/** The parts of something by their names, and a list where there may be none yet. */
const partsOf = (all: object) => all as Record<string, unknown>, /* any object is that */ listOf = (v: unknown): unknown[] => Array.isArray(v) ? v : [];
export const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);
/** New values of some fields, null to take away one that may be missing, and for lists also what makes the new from the
 *  old one, which is empty where there is none yet. */
export type Fields<T> = { [K in keyof T]?: T[K] | ({} extends Pick<T, K> ? null : never) | (NonNullable<T[K]> extends unknown[] ? (old: NonNullable<T[K]>) => NonNullable<T[K]> : never) };
/** Something kept field by field: `change` has the new values, or for a list what makes the new from the old
 *  one, so that two who change different entries both get their way. */
export function setFields<R extends Good, T extends object>(shelf: Shelf<R, T>, change: Fields<NoInfer<T>>, words: string): Promise<boolean> {
  const given = partsOf(change), keys = Object.keys(given), plain = keys.filter((k) => typeof given[k] !== 'function');
  const only = (all: T) => Object.fromEntries(plain.map((k) => [k, partsOf(all)[k] ?? null]));
  const make = (all: T): T => ({ ...all, ...Object.fromEntries(keys.map((k): [string, unknown] => { const to = given[k]; return [k, typeof to === 'function' ? to(partsOf(all)[k] ?? []) : to]; })) });
  return shelf.change(make, words, { touches: only, back: (was, now) => {
    const old = only(was), lists = keys.filter((k) => !plain.includes(k));
    return (all: T): T => ({ ...all, ...old, ...Object.fromEntries(lists.map((k) => [k, likewise(listOf(partsOf(now)[k]), listOf(partsOf(was)[k]), listOf(partsOf(all)[k]))])) });
  } });
}
/** The fields that differ, as they were and as they are to be, for the server to see whether they still are that. */
export function differing(from: object, to: object): PartChange {
  const keys = Object.keys(to).filter((k) => !same(partsOf(from)[k], partsOf(to)[k])), some = (all: object) => Object.fromEntries(keys.map((k) => [k, partsOf(all)[k] ?? null]));
  return { was: some(from), now: some(to) };
}
const shelves: { forget: () => void }[] = [];
/** For forget.ts: somebody else could be reading now. */
export function forgetKept(): void { for (const s of shelves) s.forget(); }
type Good = { failed?: undefined };
/** Makes the new from the old, and calls `replaces` where that replaces what somebody else changed. */
export type Change<T> = (all: T, replaces: () => void) => T;
/** `touches` picks what a change is about, `back` gives the change that undoes it, or null if nothing does. A `quiet` one says
 *  nothing, and `late` is what to say if there was nothing left to change. */
export type ChangeMore<T> = { touches?: ((all: T) => unknown) | undefined, back?: (was: T, now: T) => Change<T> | null, quiet?: boolean | undefined, late?: string | undefined };
/** What the server answers, `R`, and in it what can be changed, `T`. */
export type Shelf<R extends Good, T> = {
  /** False if there was no answer. */
  refresh: () => Promise<boolean>,
  /** False if it wasn't saved. */
  change: (apply: Change<T>, words: string, more?: ChangeMore<T>) => Promise<boolean>,
  readonly reply: R | null, readonly now: T,
  take: (answer: R) => void,
};
type Waiting<T> = ChangeMore<T> & { apply: Change<T>, words: string, back: NonNullable<ChangeMore<T>['back']>, done: (saved: boolean) => void };
/** Something the server keeps. A change shows at once and is sent at once, one after the other. One that is
 *  refused is as it was. If another device changed something meanwhile, this change goes on top of it.
 *  `load` asks for it, `part` picks what can be changed out of the answer, and `send(from, to, reply)` saves. */
export function kept<R extends Good, T>({ load, part, send, after = () => {} }: {
  load: () => Promise<R | Failed>, part: (reply: R | null) => T, send: (from: T, to: T, reply: R) => Promise<R | Failed>, after?: (from: T, to: T) => void,
}): Shelf<R, T> {
  let reply: R | null = null, waiting: Waiting<T>[] = [], working = false, stale = false, leaves = false, asked = 0, shown = 0; // the newest question, and that of the answer that is shown
  const apply = (all: T, change: Waiting<T>): T => change.apply(all, () => {});
  /** `apply` makes the new from the old one, and calls its second argument where it replaces what somebody else
   *  changed. `touches` picks what a change is about, for those that can't tell. */
  const change: Shelf<R, T>['change'] = (apply, words, { touches, back = (was: T) => () => was, quiet, late } = {}) => new Promise((done) => {
    waiting.push({ apply, words, touches, back, quiet, late, done });
    redraw();
    if (!working) work();
  });
  async function work(): Promise<void> {
    working = true;
    shown = ++asked; // whatever was asked before this may tell of what was before it
    for (let one; (one = waiting[0]);) {
      // Before the first answer, or once it was forgotten, there is nothing yet that could be changed.
      let answer: R | Failed = reply ?? await load(), replaces = false;
      if (!reply) { if (answer.failed == null) reply = answer; else toast(NOT_SENT); }
      let from = part(reply), to = from;
      const was = one.touches?.(from);
      for (let patience = 0; reply && patience < 4; patience++) {
        replaces = false;
        from = part(reply);
        if (one.touches) replaces = !same(was, one.touches(from));
        to = one.apply(from, () => { replaces = true; });
        if (same(from, to)) { answer = reply; break; }
        answer = await send(from, to, reply);
        if (answer.failed !== 409) break;
        const newer = await load();
        if (newer.failed != null) { answer = newer; toast(NO_ANSWER); break; }
        reply = newer;
      }
      waiting.shift();
      const { failed } = answer;
      if (failed === 0 || (failed ?? 0) >= 500) stale = true; // nobody knows whether it is saved
      if (failed === 409) toast('Somebody else is changing this right now. Try again.');
      if (answer.failed == null) {
        const changed = !same(from, to);
        reply = answer;
        after(from, part(reply));
        const words = `${one.words}${replaces ? ' It replaces what somebody else just changed.' : ''}`, undo = one.back(from, part(reply));
        if (!one.quiet && changed) tell(words, undo && (() => change(undo, 'As it was.', { touches: one.touches, back: () => null, late: 'Somebody else changed it meanwhile, so it stays.' })));
        if (!changed && one.late) tell(one.late);
      }
      one.done(failed == null);
      redraw();
    }
    working = false;
    shown = ++asked;
    if (leaves) forget();
    if (stale) { stale = false; refresh(); }
  }
  /** Ask again. While something is being saved that has to wait. */
  async function refresh(): Promise<boolean> {
    if (working) { stale = true; return true; }
    const mine = ++asked, newer = await load();
    if (newer.failed != null) return false;
    if (working) { stale = true; return true; }
    if (mine < shown) return true;
    shown = mine;
    const isNew = !same(reply, newer);
    reply = newer;
    if (isNew) redraw();
    return true;
  }
  /** Also what is on its way. What was changed before is still sent, and goes after that. */
  function forget(): void { shown = ++asked; leaves = working; if (!working) reply = null; }
  shelves.push({ forget });
  return {
    refresh, change,
    /** Everything the server said last. */
    get reply(): R | null { return reply; },
    /** What can be changed, as it is with all that was changed here. */
    get now(): T { return waiting.reduce(apply, part(reply)); },
    /** The server said something newer by another way. */
    take(answer: R): void { if (!working) { reply = answer; shown = ++asked; } },
  };
}

/** On a slow line people press twice. The second time does nothing while the first is on its way. */
export function once<A extends unknown[]>(go: (...all: A) => unknown): (...all: A) => Promise<void> {
  let busy = false;
  return async (...all) => {
    if (busy) return;
    busy = true;
    try { await go(...all); } finally { busy = false; }
  };
}

// ---------- rows ----------
const label = <E extends Element>(e: E, name?: string): E => { if (name && !e.getAttribute('aria-label')) e.setAttribute('aria-label', name); return e; };
export const labeled = label;
export function row(name: string, why?: string | null, ...controls: HTMLElement[]): HTMLDivElement {
  const e = el('div', 'opt'), words = el('div'), hold = el('div', 'ctl');
  words.append(text('b', name), ...(why ? [text('small', why)] : []));
  for (const c of controls) label(c, name);
  e.dataset.name = name;
  // On a phone these stand below the words.
  const [first] = controls, wide = controls.filter((c) => c.matches('input:not([type=file]),select,.btn,.lv')), several = wide.length > 1 && wide.some((c) => c.matches('input,select')) || first?.matches('.days');
  if (controls.length > 2 || several || (why?.length ?? 0) > 36 && (first?.matches('input:not(.short,[type=file],[type=time])') || first instanceof HTMLSelectElement && [...first.options].some((o) => o.text.length > 14))) e.classList.add('many');
  if (controls.length) hold.append(...controls);
  e.append(words, ...(controls.length ? [hold] : []));
  return e;
}
/** A row that leads on: to a page below this one, or out of the settings. */
export function way(name: string, why: string | null | undefined, state: string | null | undefined, go: () => void, now?: boolean): HTMLButtonElement {
  const e = el('button', 'way'), words = el('span'), mark = svg('svg', { class: 'i', viewBox: '0 0 12 16', 'aria-hidden': 'true' });
  words.append(text('b', name), ...(why ? [text('small', why)] : []));
  mark.append(svg('path', { d: 'M4 3l5 5-5 5' }));
  e.append(words, ...(state ? [text('em', state, now ? 'now' : '')] : []), mark);
  e.dataset.name = name;
  e.onclick = go;
  return e;
}
/** The heading of a part of a page. */
export const part = (name: string, why?: string): HTMLElement[] => [text('h4', name), ...(why ? [text('p', why, 'why')] : [])];
export const lead = (words: string): HTMLParagraphElement => text('p', words, 'why lead');

let searching = false;
/** Whether rows are only made to look for one, so that nothing is asked or begun. */
export const isSearching = (): boolean => searching;
export function whileSearching<T>(fn: () => T): T { searching = true; try { return fn(); } finally { searching = false; } }
let drawing = false;
/** Browsers tell of a change when a field that is written in goes away. That isn't one. */
export function whileDrawing(fn: () => void): void { drawing = true; try { fn(); } finally { drawing = false; } }
/** A field that knows how to send what was typed in it. */
export type Field = HTMLInputElement & { send?: (me: Field) => void };
/** Whether something was typed that isn't sent yet. */
export const isTyped = (i: HTMLInputElement): boolean => i.matches('input:not([type=range],[type=file],[readonly])') && i.value !== i.defaultValue;
/** Before a page is left, what was typed in it counts. */
export function sendTyped(box: ParentNode): void { for (const i of box.querySelectorAll<Field>('input')) if (isTyped(i)) i.send?.(i); }

/** What an event is about now. The page may have put the handler of a new field into the one that is there; see settings.ts. */
const meOf = <E extends HTMLElement>(e: Event) => e.currentTarget as E; // each is only used for elements of the kind it was given to
/** Properties of an input: `placeholder`, `maxLength`, `className` and so on. */
type FieldMore = Partial<HTMLInputElement>;
/** What is typed here is sent when the field is left, or with Enter. `set` returns false for what makes no sense.
 *  What a field does is asked of the field itself, as the page may give it something newer to do; see settings.ts. */
export function field(value: string | number | null | undefined, set: (typed: number, me: Field) => unknown, more: FieldMore & { numeric: true }): Field;
export function field(value: string | number | null | undefined, set: (typed: string, me: Field) => unknown, more?: FieldMore): Field;
export function field(value: string | number | null | undefined, set: (typed: never, me: Field) => unknown, { numeric, ...more }: FieldMore & { numeric?: boolean } = {}): Field {
  const i: Field = el('input');
  Object.assign(i, { autocapitalize: 'off', spellcheck: false, maxLength: 40, autocomplete: 'off' }, more);
  if (numeric) i.inputMode = 'decimal';
  i.defaultValue = String(value ?? '');
  i.send = (me) => {
    if (drawing || !isTyped(me)) return;
    const was = me.defaultValue, typed = numeric ? parseFloat(me.value.replace(',', '.')) : me.value.trim();
    me.defaultValue = me.value;
    if (numeric && !Number.isFinite(typed)) { me.value = me.defaultValue = was; return toast('That has to be a number.'); }
    // The two ways to call this say which of the two `set` takes.
    if (set(typed as never, me) === false) me.value = me.defaultValue = was;
  };
  // Times and counts tell of every step on the way, so these wait until the field is left.
  i.onchange = (e) => { const me = meOf<Field>(e); if (!/^(time|number)$/.test(me.type) || document.activeElement !== me) me.send?.(me); };
  i.onblur = (e) => { const me = meOf<Field>(e); me.send?.(me); };
  i.onkeydown = (e) => { const me = meOf<Field>(e); if (e.key === 'Enter') me.send?.(me); };
  return i;
}
/** Hertz of what was typed where megahertz are expected, or nothing after having said why. `rules` are those of `meant`. */
export function readFrequency(input: HTMLInputElement, rules?: Rules): Hz | undefined {
  const { hz, why, unclear } = meant(input.value, rules);
  if (hz != null) return hz;
  if (unclear) input.inputMode = 'text'; // a phone's keyboard for numbers has no letters
  toast(why);
  return undefined;
}
/** A field for a frequency in MHz, which also takes kHz. `write` makes words of it, and `set` gets hertz. */
export function frequencyField(hz: Hz, write: (hz: Hz) => string, rules: Rules, set: (hz: Hz) => unknown): Field {
  return field(write(hz), (_, me) => {
    const now = readFrequency(me, rules);
    if (!now) return false;
    me.value = me.defaultValue = write(now);
    return set(now);
  }, { inputMode: 'decimal', className: 'short' });
}
/** A field for something that is only sent with a button beside it. */
export function draftField(more?: FieldMore): HTMLInputElement { const i = el('input'); Object.assign(i, { autocapitalize: 'off', spellcheck: false, autocomplete: 'off', maxLength: 40 }, more); i.dataset.draft = ''; return i; }
export function pick(options: (readonly [value: string | number, name: string])[], value: string | number | null | undefined, set: (value: string) => void): HTMLSelectElement {
  const s = el('select');
  s.append(...options.map(([v, name]) => { const o = text('option', name); o.value = String(v); o.defaultSelected = String(v) === String(value); return o; }));
  s.onchange = (e) => { if (!drawing) set(meOf<HTMLSelectElement>(e).value); };
  return s;
}
export function flip(on: boolean | undefined, set: (on: boolean) => void): HTMLButtonElement {
  const b = el('button', 'sw');
  b.setAttribute('role', 'switch');
  b.setAttribute('aria-checked', !!on);
  b.onclick = () => set(!on);
  return b;
}
export function act(name: string, go: (e: Event) => void, off?: unknown): HTMLButtonElement { const b = text('button', name, 'btn'); b.onclick = go; b.disabled = !!off; return b; }
/** A button that lets a file be chosen. */
export function choose(name: string, accept: string, take: (file: File) => void, what: string): [HTMLButtonElement, HTMLInputElement] {
  const b = act(name, (e) => meOf(e).parentElement?.querySelector<HTMLInputElement>('[type=file]')?.click()), file = el('input');
  Object.assign(file, { type: 'file', accept, hidden: true });
  file.setAttribute('aria-label', what);
  file.onchange = (e) => { const me = meOf<HTMLInputElement>(e), [chosen] = me.files ?? []; if (chosen) take(chosen); me.value = ''; };
  return [b, file];
}
export function note(title: string, ...more: (string | Node)[]): HTMLDivElement { const e = el('div', 'keep'); e.append(text('b', title), ...more.map((m) => typeof m === 'string' ? text('p', m) : m)); return e; }

const RESTS = 500;
/** Calls `done` when a bar is let go, however it was moved. */
export function letGo(input: HTMLInputElement, done: (value: number) => void): void {
  let timer = 0, down = false;
  const rest = () => { clearTimeout(timer); timer = setTimeout(() => { if (down) rest(); else finish(); }, RESTS); }, finish = () => { clearTimeout(timer); timer = 0; done(+input.value); };
  const bar = input.parentElement ?? input;
  bar.addEventListener('pointerdown', () => { down = true; });
  for (const kind of ['pointerup', 'pointercancel']) bar.addEventListener(kind, () => { down = false; });
  input.addEventListener('input', rest);
  input.addEventListener('change', () => { down = false; if (timer) finish(); });
}

// ---------- what only this browser keeps ----------
/** Change something that only counts on this device. `then` makes it count. */
export function setOwn<K extends keyof Store>(key: K, value: Store[K], words: string, then?: (value: Store[K]) => void): void {
  const was = store[key];
  store[key] = value;
  then?.(value);
  save();
  redraw();
  tell(words, () => { store[key] = was; then?.(was); save(); redraw(); toast('As it was.'); });
}
/** What of the store is either on or off. */
type Switch = { [K in keyof Store]: Store[K] extends boolean ? K : never }[keyof Store];
export const own = (key: Switch, name: string, why?: string, then?: (on: boolean) => void): HTMLDivElement => row(name, why, flip(store[key], (v) => setOwn(key, v, `${name}: ${v ? 'on' : 'off'}`, then)));
