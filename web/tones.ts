// Which color a level gets: the ramp somebody chose, over the noise and the range of the band.
import { colorAt, stops } from './ramps.js';
import { store } from './state.js';
import { clamp } from './util.js';
import type { Rgb } from './ramps.js';

export const BYTES_PER_DB = 1.7;    // from the frame format
const NOISE_AT = .07, QUIET_AT = .025, LEAST_DB = 32, MOST_DB = 58; // the colors span this much, as the signals need
/** Smaller changes of the noise or the range, in levels and dB, are not worth other colors. */
const SAME = [.5, 2] as const, FINE = 4; // parts of a level that the noise is measured in
/** The color of each level, ready for a picture, and of a place where nothing was received. */
export const bright = new Uint32Array(256);
export let empty = 0, trace: number[] = [], ramp = stops(store.ramp);
const HUSH = .3; // what is left of the height of noise over its own level, with a quiet background
let floor = 0, floorKnown = false, range = 42, swing = 5; // levels that noise swings by
/** Goes up with every change of the colors. */
export let toned = 0;

/** 0 to 1, with the band's own noise always near the bottom. */
export const strength = (level: number): number => level < 0 ? 0 : colorFor(level - floor);
/** Darker at the bottom, where the noise is, and unchanged from a third up. */
/** Noise swings around its level. What is within that is brought down, and what is clearly above it stays as it is. */
function hushed(over: number, swing: number): number {
  if (!store.ground || over <= 0) return over;
  const t = clamp((over / swing - 1.6) / 2.4, 0, 1);
  return over * (HUSH + (1 - HUSH) * t * t * (3 - 2 * t));
}
const deep = (v: number) => v < .32 ? v * (.5 + .5 * v / .32) : v;
/** The same for a level given as what it is above the noise. The listener's own taste comes on top. */
export const colorFor = (over: number, by = swing): number => clamp((store.ground ? QUIET_AT : NOISE_AT) + store.bright / 200 + hushed(over, by) / (BYTES_PER_DB * range * 2 ** (-store.contrast / 60)), 0, .999);
/** How far a level is above the noise, in dB. */
export const aboveNoise = (level: number): number => (level - floor) / BYTES_PER_DB;

export const floorNow = (): number => floor;

// In 3D the noise is the ground, and what stands out of it is as high as it is strong.
const GROUND = .17, BEND = 1.1; // the part of the range that is ground, and how much the strong ones stand out more
/** How high a level stands, 0 to 1. */
export const heightOf = (level: number): number => level < 0 ? 0 : clamp(((level - floor) / (BYTES_PER_DB * range * 2 ** (-store.contrast / 60)) - GROUND) / (1 - GROUND), 0, 1) ** BEND;
/** The strength of what stands so high. */
export const strengthOf = (height: number): number => clamp(NOISE_AT + store.bright / 200 + GROUND + height ** (1 / BEND) * (1 - GROUND), 0, .999);

/** The color of each level over another noise than the band's, for a picture. */
export function tints(floor: number, by: number): Uint32Array {
  return Uint32Array.from({ length: 256 }, (_, level) => {
    const [r, g, b] = colorAt(ramp, deep(level ? colorFor(level - floor, by) : 0));
    return 255 << 24 | b << 16 | g << 8 | r;
  });
}
/** What those colors go by, to tell when they have changed: the ramp, and where on it something fairly strong is. */
export const tasteNow = (): { ramp: string, at: number } => ({ ramp: `${store.ramp} ${store.ground}`, at: colorFor(BYTES_PER_DB * 15) });

function setFloor(value: number) {
  floor = value;
  floorKnown = true;
  toned++;
  for (let level = 0; level < 256; level++) {
    const [r, g, b] = colorAt(ramp, deep(strength(level)));
    bright[level] = 255 << 24 | b << 16 | g << 8 | r;
  }
}

/** Use the ramp this browser has chosen. The caller redraws. */
export function useRamp(): void {
  ramp = stops(store.ramp);
  const [r, g, b] = ramp[0]!, known = floorKnown; // every ramp has some
  empty = 255 << 24 | b << 16 | g << 8 | r;
  // The line above takes a middle color of the ramp, light enough to see on the dark.
  const middle = colorAt(ramp, .5), lighten = Math.max(0, .75 - Math.max(...middle) / 255 * .3);
  trace = middle.map((c) => Math.round(c + (255 - c) * lighten));
  setFloor(floor);
  floorKnown = known;
}
useRamp();

/** The noise level of some rows, a low percentile so that signals don't count, and how far the strongest
 *  rise above it, in dB. A part of a band goes by the noise of all of it, or zooming would change every color. */
function measure(rows: Float32Array[], part: boolean): { level: number, swings: number, most: number } | null {
  const counts = new Uint32Array(256 * FINE); // every place asked for below is one of these
  let total = 0;
  for (const row of rows) for (const level of row) if (level >= 0) { counts[Math.min(level * FINE | 0, counts.length - 1)]!++; total++; }
  if (!total) return null;
  let seen = 0, level = 0;
  while (level < counts.length - 1 && (seen += counts[level]!) < total * .35) level++;
  // The lower half of a bell curve tells how wide it is, whatever stations there are above.
  let few = 0, tenth = 0;
  while (tenth < level && (few += counts[tenth]!) < total * .1) tenth++;
  const swings = clamp((level - tenth) / FINE / .9, 2, 10);
  let strong = counts.length - 1;
  for (let over = 0; strong > level && (over += counts[strong]!) < total * .002;) strong--;
  level = part && floorKnown ? floor : level / FINE + .5;
  return { level, swings, most: clamp((strong / FINE - level) / BYTES_PER_DB + 6, LEAST_DB, MOST_DB) };
}

/** Ease along with the band over `moved` rows. Rows already drawn keep their colors, so nothing flashes.
 *  True when there was nothing to go by until now. */
export function follow(rows: Float32Array[], moved: number, part: boolean): boolean {
  const now = measure(rows, part);
  if (now && !floorKnown) { range = now.most; swing = now.swings; setFloor(now.level); return true; }
  if (now && moved && (Math.abs(now.level - floor) > SAME[0] || Math.abs(now.most - range) > SAME[1])) {
    const step = Math.min(1, Math.abs(moved) * .02);
    range += (now.most - range) * step;
    swing += (now.swings - swing) * step;
    setFloor(floor + (now.level - floor) * step);
  }
  return false;
}
/** Another band has its own noise level. */
export function forgetTones(): void { floorKnown = false; }
