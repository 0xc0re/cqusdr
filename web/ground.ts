// The noise is not the same all along a band: a preamplifier rolls off, a power supply nearby lifts a part of it. This
// follows it from place to place, so that the waterfall can take off what is noise there and no more.
import { store } from './state.js';

type Row = { lo: Khz, hi: Khz, levels: Uint8Array, shift: number };
const PARTS = 64;            // of the band, each with a level of its own
const ROWS = 24, EVERY = 20; // rows to judge by, and how far they are apart: a second
const SOME = 6;              // with so many it can begin
const LOW = .2;              // the part of the levels at a place that is surely noise
const REACH = 9, LEAST = .25; // parts on each side to compare with, and how many of those are taken to be free of stations
const SOFT = 4;              // parts on each side it is evened out with
const MOST: [number, number] = [-5, 20];       // levels it may lift and lower a place; 1.7 are a decibel
const CHANGED = 2;           // levels that are worth drawing everything again
let rows: Row[] = [], seen = 0, known: { lo: Khz, w: Khz, off: Float32Array } | null = null; // `off` is what to take off in each part

/** Another band has another ground. */
export function forgetGround(): void { rows = []; seen = 0; known = null; }

const counts = new Uint32Array(256);
/** The level that `part` of the values lie below. */
function lowOf(from: number, to: number): number {
  counts.fill(0);
  let some = 0;
  for (const { levels, shift } of rows) for (let x = from; x < to; x++) if (levels[x]) { counts[Math.max(0, Math.min(255, levels[x]! + shift | 0))]!++; some++; }
  let level = 0;
  for (let n = 0; level < 255 && (n += counts[level]!) < some * LOW;) level++;
  return some ? level : NaN;
}
/** Take a row of all the band that is seen, now and then. True if all of it should be drawn again. */
export function learnGround(row: Row): boolean {
  const [one] = rows;
  if (one && (one.lo !== row.lo || one.hi !== row.hi || one.levels.length !== row.levels.length)) { rows = []; seen = 0; }
  if (seen++ % EVERY) return false;
  rows.push(row);
  if (rows.length > ROWS) rows.shift();
  if (rows.length < SOME || rows.length % SOME && rows.length < ROWS || rows.length === ROWS && seen / EVERY % 5 >= 1) return false;
  const wide = row.levels.length, low = Array.from({ length: PARTS }, (_, i) => lowOf(Math.floor(i * wide / PARTS), Math.floor((i + 1) * wide / PARTS)));
  const near = (all: number[], i: number, reach: number) => all.slice(Math.max(0, i - reach), i + reach + 1).filter((v) => !Number.isNaN(v));
  // A station lies higher than what is beside it, so the lower ones around a place say what its noise is.
  const free = low.map((_, i) => { const some = near(low, i, REACH).sort((a, b) => a - b); return some[Math.floor(some.length * LEAST)] ?? NaN; });
  const even = free.map((_, i) => { const some = near(free, i, SOFT); return some.reduce((a, b) => a + b, 0) / some.length; });
  const usual = [...even].filter((v) => !Number.isNaN(v)).sort((a, b) => a - b)[PARTS >> 1];
  if (usual == null) return false;
  const off = Float32Array.from(even, (v) => Number.isNaN(v) ? 0 : Math.max(MOST[0], Math.min(MOST[1], v - usual)));
  const old = known, jump = !old || old.lo !== row.lo || off.some((v, i) => Math.abs(v - (old.off[i] ?? 0)) > CHANGED);
  if (!jump) return false; // small changes would only show as edges between rows
  known = { lo: row.lo, w: row.hi - row.lo, off };
  return store.ground;
}
/** Take the ground off levels that lie from `lo` on, `step` apart. */
export function level(out: Float32Array, lo: Khz, step: Khz): void {
  if (!known || !store.ground) return;
  const { off, w } = known, first = ((lo + step / 2 - known.lo) / w) * PARTS - .5, by = step / w * PARTS;
  for (let x = 0; x < out.length; x++) {
    if (out[x]! < 0) continue; // here and below no place lies outside: `p` stays under the last part
    const p = Math.max(0, Math.min(PARTS - 1.001, first + x * by)), i = p | 0, v = out[x]! - (off[i]! + (off[i + 1]! - off[i]!) * (p - i));
    out[x] = v > 0 ? v : 0;
  }
}
