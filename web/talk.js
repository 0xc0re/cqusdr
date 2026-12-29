// Conversations: a lane for each voice and each Morse signal, with time running sideways. Bars tell how loud it
// was, and the words our receivers read stand where they were said. The line is what one hears now.
import { isOn, listen } from './audio.js';
import { showCC } from './captions.js';
import { isLive, isPaused, keeps, live, playhead, seek } from './clock.js';
import { NOISE, sampleRow, takeReleased, takeTouched } from './history.js';
import { allLanes, farOf, follow, forgetLanes, signalOf } from './lanes.js';
import { isOpenAt, openSignal, pick, receivers, selected } from './receivers.js';
import { forgetSaid, saidNear, saidSoFar, tidySaid, whyNoWords } from './said.js';
import { openSignIn } from './sign-in.js';
import { listed } from './signals.js';
import { station } from './state.js';
import { BYTES_PER_DB, trace } from './tones.js';
import { drawTime } from './timeline.js';
import { center, inView, isGliding, redraw, wantBand } from './view.js';
import { whileMoving } from './windows.js';
import { $, calm, clamp, coarse, el, mhz, small, text, toast } from './util.js';

const MOST = 12;                              // lanes
const SPANS = { wide: 27, narrow: 72 }, SHORT = 8, LONG = 240; // seconds from the left edge to the line, at first and at the ends
const LEAST_PACE = 34;                        // pixels for a second at first, so that words have room on a middling screen
const NAMES = 184, ROOM = 270;                // pixels: the names at the left, and beside the line for words that just came
const STEP = 100;                             // milliseconds for which one loudness is worked out: two rows of the waterfall
const KEPT = 4096;                            // of them, which is more than the longest view
const TILE = 512, THIN = 3, TALL = 26;        // pixels: a canvas with bars, a bar and its gap at least, and how high they are
const LOW = 4, FULL = 26, LOUD = 6;           // dB: what noise alone reaches, what fills a bar beyond that, and what counts as heard
const HANG = 1500;                            // milliseconds through which somebody is still talking
const BUDGET = 5;                             // milliseconds of a frame for bars that are missing
const LEAST_BLOCK = 250, GROWS = 125, LETTER = 7.4, LINES = 3; // pixels: a block widens in steps, or its words would hop from line to line
const UNDER_HAND = 1500, UNDER_KEYS = 6000;   // milliseconds after a hand or a key, while no lane comes or goes
const TAIL = 220;                             // letters of the latest words on a phone

const box = $('talk'), list = box.querySelector('.lanes'), axis = box.querySelector('.axis'), foot = box.querySelector('.foot'), nobody = box.querySelector('.nobody');
let on = false, stale = true, narrow = false, arrives = false, more = 0;
let shown = 0, drawnAt = 0, tickAt = 0, tendAt = 0, wordsAt = -1, handAt = -Infinity, keyAt = -Infinity, holds = false;
let span = { ...SPANS }, chose = false; // seconds, and whether somebody chose them
let zero = 0, pace = 1, edge = 0, room = 0, many = 1, bar = 1, across = 0, moved = NaN; // `many` steps make one bar
const views = new Map(); // lane -> what is on the screen for it

export const isShown = () => on;
export function showTalk(want) {
  if (want === on) return;
  on = want;
  whileMoving(() => document.documentElement.classList.toggle('talk', on));
  box.hidden = !on;
  wantBand(on);
  showCC();
  if (on) { stale = arrives = true; shown = playhead(); tendAt = tickAt = 0; return; }
  clear();
  forgetLanes();
  redraw();
}
/** Another band: other people. */
export function forgetTalk() { clear(); forgetLanes(); forgetSaid(); tendAt = 0; }
function clear() { for (const v of views.values()) v.el.remove(); views.clear(); }
setInterval(tidySaid, 5000);

// ---------- once in each frame ----------
/** Draws what has changed. False while another view is shown. */
export function drawTalk(now) {
  if (!on) return false;
  const released = takeReleased(now), touched = takeTouched(), passed = clamp(now - drawnAt, 0, 250);
  drawnAt = now;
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
/** Going to another moment is a short ride, so that one sees where to. */
function go(passed) {
  const want = playhead(), off = want - shown;
  if (calm.matches || Math.abs(off) > span[narrow ? 'narrow' : 'wide'] * 2000) { shown = want; return; }
  shown += isPaused() ? 0 : passed;
  const left = want - shown;
  shown = Math.abs(left) < .5 ? want : shown + left * (1 - Math.exp(-passed / 130));
}

// ---------- how much time there is on the screen ----------
function layOut() {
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
const xOf = (ms) => (ms - zero) / 1000 * pace;
function move() {
  const x = Math.round((edge - xOf(shown)) * 10) / 10;
  if (x === moved) return;
  moved = x;
  if (Math.abs(x) > 1e6) { stale = true; return; }
  for (const v of views.values()) v.run.style.transform = v.bars.style.transform = `translateX(${x}px)`;
}
function drawAxis() {
  const parts = [], step = [1, 2, 5, 10, 15, 30, 60, 120].find((s) => s * pace >= 96) ?? 120, past = !isLive();
  axis.past = past;
  if (narrow) return axis.replaceChildren();
  const put = (words, x, cls) => { const e = text('span', words, cls); e.style.left = `${NAMES + x}px`; parts.push(e); };
  for (let s = step; edge - s * pace > 34; s += step) put(`${s < 60 || s % 60 ? `${s} s` : `${s / 60} min`} ${past ? 'before' : 'ago'}`, edge - s * pace);
  put(past ? 'You hear' : 'Now', edge, 'now');
  axis.replaceChildren(...parts);
}
/** Show `by` times as much time. */
function stretch(by) {
  const key = narrow ? 'narrow' : 'wide';
  span[key] = clamp(span[key] * by, SHORT, LONG);
  chose = true;
  stale = true;
  for (const [b, end] of [[$('tless'), SHORT], [$('tmore'), LONG]]) b.disabled = span[key] === end;
}

// ---------- the lanes ----------
/** Whether a hand or the keyboard is on them, so that nothing may move away under it. */
const isHeld = (now) => holds || now - handAt < UNDER_HAND || now - keyAt < UNDER_KEYS && !!list.querySelector(':focus-visible');
/** Nothing comes from the radio, so nobody can tell who is quiet. */
const isDeaf = () => ['cut', 'silent', 'waiting'].includes(document.documentElement.dataset.line);

/** Twice a second: who is there, and what is said about it. */
function tend(now) {
  const held = isHeld(now);
  if (!isDeaf()) more = follow(playhead(), receivers, MOST, held);
  const all = allLanes();
  for (const [l, v] of views) if (!all.includes(l)) {
    if (v.el.contains(document.activeElement)) (views.get(all[Math.max(0, [...list.children].indexOf(v.el) - 1)]) ?? v).who.focus({ preventScroll: true });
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
  if (arrives && all.length) { arrives = false; reveal((views.get(all.find((l) => l.r === selected)) ?? views.get(all.find((l) => l.r)))?.el); }
  nobody.hidden = all.length > 0;
  if (!all.length) tellNobody();
  tellFoot();
}
/** Scroll the lanes, and nothing around them, until one is in sight. */
function reveal(e) {
  if (!e) return;
  const top = e.offsetTop, low = top + e.offsetHeight;
  if (top < list.scrollTop) list.scrollTop = top; else if (low > list.scrollTop + list.clientHeight) list.scrollTop = low - list.clientHeight;
}
const put = (e, words) => { if (e.textContent !== words) e.textContent = words; };

function show(l) {
  const v = { l, el: el('div', 'lane'), who: el('button', 'who'), track: el('div', 'track'), clip: el('div', 'loud'), bars: el('div', 'run'), run: el('div', 'run'), said: null, none: null, blocks: new Map(), tiles: new Map(), heard: new Float32Array(KEPT), when: new Float64Array(KEPT).fill(-1), top: 0, loudAt: -Infinity, latest: null, color: '', told: '' };
  v.freq = text('b', ''); v.mode = el('s'); v.hint = el('i'); v.name = el('small'); v.state = el('small');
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

function tell(v, held) {
  const { l } = v, { r } = l, now = shown;
  put(v.freq, mhz(r ? r.f : Math.round(l.f * 10) / 10));
  put(v.hint, r ? r.id : 'Listen');
  const about = r ? `Receiver ${r.id} is here` : 'Listen to it with a receiver of your own';
  if (v.who.title !== about) v.who.title = about;
  put(v.mode, l.mode);
  put(v.name, l.name ?? '');
  v.loudAt = lastLoud(v, now);
  const quiet = Math.round((now - v.loudAt) / 1000), talks = now - v.loudAt < HANG;
  const state = isDeaf() ? 'No signal' : talks ? l.kind === 'morse' ? 'Sending' : 'Talking' : !Number.isFinite(quiet) ? 'Quiet' : quiet < 60 ? `Quiet for ${Math.max(1, quiet)} s` : `Quiet for ${Math.floor(quiet / 60)} min`;
  put(v.state, r?.mute ? `${state}, muted` : state);
  const color = r ? r.color : `rgb(${trace})`;
  if (color !== v.color) { v.color = color; v.el.style.setProperty('--c', color); dropTiles(v); }
  const words = tellNone(v), seen = v.loudAt > now - span[narrow ? 'narrow' : 'wide'] * 1000 || v.blocks.size > 0;
  v.el.classList.toggle('named', !!l.name);
  v.el.classList.toggle('on', !!r);
  v.el.classList.toggle('talks', talks && !isDeaf());
  v.el.classList.toggle('worded', v.blocks.size > 0 || !!words);
  if (!held || v.fresh === undefined) v.el.classList.toggle('quiet', !seen && !words && !isDeaf());
  v.fresh = false;
}
/** Why an open one has no words. Those who have none open are asked to listen by their name already. */
function tellNone(v) {
  const { l, l: { r } } = v, why = r && l.kind === 'voice' ? whyNoWords(r) : '';
  let words = '', act = null;
  if (!r || (narrow ? v.latest : v.blocks.size) && !why) words = '';
  else if (l.kind === 'morse') words = r.reads ? (v.once ? '' : 'Text appears here once Morse can be read.') : 'This station does not read Morse.';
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
function tellNobody() {
  const band = station.band?.name ?? '', [head, next] = isDeaf() ? ['Nothing comes from the radio.', 'It goes on by itself when the signal is back. You can still go back in time.']
    : !listed() ? [`Looking for signals on ${band}.`, 'This takes a few seconds.']
      : [isLive() ? `Nobody is talking on ${band} right now.` : `Nobody was talking on ${band} then.`, 'Voices and Morse get a lane here as soon as they begin. The waterfall shows what else is on the band, or choose another band above.'];
  put(nobody.querySelector('b'), head);
  put(nobody.querySelector('p'), next);
}
function tellFoot() {
  const words = [];
  if (more > 0) words.push(`${more} more ${more === 1 ? 'is' : 'are'} on the air. These are the ${allLanes().length} most active.`);
  if (allLanes().length && !station.features.has('captions')) words.push('This station has no captions now, so voices have no words here.');
  put(foot, words.join(' '));
}

/** Listen there: with the receiver that is there already, or as a click on the waterfall would. */
function hear(l) {
  if (!isOn()) listen(true);
  if (l.r) { if (l.r.icon) l.r.acts.restore(); if (l.r.mute) l.r.acts.mute(); pick(l.r); } else openSignal(signalOf(l), true);
  // The waterfall may show another part of the band. It goes there too, or the line would be missing on the way back.
  const f = l.r?.f ?? signalOf(l).f;
  if ((isGliding() || !inView(f)) && isOpenAt(f)) center(f);
  tendAt = 0;
}
/** From its first word on. */
function replay(l, block) {
  if (!keeps(block.start)) return toast('That is too long ago. The station does not keep it any more.');
  seek((live() - block.start) / 1000 + .6);
  hear(l);
  drawTime();
}

// ---------- how loud it was ----------
const rows = new Map(); // so many columns -> room for them
/** Decibels over the noise around it, or NaN where nothing was received. */
function loudness(l, n) {
  const wide = Math.max(l.hi - l.lo, .3), side = Math.max(wide * 2, 1.5), inner = clamp(Math.round(wide / .25), 2, 12), col = wide / inner, outer = Math.ceil(side / col), all = inner + outer * 2;
  if (!rows.has(all)) rows.set(all, new Float32Array(all));
  const row = rows.get(all), from = (l.lo + l.hi) / 2 - wide / 2 - outer * col;
  let best = NaN;
  for (const slot of [n * 2, n * 2 + 1]) {
    if (!sampleRow(slot, from, all * col, row) || row[outer] < 0) continue;
    const own = row.slice(outer, outer + inner).sort(), top = l.kind === 'morse' ? own.subarray(inner - 1) : own.subarray(inner >> 1);
    const around = [...row.subarray(0, outer), ...row.subarray(outer + inner)].filter((v) => v >= 0).sort((a, b) => a - b);
    // Beside a crowd there is no noise to be seen, so it counts as no higher than a little over the band's own.
    const noise = Math.min(around[Math.floor(around.length * .3)] ?? NOISE, NOISE + 10 * BYTES_PER_DB), over = (top.reduce((a, b) => a + b) / top.length - noise) / BYTES_PER_DB;
    if (!(best > over)) best = over;
  }
  return best;
}
function at(v, n) {
  const i = n % KEPT;
  if (v.when[i] !== n) { v.when[i] = n; v.top = Math.max(v.top, n); v.heard[i] = loudness(v.l, n); }
  return v.heard[i];
}
/** When it was last heard before a moment, as far as that is known. */
function lastLoud(v, now) {
  for (let n = Math.floor(now / STEP) - 1, k = 0; k < KEPT - 1; k++, n--) if (v.when[n % KEPT] === n && v.heard[n % KEPT] > LOUD) return n * STEP;
  return -Infinity;
}
/** Rows came for these steps and later ones, so they are worked out again. */
function forgetBars(v, from) {
  for (let n = Math.max(from, v.top - KEPT + 1); n <= v.top; n++) v.when[n % KEPT] = -1;
  for (const [k, t] of v.tiles) { const first = k * t.done.length, a = Math.max(0, Math.floor(from / many) - first); if (a < t.done.length) t.done.fill(0, a); }
}
function dropTiles(v) { for (const t of v.tiles.values()) t.e.remove(); v.tiles.clear(); }

/** Draw the bars that are missing, the newest first. False when the time for it is up. */
function drawBars(v, end) {
  const each = Math.ceil(TILE / bar), last = Math.floor(shown / STEP / many) - 1, first = Math.floor((shown - edge / pace * 1000) / STEP / many);
  for (const [k, t] of v.tiles) if ((k + 1) * each < first || k * each > last + each) { t.e.remove(); v.tiles.delete(k); }
  for (let j = last, n = 0; j >= first; j--) {
    const k = Math.floor(j / each), i = j - k * each, t = v.tiles.get(k) ?? tile(v, k, each);
    if (t.done[i]) continue;
    let most = NaN;
    for (let q = j * many; q < (j + 1) * many; q++) { const db = at(v, q); if (!(most > db)) most = Number.isNaN(db) ? most : db; }
    t.done[i] = 1;
    const x = i * bar, w = Math.max(1, bar - 1), h = most > LOW ? 2 + clamp((most - LOW) / FULL, 0, 1) * (TALL - 4) : 1;
    t.c.clearRect(x, 0, bar, TALL);
    if (!Number.isNaN(most)) { t.c.globalAlpha = most > LOW ? 1 : .3; t.c.fillRect(x, TALL - h, w, h); }
    if (++n % 16 === 0 && performance.now() > end) return false;
  }
  return true;
}
function tile(v, k, each) {
  const e = el('canvas'), dense = Math.min(2, devicePixelRatio || 1), wide = Math.ceil(each * bar);
  e.width = Math.ceil(wide * dense);
  e.height = TALL * dense;
  e.style.cssText = `left:${xOf(k * each * many * STEP)}px;width:${wide}px`;
  e.setAttribute('aria-hidden', true);
  const c = e.getContext('2d'), t = { e, c, done: new Uint8Array(each) };
  c.setTransform(dense, 0, 0, dense, 0, 0);
  c.fillStyle = v.color || '#fff';
  v.bars.append(e);
  v.tiles.set(k, t);
  return t;
}

// ---------- the words ----------
function drawWords(v) {
  const { l } = v, all = saidNear(l.kind, l.f, farOf(l.kind)), oldest = shown - edge / pace * 1000;
  let i = all.length - 1;
  while (i >= 0 && all[i].start > shown) i--;
  if (narrow) return drawLatest(v, all, i, oldest);
  const there = new Set();
  // A short one is wider than its time, so it may reach in from the left.
  for (let next = Infinity; i >= 0 && Math.max(all[i].end, all[i].start + LEAST_BLOCK / pace * 1000) > oldest; next = all[i--].start) {
    const o = all[i];
    there.add(o.key);
    let b = v.blocks.get(o.key);
    if (!b) v.blocks.set(o.key, b = block(v, o));
    b.o = o;
    // The newest may be wider than its time, up to the edge of the screen: who talks fast needs that to be read.
    const long = (Math.min(shown, o.end) - o.start) / 1000 * pace, needs = (b.letters ?? 0) * LETTER / LINES + 20, till = next === Infinity ? (shown - o.start) / 1000 * pace + room - 6 : (next - o.start) / 1000 * pace - 8;
    const w = Math.max(16, Math.min(Math.max(LEAST_BLOCK, Math.ceil(Math.max(long, next === Infinity ? needs : 0) / GROWS) * GROWS), till));
    if (b.at !== o.start) b.e.style.left = `${xOf(b.at = o.start)}px`;
    if (!(Math.abs(b.w - w) < 1)) b.e.style.width = `${b.w = w}px`;
    write(b, o);
  }
  for (const [key, b] of v.blocks) if (!there.has(key)) { if (b.e === document.activeElement) v.who.focus({ preventScroll: true }); b.e.remove(); v.blocks.delete(key); }
}
function block(v, o) {
  const b = { e: el('button', 'over'), t: el('span'), o, w: 0, is: '' };
  b.e.append(b.t);
  b.e.tabIndex = -1; // the arrow keys go there from the lane's name
  b.e.onclick = () => replay(v.l, b.o);
  // In the order of time, also for whoever hears the page.
  v.run.insertBefore(b.e, [...v.blocks.values()].filter((q) => q.o.start > o.start).sort((p, q) => p.o.start - q.o.start)[0]?.e ?? null);
  return b;
}
const clock = (ms) => new Date(ms).toISOString().slice(11, 19);
function write(b, o) {
  let n = o.words.length;
  while (n && o.words[n - 1].ms > shown) n--;
  if (b.words === o.words && b.n === n) return;
  Object.assign(b, { words: o.words, n });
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
const spoken = (words) => words.flatMap((w) => {
  if (!w.draft && w.sure > .45) return [w.text, ' '];
  return [text(w.draft ? 'em' : 'u', w.text), ' '];
});
/** On a phone the latest words stand below the bars. Right after they began, those before are still worth reading. */
function drawLatest(v, all, i, oldest) {
  const heard = (o) => o.words.filter((w) => w.ms <= shown);
  let o = all[i], words = o ? heard(o) : [];
  if (words.length < 3 && all[i - 1] && all[i - 1].end > shown - 8000) { o = all[i - 1]; words = heard(o); }
  if (o && o.end < Math.min(oldest, shown - 60_000)) o = null;
  v.latest = o ?? null;
  v.said.hidden = !o;
  if (!o) return;
  let long = 0, from = words.length;
  while (from && long < TAIL) long += words[--from].text.length + 1;
  const last = words.slice(from), is = `${o.key} ${from} ${last.map((w) => w.text + (w.draft ? 1 : 0)).join(' ')}`;
  if (v.is === is) return;
  v.is = is;
  v.said.replaceChildren(...(from ? ['… '] : []), ...spoken(last));
  v.said.setAttribute('aria-label', `Hear again from ${clock(o.start)}: ${last.map((w) => w.text).join(' ')}`);
}

// ---------- hands and keys ----------
export function setupTalk(toWaterfall) {
  $('tmore').onclick = () => stretch(1.6);
  $('tless').onclick = () => stretch(1 / 1.6);
  nobody.querySelector('button').onclick = toWaterfall;
  new ResizeObserver(() => { if (list.clientWidth !== across) stale = true; }).observe(list);
  for (const size of [small, coarse]) size.addEventListener('change', () => { stale = true; });
  box.addEventListener('wheel', (e) => {
    const scrolls = list.scrollHeight > list.clientHeight + 1 && list.contains(e.target);
    if (!e.ctrlKey && (scrolls || !e.deltaY)) return;
    e.preventDefault();
    const lines = e.deltaMode === 1 ? 30 : 1;
    // Fingers on a pad that pinch come as small steps with Ctrl.
    stretch(1.0018 ** clamp(e.deltaY * lines * (e.ctrlKey && Math.abs(e.deltaY) < 50 ? 5 : 1), -300, 300));
  }, { passive: false });
  const fingers = new Map();
  let pinch = null;
  const apart = () => { const [a, b] = [...fingers.values()]; return Math.max(20, Math.hypot(a.x - b.x, a.y - b.y)); };
  box.addEventListener('pointerdown', (e) => {
    holds = true;
    if (e.pointerType !== 'touch') return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    pinch = fingers.size === 2 ? { apart: apart(), span: span[narrow ? 'narrow' : 'wide'] } : null;
  });
  box.addEventListener('pointermove', (e) => {
    if (list.contains(e.target)) handAt = performance.now();
    if (!fingers.has(e.pointerId)) return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pinch && fingers.size === 2) stretch(pinch.span * pinch.apart / apart() / span[narrow ? 'narrow' : 'wide']);
  });
  for (const kind of ['pointerup', 'pointercancel']) addEventListener(kind, (e) => { fingers.delete(e.pointerId); if (!fingers.size) holds = false; if (fingers.size < 2) pinch = null; }, true);
  box.addEventListener('keydown', (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    keyAt = performance.now();
    const by = { '+': 1 / 1.6, '=': 1 / 1.6, '-': 1.6 }[e.key];
    if (by) { e.preventDefault(); return stretch(by); }
    const all = [...views.values()].sort((a, b) => a.l.f - b.l.f), i = all.findIndex((v) => v.el.contains(e.target));
    if (i < 0) return;
    const v = all[i], seen = [...v.run.children], k = seen.indexOf(e.target);
    const to = {
      ArrowUp: () => all[i - 1]?.who, ArrowDown: () => all[i + 1]?.who, Home: () => v.who, End: () => seen.at(-1),
      ArrowRight: () => seen[k + 1], ArrowLeft: () => k < 0 ? null : seen[k - 1] ?? v.who,
    }[e.key];
    if (!to) return;
    e.preventDefault();
    const next = to();
    next?.focus({ preventScroll: true });
    if (next === all[i - 1]?.who || next === all[i + 1]?.who) reveal(next?.parentNode);
  });
}
