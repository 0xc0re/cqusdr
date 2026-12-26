// Plays the last 24 hours on the globe in thirty seconds, from what day.js holds: contacts and nothing
// else, for the owner too. What was heard at a moment follows from the moment alone, so a hand can go
// back and forth through it.
import { clockTime, live } from './clock.js';
import { contacts, DAY, hasPlaces, HOUR, listened, placeOf, version } from './day.js';
import { cam, project, upOf } from './map-view.js';
import { station } from './state.js';
import { $, calm, clamp, drag, el, FONT, ICON, say, text, typing } from './util.js';

const LASTS = 30_000;            // milliseconds for the whole day
const BLOOM = 55 * 60_000;       // how long someone new shines, in the time that is played
const AWAY = 45 * 60_000;        // who was silent for longer is new again
const FADE = 900;                // milliseconds from the live globe to the day, and back
const MINUTE = 60_000, USUAL = [140, 240, 218];

/** `at` is how much of the day has passed, from 0 to 1, and `shown` how much of it is to be seen
 *  instead of the live globe. */
const day = { on: false, at: 0, shown: 0, plays: false, held: false, left: null };
let people = [], built = -1, begin = 0, stopped = () => {}, changed = () => {};
let clock = '', legend = '';

export const isPlaying = () => day.on;
/** How much of what is on the globe is the live one. */
export const liveShare = () => 1 - day.shown;
const start = () => live() - DAY;
/** The moment that is shown, in milliseconds since 1970, or null for now. */
export function moment() {
  if (!day.on) return null;
  if (calm.matches && day.plays && !day.held) return start() + Math.floor(day.at * 24 + 1e-6) * HOUR;
  return start() + day.at * DAY;
}
/** When the sun is where it is drawn. After leaving the day it goes on to now by the shorter way. */
export function sunTime() {
  if (day.on) return moment();
  if (day.left == null || !day.shown) return live();
  const off = ((live() - day.left) % DAY + 1.5 * DAY) % DAY - DAY / 2, u = day.shown;
  return live() - off * u * u * (3 - 2 * u);
}

// ---------- who was there ----------
/** One for each station and place, with everything heard from it, the first first. */
function gather() {
  if (built === version) return;
  built = version;
  const all = new Map();
  for (const r of contacts()) {
    const place = r.place ?? placeOf(r.call);
    if (!place) continue;
    const key = `${r.call} ${place.lat.toFixed(1)} ${place.lon.toFixed(1)}`;
    let p = all.get(key);
    if (!p) all.set(key, p = { layer: 'contacts', past: true, name: r.call, lat: place.lat, lon: place.lon, up: upOf(place.lat), heard: [], n: -1 });
    p.heard.push(r);
  }
  people = [...all.values()];
  for (const p of people) {
    p.heard.sort((a, b) => a.first - b.first);
    let before = null;
    p.heard = p.heard.map((r) => {
      const goesOn = before && before.band === r.band && r.first - before.last < AWAY;
      return before = { first: r.first, last: Math.max(r.last, goesOn ? before.last : 0), born: goesOn ? before.born : r.first, band: r.band, decoder: r.decoder, f: r.f };
    });
  }
}
const colors = new Map();
// Megahertz and the hue there.
const HUES = [[1.8, 0], [3.6, 62], [7, 145], [14, 210], [21, 245], [28, 280], [50, 315]];
// 80 m keeps clear of the amber of the towns.
/** A color for each band, from red for long waves to violet for short ones. */
function colorOf(band) {
  const c = colors.get(band);
  if (c) return c;
  const known = station.bands?.find((b) => b.name === band), mhz = known ? (known.lo + known.hi) / 2000 : 7;
  const n = clamp(HUES.findIndex(([m]) => m > mhz), 1, HUES.length - 1), [[a, from], [b, to]] = HUES.slice(n - 1, n + 1);
  const hue = mhz > 50 ? 325 : from + (to - from) * clamp(Math.log(mhz / a) / Math.log(b / a), 0, 1), f = (n) => { const k = (n + hue / 30) % 12; return Math.round(255 * (.72 - .26 * clamp(Math.min(k - 3, 9 - k), -1, 1))); };
  colors.set(band, [f(0), f(8), f(4)]);
  return colors.get(band);
}
const glows = new Map();
function glowOf(color) {
  const key = color.join();
  let g = glows.get(key);
  if (g) return g;
  g = el('canvas');
  g.width = g.height = 64;
  const c = g.getContext('2d'), round = c.createRadialGradient(32, 32, 0, 32, 32, 32);
  for (const [at, a] of [[0, .95], [.18, .5], [.5, .13], [1, 0]]) round.addColorStop(at, `rgba(${key},${a})`);
  c.fillStyle = round;
  c.fillRect(0, 0, 64, 64);
  glows.set(key, g);
  return g;
}

/** Draw everybody as they were at the moment shown, and while that fades, at the last one. Gives where each is, to be pointed at. */
export function drawDay(c, chosen) {
  gather();
  const spots = [], t = day.on ? moment() : day.shown ? day.left : null, later = day.on ? 0 : (1 - day.shown) * FADE / LASTS * DAY, still = calm.matches, size = .6 + .4 * cam.flat, on = new Set();
  if (t == null) return spots;
  // Where only a few were heard, each is larger and stays longer, and says its name.
  const rare = clamp(1 - people.length / 60, 0, 1), lasts = BLOOM * (1 + 1.6 * rare);
  c.font = '500 13px ' + FONT;
  c.textBaseline = 'middle';
  for (const p of people) {
    const { heard } = p;
    let n = p.n;
    while (n + 1 < heard.length && heard[n + 1].first <= t) n++;
    while (n >= 0 && heard[n].first > t) n--;
    p.n = n;
    const h = heard[n];
    if (!h || h.first < begin && h.last < begin) continue;
    const q = project(p.lon, p.lat, p.up), at = Math.min(t, h.last);
    if (!q.on || q.x < -60 || q.y < -60 || q.x > cam.W + 60 || q.y > cam.H + 60) continue;
    Object.assign(p, { at, band: h.band, decoder: h.decoder, f: h.f });
    on.add(h.band);
    spots.push({ x: q.x, y: q.y, item: p, born: t - h.born + later, silent: t - at });
  }
  const many = on.size > 1;
  for (const s of spots) {
    const color = many ? colorOf(s.item.band) : USUAL, old = s.silent < HOUR ? .25 * s.silent / HOUR : .35 + .4 * s.silent / DAY, new_ = still ? +(s.born < HOUR) * .6 : clamp(1 - s.born / lasts, 0, 1);
    if (new_ > 0) {
      const r = (still ? 12 : 9 + 15 * (1 - new_ ** 3)) * (1 + .8 * rare);
      c.globalCompositeOperation = 'lighter';
      c.globalAlpha = day.shown * new_ * new_;
      c.drawImage(glowOf(color), s.x - r, s.y - r, r * 2, r * 2);
      c.globalCompositeOperation = 'source-over';
    }
    const r = 3.5 * size * (1 + .5 * new_ + .8 * rare), white = new_ * new_ * .8;
    c.globalAlpha = day.shown * (1 - .65 * old);
    c.beginPath(); c.arc(s.x, s.y, r, 0, 7);
    c.strokeStyle = 'rgba(6,16,20,.75)'; c.lineWidth = 2 * size; c.stroke();
    c.fillStyle = `rgb(${color.map((v) => Math.round(v + (255 - v) * white))})`; c.fill();
    if (rare > .6 && new_ > 0 && s.item !== chosen) {
      c.globalAlpha = day.shown * Math.min(1, new_ * 1.6);
      c.fillStyle = '#e8f4ea';
      c.shadowColor = '#04090c'; c.shadowBlur = 5;
      c.fillText(s.item.name, s.x + r + 8, s.y + .5);
      c.shadowBlur = 0;
    }
    if (s.item === chosen) { c.globalAlpha = 1; c.strokeStyle = '#fff'; c.lineWidth = 2; c.beginPath(); c.arc(s.x, s.y, 14, 0, 7); c.stroke(); }
  }
  c.globalAlpha = 1;
  tellBands(many ? [...on] : []);
  return spots;
}
// ---------- the clock, and the line to go along ----------
const box = el('div'), hour = el('b'), names = el('div'), bar = el('div'), slide = el('div'), done = el('i'), knob = el('i');
const hold = text('button', ''), shut = text('button', '×'), press = text('button', 'Play');
/** The button that starts it. */
export const playButton = press;

/** `over` is where the line goes, `globe` what the clock stands on. `ended` is told when it is over,
 *  and whether by itself; `again` whenever there is something to draw. */
export function setupPlay({ over, globe, began, resumed, ended, again }) {
  stopped = ended;
  changed = again;
  press.id = 'playday';
  press.innerHTML = ICON.play;
  press.append('Play');
  press.title = 'See the last 24 hours pass in 30 seconds';
  press.setAttribute('aria-label', 'Play the last day');
  press.hidden = true;
  press.onclick = () => {
    if (!hasPlaces()) return;
    Object.assign(day, { on: true, at: 0, plays: true, held: false, left: null, shown: calm.matches ? 1 : 0 });
    began();
    draw();
    hold.focus({ preventScroll: true });
    say('Playing the last 24 hours. Space pauses, Escape ends it.');
  };
  box.id = 'dayclock';
  box.setAttribute('aria-hidden', true);
  box.append(hour, names);
  bar.id = 'playbar';
  bar.setAttribute('role', 'group');
  bar.setAttribute('aria-label', 'The last day');
  slide.id = 'dayslide';
  slide.tabIndex = 0;
  slide.setAttribute('role', 'slider');
  slide.setAttribute('aria-label', 'Time of day');
  slide.setAttribute('aria-valuemin', 0);
  slide.setAttribute('aria-valuemax', 1440);
  slide.append(done, knob);
  shut.title = 'Back to now';
  shut.setAttribute('aria-label', 'Back to now');
  shut.onclick = () => endDay();
  hold.onclick = () => toggle();
  bar.append(hold, slide, shut);
  over.append(bar);
  globe.append(box);
  box.hidden = bar.hidden = true;
  const toggle = () => {
    if (day.plays) return stopDay();
    if (day.at >= 1) day.at = 0;
    day.plays = true;
    resumed();
    draw();
  };
  const go = (to) => { day.at = clamp(to, 0, 1); draw(); };
  drag(slide, (k) => {
    const b = slide.getBoundingClientRect(), was = day.at;
    day.held = true;
    go((k.clientX - b.left) / b.width);
    slide.focus({ preventScroll: true });
    return { b, was, x: k.clientX };
  }, (from, dx, dy, k) => go(k.type === 'pointercancel' ? from.was : (k.clientX - from.b.left) / from.b.width), () => { day.held = false; draw(); });
  slide.addEventListener('pointercancel', () => { day.held = false; });
  slide.addEventListener('keydown', (e) => {
    const steps = { ArrowLeft: -10, ArrowDown: -10, ArrowRight: 10, ArrowUp: 10, PageDown: -60, PageUp: 60 }, by = steps[e.key];
    if (!by && e.key !== 'Home' && e.key !== 'End') return;
    e.preventDefault();
    day.plays = false;
    go(e.key === 'Home' ? 0 : e.key === 'End' ? 1 : day.at + by / 1440);
  });
  addEventListener('keydown', (e) => {
    if (!day.on || !$('set').hidden) return;
    if (e.key === 'Escape') return endDay();
    // A button that has the keyboard is pressed by the space bar, and so is ours.
    if (e.key !== ' ' || e.repeat || typing(e.target) || e.target.closest?.('button,summary,select')) return;
    e.preventDefault();
    toggle();
  });
}
/** Stop at the moment that is shown. */
export function stopDay() { if (day.plays) day.at = (moment() - start()) / DAY; day.plays = false; draw(); }
/** Back to now. `itself` when the day has just passed. */
export function endDay(itself = false) {
  if (!day.on) return;
  day.left = moment();
  Object.assign(day, { on: false, plays: false, held: false });
  if (calm.matches) day.shown = 0;
  const inside = bar.contains(document.activeElement);
  draw();
  stopped(itself);
  if (inside) press.focus({ preventScroll: true });
}
/** Without looking back, when the globe is closed. */
export function leaveDay() { if (day.on) endDay(); day.shown = 0; draw(); }

/** Let `ms` pass. True while there is something new to draw. */
export function playOn(ms) {
  press.hidden = !hasPlaces();
  const to = day.on ? 1 : 0, fades = day.shown !== to;
  if (fades) day.shown = calm.matches ? to : clamp(day.shown + (to ? ms : -ms) / FADE, 0, 1);
  if (!day.on) {
    if (!fades && people.length) { people = []; built = -1; }
    return fades;
  }
  begin = start();
  if (day.plays && !day.held) {
    day.at += ms / LASTS;
    if (day.at >= 1) { day.at = 1; endDay(true); return true; }
    draw();
    return true;
  }
  return fades;
}
/** The line is bright where a radio listened. */
function track() {
  const parts = [], from = begin || start();
  let x = 0;
  for (const t of [...listened()].sort((a, b) => a.from - b.from)) {
    const a = clamp((t.from - from) / DAY, 0, 1) * 100, b = clamp((t.to - from) / DAY, 0, 1) * 100;
    if (b <= x) continue;
    if (a > x + .2) parts.push(`#ffffff1c ${x}% ${a}%`);
    parts.push(`#ffffff5c ${Math.max(a, x)}% ${b}%`);
    x = b;
  }
  if (x < 99.8) parts.push(`#ffffff1c ${x}% 100%`);
  return listened().length ? `linear-gradient(90deg,${parts.join()})` : '#ffffff3c';
}
let lined = -1;
function draw() {
  changed();
  if (box.hidden === day.on) { box.hidden = bar.hidden = !day.on; bar.parentElement.classList.toggle('plays', day.on); hold.dataset.plays = ''; }
  if (!day.on) return;
  if (lined !== version) { lined = version; slide.style.setProperty('--track', track()); }
  if (hold.dataset.plays !== String(day.plays)) {
    hold.dataset.plays = day.plays;
    hold.innerHTML = day.plays ? ICON.pause : ICON.play;
    hold.title = day.plays ? 'Pause' : 'Go on';
    hold.setAttribute('aria-label', hold.title);
  }
  const t = moment(), runs = day.plays && !day.held, heard = [...new Set(listened().filter((b) => t >= b.from - MINUTE && t <= b.to + MINUTE).map((b) => b.band))];
  // Minutes would only flicker while it runs.
  const time = clockTime(runs && !calm.matches ? Math.floor(t / 600_000) * 600_000 : t), words = `${time}${heard.length > 3 ? `, ${heard.length} bands` : heard.length ? `, ${heard.join(', ')}` : ''}`;
  box.classList.toggle('silent', !heard.length && listened().length > 0);
  const u = calm.matches && runs ? (t - start()) / DAY : day.at;
  done.style.width = knob.style.left = `${(u * 100).toFixed(2)}%`;
  if (words === clock) return;
  hour.textContent = clock = words;
  slide.setAttribute('aria-valuenow', Math.round(u * 1440));
  slide.setAttribute('aria-valuetext', words);
}
/** Which color is which band, while there is more than one. */
function tellBands(on) {
  const order = (b) => station.bands?.find((q) => q.name === b)?.lo ?? 0;
  on.sort((a, b) => order(a) - order(b));
  const state = on.join('\n');
  if (state === legend) return;
  legend = state;
  names.replaceChildren(...on.map((b) => { const s = text('span', b), dot = el('i'); dot.style.background = `rgb(${colorOf(b)})`; s.prepend(dot); return s; }));
}
