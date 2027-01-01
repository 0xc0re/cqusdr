// Conversations: every signal on the band as a row with its trace and its text, see talk-list.ts. Voices by themselves
// have a lane each, and that is what is here: time runs sideways, bars tell how loud it was, and the words our receivers
// read stand where they were said. The line is what one hears now.
import { isOn, listen } from './audio.js';
import { showCC } from './captions.js';
import { isLive, isPaused, keeps, live, playhead, seek } from './clock.js';
import { takeReleased, takeTouched } from './history.js';
import { FAR, allLanes, forgetLanes, signalOf } from './lanes.js';
import { FULL, LOW, STEP, earFor, forgetLoud, lastLoud, loudest } from './loud.js';
import { VOICE, familyOf, modeName } from './families.js';
import { stopFollowing, follower } from './follow-along.js';
import { alwaysHere, forgetOnAir, isReal, lastHeard, learnAlways, onAir, refresh, secondsSince } from './on-air.js';
import { openSettings, isOpen as settingsAreOpen } from './open-settings.js';
import { isOpenAt, openSignal, pick, receivers, selected } from './receivers.js';
import { forgetSaid, saidNear, saidSoFar, tidySaid, whyNoWords } from './said.js';
import { openSignIn } from './sign-in.js';
import { listed } from './signals.js';
import { isOwner, station, theBand } from './state.js';
import { drawBar, fits, forgetBar, goFind, isNarrow, isTyping, narrowed, only, setupBar, showAll } from './talk-bar.js';
import { drawList, focusList, forgetList, isEmpty, setupList, showList, stepList, tendList } from './talk-list.js';
import { trace } from './tones.js';
import { drawTime } from './timeline.js';
import { center, inView, isGliding, redraw, wantBand } from './view.js';
import { whileMoving } from './windows.js';
import { $, calm, clamp, coarse, el, hit, mhz, small, text, toast } from './util.js';
import type { Ear } from './loud.js';
import type { Lane } from './lanes.js';
import type { SaidOver, SaidWord } from './said.js';

/** What somebody can do about it: the name of a button, and what that does. */
type Act = [name: string, go: () => void];
/** What is on the screen for a lane. */
type View = {
  l: Lane, el: HTMLElement, who: HTMLButtonElement, track: HTMLElement, clip: HTMLElement, bars: HTMLElement, run: HTMLElement,
  freq: HTMLElement, mode: HTMLElement, hint: HTMLElement, name: HTMLElement, state: HTMLElement,
  /** On a phone the latest words, and the over they are from. */
  said: HTMLButtonElement | null, latest: SaidOver | null,
  /** Why there are no words, as an element and in words. `once`: there were some. */
  none: HTMLElement | null, told: string, once: boolean,
  /** The overs by their keys, and the canvases with bars by their numbers. */
  blocks: Map<number, Block>, tiles: Map<number, Tile>,
  ear: Ear, loudAt: SignalMs, color: string, is: string,
  /** It wasn't told yet whether it is quiet. */
  fresh: boolean,
};
/** An over on the screen, and what of it is there: where it begins, how wide it is, and the first `n` of the words. */
type Block = { e: HTMLButtonElement, t: HTMLElement, o: SaidOver, at: SignalMs, w: number, is: string, words: SaidWord[] | null, n: number, letters: number };
/** Some of the bars. `done` has a 1 for each that is drawn. */
type Tile = { e: HTMLCanvasElement, c: CanvasRenderingContext2D, done: Uint8Array };

const MOST = 12, MOST_ROWS = 40;              // lanes, and voices while each has only a row
const SPANS = { wide: 27, narrow: 72 }, SHORT = 8, LONG = 240; // seconds from the left edge to the line, at first and at the ends
const LEAST_PACE = 34;                        // pixels for a second at first, so that words have room on a middling screen
const NAMES = 184, ROOM = 270;                // pixels: the names at the left, and beside the line for words that just came
const TILE = 512, THIN = 3, TALL = 26;        // pixels: a canvas with bars, a bar and its gap at least, and how high they are
const HANG = 1500;                            // milliseconds through which somebody is still talking
const BUDGET = 5;                             // milliseconds of a frame for bars that are missing
const LEAST_BLOCK = 250, GROWS = 125, LETTER = 7.4, LINES = 3; // pixels: a block widens in steps, or its words would hop from line to line
const UNDER_HAND = 1500, UNDER_KEYS = 6000;   // milliseconds after a hand or a key, while no lane comes or goes
const TAIL = 220;                             // letters of the latest words on a phone

const root = document.documentElement, box = $('talk'), list = box.querySelector<HTMLElement>('.lanes')!, axis: HTMLElement & { past?: boolean } = box.querySelector<HTMLElement>('.axis')!, foot = box.querySelector<HTMLElement>('.foot')!, note = foot.querySelector('span')!, choice = foot.querySelector('button')!, nobody = box.querySelector<HTMLElement>('.nobody')!; // `!` here and below is for what index.html has in it
let on = false, byRow = false, stale = true, narrow = false, arrives = false, more = 0;
let shown: SignalMs = 0, drawnAt: ClockMs = 0, tickAt: ClockMs = 0, tendAt: ClockMs = 0, wordsAt = -1, handAt: ClockMs = -Infinity, keyAt: ClockMs = -Infinity, holds = false;
let span = { ...SPANS }, chose = false; // seconds, and whether somebody chose them
let zero: SignalMs = 0, pace = 1, edge = 0, room = 0, many = 1, bar = 1, across = 0, moved = NaN; // `many` steps make one bar
const views = new Map<Lane, View>(); // lane -> what is on the screen for it

export const isShown = (): boolean => on;
export function showTalk(want: boolean): void {
  if (want === on) return;
  on = want;
  whileMoving(() => root.classList.toggle('talk', on));
  box.hidden = !on;
  wantBand(on);
  showCC();
  if (on) { stale = arrives = true; shown = playhead(); tendAt = tickAt = 0; return; }
  clear();
  showList(false);
  forgetLanes();
  forgetOnAir();
  redraw();
}
/** Another band: other people. */
export function forgetTalk(): void { clear(); forgetList(); forgetLanes(); forgetOnAir(); forgetSaid(); forgetBar(); tendAt = 0; }
function clear(): void { for (const v of views.values()) v.el.remove(); views.clear(); }
setInterval(tidySaid, 5000);

// ---------- once in each frame ----------
/** Draws what has changed. False while another view is shown. */
export function drawTalk(now: ClockMs): boolean {
  if (!on) return false;
  const released = takeReleased(now), touched = takeTouched(), passed = clamp(now - drawnAt, 0, 250);
  drawnAt = now;
  if (byRow !== (only() !== VOICE)) arrangeBy(!byRow);
  if (byRow) {
    shown = playhead();
    if (now - tendAt > 500) { tendAt = now; tend(now); }
    drawList(now, released, touched);
    return true;
  }
  if (stale) layOut();
  if (!pace) return true;
  go(passed);
  if (released) for (const v of views.values()) forgetBars(v, -Infinity); else if (touched >= 0) for (const v of views.values()) forgetBars(v, Math.floor(touched / 2));
  if (now - tendAt > 500) { tendAt = now; tend(now); }
  if (calm.matches ? now - tickAt > 1000 : true) move();
  if (now - tickAt > (calm.matches ? 1000 : STEP) || released || wordsAt !== saidSoFar()) { tickAt = now; wordsAt = saidSoFar(); for (const v of views.values()) drawWords(v); }
  const end = performance.now() + BUDGET;
  for (const v of views.values()) if (!drawBars(v, end)) break;
  return true;
}
/** All signals as rows, or the voices in lanes. */
function arrangeBy(rows: boolean): void {
  byRow = rows;
  clear();
  box.classList.toggle('byrow', byRow);
  list.hidden = byRow;
  stale = arrives = true;
  shown = playhead();
  tendAt = 0;
}
/** Going to another moment is a short ride, so that one sees where to. */
function go(passed: number): void {
  const want = playhead(), off = want - shown;
  if (calm.matches || Math.abs(off) > span[narrow ? 'narrow' : 'wide'] * 2000) { shown = want; return; }
  shown += isPaused() ? 0 : passed;
  const left = want - shown;
  shown = Math.abs(left) < .5 ? want : shown + left * (1 - Math.exp(-passed / 130));
}

// ---------- how much time there is on the screen ----------
function layOut(): void {
  if (narrow !== small.matches) { narrow = small.matches; clear(); }
  across = list.clientWidth;
  const W = across - (narrow ? 28 : NAMES);
  if (W < 60) { pace = 0; return; }
  stale = false;
  room = narrow ? 0 : Math.round(clamp(W * .21, 110, ROOM));
  edge = W - room;
  // By default words have room to be read; a hand may ask for more time than that.
  if (!chose) span.wide = Math.min(SPANS.wide, Math.max(SHORT, edge / LEAST_PACE));
  pace = edge / span[narrow ? 'narrow' : 'wide'];
  many = 1;
  while (many * STEP / 1000 * pace < THIN) many *= 2;
  bar = many * STEP / 1000 * pace;
  zero = Math.floor(shown / 1000) * 1000;
  box.style.setProperty('--room', `${room}px`);
  moved = NaN;
  for (const v of views.values()) { dropTiles(v); for (const b of v.blocks.values()) b.at = b.w = NaN; }
  drawAxis();
  tickAt = 0;
}
const xOf = (ms: SignalMs): number => (ms - zero) / 1000 * pace;
function move(): void {
  const x = Math.round((edge - xOf(shown)) * 10) / 10;
  if (x === moved) return;
  moved = x;
  if (Math.abs(x) > 1e6) { stale = true; return; }
  for (const v of views.values()) v.run.style.transform = v.bars.style.transform = `translateX(${x}px)`;
}
function drawAxis(): void {
  const parts: HTMLElement[] = [], step = [1, 2, 5, 10, 15, 30, 60, 120].find((s) => s * pace >= 96) ?? 120, past = !isLive();
  axis.past = past;
  if (narrow) return axis.replaceChildren();
  const put = (words: string, x: number, cls?: string) => { const e = text('span', words, cls); e.style.left = `${NAMES + x}px`; parts.push(e); };
  for (let s = step; edge - s * pace > 34; s += step) put(`${s < 60 || s % 60 ? `${s} s` : `${s / 60} min`} ${past ? 'before' : 'ago'}`, edge - s * pace);
  put(past ? 'You hear' : 'Now', edge, 'now');
  axis.replaceChildren(...parts);
}
/** Show `by` times as much time. */
function stretch(by: number): void {
  const key = narrow ? 'narrow' : 'wide';
  span[key] = clamp(span[key] * by, SHORT, LONG);
  chose = true;
  stale = true;
  for (const [b, end] of [[$('tless'), SHORT], [$('tmore'), LONG]] satisfies [HTMLButtonElement, number][]) b.disabled = span[key] === end;
}

// ---------- the lanes ----------
/** Whether a hand or the keyboard is on them, so that nothing may move away under it. */
const isHeld = (now: ClockMs): boolean => holds || now - handAt < UNDER_HAND || now - keyAt < UNDER_KEYS && !!list.querySelector(':focus-visible');
/** Nothing comes from the radio, so nobody can tell who is quiet. */
const isDeaf = (): boolean => ['cut', 'silent', 'waiting'].includes(root.dataset.line ?? '');

/** Twice a second: who is there, and what is said about it. */
function tend(now: ClockMs): void {
  const held = !byRow && isHeld(now);
  learnAlways();
  showList(byRow);
  if (!isDeaf()) more = refresh(receivers, byRow ? MOST_ROWS : MOST, held);
  if (byRow) {
    drawBar(tendList(now, isDeaf()));
    nobody.hidden = !isEmpty();
    if (isEmpty()) tellNobody();
    return tellFoot();
  }
  drawBar(counted());
  const all = allLanes();
  for (const [l, v] of views) if (!all.includes(l)) {
    const beside = all[Math.max(0, [...list.children].indexOf(v.el) - 1)];
    if (v.el.contains(document.activeElement)) (beside && views.get(beside) || v).who.focus({ preventScroll: true });
    v.el.remove();
    views.delete(l);
  }
  all.forEach((l, i) => {
    const v = views.get(l) ?? show(l);
    // Only one that is new or was tuned elsewhere goes to another place.
    if (list.children[i] !== v.el) list.insertBefore(v.el, list.children[i] ?? null);
  });
  for (const v of views.values()) tell(v, held);
  if (axis.past !== !isLive()) drawAxis();
  // What one listens to is in sight when the view opens.
  if (arrives && all.length) { arrives = false; const mine = all.find((l) => l.r === selected) ?? all.find((l) => l.r); reveal(mine && views.get(mine)?.el); }
  for (const v of views.values()) v.el.hidden = isNarrow() && !fits(...wordsOf(v.l));
  nobody.hidden = [...views.values()].some((v) => !v.el.hidden);
  if (!nobody.hidden) tellNobody();
  tellFoot();
}
function counted(): Map<string, number> {
  const there = new Map<string, number>();
  for (const r of onAir()) if (isReal(r)) there.set(r.family, (there.get(r.family) ?? 0) + 1);
  return there;
}
function wordsOf(l: Lane): [last: string, all: string] {
  const overs = saidNear(l.f, FAR).map((o) => o.words.map((w) => w.text).join(' '));
  return [overs.at(-1) ?? '', `${l.name ?? ''} ${overs.join(' ')}`];
}
/** Scroll the lanes, and nothing around them, until one is in sight. */
function reveal(e: HTMLElement | null | undefined): void {
  if (!e) return;
  const top = e.offsetTop, low = top + e.offsetHeight;
  if (top < list.scrollTop) list.scrollTop = top; else if (low > list.scrollTop + list.clientHeight) list.scrollTop = low - list.clientHeight;
}
const put = (e: HTMLElement, words: string): void => { if (e.textContent !== words) e.textContent = words; };

function show(l: Lane): View {
  const v: View = { l, el: el('div', 'lane'), who: el('button', 'who'), track: el('div', 'track'), clip: el('div', 'loud'), bars: el('div', 'run'), run: el('div', 'run'), said: null, none: null, blocks: new Map(), tiles: new Map(), ear: earFor(l), loudAt: -Infinity, latest: null, color: '', told: '', is: '', once: false, fresh: true, freq: text('b', ''), mode: el('s'), hint: el('i'), name: el('small'), state: el('small') };
  v.el.setAttribute('role', 'listitem');
  v.who.append(v.freq, v.mode, v.hint, v.name, v.state);
  v.who.onclick = () => hear(l);
  v.clip.append(v.bars);
  v.track.append(v.clip, v.run);
  v.el.append(v.who, v.track);
  if (narrow) { v.said = el('button', 'latest'); v.said.hidden = true; v.said.title = 'Hear this again'; v.said.onclick = () => { if (v.latest) replay(l, v.latest); }; v.el.append(v.said); }
  views.set(l, v);
  if (Number.isFinite(moved)) v.run.style.transform = v.bars.style.transform = `translateX(${moved}px)`;
  return v;
}

function tell(v: View, held: boolean): void {
  const { l } = v, { r } = l, now = shown;
  put(v.freq, mhz(r ? r.f : Math.round(l.f * 10) / 10));
  put(v.hint, r ? r.id : 'Listen');
  const about = r ? `Receiver ${r.id} is here` : 'Listen to it with a receiver of your own';
  if (v.who.title !== about) v.who.title = about;
  put(v.mode, l.mode);
  put(v.name, l.name ?? '');
  v.loudAt = lastLoud(v.ear, now);
  const quiet = Math.round((now - v.loudAt) / 1000), talks = now - v.loudAt < HANG;
  const state = isDeaf() ? 'No signal' : talks ? 'Talking' : !Number.isFinite(quiet) ? 'Quiet' : quiet < 60 ? `Quiet for ${Math.max(1, quiet)} s` : `Quiet for ${Math.floor(quiet / 60)} min`;
  put(v.state, r?.mute ? `${state}, muted` : state);
  const color = r ? r.color : `rgb(${trace})`;
  if (color !== v.color) { v.color = color; v.el.style.setProperty('--c', color); dropTiles(v); }
  const words = tellNone(v), seen = v.loudAt > now - span[narrow ? 'narrow' : 'wide'] * 1000 || v.blocks.size > 0;
  v.el.classList.toggle('named', !!l.name);
  v.el.classList.toggle('on', !!r);
  v.el.classList.toggle('talks', talks && !isDeaf());
  v.el.classList.toggle('worded', v.blocks.size > 0 || !!words);
  if (!held || v.fresh) v.el.classList.toggle('quiet', !seen && !words && !isDeaf());
  v.fresh = false;
}
/** Why an open one has no words. Those who have none open are asked to listen by their name already. */
function tellNone(v: View): string {
  const { l, l: { r } } = v, why = r ? whyNoWords(r) : '';
  let words = '', act: Act | null = null;
  if (!r || (narrow ? v.latest : v.blocks.size) && !why) words = '';
  else if (!station.features.has('captions')) words = ''; // said once, below
  else if (r.nocc) { words = `Captions are off for receiver ${r.id}.`; act = ['Turn them on', () => { r.acts.captions(); tendAt = 0; }]; }
  else if (why) { words = why; if (station.role !== 'owner') act = ['Sign in', openSignIn]; }
  else if (why === null) words = 'Captions appear here if they are allowed on this frequency.';
  else if (!v.once) words = 'Captions appear here a few seconds after someone speaks.';
  if (v.blocks.size || v.latest) v.once = true;
  if (v.told === words) return words;
  v.told = words;
  v.none?.remove();
  v.none = null;
  if (!words) return words;
  v.none = el('p', 'none');
  v.none.append(text('span', words));
  if (act) { const b = text('button', act[0]); b.onclick = act[1]; v.none.append(b); }
  v.el.append(v.none);
  return words;
}
/** Why there is nothing to see: what is looked for, where, and what was there last. */
function tellNobody(): void {
  const band = station.band?.name ?? '', [head, next, act] = whyNobody(band), back = nobody.querySelectorAll('button')[1]!;
  put(nobody.querySelector('b')!, head);
  put(nobody.querySelector('p')!, next);
  back.hidden = !act;
  if (act) { put(back, act[0]); back.onclick = act[1]; }
}
const listOf = (all: string[]): string => all.length > 1 ? `${all.slice(0, -1).join(', ')} and ${all.at(-1)}` : all.join('');
function whyNobody(band: string): [head: string, next: string, act?: Act | null] {
  if (isDeaf()) return ['Nothing comes from the radio.', 'It goes on by itself when the signal is back. You can still go back in time.'];
  const there = [...counted().values()].reduce((a, n) => a + n, 0);
  if (there && (isNarrow() || byRow && only())) return [`None of ${there} ${there === 1 ? 'signal' : 'signals'} on ${band} match`, narrowed(), ['Show all signals', showAll]];
  if (!listed()) return [`Looking for signals on ${band}.`, 'This takes a few seconds.'];
  if (!byRow) return [isLive() ? `Nobody is talking on ${band} right now.` : `Nobody was talking on ${band} then.`, 'Voices get a lane here as soon as they begin. The waterfall shows what else is on the band, or choose another band above.'];
  const { lo, hi } = theBand(), at = (f: Khz) => (f / 1000).toFixed(3), last = lastHeard(), places = new Map<string, string[]>();
  for (const { decoder, f } of alwaysHere() ?? []) if (familyOf(decoder)) places.set(modeName(decoder), [...places.get(modeName(decoder)) ?? [], at(f)]);
  const reads = [...places].map(([name, all]) => `${name} at ${listOf([...new Set(all)])}`), long = (s: number) => s < 90 ? `${Math.round(s)} s` : `${Math.round(s / 60)} minutes`, when = last && long(secondsSince(last.ms));
  return [isLive() ? `Nobody is on ${band}` : `Nobody was on ${band} then`, [
    `Listening from ${at(lo)} to ${at(hi)} MHz for voice and Morse${reads.length ? `, and decoding ${listOf(reads)} MHz` : ''}.`,
    last && `The last signal was ${last.name} on ${(last.f / 1000).toFixed(5)} MHz, ${when} ago${last.snr == null ? '' : ` at ${Math.round(last.snr)} dB`.replace('-', '−')}.`,
  ].filter(Boolean).join(' '), last && isLive() && keeps(last.ms - 10_000) ? [`Go back ${when}`, () => { seek(secondsSince(last.ms) + 10); drawTime(); }] : null];
}
function tellFoot(): void {
  const words: string[] = [], always = alwaysHere();
  if (more > 0) words.push(byRow ? `${more} more ${more === 1 ? 'voice is' : 'voices are'} on the air. These are the ${allLanes().length} most active.` : `${more} more ${more === 1 ? 'is' : 'are'} on the air. These are the ${allLanes().length} most active.`);
  if (!byRow && allLanes().length && !station.features.has('captions')) words.push('This station has no captions now, so voices have no words here.');
  const other = byRow && always && !always.some((a) => familyOf(a.decoder)) ? [...new Set(always.map((a) => modeName(a.decoder)))] : null;
  if (other) words.push(other.length ? `In the background this station decodes only ${listOf(other)} on ${theBand().name}, and no conversations.` : `This station decodes nothing in the background on ${theBand().name}.`, 'Signals have text once a receiver reads them.');
  put(note, words.join(' '));
  choice.hidden = !other || !isOwner();
  foot.hidden = !words.length;
}

/** Listen there: with the receiver that is there already, or as a click on the waterfall would. */
function hear(l: Lane): void {
  if (!isOn()) listen(true);
  if (l.r) { if (l.r.icon) l.r.acts.restore(); if (l.r.mute) l.r.acts.mute(); pick(l.r); } else openSignal(signalOf(l), true);
  // The waterfall may show another part of the band. It goes there too, or the line would be missing on the way back.
  const f = l.r?.f ?? signalOf(l).f;
  if ((isGliding() || !inView(f)) && isOpenAt(f)) center(f);
  tendAt = 0;
}
/** From its first word on. */
function replay(l: Lane, block: SaidOver): void {
  if (!keeps(block.start)) return toast('That is too long ago. The station does not keep it any more.');
  seek((live() - block.start) / 1000 + .6);
  hear(l);
  drawTime();
}

// ---------- how loud it was ----------
function forgetBars(v: View, from: number): void {
  forgetLoud(v.ear, from);
  for (const [k, t] of v.tiles) { const first = k * t.done.length, a = Math.max(0, Math.floor(from / many) - first); if (a < t.done.length) t.done.fill(0, a); }
}
function dropTiles(v: View): void { for (const t of v.tiles.values()) t.e.remove(); v.tiles.clear(); }

/** Draw the bars that are missing, the newest first. False when the time for it is up. */
function drawBars(v: View, end: ClockMs): boolean {
  const each = Math.ceil(TILE / bar), last = Math.floor(shown / STEP / many) - 1, first = Math.floor((shown - edge / pace * 1000) / STEP / many);
  for (const [k, t] of v.tiles) if ((k + 1) * each < first || k * each > last + each) { t.e.remove(); v.tiles.delete(k); }
  for (let j = last, n = 0; j >= first; j--) {
    const k = Math.floor(j / each), i = j - k * each, t = v.tiles.get(k) ?? tile(v, k, each);
    if (t.done[i]) continue;
    const most = loudest(v.ear, j * many, many);
    t.done[i] = 1;
    const x = i * bar, w = Math.max(1, bar - 1), h = most > LOW ? 2 + clamp((most - LOW) / FULL, 0, 1) * (TALL - 4) : 1;
    t.c.clearRect(x, 0, bar, TALL);
    if (!Number.isNaN(most)) { t.c.globalAlpha = most > LOW ? 1 : .3; t.c.fillRect(x, TALL - h, w, h); }
    if (++n % 16 === 0 && performance.now() > end) return false;
  }
  return true;
}
function tile(v: View, k: number, each: number): Tile {
  const e = el('canvas'), dense = Math.min(2, devicePixelRatio || 1), wide = Math.ceil(each * bar);
  e.width = Math.ceil(wide * dense);
  e.height = TALL * dense;
  e.style.cssText = `left:${xOf(k * each * many * STEP)}px;width:${wide}px`;
  e.setAttribute('aria-hidden', true);
  const c = e.getContext('2d')!, t: Tile = { e, c, done: new Uint8Array(each) };
  c.setTransform(dense, 0, 0, dense, 0, 0); // every browser of today has it
  c.fillStyle = v.color || '#fff';
  v.bars.append(e);
  v.tiles.set(k, t);
  return t;
}

// ---------- the words ----------
function drawWords(v: View): void {
  const { l } = v, all = saidNear(l.f, FAR), oldest = shown - edge / pace * 1000;
  let i = all.findLastIndex((o) => o.start <= shown);
  if (narrow) return drawLatest(v, all, i, oldest);
  const there = new Set<number>();
  // A short one is wider than its time, so it may reach in from the left.
  for (let next = Infinity, o; (o = all[i]) && Math.max(o.end, o.start + LEAST_BLOCK / pace * 1000) > oldest; next = o.start, i--) {
    there.add(o.key);
    let b = v.blocks.get(o.key);
    if (!b) v.blocks.set(o.key, b = block(v, o));
    b.o = o;
    // The newest may be wider than its time, up to the edge of the screen: who talks fast needs that to be read.
    const long = (Math.min(shown, o.end) - o.start) / 1000 * pace, needs = b.letters * LETTER / LINES + 20, till = next === Infinity ? (shown - o.start) / 1000 * pace + room - 6 : (next - o.start) / 1000 * pace - 8;
    const w = Math.max(16, Math.min(Math.max(LEAST_BLOCK, Math.ceil(Math.max(long, next === Infinity ? needs : 0) / GROWS) * GROWS), till));
    if (b.at !== o.start) b.e.style.left = `${xOf(b.at = o.start)}px`;
    if (!(Math.abs(b.w - w) < 1)) b.e.style.width = `${b.w = w}px`;
    write(b, o);
  }
  for (const [key, b] of v.blocks) if (!there.has(key)) { if (b.e === document.activeElement) v.who.focus({ preventScroll: true }); b.e.remove(); v.blocks.delete(key); }
}
function block(v: View, o: SaidOver): Block {
  const b: Block = { e: el('button', 'over'), t: el('span'), o, at: NaN, w: 0, is: '', words: null, n: 0, letters: 0 };
  b.e.append(b.t);
  b.e.tabIndex = -1; // the arrow keys go there from the lane's name
  b.e.onclick = () => replay(v.l, b.o);
  // In the order of time, also for whoever hears the page.
  v.run.insertBefore(b.e, [...v.blocks.values()].filter((q) => q.o.start > o.start).sort((p, q) => p.o.start - q.o.start)[0]?.e ?? null);
  return b;
}
const clock = (ms: SignalMs): string => new Date(ms).toISOString().slice(11, 19);
function write(b: Block, o: SaidOver): void {
  const n = o.words.findLastIndex((w) => w.ms <= shown) + 1;
  if (b.words === o.words && b.n === n) return;
  Object.assign(b, { words: o.words, n } satisfies Partial<typeof b>);
  const words = o.words.slice(0, n), is = words.map((w) => w.text + (w.draft ? 1 : 0)).join(' ');
  b.e.classList.toggle('now', n < o.words.length || !!words.at(-1)?.draft);
  if (b.is === is) return;
  b.is = is;
  b.t.replaceChildren(...spoken(words));
  const all = words.map((w) => w.text).join(' ');
  b.letters = all.length;
  b.e.title = all;
  b.e.setAttribute('aria-label', `Hear again from ${clock(o.start)}: ${all}`);
}
/** Always text, never markup. What the recognizer doubted, and what may still change, looks so. */
const spoken = (words: SaidWord[]) => words.flatMap((w): (string | Node)[] => {
  if (!w.draft && w.sure > .45) return [w.text, ' '];
  return [text(w.draft ? 'em' : 'u', w.text), ' '];
});
/** On a phone the latest words stand below the bars. Right after they began, those before are still worth reading. */
function drawLatest(v: View, all: SaidOver[], i: number, oldest: SignalMs): void {
  const heard = (o: SaidOver) => o.words.filter((w) => w.ms <= shown);
  const { said } = v, before = all[i - 1];
  if (!said) return;
  let o = all[i], words = o ? heard(o) : [];
  if (words.length < 3 && before && before.end > shown - 8000) { o = before; words = heard(o); }
  if (o && o.end < Math.min(oldest, shown - 60_000)) o = undefined;
  v.latest = o ?? null;
  said.hidden = !o;
  if (!o) return;
  let long = 0, from = words.length;
  while (from && long < TAIL) long += (words[--from]?.text.length ?? 0) + 1;
  const last = words.slice(from), is = `${o.key} ${from} ${last.map((w) => w.text + (w.draft ? 1 : 0)).join(' ')}`;
  if (v.is === is) return;
  v.is = is;
  said.replaceChildren(...(from ? ['… '] : []), ...spoken(last));
  said.setAttribute('aria-label', `Hear again from ${clock(o.start)}: ${last.map((w) => w.text).join(' ')}`);
}

// ---------- hands and keys ----------
/** For keys that mean something here wherever the keyboard is, but for a field, a menu or a window over the page. */
function onKey(e: KeyboardEvent): void {
  if (!on || e.ctrlKey || e.metaKey || e.altKey || isTyping(e) || settingsAreOpen() || root.classList.contains('wholly') || !$('hello').hidden) return;
  const t = hit(e), bare = t === document.body, here = bare || box.contains(t);
  if (e.key === '/') { e.preventDefault(); e.stopPropagation(); return goFind(); }
  if (e.key === 'Escape' && (here || follower()?.el.contains(t)) && !document.querySelector('.bar details[open]:not(#views),#dock details[open]')) {
    if (!stopFollowing()) return;
    e.preventDefault();
    e.stopPropagation();
    tendAt = 0;
    if (byRow) focusList();
  } else if (byRow && (bare || t?.closest('.rows')) && stepList(e.key)) e.preventDefault();
}
export function setupTalk(toWaterfall: () => void): void {
  const again = () => { tendAt = 0; };
  setupBar(again, () => { if (byRow) focusList(); else list.querySelector<HTMLElement>('.who')?.focus({ preventScroll: true }); });
  setupList(again);
  choice.onclick = () => openSettings('decode');
  document.addEventListener('keydown', onKey, true);
  $('tmore').onclick = () => stretch(1.6);
  $('tless').onclick = () => stretch(1 / 1.6);
  nobody.querySelector('button')!.onclick = toWaterfall;
  new ResizeObserver(() => { if (list.clientWidth !== across) stale = true; }).observe(list);
  for (const size of [small, coarse]) size.addEventListener('change', () => { stale = true; });
  box.addEventListener('wheel', (e) => {
    if (byRow) return; // the rows scroll by themselves
    const scrolls = list.scrollHeight > list.clientHeight + 1 && list.contains(hit(e));
    if (!e.ctrlKey && (scrolls || !e.deltaY)) return;
    e.preventDefault();
    const lines = e.deltaMode === 1 ? 30 : 1;
    // Fingers on a pad that pinch come as small steps with Ctrl.
    stretch(1.0018 ** clamp(e.deltaY * lines * (e.ctrlKey && Math.abs(e.deltaY) < 50 ? 5 : 1), -300, 300));
  }, { passive: false });
  const fingers = new Map<number, { x: number, y: number }>();
  let pinch: { apart: number, span: number } | null = null;
  const apart = () => { const [a, b] = [...fingers.values()]; return Math.max(20, a && b ? Math.hypot(a.x - b.x, a.y - b.y) : 0); };
  box.addEventListener('pointerdown', (e) => {
    holds = true;
    if (e.pointerType !== 'touch') return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    pinch = fingers.size === 2 ? { apart: apart(), span: span[narrow ? 'narrow' : 'wide'] } : null;
  });
  box.addEventListener('pointermove', (e) => {
    if (list.contains(hit(e))) handAt = performance.now();
    if (!fingers.has(e.pointerId)) return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pinch && fingers.size === 2 && !byRow) stretch(pinch.span * pinch.apart / apart() / span[narrow ? 'narrow' : 'wide']);
  });
  for (const kind of ['pointerup', 'pointercancel'] as const) addEventListener(kind, (e) => { fingers.delete(e.pointerId); if (!fingers.size) holds = false; if (fingers.size < 2) pinch = null; }, true);
  box.addEventListener('keydown', (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    keyAt = performance.now();
    const by = e.key === '+' || e.key === '=' ? 1 / 1.6 : e.key === '-' ? 1.6 : 0;
    if (by && !byRow && !isTyping(e)) { e.preventDefault(); return stretch(by); }
    const all = [...views.values()].sort((a, b) => a.l.f - b.l.f), i = all.findIndex((q) => q.el.contains(hit(e))), v = all[i];
    if (!v) return;
    const seen = [...v.run.querySelectorAll('button')], k = seen.findIndex((b) => b === e.target);
    const ways: Record<string, () => HTMLElement | null | undefined> = {
      ArrowUp: () => all[i - 1]?.who, ArrowDown: () => all[i + 1]?.who, Home: () => v.who, End: () => seen.at(-1),
      ArrowRight: () => seen[k + 1], ArrowLeft: () => k < 0 ? null : seen[k - 1] ?? v.who,
    }, to = ways[e.key];
    if (!to) return;
    e.preventDefault();
    const next = to();
    next?.focus({ preventScroll: true });
    if (next === all[i - 1]?.who || next === all[i + 1]?.who) reveal(next?.parentElement);
  });
}
