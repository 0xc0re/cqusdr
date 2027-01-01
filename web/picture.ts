// A picture of a part of the band on a canvas, one row under the other. The canvas has room around it, so that while
// the view slides along the band or time goes on only what comes into view is drawn, and nothing has to be moved.
import { sampleRow } from './history.js';
import { APART, LOOKS, REACH, all, findHum } from './hum.js';
import { store } from './state.js';
import { BYTES_PER_DB, bright, empty, floorNow } from './tones.js';
import type { Hum, Job } from './hum.js';

const QUIET_DB: [number, number] = [5, 11]; // a spot weaker than the first is noise and is smoothed, one above the second is left alone
const PAD = REACH + 1;       // columns beyond each edge that are looked at for hum, too
const PIECE = 32;            // rows drawn in one go
const AHEAD = 32;            // columns drawn in one go
const SIDE = 480, ROOM = 300; // columns on each side, and slots of time above and below

export type Picture = {
  canvas: HTMLCanvasElement, c: CanvasRenderingContext2D, per: number,
  /** The frequency at the left edge of column 0, and how much each column takes. */
  base: Khz, step: Khz,
  /** What is seen of it, in columns and rows, and the room there is on each side and above and below. */
  W: number, H: number, side: number, room: number,
  left: number, right: number, zero: number, from: number, to: number,
  /** Its hum from PAD columns beyond the canvas on, and how much of that was taken off when it was drawn. None before anything was. */
  hum: Hum & { drawn: Float32Array<ArrayBuffer> } | null, humSlot: number,
  /** What its style was set to last, by waterfall.ts. */
  wide?: string, tall?: string, move?: string, level?: number, part?: number,
};
/** An empty picture. `per` slots of time go into each of its rows. Column 0 is where it began, and `left` to `right`
 *  are drawn. Rows are those of the canvas: `zero` is the slot of the one at `room`, and `from` to `to` are drawn. */
export const makePicture = (per = 1): Picture => {
  const canvas = document.createElement('canvas');
  canvas.style.display = 'none';
  return { canvas, c: canvas.getContext('2d')!, per, base: 0, step: 1, W: 0, H: 0, side: 0, room: 0, left: 0, right: 0, zero: 0, from: 0, to: 0, hum: null, humSlot: 0 };
};
export const wideOf = (p: Picture): Khz => p.W * p.step;
/** The row of the canvas that shows a slot. */
export const rowOf = (p: Picture, slot: number): number => p.room - Math.floor((slot - p.zero) / p.per);

/** Look for hum in the columns from `x0` to `x1` as it is at `slot`. */
function* humIn(p: Picture, x0: number, x1: number, slot: number): Job<Hum> {
  const rows: Float32Array[] = [], W = x1 - x0;
  for (let k = 0; store.calm && k < LOOKS; k++) {
    const row = new Float32Array(W);
    if (sampleRow(slot - k * APART, p.base + x0 * p.step, W * p.step, row)) rows.push(row);
    if (k % 8 === 7) yield;
  }
  return yield* findHum(rows, W);
}
/** Look again at one that was drawn, bit by bit. Returns how many columns look much different from what is drawn. */
export function* watchHum(p: Picture, slot: number): Job<number> {
  const { left, right, hum, side } = p, x0 = left - PAD, { fade, usual } = yield* humIn(p, x0, right + PAD, slot);
  let changed = 0;
  // The view was slid meanwhile, or it is another picture.
  if (p.hum !== hum || p.left !== left || p.right !== right) return 0;
  for (let x = left; x < right; x++) if (Math.abs(fade[x - x0]! - hum!.drawn[x + side + PAD]!) > 6) changed++; // what is drawn has its hum, and lies inside of both
  hum!.fade.set(fade, x0 + side + PAD);
  hum!.usual.set(usual, x0 + side + PAD);
  p.humSlot = slot;
  return changed;
}
/** Take the hum off some columns from `x0` on, but never dig below what lies around the line. */
export function calm(p: Picture, x0: number, row: Float32Array): void {
  if (!p.hum) return;
  const { fade, usual } = p.hum;
  for (let i = 0, x = x0 + p.side + PAD; i < row.length; i++, x++) if (fade[x] && row[i]! > usual[x]!) row[i] = Math.max(usual[x]!, row[i]! - fade[x]!); // beyond them `fade` has nothing
}

/** Draw some columns in some rows of the canvas. Noise is blended with its neighbors, so that it lies there like
 *  water and weak signals show; whatever stands out keeps every detail. */
export function paint(p: Picture, x0: number, x1: number, y0: number, y1: number): void {
  const W = x1 - x0, count = y1 - y0;
  if (W < 1 || count < 1) return;
  const image = p.c.createImageData(W, count), pixels = new Uint32Array(image.data.buffer), lo = p.base + (x0 - 1) * p.step, wide = (W + 2) * p.step;
  const [weak, clear] = QUIET_DB.map((db) => floorNow() + db * BYTES_PER_DB) as [number, number], per = 1 / (clear - weak);
  let a = new Float32Array(W + 2), b = new Float32Array(W + 2), d = new Float32Array(W + 2);
  const read = (y: number, out: Float32Array) => {
    sampleRow(p.zero + (p.room - y) * p.per, lo, wide, out);
    calm(p, x0 - 1, out);
    // Beyond the edge of the band it is as at the edge.
    if (out[0]! < 0) out[0] = out[1]!; // here and below each has W + 2 places
    if (out[W + 1]! < 0) out[W + 1] = out[W]!;
  };
  read(y0, a); read(y0 + 1, b); read(y0 + 2, d);
  for (let y = 0, o = 0; y < count; y++) {
    for (let x = 1; x <= W; x++, o++) {
      const v = a[x]!;
      if (v < 0) { pixels[o] = empty; continue; }
      const soft = (v * 2 + a[x - 1]! + a[x + 1]! + b[x]! * 2 + b[x - 1]! + b[x + 1]! + d[x]! * 2) * .1;
      const u = (soft - weak) * per, keep = u <= 0 ? 0 : u >= 1 ? 1 : u;
      const level = soft + (v - soft) * keep;
      pixels[o] = bright[level < 0 ? 0 : level | 0]!;
    }
    [a, b, d] = [b, d, a];
    if (y + 1 < count) read(y0 + y + 3, d);
  }
  p.c.putImageData(image, x0 + p.side, y0);
}

/** Draw all of a part of the band, bit by bit. `loose` gives it room to be slid along. */
export function* develop(p: Picture, lo: Khz, w: Khz, W: number, H: number, slot: number, loose = true): Job<undefined> {
  const side = loose ? Math.min(SIDE, W >> 2) : 0, room = Math.ceil(ROOM / p.per), { canvas } = p;
  Object.assign(p, { base: lo, step: w / W, W, H, side, room, left: 0, right: W, zero: slot, from: room, to: room + H, humSlot: slot } satisfies Partial<typeof p>);
  // This empties it, too.
  canvas.width = W + 2 * side;
  canvas.height = H + 2 * room;
  p.hum = { fade: new Float32Array(canvas.width + 2 * PAD), usual: new Float32Array(canvas.width + 2 * PAD), drawn: new Float32Array(0) };
  yield* findSome(p, 0, W);
  p.hum.drawn = p.hum.fade.slice();
  for (let y = 0; y < H; y += PIECE) { paint(p, 0, W, room + y, room + Math.min(H, y + PIECE)); yield; }
}
/** Know the hum of some columns, and of one on each side of them. */
function* findSome(p: Picture, x0: number, x1: number): Job<void> {
  const { fade, usual } = yield* humIn(p, x0 - PAD, x1 + PAD, p.humSlot), at = x0 - 1 + p.side + PAD, cut = (values: Float32Array) => values.subarray(PAD - 1, values.length - PAD + 1);
  p.hum!.fade.set(cut(fade), at); // develop() has made it
  p.hum!.usual.set(cut(usual), at);
}

/** Go along with the view, which begins at column `n`, and with the time. False if that goes beyond the canvas. */
export function reach(p: Picture, n: number, slot: number): boolean {
  const { side, room, W, H } = p, top = rowOf(p, slot), end = top + H;
  if (n < -side || n > side || top < 0 || end > p.canvas.height || end <= p.from || top >= p.to) return false;
  // New rows, as wide as what there is.
  if (top < p.from) { paint(p, p.left, p.right, top, p.from); p.from = top; }
  if (end > p.to) { paint(p, p.left, p.right, p.to, end); p.to = end; }
  if (n >= p.left && n + W <= p.right) return true;
  // New columns, only as high as the screen.
  const add = (x0: number, x1: number) => {
    all(findSome(p, x0, x1));
    const { drawn, fade } = p.hum!; // as above
    drawn.set(fade.subarray(x0 + side + PAD, x1 + side + PAD), x0 + side + PAD);
    paint(p, x0, x1, top, end);
  };
  if (n < p.left) { const x = Math.max(-side, n - AHEAD); add(x, p.left); p.left = x; }
  if (n + W > p.right) { const x = Math.min(W + side, n + W + AHEAD); add(p.right, x); p.right = x; }
  Object.assign(p, { from: top, to: end } satisfies Partial<typeof p>);
  return true;
}
/** Take over what `p` shows into another picture that begins at column `n` of it. */
export function moveOn(p: Picture, into: Picture, n: number, slot: number): boolean {
  const { canvas, c } = into, { step, W, H, side, room, zero, from, to, humSlot } = p;
  Object.assign(into, { base: p.base + n * step, step, W, H, side, room, zero, from, to, humSlot } satisfies Partial<typeof into>);
  if (canvas.width !== p.canvas.width || canvas.height !== p.canvas.height) { canvas.width = p.canvas.width; canvas.height = p.canvas.height; }
  c.globalCompositeOperation = 'copy';
  c.drawImage(p.canvas, -n, 0);
  c.globalCompositeOperation = 'source-over';
  into.left = Math.max(-p.side, p.left - n);
  into.right = Math.min(p.W + p.side, p.right - n);
  const move = (old: Float32Array) => { const out = new Float32Array(old.length); if (n > 0) out.set(old.subarray(n)); else out.set(old.subarray(0, old.length + n), -n); return out; };
  into.hum = { fade: move(p.hum!.fade), usual: move(p.hum!.usual), drawn: move(p.hum!.drawn) }; // it has been drawn
  return into.left < into.right && reach(into, 0, slot);
}
