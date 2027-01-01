// Where the World view looks: a globe from afar, a flat map from close by, and everything in
// between while one turns into the other.
import { calm, clamp } from './util.js';

/** A place on the Earth, in degrees. */
export type LatLon = { lat: number, lon: number };
/** The same with how far up it is on the flat map: see upOf(). */
export type Placed = LatLon & { up: number };
/** A direction from the middle of the Earth, of length 1. */
export type Direction = [x: number, y: number, z: number];
/** What projectBall() needs of a place: its direction, and where it is on the flat map. */
export type Ball = [...Direction, lon: number, up: number];
/** Where a place is on the screen, in pixels, and whether it is on our side of the globe. */
export type OnScreen = { x: number, y: number, on: boolean };

export const RAD = Math.PI / 180;
const FLATTENS = 1.7;            // the globe is flat once it has grown this much beyond the screen
const NORTHMOST = 80, EASE = 90; // degrees, milliseconds
const smooth = (u: number): number => { u = clamp(u, 0, 1); return u * u * (3 - 2 * u); };
export const wrap = (lon: number): number => ((lon + 540) % 360 + 360) % 360 - 180;
/** Up the flat map, in the same unit as the longitude in radians. */
export const upOf = (lat: number): number => Math.asinh(Math.tan(clamp(lat, -85, 85) * RAD));

/** `R` is how many pixels a radian of the Earth takes where we look, which is at `x` and `y` on the
 *  screen: in the middle of what the windows at the left leave free. */
export const cam = {
  lon: -75, lat: 28, R: 0, W: 0, H: 0, x: 0, y: 0, left: 0, most: 160_000, touched: false,
  // Worked out from those by look(): how far the drawn map covers the picture of the globe, how far that has been
  // flattened, how many times it was doubled since it is flat, pixels for a radian along the equator of the flat map,
  // how far up we look on that, and what is to the right, up and towards us on the globe.
  drawn: 0, flat: 0, beyond: 0, M: 0, up: 0, axes: { E: [0, 1, 0], N: [0, 0, 1], O: [1, 0, 0] } as { E: Direction, N: Direction, O: Direction }, // look() writes others there
};
let goal: { R: number, x: number, y: number, place: LatLon | null, whole?: boolean } | null = null, turning: LatLon | null = null; // where a zoom or a turn is going
let taken = 0;                   // how much of the left lies under windows, which `cam.left` follows

const base = (): number => Math.min(cam.H * .52, (cam.W - cam.left) * .46);
const grown = (): number => Math.hypot(Math.max(cam.x, cam.W - cam.x), cam.H / 2) * 1.02;
/** The scale of the flat map is what is limited, and away from the equator that takes a larger globe. */
const limit = (R: number): number => clamp(R, base() * .7, Math.max(cam.most / Math.cos(cam.lat * RAD), base()));

/** `beside` is how many pixels at the left lie under windows. */
export function resize(W: number, H: number, beside = 0): boolean {
  taken = Math.min(beside, W / 2);
  if (W === cam.W && H === cam.H) return false;
  fit(W, H, cam.W ? cam.left : taken);
  return true;
}
function fit(W: number, H: number, from: number): void {
  const old = cam.W ? base() : 0, wasRound = !old || cam.R < grown(), wasFlat = cam.flat === 1;
  Object.assign(cam, { W, H, left: from, x: (W + from) / 2, y: H / 2 } satisfies Partial<typeof cam>);
  // A globe keeps filling its place; a map keeps its scale.
  cam.R = wasRound ? limit(old ? cam.R / old * base() : base()) : limit(wasFlat ? Math.max(cam.R, grown() * FLATTENS) : cam.R);
  look();
}
/** Work out everything that depends on where we look. */
function look(): void {
  const a = cam.lon * RAD, b = cam.lat * RAD, C = Math.cos(a), S = Math.sin(a), c = Math.cos(b), s = Math.sin(b);
  const u = Math.log(cam.R / grown()) / Math.log(FLATTENS);
  cam.axes = { E: [-S, C, 0], N: [-s * C, -s * S, c], O: [c * C, c * S, s] };
  cam.drawn = smooth(u / .4);
  cam.flat = smooth((u - .25) / .75);
  cam.beyond = (u - 1) * Math.log2(FLATTENS);
  cam.M = cam.R * c;
  cam.up = upOf(cam.lat);
}

/** Where a place is on the screen. `up` is `upOf(lat)`, if known already. */
export function project(lon: number, lat: number, up = upOf(lat)): OnScreen {
  const t = cam.flat, x0 = cam.x, y0 = cam.y, across = wrap(lon - cam.lon) * RAD;
  if (t === 1) return { x: x0 + across * cam.M, y: y0 - (up - cam.up) * cam.M, on: true };
  const a = lon * RAD, b = lat * RAD, c = Math.cos(b), p: Direction = [c * Math.cos(a), c * Math.sin(a), Math.sin(b)];
  const q = round(p[0], p[1], p[2]);
  return { x: x0 + mix(q.x, across * cam.M, t), y: y0 - mix(q.y, (up - cam.up) * cam.M, t), on: q.on };
}
/** The same for many places that stay: `ballOf` is worked out once. */
export function projectBall([x, y, z, lon, up]: Ball): OnScreen {
  const q = round(x, y, z), t = cam.flat;
  q.x = cam.x + (t ? mix(q.x, wrap(lon - cam.lon) * RAD * cam.M, t) : q.x);
  q.y = cam.y - (t ? mix(q.y, (up - cam.up) * cam.M, t) : q.y);
  return q;
}
export function ballOf(lon: number, lat: number): Ball {
  const a = lon * RAD, b = lat * RAD, c = Math.cos(b);
  return [c * Math.cos(a), c * Math.sin(a), Math.sin(b), lon, upOf(lat)];
}
const mix = (a: number, b: number, t: number): number => a + (b - a) * t;
/** The globe as seen from far away. What is behind it lands outside its edge, so shapes stay whole. */
export function round(px: number, py: number, pz: number): OnScreen {
  const { E, N, O } = cam.axes;
  let x = px * E[0] + py * E[1], y = px * N[0] + py * N[1] + pz * N[2];
  const on = px * O[0] + py * O[1] + pz * O[2] > 0;
  if (!on) { const r = Math.hypot(x, y) || 1e-9; x *= (2 - r) / r; y *= (2 - r) / r; }
  return { x: x * cam.R, y: y * cam.R, on };
}
/** The place under a point of the screen, or null next to the globe. */
export function placeAt(x: number, y: number): LatLon | null {
  const dx = x - cam.x, dy = cam.y - y;
  if (cam.flat > 0) {
    const p = { lon: wrap(cam.lon + dx / cam.M / RAD), lat: clamp(Math.atan(Math.sinh(cam.up + dy / cam.M)) / RAD, -84, 84) };
    for (let i = 0; i < 8 && cam.flat < 1; i++) {
      const q = project(p.lon, p.lat);
      p.lon = wrap(p.lon + (x - q.x) / cam.R / Math.max(.2, Math.cos(p.lat * RAD)) / RAD);
      p.lat = clamp(p.lat - (y - q.y) / cam.R / RAD, -84, 84);
    }
    return p;
  }
  const X = dx / cam.R, Y = dy / cam.R, q = X * X + Y * Y;
  if (q >= 1) return null;
  const Z = Math.sqrt(1 - q), { E, N, O } = cam.axes, v = (i: 0 | 1 | 2) => X * E[i] + Y * N[i] + Z * O[i];
  return { lon: Math.atan2(v(1), v(0)) / RAD, lat: Math.asin(clamp(v(2), -1, 1)) / RAD };
}

/** Follow a hand that drags the map by this many pixels. */
export function drag(dx: number, dy: number): void {
  const M = cam.M, wasFlat = cam.flat === 1;
  turning = null;
  cam.touched = true;
  if (goal) { goal.x += dx; goal.y += dy; } // a zoom that isn't over goes on around the same place
  shift(dx, dy);
  // A flat map keeps its scale while it moves, so nothing on it has to be drawn again.
  if (wasFlat) { cam.R = Math.max(grown() * FLATTENS, M / Math.cos(cam.lat * RAD)); if (goal) goal.R = Math.max(goal.R, cam.R); look(); }
}
function shift(dx: number, dy: number): void {
  cam.lon = wrap(cam.lon - dx / cam.R / Math.max(.2, Math.cos(cam.lat * RAD)) / RAD);
  cam.lat = clamp(cam.flat === 1 ? Math.atan(Math.sinh(cam.up + dy / cam.M)) / RAD : cam.lat + dy / cam.R / RAD, -NORTHMOST, NORTHMOST);
  look();
}
/** Move so that a place is at a point of the screen. */
export function hold(place: LatLon, x: number, y: number): void {
  for (let i = 0; i < 5; i++) {
    const p = project(place.lon, place.lat);
    if (!p.on || Math.abs(p.x - x) + Math.abs(p.y - y) < .05) return;
    shift(x - p.x, y - p.y);
  }
}
/** Zoom by a factor around a point. */
export function zoomBy(factor: number, x = cam.x, y = cam.y): void {
  turning = null;
  cam.touched = true;
  goal = { R: limit((goal?.R ?? cam.R) * factor), x, y, place: goal && goal.x === x && goal.y === y ? goal.place : placeAt(x, y) };
  if (calm.matches) step(1e9);
}
/** At once, for two fingers. */
export function zoomTo(R: number): void { goal = null; turning = null; cam.touched = true; cam.R = limit(R); look(); }
export function turnTo(lon: number, lat: number): void {
  goal = null;
  turning = { lon, lat: clamp(lat, -60, 65) };
  if (calm.matches) step(1e9);
}
/** All of the globe, turned to a place if one is given. */
export function wholeGlobe(home?: LatLon | null): void {
  if (home) turnTo(home.lon, home.lat);
  cam.touched = true;
  goal = { R: base(), x: cam.x, y: cam.y, place: null, whole: true };
  if (calm.matches) step(1e9);
}

/** Go on with a zoom or turn. True while something moves. */
export function step(ms: number): boolean {
  let moves = false;
  if (cam.left !== taken) {
    const on = calm.matches ? taken : cam.left + (taken - cam.left) * (1 - Math.exp(-ms / 160));
    fit(cam.W, cam.H, Math.abs(taken - on) < .5 ? taken : on);
    moves = true;
  }
  if (turning) {
    const across = wrap(turning.lon - cam.lon), up = turning.lat - cam.lat, k = 1 - Math.exp(-ms / 260);
    cam.lon = wrap(cam.lon + across * k);
    cam.lat += up * k;
    if (Math.abs(across) + Math.abs(up) < .3) turning = null;
    look();
    moves = true;
  }
  if (!goal) return moves;
  if (goal.whole) goal.R = base();
  const left = Math.log(goal.R / cam.R), done = Math.abs(left) < .002;
  cam.R = done ? goal.R : cam.R * Math.exp(left * (1 - Math.exp(-ms / EASE)));
  look();
  if (goal.place) hold(goal.place, goal.x, goal.y);
  if (done) goal = null;
  return true;
}
