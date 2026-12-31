// What all pages of the settings are made of: rows with a switch, a choice, a field or a way on,
// and things the server keeps, which are changed at once and can be put back.
import { meant } from './frequencies.js';
import { el, svg, text, toast } from './util.js';
import { save, store } from './state.js';
import { likewise } from './together.js';

/** What the window of the settings does for its pages: `draw` shows the page anew, `open` goes a level deeper. */
let shell = { draw() {}, open() {}, back() {} };
export function connectShell(hooks) { shell = hooks; }
export const redraw = () => shell.draw();
export const openPage = (...where) => shell.open(...where);
export const leavePage = () => shell.back();

// ---------- the server ----------
/** It may have come through, and only the answer got lost. */
const NO_ANSWER = 'The server didn\'t answer, so this may not be saved.';
const PATIENCE = 15_000, UPLOAD = 120_000; // milliseconds: a dead line may not hold up what is changed after it
let leaving = false; // what is asked now has to outlive the page
/** The answer, or `{ failed }` with the status after having said why. 409 is for the caller to deal with, and a page that only looks again and again says nothing. */
export async function ask(method, path, body) {
  try {
    const plain = body !== undefined && typeof body !== 'string' && !(body instanceof Blob);
    const reply = await fetch(path, { method, keepalive: leaving, signal: AbortSignal.timeout(plain || body === undefined ? PATIENCE : UPLOAD), ...(plain && { headers: { 'Content-Type': 'application/json' } }), body: plain ? JSON.stringify(body) : body });
    if (reply.ok) { const words = await reply.text(); return words ? JSON.parse(words) : {}; }
    const why = await reply.text();
    if (reply.status !== 409 && method !== 'GET') toast(why || 'That did not work. Try again.');
    return { failed: reply.status };
  } catch { if (method !== 'GET') toast(NO_ANSWER); return { failed: 0 }; }
}

const SOON = 5000; // milliseconds in which something can be put back
/** Say what was changed. `undo` puts it back. */
export function tell(words, undo) { toast(words, undo, SOON); }

let coming = null; // { words, run, timer, stays }: what can't be put back afterwards, and so waits a moment
/** Do something that can't be undone in a moment, unless Undo is pressed. What `stays` is no use without
 *  this page, so it isn't done when the page is left. */
export function presently(words, run, stays = false) {
  if (coming?.words === words) { coming.run = run; return; } // pressed twice, or typed anew
  doNow();
  const mine = coming = { words, run, stays, timer: setTimeout(() => { if (coming === mine) doNow(); }, SOON) };
  tell(words, () => { if (coming !== mine) return toast('It is done already.'); clearTimeout(mine.timer); coming = null; toast('As it was.'); redraw(); });
}
function doNow() {
  if (!coming) return;
  const { run, timer } = coming;
  clearTimeout(timer);
  coming = null;
  run();
}
addEventListener('pagehide', () => { leaving = true; if (coming?.stays) { clearTimeout(coming.timer); coming = null; } doNow(); });
addEventListener('pageshow', () => { leaving = false; });

export const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
/** Something kept field by field: `change` has the new values, or for a list what makes the new from the old
 *  one, so that two who change different entries both get their way. */
export function setFields(shelf, change, words) {
  const keys = Object.keys(change), plain = keys.filter((k) => typeof change[k] !== 'function');
  const only = (all) => Object.fromEntries(plain.map((k) => [k, all[k] ?? null]));
  const make = (all) => ({ ...all, ...Object.fromEntries(keys.map((k) => [k, plain.includes(k) ? change[k] : change[k](all[k] ?? [])])) });
  return shelf.change(make, words, { touches: only, back: (was, now) => {
    const old = only(was), lists = keys.filter((k) => !plain.includes(k));
    return (all) => ({ ...all, ...old, ...Object.fromEntries(lists.map((k) => [k, likewise(now[k] ?? [], was[k] ?? [], all[k] ?? [])])) });
  } });
}
/** The fields that differ, as they were and as they are to be, for the server to see whether they still are that. */
export function differing(from, to) {
  const keys = Object.keys(to).filter((k) => !same(from[k], to[k])), some = (all) => Object.fromEntries(keys.map((k) => [k, all[k] ?? null]));
  return { was: some(from), now: some(to) };
}
const shelves = [];
/** For forget.js: somebody else could be reading now. */
export function forgetKept() { for (const s of shelves) s.forget(); }
/** Something the server keeps. A change shows at once and is sent at once, one after the other. One that is
 *  refused is as it was. If another device changed something meanwhile, this change goes on top of it.
 *  `load` asks for it, `part` picks what can be changed out of the answer, and `send(from, to, reply)` saves. */
export function kept({ load, part, send, after = () => {} }) {
  let reply = null, waiting = [], working = false, stale = false, leaves = false, asked = 0, shown = 0; // the newest question, and that of the answer that is shown
  const apply = (all, change) => change.apply(all, () => {});
  /** `apply` makes the new from the old one, and calls its second argument where it replaces what somebody else
   *  changed. `touches` picks what a change is about, for those that can't tell. */
  const change = (apply, words, { touches, back = (was) => () => was, quiet, late } = {}) => new Promise((done) => {
    waiting.push({ apply, words, touches, back, quiet, late, done });
    redraw();
    if (!working) work();
  });
  async function work() {
    working = true;
    shown = ++asked; // whatever was asked before this may tell of what was before it
    while (waiting.length) {
      const one = waiting[0];
      let replaces = false, from, to, answer, was = one.touches?.(part(reply));
      for (let patience = 0; patience < 4; patience++) {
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
      if (!answer.failed && answer.failed != null || answer.failed >= 500) stale = true; // nobody knows whether it is saved
      if (answer.failed === 409) toast('Somebody else is changing this right now. Try again.');
      if (answer.failed == null) {
        const changed = !same(from, to);
        reply = answer;
        after(from, part(reply));
        const words = `${one.words}${replaces ? ' It replaces what somebody else just changed.' : ''}`, undo = one.back(from, part(reply));
        if (!one.quiet && changed) tell(words, undo && (() => change(undo, 'As it was.', { touches: one.touches, back: () => null, late: 'Somebody else changed it meanwhile, so it stays.' })));
        if (!changed && one.late) tell(one.late);
      }
      one.done(answer.failed == null);
      redraw();
    }
    working = false;
    shown = ++asked;
    if (leaves) forget();
    if (stale) { stale = false; refresh(); }
  }
  /** Ask again. While something is being saved that has to wait. */
  async function refresh() {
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
  function forget() { shown = ++asked; leaves = working; if (!working) reply = null; }
  shelves.push({ forget });
  return {
    refresh, change,
    /** Everything the server said last. */
    get reply() { return reply; },
    /** What can be changed, as it is with all that was changed here. */
    get now() { return waiting.reduce(apply, part(reply)); },
    /** The server said something newer by another way. */
    take(answer) { if (!working) { reply = answer; shown = ++asked; } },
  };
}

/** On a slow line people press twice. The second time does nothing while the first is on its way. */
export function once(go) {
  let busy = false;
  return async (...all) => {
    if (busy) return;
    busy = true;
    try { await go(...all); } finally { busy = false; }
  };
}

// ---------- rows ----------
const label = (e, name) => { if (name && !e.getAttribute('aria-label')) e.setAttribute('aria-label', name); return e; };
export const labeled = label;
export function row(name, why, ...controls) {
  const e = el('div', 'opt'), words = el('div'), hold = el('div', 'ctl');
  words.append(text('b', name), ...(why ? [text('small', why)] : []));
  for (const c of controls) label(c, name);
  e.dataset.name = name;
  // On a phone these stand below the words.
  const wide = controls.filter((c) => c.matches('input:not([type=file]),select,.btn,.lv')), several = wide.length > 1 && wide.some((c) => c.matches('input,select')) || controls[0]?.matches('.days');
  if (controls.length > 2 || several || why?.length > 36 && (controls[0]?.matches('input:not(.short,[type=file],[type=time])') || [...controls[0]?.options ?? []].some((o) => o.text.length > 14))) e.classList.add('many');
  if (controls.length) hold.append(...controls);
  e.append(words, ...(controls.length ? [hold] : []));
  return e;
}
/** A row that leads on: to a page below this one, or out of the settings. */
export function way(name, why, state, go, now) {
  const e = el('button', 'way'), words = el('span'), mark = svg('svg', { class: 'i', viewBox: '0 0 12 16', 'aria-hidden': 'true' });
  words.append(text('b', name), ...(why ? [text('small', why)] : []));
  mark.append(svg('path', { d: 'M4 3l5 5-5 5' }));
  e.append(words, ...(state ? [text('em', state, now ? 'now' : '')] : []), mark);
  e.dataset.name = name;
  e.onclick = go;
  return e;
}
/** The heading of a part of a page. */
export const part = (name, why) => [text('h4', name), ...(why ? [text('p', why, 'why')] : [])];
export const lead = (words) => text('p', words, 'why lead');

let searching = false;
/** Whether rows are only made to look for one, so that nothing is asked or begun. */
export const isSearching = () => searching;
export function whileSearching(fn) { searching = true; try { return fn(); } finally { searching = false; } }
let drawing = false;
/** Browsers tell of a change when a field that is written in goes away. That isn't one. */
export function whileDrawing(fn) { drawing = true; try { fn(); } finally { drawing = false; } }
/** Whether something was typed that isn't sent yet. */
export const isTyped = (i) => i.matches('input:not([type=range],[type=file],[readonly])') && i.value !== i.defaultValue;
/** Before a page is left, what was typed in it counts. */
export function sendTyped(box) { for (const i of box.querySelectorAll('input')) if (isTyped(i)) i.send?.(i); }

/** What is typed here is sent when the field is left, or with Enter. `set` returns false for what makes no sense.
 *  What a field does is asked of the field itself, as the page may give it something newer to do; see settings.js. */
export function field(value, set, { numeric, ...more } = {}) {
  const i = el('input');
  Object.assign(i, { autocapitalize: 'off', spellcheck: false, maxLength: 40, autocomplete: 'off' }, more);
  if (numeric) i.inputMode = 'decimal';
  i.defaultValue = value ?? '';
  i.send = (me) => {
    if (drawing || !isTyped(me)) return;
    const was = me.defaultValue, typed = numeric ? parseFloat(me.value.replace(',', '.')) : me.value.trim();
    me.defaultValue = me.value;
    if (numeric && !Number.isFinite(typed)) { me.value = me.defaultValue = was; return toast('That has to be a number.'); }
    if (set(typed, me) === false) me.value = me.defaultValue = was;
  };
  // Times and counts tell of every step on the way, so these wait until the field is left.
  i.onchange = ({ currentTarget: me }) => { if (!/^(time|number)$/.test(me.type) || document.activeElement !== me) me.send(me); };
  i.onblur = ({ currentTarget: me }) => me.send(me);
  i.onkeydown = ({ key, currentTarget: me }) => { if (key === 'Enter') me.send(me); };
  return i;
}
/** Hertz of what was typed where megahertz are expected, or nothing after having said why. `rules` are those of `meant`. */
export function readFrequency(input, rules) {
  const { hz, why, unclear } = meant(input.value, rules);
  if (hz) return hz;
  if (unclear) input.inputMode = 'text'; // a phone's keyboard for numbers has no letters
  toast(why);
}
/** A field for a frequency in MHz, which also takes kHz. `write` makes words of it, and `set` gets hertz. */
export function frequencyField(hz, write, rules, set) {
  return field(write(hz), (_, me) => {
    const now = readFrequency(me, rules);
    if (!now) return false;
    me.value = me.defaultValue = write(now);
    return set(now);
  }, { inputMode: 'decimal', className: 'short' });
}
/** A field for something that is only sent with a button beside it. */
export function draftField(more) { const i = el('input'); Object.assign(i, { autocapitalize: 'off', spellcheck: false, autocomplete: 'off', maxLength: 40 }, more); i.dataset.draft = ''; return i; }
export function pick(options, value, set) {
  const s = el('select');
  s.append(...options.map(([v, name]) => { const o = text('option', name); o.value = v; o.defaultSelected = String(v) === String(value); return o; }));
  s.onchange = ({ currentTarget: me }) => { if (!drawing) set(me.value); };
  return s;
}
export function flip(on, set) {
  const b = el('button', 'sw');
  b.setAttribute('role', 'switch');
  b.setAttribute('aria-checked', !!on);
  b.onclick = () => set(!on);
  return b;
}
export function act(name, go, off) { const b = text('button', name, 'btn'); b.onclick = go; b.disabled = !!off; return b; }
/** A button that lets a file be chosen. */
export function choose(name, accept, take, what) {
  const b = act(name, ({ currentTarget: me }) => me.parentElement.querySelector('[type=file]').click()), file = el('input');
  Object.assign(file, { type: 'file', accept, hidden: true });
  file.setAttribute('aria-label', what);
  file.onchange = ({ currentTarget: me }) => { const [chosen] = me.files; if (chosen) take(chosen); me.value = ''; };
  return [b, file];
}
export function note(title, ...more) { const e = el('div', 'keep'); e.append(text('b', title), ...more.map((m) => typeof m === 'string' ? text('p', m) : m)); return e; }

const RESTS = 500;
/** Calls `done` when a bar is let go, however it was moved. */
export function letGo(input, done) {
  let timer = 0, down = false;
  const rest = () => { clearTimeout(timer); timer = setTimeout(() => { if (down) rest(); else finish(); }, RESTS); }, finish = () => { clearTimeout(timer); timer = 0; done(+input.value); };
  input.parentElement.addEventListener('pointerdown', () => { down = true; });
  for (const kind of ['pointerup', 'pointercancel']) input.parentElement.addEventListener(kind, () => { down = false; });
  input.addEventListener('input', rest);
  input.addEventListener('change', () => { down = false; if (timer) finish(); });
}

// ---------- what only this browser keeps ----------
/** Change something that only counts on this device. `then` makes it count. */
export function setOwn(key, value, words, then) {
  const was = store[key];
  store[key] = value;
  then?.(value);
  save();
  redraw();
  tell(words, () => { store[key] = was; then?.(was); save(); redraw(); toast('As it was.'); });
}
export const own = (key, name, why, then) => row(name, why, flip(store[key], (v) => setOwn(key, v, `${name}: ${v ? 'on' : 'off'}`, then)));
