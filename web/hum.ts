// Lines that are always there, to the same strength and only a few hertz wide, come from power supplies and
// the like. They step back behind what people send.
import { BYTES_PER_DB } from './tones.js';

export const LOOKS = 48, APART = 20; // rows that show whether a line ever changes, and how far apart they are: a second
export const REACH = 16;     // columns on each side that show what the band is like around a line
const HUM_DB = [3, 26] as const; // a line this far above its surroundings may be hum; a stronger one is a station
const PIECE = 600;           // columns looked at in one go

/** A job that is made to be done bit by bit, and what comes of it. */
export type Job<T> = Generator<undefined, T, unknown>;
/** For each column how much to take off, and the level around it, below which nothing is taken. */
export type Hum = { fade: Float32Array<ArrayBuffer>, usual: Float32Array<ArrayBuffer> };

/** How much to take off each column. A few columns at a time, so that nothing else has to wait. */
export function* findHum(rows: Float32Array[], W: number): Job<Hum> {
  const out = new Float32Array(W), usual = new Float32Array(W);
  if (rows.length < 10) return { fade: out, usual };
  const low = new Float32Array(W), at = rows.length * .12 | 0, least = new Float32Array(at + 1);
  // Every row has W columns, and no place below lies outside of its array: `near` has room for one more than is ever in it.
  for (let x = 0; x < W; x++) {
    // The level that few of the rows are below.
    let n = 0;
    for (let k = 0; k < rows.length; k++) {
      const v = rows[k]![x]!;
      if (n > at && v >= least[at]!) continue;
      let i = n > at ? at : n++;
      for (; i > 0 && least[i - 1]! > v; i--) least[i] = least[i - 1]!;
      least[i] = v;
    }
    low[x] = least[at]!;
    if (x % PIECE === PIECE - 1) yield;
  }
  // What the band around it is like without it: the middle one of all that lie near, kept in order.
  const near = new Float32Array(REACH * 2 + 2);
  let n = 0;
  const find = (v: number) => { let a = 0, b = n; while (a < b) { const m = a + b >> 1; if (near[m]! < v) a = m + 1; else b = m; } return a; };
  const add = (v: number) => { const i = find(v); near.copyWithin(i + 1, i, n++); near[i] = v; };
  for (let x = 0; x < Math.min(W, REACH); x++) add(low[x]!);
  for (let x = 0; x < W; x++) {
    if (x + REACH < W) add(low[x + REACH]!);
    if (x > REACH) { const i = find(low[x - REACH - 1]!); near.copyWithin(i, i + 1, n--); }
    const middle = usual[x] = near[n >> 1]!, over = (low[x]! - middle) / BYTES_PER_DB;
    if (low[x]! >= 0 && over > HUM_DB[0] && over < HUM_DB[1]) out[x] = (low[x]! - middle) * .9;
    if (x % PIECE === PIECE - 1) yield;
  }
  // The edges of a line that lies between two columns.
  for (let x = 1; x < W - 1; x++) if (!out[x] && (out[x - 1] || out[x + 1])) out[x] = Math.max(0, Math.min(out[x - 1] || out[x + 1]!, low[x]! - Math.min(low[x - 1]!, low[x + 1]!)));
  return { fade: out, usual };
}
/** Do all of a job that is made to be done bit by bit. */
export function all<T>(job: Job<T>): T { for (;;) { const { done, value } = job.next(); if (done) return value; } }
export const humOf = (rows: Float32Array[], W: number): Hum => all(findHum(rows, W));
