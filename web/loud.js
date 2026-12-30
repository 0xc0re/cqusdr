// How loud a voice was at each moment, worked out from the rows of the waterfall and kept for a while.
import { NOISE, sampleRow } from './history.js';
import { BYTES_PER_DB } from './tones.js';
import { clamp } from './util.js';

export const STEP = 100;                             // milliseconds for which one loudness is worked out: two rows of the waterfall
const KEPT = 4096;                                   // of them, which is more than the longest view
export const LOW = 4, FULL = 26, LOUD = 6;           // dB: what noise alone reaches, what fills a bar beyond that, and what counts as heard

/** What is known of a lane. */
export const earFor = (l) => ({ l, heard: new Float32Array(KEPT), when: new Float64Array(KEPT).fill(-1), top: 0 });
const rows = new Map(); // so many columns -> room for them
/** Decibels over the noise around it, or NaN where nothing was received. */
function loudness(l, n) {
  const wide = Math.max(l.hi - l.lo, .3), side = Math.max(wide * 2, 1.5), inner = clamp(Math.round(wide / .25), 2, 12), col = wide / inner, outer = Math.ceil(side / col), all = inner + outer * 2;
  if (!rows.has(all)) rows.set(all, new Float32Array(all));
  const row = rows.get(all), from = (l.lo + l.hi) / 2 - wide / 2 - outer * col;
  let best = NaN;
  for (const slot of [n * 2, n * 2 + 1]) {
    if (!sampleRow(slot, from, all * col, row) || row[outer] < 0) continue;
    const top = row.slice(outer, outer + inner).sort().subarray(inner >> 1);
    const around = [...row.subarray(0, outer), ...row.subarray(outer + inner)].filter((v) => v >= 0).sort((a, b) => a - b);
    // Beside a crowd there is no noise to be seen, so it counts as no higher than a little over the band's own.
    const noise = Math.min(around[Math.floor(around.length * .3)] ?? NOISE, NOISE + 10 * BYTES_PER_DB), over = (top.reduce((a, b) => a + b) / top.length - noise) / BYTES_PER_DB;
    if (!(best > over)) best = over;
  }
  return best;
}
export function loudAt(ear, n) {
  const i = n % KEPT;
  if (ear.when[i] !== n) { ear.when[i] = n; ear.top = Math.max(ear.top, n); ear.heard[i] = loudness(ear.l, n); }
  return ear.heard[i];
}
/** The loudest of `many` steps from `n` on. */
export function loudest(ear, n, many) {
  let most = NaN;
  for (let q = n; q < n + many; q++) { const db = loudAt(ear, q); if (!(most > db)) most = Number.isNaN(db) ? most : db; }
  return most;
}
/** When it was last heard before a moment, as far as that is known. */
export function lastLoud(ear, now) {
  for (let n = Math.floor(now / STEP) - 1, k = 0; k < KEPT - 1; k++, n--) if (ear.when[n % KEPT] === n && ear.heard[n % KEPT] > LOUD) return n * STEP;
  return -Infinity;
}
/** Rows came for these steps and later ones, so they are worked out again. */
export function forgetLoud(ear, from) { for (let n = Math.max(from, ear.top - KEPT + 1); n <= ear.top; n++) ear.when[n % KEPT] = -1; }
