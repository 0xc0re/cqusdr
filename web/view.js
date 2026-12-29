// Which part of the band is on the screen, and how it gets from one to the next.
import { send } from './connection.js';
import { station, store } from './state.js';
import { $, calm, clamp } from './util.js';

const NARROWEST = 3; // kilohertz
const MARGIN = .25, FAR_MARGIN = .6; // ask for a little beyond each edge, so panning has something to show, and in 3D for what is seen far away
const HELD = 150; // milliseconds without a movement
const FEWEST = 256, FEW = 384;  // columns: while nobody looks, and at most where data costs

export const view = { lo: 0, w: 1 };
let asked = '', reached = [0, 0], timer = 0, askedAt = 0, changed = true, stale = true, resting = false;

const SCALE = 32, TALLEST = 220, SHORT_SCREEN = 720;
/** Height of the signal line and the frequency scale under it. */
export let TOP = 96;
let below = 0;
/** Take the height this listener chose, or one that suits the screen. `px` are what docked windows take at the bottom of it. */
export function setTop(px = below) {
  below = px;
  const high = innerHeight - below;
  const wanted = store.spectrum >= 0 ? store.spectrum : high < SHORT_SCREEN ? 34 : 64;
  TOP = SCALE + clamp(Math.round(wanted), 0, Math.min(TALLEST, high / 3));
  document.documentElement.style.setProperty('--top', `${TOP}px`);
  $('split').setAttribute('aria-valuenow', TOP - SCALE);
  changed = true;
}
/** While the waterfall is a landscape (relief.js): how far down its front edge lies, on which the frequencies stand,
 *  and what share of the edge a point of the ground lies behind. */
export const land = { on: false, front: 0, across: (u) => u };
/** Where a tip about something on the scale goes. */
export const tipTop = () => land.on ? Math.max(4, land.front - 44) : TOP + 10;
export const at = (f) => (f - view.lo) / view.w * 100;
export const inView = (f) => f >= view.lo && f <= view.lo + view.w;
let across = 0;
/** Pixels. Measured once in each frame, as asking after every change would lay out the page again. */
export const width = () => across ||= $('scope').clientWidth;
export const perPixel = () => view.w / Math.max(1, width());
/** How far across the band a point of the screen is, from 0 to 1. In 3D that takes its height, too. */
export function shareAt(clientX, clientY) {
  const b = $('scope').getBoundingClientRect(), u = (clientX - b.left) / b.width;
  return land.on && clientY != null ? land.across(u, clientY - b.top) : u;
}
export const freqAt = (clientX, clientY) => view.lo + shareAt(clientX, clientY) * view.w;

/** True once after anything that moves what lies on the band. */
export function takeChanged() { const c = changed; changed = false; return c; }
/** True once after anything that needs the waterfall drawn again as well, such as other colors. */
export function takeStale() { const s = stale; stale = false; return s; }
export function redraw() { changed = true; stale ||= !held; across = 0; }
let held = 0;
/** A hand moves a border of the band. Until it rests the waterfall is stretched, and nothing is asked for. */
export function stretching() { clearTimeout(held); held = setTimeout(() => { held = 0; redraw(); askServer(); }, HELD); }
export const isStretching = () => !!held;

// ---------- moving at once, as the hand does ----------
/** The nearest view there is on this band. */
function fit(lo, w) {
  const b = station.band, wide = clamp(w, Math.min(NARROWEST, b.hi - b.lo), b.hi - b.lo);
  return { lo: clamp(lo, b.lo, b.hi - wide), w: wide };
}
function show(to) { Object.assign(view, to); changed = true; }

export function look(lo, w) {
  if (!station.band) return;
  trip = null;
  show(fit(lo, w));
  clearTimeout(timer);
  timer = setTimeout(askServer, 120);
  // A long way in one go: what has come into view can't wait for the end of it.
  if ((view.lo < reached[0] || view.lo + view.w > reached[1]) && performance.now() - askedAt > 500) askServer();
}
/** Show `w` kilohertz with a frequency at `u`, from 0 at the left edge to 1 at the right. */
export function hold(f, u, w) {
  if (station.band) look(f - u * clamp(w, NARROWEST, station.band.hi - station.band.lo), w);
}
export const zoom = (factor, u = .5) => hold(view.lo + u * view.w, u, view.w * factor);
export const showAll = () => look(station.band.lo, station.band.hi - station.band.lo);

// ---------- gliding, for everything that is chosen and not dragged ----------
const STEP = 280, LONGEST = 450; // milliseconds
let trip = null; // { from, to, since, time, back }
export const isGliding = () => !!trip;
/** Where the view is going, or where it is. */
export const goal = () => trip?.to ?? view;

/** Go to a part of the band: fast at first, then coming to rest. The server hears of it right away, so that the
 *  rows are there on arrival. */
export function glide(lo, w) {
  if (!station.band) return;
  const to = fit(lo, w), from = { ...view };
  if (Math.abs(to.lo - from.lo) < to.w * 1e-6 && Math.abs(to.w / from.w - 1) < 1e-6) return look(to.lo, to.w);
  if (calm.matches || document.hidden) { look(to.lo, to.w); return redraw(); }
  const far = Math.abs(to.lo + to.w / 2 - from.lo - from.w / 2) / Math.max(to.w, from.w), deep = Math.abs(Math.log2(to.w / from.w));
  const long = clamp(Math.max((far - .5) / 1.5, (deep - 1) / 3), 0, 1);
  // From one place to another far away it pulls back a little, so that people see where they go.
  trip = { from, to, since: performance.now(), time: STEP + (LONGEST - STEP) * long, back: far > 1 ? Math.min(.6, far * .15) : 0 };
  clearTimeout(timer);
  askServer();
}
/** Move on, once in each frame. */
export function tickGlide(now = performance.now()) {
  across = 0;
  if (!trip) return;
  const { from, to, since, time, back } = trip, t = clamp((now - since) / time, 0, 1), e = 1 - (1 - t) ** 3;
  if (t === 1) { show(to); trip = null; return askServer(); }
  // What is at the same place before and after stays there all the way.
  const plain = from.w * (to.w / from.w) ** e, part = Math.abs(to.w / from.w - 1) < 1e-6 ? e : (from.w - plain) / (from.w - to.w);
  const w = plain * (1 + back * 4 * e * (1 - e));
  show(fit(from.lo + (to.lo - from.lo) * part - (w - plain) / 2, w));
}
/** Stay where it is now: a hand has taken hold of it. */
export function stopGlide() { if (trip) look(view.lo, view.w); }

/** Zoom by a button or a key. Pressed twice, it goes on from where the first was going. */
export function glideBy(factor, u = .5) {
  if (!station.band) return;
  const { lo, w } = goal(), wide = fit(lo, w * factor).w;
  glide(lo + u * (w - wide), wide);
}
export const slideBy = (part) => { const { lo, w } = goal(); glide(lo + w * part, w); };
export const wholeBand = () => glide(station.band.lo, station.band.hi - station.band.lo);
/** Bring a frequency to the middle, unless it can be seen where the view is going. */
export function center(f) {
  const { lo, w } = goal();
  if (f < lo || f > lo + w || !trip) glide(f - w / 2, w);
}

// ---------- the server ----------
/** While nobody looks, ask for the least that keeps the clock and the line honest. */
export function rest(on) {
  if (on === resting) return;
  resting = on;
  askServer();
}
/** While Conversations is shown, all of the band is needed at once, whatever the waterfall showed. On recordings the
 *  pauses of a voice show as well in columns of 1 kHz as in the finest; Morse beside Morse needs these. */
const FINE = .25; // kilohertz for a column
let all = false;
export function wantBand(on) {
  if (on === all) return;
  all = on;
  askServer();
}
const isCostly = () => store.thrifty && (navigator.connection?.type === 'cellular' || !!navigator.connection?.saveData);
export function askServer(again) {
  const b = station.band, { lo: from, w } = goal();
  if (!b || width() < 20 || held && again !== true) return;
  if (resting) return ask(b.lo, b.hi, FEWEST, again);
  if (all) return ask(b.lo, b.hi, clamp(Math.round((b.hi - b.lo) / FINE), FEWEST, isCostly() ? FEW : 2048), again);
  const more = w * (land.on ? FAR_MARGIN : MARGIN), lo = Math.max(b.lo, from - more), hi = Math.min(b.hi, from + w + more);
  // One column for each pixel: more can't be told apart, and the windows have finer rows of their own.
  ask(lo, hi, clamp(Math.round((hi - lo) / w * width()), FEWEST, isCostly() ? FEW : 2048), again);
}
function ask(lo, hi, columns, again) {
  const wanted = `${lo},${hi},${columns}`;
  if (wanted === asked && again !== true) return;
  if (send('view', { low_hz: lo * 1000, high_hz: hi * 1000, columns })) { asked = wanted; reached = [lo, hi]; askedAt = performance.now(); }
}
