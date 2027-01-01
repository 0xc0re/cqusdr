// The waterfall and the live spectrum above it. While the view moves, the picture that is there is slid and stretched
// along with it, and only what comes into view is drawn. Once it rests, everything is drawn again in the background,
// a little in each frame, and takes the place of the other.
import { playhead } from './clock.js';
import { forgetGround } from './ground.js';
import { isWaiting, sampleRow, slotOf, takeReleased, takeTouched } from './history.js';
import { all } from './hum.js';
import { calm as takeHum, develop, makePicture, moveOn, paint, reach, rowOf, watchHum, wideOf } from './picture.js';
import { covers, drawRelief, isFolding, stands } from './relief.js';
import { TOP, goal, isGliding, isStretching, view, width } from './view.js';
import { colorAt } from './ramps.js';
import { store, theBand } from './state.js';
import { bright, empty, follow, forgetTones, heightOf, ramp, strength, strengthOf, trace } from './tones.js';
import { $, calm, clamp } from './util.js';
import type { Job } from './hum.js';
import type { Picture } from './picture.js';
import type { View } from './view.js';
export { humOf } from './hum.js';
export { aboveNoise, colorFor, floorNow, useRamp } from './tones.js';

// One row is a twentieth of a second and one pixel, so the band falls 20 pixels a second.
const REST = 100;            // milliseconds without a movement, then it is drawn again
const SLICE = 6;             // milliseconds of each frame for that
const SOFT = 150;            // milliseconds in which one picture takes the place of the other
const SINK = 260, RISE = 300, AFLOAT = .3, DEEP = 12; // the same for another band: milliseconds, what is left of the old one meanwhile, and pixels
const LONGEST_SINK = 2500, FIRST_ROWS = 500; // how long to wait for the new band, and for more than its first row
const FAR_COLUMNS = 720, FAR_ROWS = 3; // a rough picture of more of the band lies under the sharp one, for zooming out
const FEW_ROWS = 60;         // with less room than this for new rows it is time for a new picture

const far = makePicture(FAR_ROWS);
/** The picture that is shown, the one before it while it fades, and the one being drawn. */
let front = makePicture(), was = makePicture(), back = makePicture();
$('fall').append(...[far, front, was, back].map((p) => p.canvas));
/** What is done bit by bit: another picture, which may take its place softly, or a look for hum. */
type Work = { steps: Job<number | undefined>, soft?: boolean, hum?: true, done?: boolean | undefined, value?: number | undefined };
/** Another band comes: since when, what was seen of the old one and at which slot, when its first rows came and whether
 *  those that fill in did, and from when on the new picture rises, or 0. */
type Turn = { at: ClockMs, view: View, slot: number, rows: ClockMs, filled?: true, ready: ClockMs };
let job: Work | null = null, due = false; // what is being drawn, and whether something has changed since that began
let movedAt: ClockMs = -Infinity, seen: View = { lo: 0, w: 0 }, spread = false, farFades = false, fadeAt: ClockMs = -Infinity, turn: Turn | null = null, humAt: ClockMs = 0, fadedAt: ClockMs = 0;
let stood = false; // whether the signal line stood on the land's edge
let slotShown = -1, line = new Float32Array(0), mean: Float32Array | null = null, peaks: Float32Array | null = null, drawnFor: View = { lo: 0, w: 0 };

/** Put sampled levels into row `y` of a picture. */
function put(pixels: Uint32Array, y: number, W: number, levels: Float32Array): void {
  for (let x = 0, o = y * W; x < W; x++, o++) {
    const level = levels[x]!; // there are W. 256 would be 115 dB over the noise, which nothing reaches
    pixels[o] = level < 0 ? empty : bright[level | 0]!;
  }
}
/** Draw `count` rows of any part of the band into a canvas, newest at the top. */
export function drawPiece(canvas: HTMLCanvasElement, slotAt: (y: number) => number, count: number, lo: Khz, w: Khz): ImageData {
  const W = canvas.width, c = canvas.getContext('2d')!, picture = c.createImageData(W, count);
  const pixels = new Uint32Array(picture.data.buffer), levels = new Float32Array(W);
  for (let y = 0; y < count; y++) { sampleRow(slotAt(y), lo, w, levels); put(pixels, y, W, levels); }
  c.putImageData(picture, 0, 0);
  return picture;
}
export const levelsNow = (lo: Khz, w: Khz, out: Float32Array): boolean => sampleRow(slotOf(playhead()), lo, w, out);

// ---------- the pictures ----------
const isSame = (p: Picture) => Math.abs(view.w / wideOf(p) - 1) < 1e-9;
const sticksOut = (p: Picture) => view.lo < p.base + (p.left - .6) * p.step || view.lo + view.w > p.base + (p.right + .6) * p.step;
/** How much another width than its own a picture has to be stretched to. */
const stretch = (p: Picture) => Math.abs(Math.log2(view.w / wideOf(p)));
/** The column at the left edge of the screen. */
const columnOf = (p: Picture) => isSame(p) ? Math.round((view.lo - p.base) / p.step) : p.left;

/** Lay a picture where its part of the band is now, and its rows where their time is. */
function seat(p: Picture, slot: number, level: number, down = 0): void {
  const k = wideOf(p) / view.w, x = (p.base - p.side * p.step - view.lo) / view.w * width(), y = slot - p.zero - p.room * p.per + down, straight = Math.abs(k - 1) < 1e-9;
  const move = `translate(${straight && Math.abs(x - Math.round(x)) < .01 ? Math.round(x) : x.toFixed(3)}px,${+y.toFixed(2)}px)${straight ? '' : ` scaleX(${k})`}`;
  const { style } = p.canvas, wide = `${p.canvas.width * width() / p.W}px`, tall = `${p.canvas.height * p.per}px`;
  if (p.wide !== wide) style.width = p.wide = wide;
  if (p.tall !== tall) style.height = p.tall = tall;
  if (p.move !== move) style.transform = p.move = move;
  if (p.level !== level) style.zIndex = String(p.level = level);
}
function fade(p: Picture, part: number): void {
  if (p.part === part) return;
  p.part = part;
  p.canvas.style.opacity = String(part);
  p.canvas.style.display = part ? '' : 'none';
}
/** The canvas that is shown. The top left corner of the screen is at `x` and `y` on it, where the row of `slot` lies, and column 0 begins at `lo`. */
export const shown = (): { canvas: HTMLCanvasElement, x: number, y: number, slot: number, W: number, H: number, lo: Khz, step: Khz } => ({ canvas: front.canvas, x: columnOf(front) + front.side, y: rowOf(front, slotShown), slot: slotShown, W: front.W, H: front.H, lo: front.base - front.side * front.step, step: front.step });

/** Whether a better picture than the one that is shown is still being drawn, or is about to be. */
export const isDrawing = (): boolean => due || !!job && !job.hum;

/** The rough picture. It reaches as far as the movement goes, or a good way beyond the edges. */
function drawFar(H: number, slot: number): void {
  const to = goal(), b = theBand(), more = view.w * (isGliding() ? .35 : 1);
  const lo = Math.max(b.lo, Math.min(view.lo - more, to.lo)), hi = Math.min(b.hi, Math.max(view.lo + view.w + more, to.lo + to.w));
  all(develop(far, lo, hi - lo, Math.min(FAR_COLUMNS, front.W), Math.ceil(H / FAR_ROWS) + 1, slot, false));
  spread = true;
}

/** What was drawn in the background takes the place of what is there, which fades if it is a soft change. */
function swap(soft: boolean, now: ClockMs): void {
  // While the picture of another band still sinks, it stays the one before.
  if (turn) { [front, back] = [back, front]; fade(back, 0); return; }
  [front, was, back] = [back, front, was];
  fade(back, 0);
  soft &&= !calm.matches;
  if (soft) fadeAt = now;
  farFades = soft && spread;
  spread = false;
}
/** Take the picture along with the view and the time. False if nothing of it is left to go on from. */
function go(slot: number): boolean {
  const n = columnOf(front);
  if (reach(front, n, slot)) return true;
  if (!isSame(front) || Math.abs(n) >= front.W || turn) return false;
  // A long way in one go. The room is used up, so what is there moves into another one.
  if (job && !job.hum) { job = null; due = true; }
  if (!moveOn(front, back, n, slot)) return false;
  swap(false, 0);
  fade(was, 0);
  return true;
}

/** Another band comes: the old picture sinks and darkens until the new one can rise. */
function leave(): void {
  job = null;
  // What still belongs to the old one must not be taken for the new.
  takeReleased(Infinity);
  takeTouched();
  if (front.W && !calm.matches && !turn) {
    fade(was, 0);
    [front, was] = [was, front];
    turn = { at: performance.now(), view: { ...view }, rows: 0, ready: 0, slot: slotShown };
  }
  front.W = 0;
}
/** Returns how visible the new picture is, and how far down it lies. */
function turning(now: ClockMs): [part: number, down: number] {
  if (!turn) return [1, 0];
  const ease = (t: number) => 1 - (1 - clamp(t, 0, 1)) ** 3;
  if (!turn.ready && (turn.rows && !due && !job && (turn.filled || now - turn.rows > FIRST_ROWS && !isWaiting()) || now - turn.at > LONGEST_SINK)) turn.ready = Math.max(now, turn.at + SINK * .6);
  const sunk = ease((now - turn.at) / SINK), risen = turn.ready ? ease((now - turn.ready) / RISE) : 0;
  // It stands still where it was, whatever the view shows now.
  const { lo, w } = view;
  if (risen === 1) turn = null;
  fade(was, (1 - (1 - AFLOAT) * sunk) * (1 - risen));
  if (turn) { Object.assign(view, turn.view); seat(was, turn.slot, 0, DEEP * sunk); Object.assign(view, { lo, w } satisfies Partial<typeof view>); }
  return [risen, DEEP * (1 - risen)];
}

/** Bring the waterfall up to date. `full` draws everything at once, otherwise only what is new. */
export function drawWaterfall(full?: boolean): boolean {
  // Very wide screens get two pixels per column: rows never hold more detail than that.
  // While a hand changes the size of the band, the picture keeps its columns and is stretched.
  const held = isStretching() && front.W, W = held || Math.round(width() / (width() > 2600 ? 2 : 1)), H = Math.max(10, $('scope').clientHeight - TOP);
  if (held) front.H = H;
  if (W < 20) return false;
  const now = performance.now(), slot = slotOf(playhead()), released = takeReleased(now), first = takeTouched();
  const moved = view.lo !== seen.lo || view.w !== seen.w, fell = slot - slotShown, late = first >= 0 && first <= slot ? slot - first + 1 : 0;
  if (moved) { seen = { ...view }; movedAt = now; }
  if (released) { due = true; if (turn) turn.filled = true; }
  if (turn && (late || released)) turn.rows ||= now;

  if (full || fell || late || released) {
    const rows: Float32Array[] = [];
    for (let k = 0; k < 80; k += 8) { const row = new Float32Array(W); if (sampleRow(slot - k, view.lo, view.w, row)) rows.push(row); }
    full = follow(rows, fell, view.w < (theBand().hi - theBand().lo) * .95) || full;
  }
  const covered = covers(), sharp = covered ? !full : !full && front.W === W && front.H === H && go(slot);
  if (covered) putAway(); else if (sharp) {
    // Rows can arrive a moment after their place was drawn, so redraw down to the oldest new one.
    const y = rowOf(front, slot);
    if (late > fell) paint(front, front.left, front.right, y, Math.min(front.to, y + late));
    if (isSame(front)) spread = false; else if (sticksOut(front) && (!spread || sticksOut(far) || !reach(far, 0, slot))) drawFar(H, slot);
    work(W, H, slot, now);
  } else {
    job = null;
    due = spread = farFades = false;
    all(develop(front, view.lo, view.w, W, H, slot));
    humAt = now;
  }

  if (!covered) showPictures(slot, now);
  slotShown = slot;
  const folds = isFolding();
  drawRelief(slot, late, released, now);
  if (!full && sharp && !fell && !late && !moved && !folds && stood === !!stands()) return false;
  drawSpectrum(W, slot, fell);
  return true;
}
/** The land covers them. They are drawn anew once they can be seen again. */
function putAway(): void {
  job = turn = null;
  due = spread = farFades = false;
  front.W = 0;
  for (const p of [front, was, far]) fade(p, 0);
}
function showPictures(slot: number, now: ClockMs): void {
  const [risen, down] = turn ? turning(now) : [1, 0], left = turn ? 0 : clamp(1 - (now - fadeAt) / SOFT, 0, 1);
  if (!left) farFades = false;
  fade(front, risen);
  seat(front, slot, left || turn ? 0 : 1, down);
  if (!turn) { fade(was, left); if (left) seat(was, slot, 2); }
  fade(far, spread ? risen : farFades ? left : 0);
  if (far.part) seat(far, slot, farFades ? 1 : 0, down);
}

/** Whatever has to be drawn again, a little at a time. */
function work(W: number, H: number, slot: number, now: ClockMs): void {
  const gliding = isGliding(), rests = !gliding && now - movedAt >= REST, n = columnOf(front), exact = isSame(front) && Math.abs(view.lo - front.base) < front.step * 1e-6;
  // Someone who goes on moving gets a better picture on the way, too, before the room of this one is used up.
  const rough = !gliding && !rests && (sticksOut(front) || stretch(front) > .7 || Math.abs(n) > front.side * .4), old = Math.min(rowOf(front, slot), front.room * 2 - rowOf(front, slot)) < FEW_ROWS;
  // Rows that are on their way are worth waiting for.
  if ((!job || job.hum) && (rough || old && !gliding || (gliding ? due : rests && (due || !exact)) && !isWaiting())) {
    const { lo, w } = gliding ? goal() : view;
    job = { steps: develop(back, lo, w, W, H, slot), soft: due || !isSame(front) };
    due = false;
  } else if (!job && rests && now - humAt > 1000) {
    humAt = now;
    job = { steps: watchHum(front, slot), hum: true };
  }
  if (!job) return;
  for (const end = now + SLICE; !job.done && performance.now() < end;) {
    const { done, value } = job.steps.next();
    if (done) Object.assign(job, { done, value } satisfies Partial<typeof job>);
  }
  // The place it takes may still be in use by the one before.
  if (!job.done || !job.hum && (gliding || job.soft && now - fadeAt < SOFT)) return;
  const { hum, value, soft } = job;
  job = null;
  // Such a look ends with how many columns changed.
  if (hum) { if (value! > W * .004 && now - fadedAt > 4000) { due = true; fadedAt = now; } return; }
  // The hand may have gone somewhere else meanwhile.
  if (stretch(back) > stretch(front) + .05 || Math.abs(columnOf(back)) > back.side || Math.abs(slot - back.zero) > back.room) { due = true; return; }
  swap(!!soft, now);
  go(slot);
}

// ---------- the signal line ----------
/** The same values where they lie now. What wasn't there before is taken from `now`. */
function carry(values: Float32Array, now: Float32Array<ArrayBuffer>, W: number): Float32Array<ArrayBuffer> {
  const from = drawnFor, k = view.w / from.w, first = (view.lo - from.lo) / from.w * W;
  return now.map((v, x) => {
    const p = first + (x + .5) * k - .5, i = Math.floor(p + 1e-6), u = Math.max(0, p - i);
    return i >= 0 && i < W ? values[i]! + ((values[i + 1] ?? values[i]!) - values[i]!) * u : v; // there are W
  });
}
function drawSpectrum(W: number, slot: number, fell: number): void {
  if (line.length !== W) { line = new Float32Array(W); mean = null; }
  sampleRow(slot, view.lo, view.w, line);
  if (isSame(front)) takeHum(front, columnOf(front), line);
  // In 3D it stands on the land's front edge, and is as high as that.
  const up = stands(), levels = line.map(up ? heightOf : strength);
  if (stood !== !!up) { stood = !!up; mean = null; }
  if (!mean || !peaks || fell < 0) { mean = levels; peaks = levels.slice(); } else {
    if (drawnFor.lo !== view.lo || drawnFor.w !== view.w) { mean = carry(mean, levels, W); peaks = carry(peaks, levels, W); }
    if (fell) for (let x = 0; x < W; x++) mean[x]! += (levels[x]! - mean[x]!) * .3; // all of them have W places
  }
  drawnFor = { ...view };
  // Where it lately was at its strongest, sinking slowly.
  for (let x = 0; x < W; x++) peaks[x] = Math.max(mean[x]!, peaks[x]! - .0035 * Math.min(20, Math.max(0, fell)));

  const canvas = $('spec'), wide = width(), tall = up?.tall ?? TOP - 32, dense = Math.min(2, devicePixelRatio || 1), c = canvas.getContext('2d')!;
  const across = Math.round(wide * dense), down = Math.max(1, Math.round(tall * dense));
  if (canvas.width !== across || canvas.height !== down) { canvas.width = across; canvas.height = down; }
  if (tall < 4) return;
  const y = up ? (v: number) => tall - 1 - v * (tall - 6) : (v: number) => tall - 2 - clamp(v - .04, 0, 1) * tall * .84, px = wide / W;
  const fill = c.createLinearGradient(0, 0, 0, tall), edge = store.tint ? c.createLinearGradient(0, 0, 0, tall) : `rgb(${trace})`;
  if (typeof edge !== 'string') {
    // Each height has the color the waterfall gives to that strength, light enough to see on the dark.
    for (let i = 0; i <= 16; i++) {
      const v = up ? strengthOf(1 - i / 16) : .04 + (tall - 2 - i / 16 * tall) / (tall * .84), color = colorAt(ramp, clamp(v, 0, .999)), lift = Math.max(0, 90 - Math.max(...color)) / 255;
      fill.addColorStop(i / 16, `rgba(${color}, .75)`);
      edge.addColorStop(i / 16, `rgb(${color.map((q) => Math.round(q + (255 - q) * lift))})`);
    }
  } else {
    fill.addColorStop(0, `rgba(${trace}, .6)`);
    fill.addColorStop(1, `rgba(${trace}, .06)`);
  }
  c.setTransform(dense, 0, 0, dense, 0, 0);
  c.clearRect(0, 0, wide, tall);
  const path = new Path2D(), high = new Path2D();
  for (let x = 0; x < W; x++) { path.lineTo(x * px, y(mean[x]!)); high.lineTo(x * px, y(peaks[x]!)); }
  const area = new Path2D(path);
  area.lineTo(wide, tall);
  area.lineTo(0, tall);
  c.fillStyle = fill;
  c.fill(area);
  c.strokeStyle = `rgba(${trace}, .28)`;
  c.lineWidth = 1;
  if (!up) c.stroke(high);
  c.strokeStyle = edge;
  c.stroke(path);
}
/** Another band has its own noise level. */
export function forgetFloor(): void { leave(); forgetTones(); forgetGround(); mean = peaks = null; }
