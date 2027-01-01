// Captions in a strip of their own below the waterfall: on which frequency, when, and what is said.
// It is there whenever a voice receiver is open, and the last few hundred entries can be read again.
import { live, seek, timeOf } from './clock.js';
import { listenerOf, onRefused } from './link.js';
import { isMode } from './modes.js';
import { SILENCE, grouper, linesOf } from './overs.js';
import { openMark } from './receivers.js';
import { redraw } from './settings-kit.js';
import { openSignIn } from './sign-in.js';
import { under } from './signals.js';
import { save, station, store } from './state.js';
import { forgetSpeech, onWords } from './words.js';
import { inTalk, placeAll } from './windows.js';
import { $, clamp, drag, el, mhz, small, text, toast } from './util.js';
import type { Listener } from './link.js';
import type { ModeName } from './modes.js';
import type { Grouper, Over, Said } from './overs.js';
import type { ReceiverWindow } from './windows.js';

/** Its box on the page, the receiver as long as that is there, and the letter and color it has or had. */
type Ours = { el: HTMLElement, r: ReceiverWindow | null, id: string, color: string };
/** An over of overs.ts with all that is shown of it. `known`: the name is more than a frequency. */
type Spoken = Over & Ours & { group: Grouper, mode: ModeName, band: string | undefined, name: string, known: boolean, draftAt: ClockMs, note?: undefined };
/** Why there are no captions. */
type Note = Ours & { note: string, last: SignalMs, group?: undefined, draft?: undefined };
type Turn = Spoken | Note;

const KEEP = 400, LONG_AGO = 24 * 3600_000; // entries, and milliseconds
const GONE = 12_000;      // a draft that nothing followed
const strip = $('capt'), list = strip.querySelector('.turns')!, latest = $('capnew');
let turns: Turn[] = [];
let following = true;
let groups = new WeakMap<Listener, Grouper>(); // for each receiver

/** The name of what is heard, and whether it is more than its frequency. */
function speaker(r: Listener): [name: string, known: boolean] {
  const name = r.digital && r.talker ? r.talker : under(r.f)?.name;
  return [name ?? `${mhz(r.f)} ${r.mode}`, !!name];
}
/** Of all that listens only the windows of receivers have an element. */
const isWindow = (r: Listener | undefined): r is ReceiverWindow => !!r?.el;
const time = (ms: SignalMs): string => new Date(ms).toISOString().slice(11, 19);

/** Told by words.ts about everything a receiver of ours decoded. */
onWords((id, item) => {
  const r = listenerOf(id);
  if (!isWindow(r) || item.payload.type !== 'words') return;
  let group = groups.get(r);
  if (!group) groups.set(r, group = grouper(timeOf, live));
  const [name, known] = speaker(r), { made, changed, gone } = group.take(item, r.f, r.digital ? name : null) as { made: Over[], changed: Spoken[], gone: Spoken[] }; // each becomes that below, as soon as it is made
  for (const turn of changed) {
    if (made.includes(turn)) add(Object.assign(turn, { el: el('div', 'turn'), r, group, id: r.id, color: r.color, mode: r.mode, band: station.band?.id, name, known, draftAt: 0 } satisfies Partial<typeof turn>));
    turn.draftAt = performance.now();
    tellTime(turn);
    paint(turn);
  }
  for (const turn of gone) forget(turn);
  if (known && changed.length) rename(changed, name);
  scroll();
});
/** The station's name may be known only after its first words. */
function rename(changed: Spoken[], name: string): void {
  const run = changed.at(-1)?.run, late = turns.filter((t) => t.note == null).filter((t) => t.run === run && t.name !== name && (!t.known || changed.includes(t)));
  for (const t of late) { Object.assign(t, { name, known: true } satisfies Partial<typeof t>); t.el.querySelector('.hd b')!.textContent = name; tellTime(t); }
  for (const t of late) { head(t); head(after(t)); }
}
onRefused((why, r) => {
  if (!isWindow(r)) return;
  for (const old of turns.filter((t) => t.note != null && (t.r === r || !t.r?.el.isConnected))) forget(old);
  add({ el: el('div', 'turn note'), r, id: r.id, color: r.color, note: why, last: live() });
  scroll();
});

function add(turn: Turn): void {
  const badge = text('b', turn.id, 'who');
  badge.style.setProperty('--c', turn.color);
  if (turn.note != null) {
    turn.el.append(badge, text('p', turn.note));
    if (station.role !== 'owner') { const b = text('button', 'Sign in'); b.onclick = openSignIn; turn.el.append(b); }
  } else {
    const name = el('div', 'hd'), when = el('button', 'when');
    when.title = 'Go back and hear this';
    when.onclick = () => replay(turn);
    name.append(text('b', turn.name));
    turn.el.append(badge, name, when, el('div', 'over'));
    tellTime(turn);
  }
  turns.push(turn);
  list.append(turn.el);
  const [oldest] = turns;
  if (oldest && turns.length > KEEP) forget(oldest);
  head(turn);
  strip.classList.add('some');
  showCC();
}
function forget(turn: Turn): void {
  const next = after(turn);
  turn.el.remove();
  turns = turns.filter((t) => t !== turn);
  turn.group?.forget(turn);
  head(next);
}
function tellTime(turn: Spoken): void {
  const b = turn.el.querySelector('.when')!; // made in add(), as are the other parts
  if (b.textContent === time(turn.ms) && b.ariaLabel?.includes(turn.name)) return;
  b.textContent = time(turn.ms);
  b.ariaLabel = `${time(turn.ms)}, ${turn.name}: go back and hear this`;
}
const after = (turn: Turn): Turn | undefined => turns[turns.indexOf(turn) + 1];
const alike = (a: Spoken | null | undefined, b: Spoken): boolean => !!a && a.id === b.id && a.color === b.color && a.name === b.name;
const apart = (a: Spoken | null | undefined, b: Spoken): boolean => !!a && Math.abs(b.ms - a.last) > SILENCE * 1000;
/** Whose words they are is told only when that changes, and a long silence leaves a gap. */
function head(turn: Turn | undefined): void {
  if (!turn || turn.note != null) return;
  const before = turns[turns.indexOf(turn) - 1];
  turn.el.classList.toggle('same', before?.note == null && alike(before, turn));
  turn.el.classList.toggle('later', before?.note == null && apart(before, turn));
}
/** Everything that was said goes, here and on the waterfall. */
export function forgetCaptions(): void {
  for (const turn of turns) turn.el.remove();
  turns = [];
  groups = new WeakMap();
  forgetSpeech();
  strip.classList.remove('some');
  following = true;
  scroll();
}
/** What was said a day ago goes, and what was said here doesn't keep a window that is gone. */
export function tidyCaptions(): void {
  const oldest = live() - LONG_AGO;
  for (const t of turns) { if (t.last < oldest) forget(t); else if (t.r && !t.r.el.isConnected) t.r = null; }
  if (!turns.length) { strip.classList.remove('some'); showCC(); }
}
/** Lines that stay as they were are left alone, so that what somebody has selected there stays selected. */
function paint(turn: Spoken): void {
  const spoken = (w: Said): (string | Node)[] => { if (w.sure > .45) return [w.text, ' ']; const e = text('u', w.text); e.title = 'Not sure about this word'; return [e, ' ']; };
  const box = turn.el.querySelector('.over')!, drafted = new Set(turn.draft), lines = linesOf([...turn.words, ...drafted]);
  while (box.children.length > lines.length) box.lastChild?.remove();
  lines.forEach((words, i) => {
    const sure = words.filter((w) => !drafted.has(w)), draft = words.filter((w) => drafted.has(w)).map((w) => w.text).join(' ');
    const p: Element & { is?: string } = box.children[i] ?? box.appendChild(el('p')), is = JSON.stringify([sure.map((w) => [w.text, w.sure > .45]), draft]);
    if (p.is === is) return;
    p.is = is;
    p.replaceChildren(...sure.flatMap(spoken));
    if (draft) p.append(text('i', draft));
  });
}
function scroll(): void { if (following) list.scrollTop = list.scrollHeight; latest.hidden = following; }
list.addEventListener('scroll', () => { following = list.scrollHeight - list.scrollTop - list.clientHeight < 30; latest.hidden = following; });
latest.onclick = () => { following = true; scroll(); };

function replay(turn: Spoken): void {
  if (turn.band !== station.band?.id) return toast('That was on another band. Only the band that is on now can be played again.');
  seek((live() - turn.ms) / 1000 + 1);
  if (isMode(turn.mode)) openMark({ f: turn.f, mode: turn.mode });
}
$('capcopy').onclick = async () => {
  let last: Spoken | null = null;
  const all = turns.flatMap((t) => {
    if (t.note != null || !t.words.length) return [];
    const same = alike(last, t), gap = last && (!same || apart(last, t)) ? [''] : [];
    last = t;
    // The lines of an entry stand below each other, beside its time.
    return [...gap, ...same ? [] : [t.name], ...linesOf(t.words).map((words, i) => `${i ? ' '.repeat(8) : time(t.ms)}  ${words.map((w) => w.text).join(' ')}`)];
  }).join('\n');
  if (!all) return toast('There is nothing to copy yet.');
  try { await navigator.clipboard.writeText(all); toast('Copied.'); } catch { toast('This browser did not allow copying.'); }
};
$('capx').onclick = toggleCC;

/** `voices` says whether a receiver is open that can have captions. */
export function showCC(voices = [...document.querySelectorAll('.pan.voice:not([data-nocc])')].length > 0): void {
  const has = station.features.has('captions'), on = has && store.captions && voices && !inTalk(); // there the lanes have the same words
  $('cc').hidden = !has;
  $('cc').setAttribute('aria-pressed', has && store.captions);
  if (strip.hidden !== on) return;
  strip.hidden = !on;
  if (on) tell(store.captionLines); else placeAll();
  scroll();
}
export function toggleCC(): void {
  store.captions = !store.captions;
  save();
  showCC();
  redraw();
  if (store.captions && strip.hidden) toast('Captions are on. They appear when a voice receiver is open.');
}
/** Drafts that nothing followed fade away. */
export function drawCaptions(): void {
  showCC();
  for (const t of turns) {
    if (!t.draft || performance.now() - t.draftAt < GONE) continue;
    t.draft = null;
    if (t.words.length) paint(t); else forget(t);
  }
}

// ---------- one line, or all of it ----------
/** One line lies on the waterfall. Pressed, all that was said takes a strip of its own below it. */
function tell(all: boolean): void {
  store.captionLines = !!all;
  strip.classList.toggle('line', !all);
  document.documentElement.classList.toggle('captioned', !!all);
  $('capline').hidden = !!all;
  $('capline').setAttribute('aria-expanded', !!all);
  if (all) size(store.captionRoom);
  following = true;
  scroll();
  placeAll(); // the windows keep clear of the line
}
/** The same, chosen in the settings. */
export function applyLines(all: boolean): void { if (!strip.hidden) tell(all); }
$('capline').onclick = () => { tell(true); save(); if ($('capline').matches(':focus-visible')) $('capless').focus(); };
$('capless').onclick = () => { tell(false); save(); };

// ---------- its height ----------
const usual = (): number => innerHeight < 640 ? 84 : small.matches ? 212 : 148; // on a phone its buttons stand above it
function size(px: number): number {
  const tall = clamp(px > 0 ? px : usual(), 60, Math.max(60, innerHeight * .5));
  document.documentElement.style.setProperty('--cap', `${Math.round(tall)}px`);
  return tall;
}
const grip = $('capgrip'), shape = (px: number) => { store.captionRoom = size(px); scroll(); save(); };
drag(grip, () => ({ px: strip.clientHeight }), (s, dx, dy) => shape(s.px - dy), () => {});
grip.ondblclick = () => { store.captionRoom = -1; size(-1); save(); };
grip.onkeydown = (e) => { const d = e.key === 'ArrowUp' ? 12 : e.key === 'ArrowDown' ? -12 : 0; if (d) { e.preventDefault(); shape(strip.clientHeight + d); } };
addEventListener('resize', () => { if (!strip.hidden) { size(store.captionRoom); scroll(); } });
