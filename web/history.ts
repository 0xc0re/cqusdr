// Every spectrum row received lately, so zooming, panning and going back redraw at once.
import { learnGround, level } from './ground.js';
/** A row as it is kept. `shift` is what brings its noise to NOISE. */
export type Row = { lo: Khz, hi: Khz, levels: Uint8Array, width: Khz, shift: number, view: RowView };
/** All rows for the same part of the band with as many columns, `width` kilohertz each. `held` is their noise, of rows of now and
 *  of those that fill in, and `some` are those to measure by. `live` is the first slot of now. */
type RowView = {
  lo: Khz, hi: Khz, width: Khz, held: [number | null, number | null], came: number, some: Row[], live: number,
  means: Map<number, { of: number, by: RowView | null, lift: number }>,
  /** What was asked for last, and what it was worked out to be from how many rows. */
  at: number, lift: number, of?: number,
};
export const ROW_MS = 50;
const SAME = 1.01; // columns in one pixel that are still taken for one, as rounding makes them a little more or less
const MOST = 3;    // rows kept for one moment
const ROOM = 96e6, ROW = 200; // bytes for all rows, and what each takes besides its levels
const slots = new Map<number, Row[]>(); // twentieth of a second -> rows covering different parts of the band, coarse to fine
let sweepAt = 0, touched = -1, held = 0;

/** Every row is shifted so that its own noise lies here. When the radio changes its gain or lightning
 *  lifts the whole band at once, only the signals still stand out, and nothing flashes. */
export const NOISE = 60;
const counts = new Uint16Array(256);
/** The level `part` of the columns stay below. Low, so that even a voice filling most of the view doesn't count. */
export function quietOf(levels: Uint8Array, part = .15): number {
  counts.fill(0);
  let some = 0, level = 0;
  for (const v of levels) if (v) { counts[v]!++; some++; } // a byte is always one of the 256
  for (let seen = 0; level < 255 && (seen += counts[level]!) < some * part;) level++;
  return level;
}
/** Follow a jump at once and a drift slowly, or the grain of the noise would show as stripes. */
export const steady = (held: number | null | undefined, now: number): number => held == null || Math.abs(now - held) > 2 ? now : held + (now - held) * .05;

/** The twentieth of a second a moment lies in. */
export const slotOf = (ms: SignalMs): number => Math.floor(ms / ROW_MS);

// ---------- the noise of each view ----------
// A pixel shows the strongest of what lies in it. So the finer the columns, the lower and the rougher the noise,
// and next to each other rows of two views would show as two blocks. Every view is therefore leveled by the mean
// of its noise at the width it is drawn, against the view that shows the most of the band.
const SAMPLES = 24, EVERY = 8;  // rows of a view to measure by, and how far they are apart
const FEWEST = 48;              // columns that say something about the noise of a place
const ROUGH = .016;             // levels that noise looks brighter for each it swings, squared
const views = new Map<string, RowView>();
let widest: RowView | null = null;

function viewOf(lo: Khz, hi: Khz, count: number): RowView {
  const key = `${lo},${hi},${count}`;
  let v = views.get(key);
  if (!v) {
    v = { lo, hi, width: (hi - lo) / count, held: [null, null], came: 0, some: [], means: new Map(), at: NaN, lift: 0, live: -1 };
    if (views.size > 40) views.delete(views.keys().next().value!); // there are 40
  } else views.delete(key);
  views.set(key, v);
  const apart = widest && (hi <= widest.lo || lo >= widest.hi);
  if (!widest || apart || hi - lo >= (widest.hi - widest.lo) * .97 && v.width < widest.width * 2) widest = v;
  return v;
}
/** The mean of the noise between two frequencies, with `per` columns in one pixel. What stands out doesn't count. */
function noiseOf(v: RowView, per: number, lo: Khz, hi: Khz): number {
  const all = v.some[0]!.levels.length, // only asked for where there are some. Below, every place is inside of its array
    from = Math.max(0, Math.floor((lo - v.lo) / v.width)), to = Math.min(all, Math.ceil((hi - v.lo) / v.width));
  const sums = new Float32Array(Math.max(1, Math.floor((to - from) / per))), squares = new Float32Array(sums.length), n = v.some.length;
  for (const { levels, shift } of v.some) {
    for (let x = 0; x < sums.length; x++) {
      const a = from + x * per;
      let most = 0;
      for (let i = Math.floor(a), end = Math.min(to, a + per); i < end; i++) if (levels[i]! > most) most = levels[i]!;
      const level = most ? most + shift : -1e6; // nothing was received there
      sums[x]! += level;
      squares[x]! += level * level;
    }
  }
  const swings = squares.map((q, x) => q / n - (sums[x]! / n) ** 2).filter((_, x) => sums[x]! > 0).sort();
  const there = sums.filter((s) => s > 0).sort(), at = (part: number) => there[Math.floor(there.length * part)]! / n;
  // The lower part of a bell curve tells where its middle is. Rough noise looks a little brighter than smooth noise.
  return there.length ? at(.3) + (at(.3) - at(.1)) * .69 + swings[swings.length >> 1]! * ROUGH : NOISE;
}
/** What to add to the rows of a view when `per` of its columns fall into one pixel. */
function liftOf(v: RowView, per: number): number {
  if (!v.some.length) return 0;
  if (v.at === per && v.of === v.some.length) return v.lift;
  const step = per > SAME ? Math.round(Math.log2(per) * 4) : 0;
  let mean = v.means.get(step);
  // Again when there are twice as many rows to go by.
  if (!mean || v.some.length >= mean.of * 2 || v.some.length === SAMPLES && mean.of < SAMPLES || mean.by !== widest) {
    const wide = widest;
    let place = 0;
    if (wide && wide !== v && wide.some.length && v.hi - v.lo < (wide.hi - wide.lo) * .97) {
      // Some parts of a band are noisier than others, and that should show as much as it does from afar.
      const more = Math.max(0, FEWEST * wide.width - (v.hi - v.lo)) / 2;
      place = Math.min(20, Math.max(-10, noiseOf(wide, 1, v.lo - more, v.hi + more) - noiseOf(wide, 1, wide.lo, wide.hi)));
    }
    v.means.set(step, mean = { of: v.some.length, by: wide, lift: NOISE + place - noiseOf(v, step ? 2 ** (step / 4) : 1, v.lo, v.hi) });
  }
  Object.assign(v, { at: per, of: v.some.length, lift: mean.lift } satisfies Partial<typeof v>);
  return mean.lift;
}

// ---------- keeping rows ----------
let batch: { view: RowView, since: ClockMs, at: ClockMs, rows: [number, Row][], done: boolean } | null = null, released = false;
/** Keep a row. `lo` and `hi` are the edges it was made for, in kilohertz. Rows sent to fill in what is on the
 *  screen come in one go after a change of view, so these wait for each other and appear together. */
export function addRow(ms: SignalMs, lo: Khz, hi: Khz, levels: Uint8Array, keepSeconds: number, earlier = false): void {
  const slot = slotOf(ms), v = viewOf(lo, hi, levels.length), i = earlier ? 1 : 0;
  v.held[i] = steady(v.held[i], quietOf(levels));
  const row: Row = { lo, hi, levels, width: v.width, shift: NOISE - v.held[i], view: v };
  if (v.came++ % EVERY === 0) { v.some.push(row); if (v.some.length > SAMPLES) v.some.shift(); }
  if (earlier) return wait(slot, row);
  if (v.live < 0 || slot < v.live) v.live = slot;
  put(slot, row);
  if (v === widest && learnGround(row)) released = true;
  touched = touched < 0 ? slot : Math.min(touched, slot);
  if (slot > sweepAt + 600) {
    sweepAt = slot;
    for (const s of slots.keys()) if (s < slot - keepSeconds * 1000 / ROW_MS) drop(s);
  }
}
const sizeOf = (rows?: Row[]): number => rows?.reduce((sum, r) => sum + r.levels.length + ROW, 0) ?? 0;
function drop(slot: number): void { held -= sizeOf(slots.get(slot)); slots.delete(slot); }
/** Bytes that the rows take. */
export const taken = (): number => held;
function put(slot: number, row: Row): void {
  // A finer row that covers an older one replaces it; the rest is drawn coarse to fine.
  const rows = (slots.get(slot) ?? []).filter((r) => r.lo < row.lo || r.hi > row.hi || r.width < row.width * .99);
  rows.push(row);
  rows.sort((a, b) => b.width - a.width);
  if (rows.length > MOST) {
    // The one that shows the most of the band stays, for whoever zooms out again.
    const most = rows.reduce((a, b) => b.hi - b.lo > a.hi - a.lo ? b : a);
    rows.splice(rows.findIndex((r) => r !== most && r !== row), 1);
  }
  held += sizeOf(rows) - sizeOf(slots.get(slot));
  // What came first goes first. The server sends it again to whoever goes back there.
  slots.delete(slot);
  slots.set(slot, rows);
  while (held > ROOM && slots.size > 1) drop(slots.keys().next().value!);
}

const HUSH = 120, LONGEST = 700; // milliseconds without another row, and that a slow line may keep people waiting
function wait(slot: number, row: Row): void {
  const now = performance.now();
  if (batch && (batch.view !== row.view || now - batch.since > LONGEST)) release();
  batch ??= { view: row.view, since: now, at: now, rows: [], done: false };
  batch.at = now;
  batch.rows.push([slot, row]);
  if (row.view.live >= 0 && slot >= row.view.live - 2) batch.done = true;
}
function release(): void {
  if (!batch) return;
  for (const [slot, row] of batch.rows) put(slot, row);
  batch = null;
  released = true;
}
/** Whether rows are on their way that will appear together. */
export const isWaiting = (): boolean => !!batch;
/** True once after such rows have appeared. */
export function takeReleased(now: ClockMs = performance.now()): boolean {
  if (batch && (batch.done || now - batch.at > HUSH || now - batch.since > LONGEST)) release();
  const r = released;
  released = false;
  return r;
}

/** The earliest slot that changed since the last call, or -1. */
export function takeTouched(): number { const t = touched; touched = -1; return t; }

/** Levels for `out.length` columns starting at `lo`; -1 where nothing was received.
 *  Where a slot has nothing it shows the row before it, unless the gap is longer than half a second. */
export function sampleRow(slot: number, lo: Khz, width: Khz, out: Float32Array): boolean {
  if (!rowAt(slot, lo, width, out)) return false;
  level(out, lo, width / out.length);
  return true;
}
function rowAt(slot: number, lo: Khz, width: Khz, out: Float32Array): boolean {
  out.fill(-1);
  const step = width / out.length, near = step * .001, hi = lo + width;
  let a = Infinity, b = -Infinity; // what is filled already
  for (let back = 0; back < 10; back++) {
    const rows = slots.get(slot - back);
    if (!rows) continue;
    const first = a === Infinity, all = (r: Row) => r.lo <= lo + near && r.hi >= hi - near;
    // One row that is fine enough for all of it is enough.
    const best = rows.find((r) => r.width <= step * SAME && all(r));
    if (best && first) { draw(best, lo, step, out, false); return true; }
    if (!first && !rows.some((r) => r.lo < a - near || r.hi > b + near)) continue;
    for (const r of best ? [best] : first ? rows : [...rows].reverse()) {
      draw(r, lo, step, out, !first);
      a = Math.min(a, r.lo);
      b = Math.max(b, r.hi);
    }
    if (a <= lo + near && b >= hi - near) break;
  }
  return a !== Infinity;
}
function draw(r: Row, lo: Khz, step: Khz, out: Float32Array, onlyGaps: boolean): void {
  const { levels } = r, last = levels.length - 1, scale = step / r.width, first = (lo - r.lo) / r.width, shift = r.shift + liftOf(r.view, Math.max(1, scale));
  const from = Math.max(0, Math.ceil(-first / scale - 1e-6)), to = Math.min(out.length, Math.ceil((levels.length - first) / scale - 1e-6));
  const c0 = first + scale / 2 - .5, i0 = Math.round(c0);
  // `from`, `to`, `last` and 0 keep every place inside of its array.
  if (!onlyGaps && Math.abs(scale - 1) < 1e-9 && Math.abs(c0 - i0) < 1e-6) { // one column for each pixel, as nearly always
    for (let x = from; x < to; x++) { const v = levels[Math.min(last, x + i0)]! + shift; out[x] = v > 0 ? v : 0; }
    return;
  }
  for (let x = from; x < to; x++) {
    if (onlyGaps && out[x]! >= 0) continue;
    const a = first + x * scale;
    if (scale > SAME) { // several columns in one pixel: the strongest wins, so thin signals stay visible
      let v = 0;
      for (let i = Math.max(0, Math.floor(a + 1e-6)), end = Math.min(last + 1, a + scale - 1e-6); i < end; i++) if (levels[i]! > v) v = levels[i]!;
      out[x] = Math.max(0, v + shift);
    } else {
      const c = Math.max(0, a + scale / 2 - .5), i = Math.min(last, Math.floor(c)), u = c - i;
      out[x] = Math.max(0, levels[i]! * (1 - u) + levels[Math.min(last, i + 1)]! * u + shift);
    }
  }
}
