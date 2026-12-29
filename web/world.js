// The world: a globe with today's real daylight that becomes a flat map from close by, with
// everything on it whose place was really received.
import { onPosition } from './words.js';
import { isOwner, station } from './state.js';
import { at, redraw } from './view.js';
import { lifted } from './sheet.js';
import { besideWindows, whileMoving } from './windows.js';
import { askAbout, hasCells, haveWorld, onMapData, station as place } from './map-data.js';
import { cover, improve, paint, paintPlain, setupLight, sunAt } from './globe-light.js';
import { drawGrid } from './grid.js';
import { drawMarkers, isPlacing, loadMarkers, onMarkers } from './markers.js';
import { closeMarkers, editMarker, openMarkers, putHere, setupMarkers } from './marker-window.js';
import { drawLand, drawNames, setSun, warmUp } from './map-flat.js';
import { forgetDay, learnDay, onDay, placeOf } from './day.js';
import { drawDay, endDay, isPlaying, leaveDay, liveShare, playOn, stopDay, sunTime } from './play-day.js';
import { clearSpot, drawReceivers, hasPlace, hintOf, partsAt } from './map-receivers.js';
import { drawItems, drawStation, find, forget, forgetOthers, heard, remember, show, shown } from './map-items.js';
import { choose, chosen, hint, lookTo, placeCard, setupPanel, sumUp } from './map-panel.js';
import { cam, drag, hold, placeAt, project, RAD, resize, step, turnTo, wholeGlobe, zoomBy, zoomTo } from './map-view.js';
import { $, calm, clamp } from './util.js';

const MOST_BEAMS = 12, IDLE_MS = 500, FINGER = 22, FLIGHT = 3000;
const CLEARLY = 8; // pixels by which a receiver has to be nearer than who was heard
const canvas = $('world');
const beams = [];
let on = false, owner = false, dirty = true, frameAt = 0, drawnAt = 0, movedAt = -Infinity, spots = [], sun = [1, 0, 0], pointer = null, summed = -Infinity;

onPosition((told) => {
  if (!station.features.has('world')) return;
  const news = heard(told);
  dirty = true;
  // Aircraft tell their place every few seconds, so only a new one is announced.
  if (!news || !on || isPlaying() || told.earlier || !shown(news.item.layer) || news.item.layer !== 'contacts' && !news.isNew) return;
  beams.push({ f: told.f, item: news.item, since: performance.now() });
  if (beams.length > MOST_BEAMS) beams.shift();
});
/** Another band is on. Who was heard stays. */
export function forgetPlaces() { forgetOthers(); beams.length = 0; if (chosen()?.layer !== 'receivers') choose(null); }
onDay((news) => {
  dirty = true;
  summed = -Infinity;
  if (!news) { leaveDay(); return forget(); }
  remember(news.map((r) => r.place ? r : { ...r, place: placeOf(r.call) }).filter((r) => r.place));
});

export function showWorld(v) {
  on = v && station.features.has('world');
  // What only the owner may see goes when the owner does.
  if (owner !== isOwner()) { forgetPlaces(); forgetDay(); }
  owner = isOwner();
  whileMoving(() => document.documentElement.classList.toggle('world', on));
  if (on) learn(); else leaveDay();
  if (!on || !owner) closeMarkers();
  pointer = null;
  dirty = true;
  redraw();
}
async function learn() {
  haveWorld();
  learnDay();
  await askAbout();
  loadMarkers(place.markers);
  summed = -Infinity;
  if (hasCells()) cam.most = 1_300_000; // about 5 meters for a pixel
  if (place.grid && !cam.touched) turnTo(place.lon, place.lat);
}

const starAt = (i, k) => { const x = Math.sin(i * 127.1 + k * 311.7) * 43758.5453; return x - Math.floor(x); };

function drawStars(c) {
  if (cam.drawn > 0) return; // the globe fills the screen
  for (let i = 0; i < 260; i++) {
    const s = starAt(i, 11), x = starAt(i, 12) * cam.W, y = starAt(i, 13) * cam.H;
    if (Math.hypot(x - cam.x, y - cam.y) < cam.R + 2) continue;
    c.fillStyle = `rgba(190,225,220,${.15 + .5 * s * s})`;
    c.fillRect(x, y, 1 + s, 1 + s);
  }
}

/** Beams run from the signal on the waterfall down to the place it came from. One that is beside what
 *  the waterfall shows comes from its edge, and fainter. */
function drawBeams(c, now) {
  for (let i = beams.length - 1; i >= 0; i--) {
    const b = beams[i], age = (now - b.since) / 2600, p = spots.find((s) => s.item === b.item);
    if (age > 1) { beams.splice(i, 1); continue; }
    if (!p) continue;
    // One from a signal the zoomed waterfall doesn't show comes from the edge it lies behind, and fainter.
    const there = at(b.f) / 100 * cam.W, x = clamp(there, 8, cam.W - 8), a = (1 - age) * (there < 0 || there > cam.W ? .5 : 1), long = Math.min(1, age * 6), g = c.createLinearGradient(x, 0, p.x, p.y);
    g.addColorStop(0, `rgba(255,243,207,${a * .15})`);
    g.addColorStop(1, `rgba(255,236,150,${a * .95})`);
    c.strokeStyle = g;
    c.lineWidth = 2.5;
    c.beginPath(); c.moveTo(x, 0); c.lineTo(x + (p.x - x) * long, p.y * long); c.stroke();
    c.strokeStyle = `rgba(255,236,150,${a})`;
    c.lineWidth = 2;
    c.beginPath(); c.arc(p.x, p.y, 6 + age * 34, 0, 7); c.stroke();
  }
}

setSun(() => sun);

/** Tell about what the pointer is on, wherever that has gone meanwhile. */
function pointAt() {
  const s = pointer && spotAt(pointer.x, pointer.y, 14);
  hint(s?.item ?? null, s?.x, s?.y, cam.W, s?.ring && hintOf(s));
  canvas.style.cursor = s ? 'pointer' : '';
}

let flight = null; // on the way to a place of the map: { to, M, since }
/** Go to a place, and to the scale `M` if one is given. Unlike a turn it ends exactly there, where the card leaves it free. */
function flyTo(to, M) {
  zoomTo(cam.R); // whatever moved stops here
  flight = { to, M, since: performance.now() };
  dirty = true;
  if (calm.matches) flyOn(1e9);
}
function flyOn(ms) {
  const { to, M, since } = flight, k = 1 - Math.exp(-ms / 170), goal = clearSpot(), R = M ? M / Math.cos(to.lat * RAD) * 1.001 : cam.R;
  if (!project(to.lon, to.lat).on) { turnTo(to.lon, to.lat); if (!calm.matches) return; }
  zoomTo(cam.R * (R / cam.R) ** k);
  const p = project(to.lon, to.lat);
  hold(to, p.x + (goal.x - p.x) * k, p.y + (goal.y - p.y) * k);
  if (Math.hypot(p.x - goal.x, p.y - goal.y) < .3 && Math.abs(cam.R / R - 1) < .001 || performance.now() - since > FLIGHT) flight = null;
}

export function drawWorld(now) {
  if (!on) return;
  const passed = clamp(now - frameAt, 0, 250), W = canvas.clientWidth, H = canvas.clientHeight, dense = Math.min(2, devicePixelRatio || 1);
  frameAt = now;
  learnDay();
  if (now - summed > 1000) { summed = now; sumUp(); }
  if (W < 20 || H < 20) return;
  if (canvas.width !== Math.round(W * dense) || canvas.height !== Math.round(H * dense)) { canvas.width = Math.round(W * dense); canvas.height = Math.round(H * dense); dirty = true; }
  if (resize(W, H, besideWindows())) dirty = true;
  if (step(Math.min(100, passed))) movedAt = now;
  if (flight) { flyOn(Math.min(100, passed)); movedAt = now; }
  const plays = playOn(passed);
  const busy = now - movedAt < 150;
  // Nothing moves most of the time, and then there is nothing to draw.
  if (!dirty && !busy && !plays && !beams.length && now - drawnAt < IDLE_MS) return;
  drawnAt = now;
  const c = canvas.getContext('2d');
  c.setTransform(dense, 0, 0, dense, 0, 0);
  c.clearRect(0, 0, W, H);
  sun = sunAt(sunTime());
  if (cam.drawn < 1 || !haveWorld()) { if (!paint(sun, dense)) paintPlain(c, sun, busy || plays); } else cover();
  drawStars(c);
  const more = cam.drawn > 0 && drawLand(c, now);
  if (shown('grid')) drawGrid(c, isPlaying());
  drawNames(c, now);
  drawStation(c);
  const dots = isPlaying() ? [] : drawReceivers(c, chosen());
  const marks = shown('markers') || isPlacing() ? drawMarkers(c, chosen(), dense) : [];
  const share = liveShare(), past = share < 1 && drawDay(c, chosen()), seen = share > 0 ? drawItems(c, now, chosen(), share, [...marks, ...dots]) : null;
  spots = isPlaying() || !seen ? past || [] : [...dots, ...marks, ...seen.spots];
  if (!isPlaying()) drawBeams(c, now);
  placeCard(spots, W, H, 8 + lifted() / 2, cam.left, !!flight);
  pointAt();
  dirty = more || !!seen?.moving || busy;
}

/** What is at a point of the screen, or the nearest within reach of a finger. */
function spotAt(x, y, reach) {
  let best = null, least = reach, receiver = null, near = reach;
  for (const s of spots) {
    const far = Math.hypot(s.x - x, s.y - y);
    if (s.ring) { if (far < near) { near = far; receiver = s; } } else if (far < least) { least = far; best = s; }
  }
  return !best || receiver && near + CLEARLY < least ? receiver : best;
}
function open(spot) {
  const item = spot?.item ?? null, parts = spot?.ring && !spot.color && partsAt(spot.ring);
  if (item && isPlaying()) stopDay();
  if (parts) { choose(null); return flyTo(parts, parts.M); }
  choose(item);
  if (spot?.ring) { if (cam.flat < 1 || hasPlace()) flyTo(item); return; }
  if (item && cam.flat === 0) turnTo(item.lon, item.lat);
}

/** Go to somebody who was heard, with the card about them. */
function flyToHeard({ decoder, call, place }) { flight = null; choose(find(decoder, call)); turnTo(place.lon, place.lat); movedAt = performance.now(); dirty = true; }
/** The same from another window, once the map is there: also if they aren't among what it shows now. */
export function showHeard(who) {
  if (isPlaying()) stopDay();
  const layer = find(who.decoder, who.call)?.layer ?? 'contacts';
  if (!shown(layer)) show(layer, true);
  lookTo(who.last);
  cam.touched = true; // or it would turn home once it knows where that is
  flyToHeard(who);
}

export function setupWorld() {
  const touch = () => { movedAt = performance.now(); dirty = true; }, stay = () => { flight = null; }, spot = (e) => { const b = canvas.getBoundingClientRect(); return { x: e.clientX - b.left, y: e.clientY - b.top }; };
  onMarkers(() => { dirty = true; });
  setupMarkers((m) => { stay(); if (cam.flat < 1) turnTo(m.lon, m.lat); else hold(m, cam.x, cam.y); touch(); });
  let warm = false;
  setupLight(canvas, () => { dirty = true; });
  onMapData(() => { dirty = true; if (!warm && haveWorld()) { warm = true; improve(); warmUp(); } });
  const home = () => wholeGlobe(place.grid ? place : null);
  setupPanel({ goTo: (to) => flyTo(to), zoom: (by) => { stay(); zoomBy(by); touch(); }, whole: () => { stay(); home(); touch(); }, editMarker, openMarkers, began: () => { beams.length = 0; if (cam.drawn > 0) wholeGlobe(); touch(); }, redraw: () => { dirty = true; }, fly: flyToHeard });

  const fingers = new Map();
  let press = null, pinch = null;
  const spread = () => { const [a, b] = [...fingers.values()]; return { far: Math.max(12, Math.hypot(a.x - b.x, a.y - b.y)), x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }; };
  const grip = () => { pinch = null; if (fingers.size === 2) { const s = spread(); pinch = { far: s.far, R: cam.R, place: placeAt(s.x, s.y) }; } };
  canvas.addEventListener('pointerdown', (e) => {
    if (e.button) return;
    stay();
    canvas.setPointerCapture(e.pointerId);
    fingers.set(e.pointerId, spot(e));
    // What is under the finger now is meant, even if the globe turns on until it is lifted.
    const p = spot(e);
    press = fingers.size === 1 ? { ...p, moved: false, on: spotAt(p.x, p.y, FINGER), place: placeAt(p.x, p.y) } : null;
    grip();
  });
  canvas.addEventListener('pointermove', (e) => {
    const was = fingers.get(e.pointerId), p = spot(e);
    if (!was) { if (e.pointerType !== 'touch') { pointer = p; pointAt(); } return; }
    if (press && !press.moved) { if (Math.hypot(p.x - press.x, p.y - press.y) < 5) return; press.moved = true; pointer = null; endDay(); }
    fingers.set(e.pointerId, p);
    if (pinch && fingers.size === 2) {
      const s = spread();
      zoomTo(pinch.R * s.far / pinch.far);
      if (pinch.place) hold(pinch.place, s.x, s.y);
    } else if (press) drag(p.x - was.x, p.y - was.y);
    touch();
  });
  const lift = (e) => {
    if (!fingers.delete(e.pointerId)) return;
    grip(); // two that stay go on zooming
    if (press && !press.moved && e.type === 'pointerup') {
      if (isPlacing()) putHere(press.place); else open(press.on);
    }
    // The finger that stays goes on moving the map.
    press = fingers.size === 1 ? { ...[...fingers.values()][0], moved: true } : null;
    touch();
  };
  canvas.addEventListener('pointerleave', () => { pointer = null; pointAt(); });
  canvas.addEventListener('pointerup', lift);
  canvas.addEventListener('pointercancel', lift);
  canvas.addEventListener('dblclick', (e) => { const p = spot(e); stay(); zoomBy(2, p.x, p.y); touch(); });
  canvas.addEventListener('wheel', (e) => {
    e.preventDefault();
    stay();
    const p = spot(e), lines = e.deltaMode === 1 ? 30 : 1;
    zoomBy(1.0022 ** -clamp(e.deltaY * lines, -400, 400), p.x, p.y);
    touch();
  }, { passive: false });
  canvas.addEventListener('keydown', (e) => {
    const far = e.shiftKey ? 240 : 80, acts = {
      ArrowLeft: () => drag(far, 0), ArrowRight: () => drag(-far, 0), ArrowUp: () => drag(0, far), ArrowDown: () => drag(0, -far),
      '+': () => zoomBy(1.5), '=': () => zoomBy(1.5), '-': () => zoomBy(1 / 1.5), 0: home, Enter: () => isPlacing() ? putHere(placeAt(cam.x, cam.y)) : open(spotAt(clearSpot().x, clearSpot().y, Infinity)),
    };
    if (!acts[e.key] || e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    stay();
    acts[e.key]();
    touch();
  });
}
