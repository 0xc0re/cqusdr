// The pictures a receiver window can show. Each draws one frame from the receiver's own
// fine rows or its sound. `p` holds what they share: size, edges, colors and time.
import { momentOf, sound, strengths } from './close-up.js';
import { ROW_MS } from './history.js';
import { colorAt, stops } from './ramps.js';
import { store } from './state.js';
import { clamp } from './util.js';
import type { Watched } from './close-up.js';

const POINTS = 128, DEEP = 34, PER_RIDGE = 2;
export type LookName = 'waterfall' | 'landscape' | 'spectrum' | 'scope' | 'ribbons' | 'orbit';
/** `tunes`: it shows the band, so a click on it can tune. */
type Look = { name: string, why: string, draw: (p: Frame) => void, tunes?: true };
/** The steps of the ramp, from 0 to 255: as `r,g,b`, and as pixels. `at` gives one of a strength from 0 to 1 for a style. */
type Colors = { words: string[], bright: Uint32Array, dim: Uint32Array, at: (t: number, a?: number) => string };
/** What a look keeps from one frame to the next, until the look, the ramp or the size changes. Each has some of these. */
export type Drawing = {
  key: string, last: ClockMs, fresh: boolean,
  /** Of the waterfall: its rows as they were drawn, and for which part of the band. The newest row or ridge has this number. */
  newest?: number, where?: string, strip?: HTMLCanvasElement, picture?: ImageData | null,
  ridges?: Float32Array[], lo?: Khz, w?: Khz,
  level?: Float32Array, peak?: Float32Array,
  wave?: Float32Array, size?: number,
  layers?: Float32Array[], next?: ClockMs,
};
/** A receiver that has a picture. Its look may come from what the browser kept, so lookOf() says which counts. */
export type Looked = Watched & { look?: string | undefined, drawing?: Drawing | null };
/** One frame: the receiver `r`, `W` by `H` pixels, the band from `lo` on, `w` wide, with the filter from `left` to `right` as
 *  parts of that, the moment `ms` of the signal, and `since` milliseconds after the last frame. */
type Frame = {
  r: Looked, c: CanvasRenderingContext2D, W: number, H: number, lo: Khz, w: Khz, now: ClockMs, keep: Drawing,
  left: number, right: number, ms: SignalMs, k: Colors, since: number,
};
export const LOOKS: Record<LookName, Look> = {
  waterfall: { name: 'Waterfall', why: 'The signal falling through time', draw: waterfall, tunes: true },
  landscape: { name: 'Landscape', why: 'The same in three dimensions, running to the horizon', draw: landscape },
  spectrum: { name: 'Spectrum', why: 'How strong each pitch is now, with the recent peaks', draw: spectrum, tunes: true },
  scope: { name: 'Scope', why: 'The sound as a glowing trace', draw: scope },
  ribbons: { name: 'Ribbons', why: 'The shape of the sound, layer behind layer', draw: ribbons },
  orbit: { name: 'Orbit', why: 'The sound drawn against itself: tones circle, voices bloom', draw: orbit },
};
const isLook = (name: unknown): name is LookName => typeof name === 'string' && Object.hasOwn(LOOKS, name);
export const lookOf = (r: Pick<Looked, 'look'>): LookName => isLook(r.look) ? r.look : 'waterfall';
/** Everything but the waterfall needs height to be worth looking at. */
export const lookRoom = (r: Pick<Looked, 'look'>): number => lookOf(r) === 'waterfall' ? 0 : 96;

// ---------- colors ----------
let table: Colors | null = null, tableFor = '';
/** 256 steps of the ramp, as strings and as pixels, bright and dimmed. */
function colors(): Colors {
  if (table && tableFor === store.ramp) return table;
  const ramp = stops(store.ramp), words: string[] = [], bright = new Uint32Array(256), dim = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    const [r, g, b] = colorAt(ramp, i / 255);
    words.push(`${r},${g},${b}`);
    bright[i] = 255 << 24 | b << 16 | g << 8 | r;
    dim[i] = 255 << 24 | b * .55 << 16 | g * .55 << 8 | r * .55;
  }
  tableFor = store.ramp;
  return table = { words, bright, dim, at: (t, a = 1) => `rgba(${words[clamp(t, 0, 1) * 255 | 0]},${a})` };
}

/** Draw a receiver's picture. `lo` and `w` are the part of the band it shows, `a` and `b` its filter. */
export function drawLook(r: Looked, canvas: HTMLCanvasElement, lo: Khz, w: Khz, a: Khz, b: Khz, now: ClockMs): void {
  const scale = Math.min(2, devicePixelRatio || 1), W = canvas.clientWidth, H = canvas.clientHeight;
  if (W < 20 || H < 10) return;
  const PW = Math.round(W * scale), PH = Math.round(H * scale), look = lookOf(r);
  if (canvas.width !== PW || canvas.height !== PH) { canvas.width = PW; canvas.height = PH; r.drawing = null; }
  const c = canvas.getContext('2d')!, key = look + store.ramp;
  if (r.drawing?.key !== key) r.drawing = { key, last: now, fresh: true };
  const keep = r.drawing, p: Frame = { r, c, W, H, lo, w, now, keep, left: (a - lo) / w, right: (b - lo) / w, ms: momentOf(r, now), k: colors(), since: Math.min(200, now - keep.last) };
  c.setTransform(scale, 0, 0, scale, 0, 0);
  c.globalAlpha = 1;
  c.globalCompositeOperation = 'source-over';
  LOOKS[look].draw(p);
  keep.last = now;
  keep.fresh = false;
}
const clear = ({ c, W, H, k }: Frame, fade = 1) => { c.fillStyle = k.at(0, fade); c.fillRect(0, 0, W, H); };

// ---------- from the fine rows ----------
/** One pixel a row, 20 a second, slid between rows so that it falls evenly. */
function waterfall(p: Frame): void {
  const { r, c, W, H, lo, w, keep, k, left, right } = p, rows = H + 2, columns = Math.round(Math.min(512, W * 1.5));
  const newest = Math.ceil(p.ms / ROW_MS), key = `${lo},${w},${left},${right},${columns},${rows}`;
  if (keep.newest !== newest || keep.where !== key) {
    if (keep.where !== key) {
      if (keep.strip?.width !== columns || keep.strip.height !== rows) keep.strip = Object.assign(document.createElement('canvas'), { width: columns, height: rows });
      keep.picture = null;
    }
    // The strip is made above when `where` is another, and the first time it is. `newest` comes with the picture.
    const s = keep.strip!.getContext('2d')!, fresh = keep.picture ? clamp(newest - keep.newest!, 0, rows) : rows;
    const picture = keep.picture ??= s.createImageData(columns, rows), pixels = new Uint32Array(picture.data.buffer), line = new Float32Array(columns);
    if (newest < keep.newest!) keep.picture = null; // back in time: start over next time
    pixels.copyWithin(fresh * columns, 0, (rows - fresh) * columns);
    for (let y = 0; y < fresh; y++) {
      const any = strengths(r, (newest - y) * ROW_MS, lo, w, line);
      for (let x = 0, o = y * columns; x < columns; x++, o++) {
        const u = x / columns;
        pixels[o] = (u < left || u > right ? k.dim : k.bright)[any ? line[x]! * 255 | 0 : 0]!; // a strength is below 1
      }
    }
    s.putImageData(picture, 0, 0);
    keep.newest = newest;
    keep.where = key;
  }
  c.imageSmoothingEnabled = true;
  c.drawImage(keep.strip!, 0, p.ms / ROW_MS - newest - 1, W, rows);
}

/** Ridges run from the front to the horizon, two rows of signal to each. */
function landscape(p: Frame): void {
  const { r, c, W, H, lo, w, keep, k } = p, span = ROW_MS * PER_RIDGE, newest = Math.floor(p.ms / span);
  let { ridges } = keep;
  // `newest` comes with the ridges.
  if (!ridges || keep.newest! > newest || keep.newest! < newest - DEEP || keep.lo !== lo || keep.w !== w) { ridges = keep.ridges = []; keep.newest = newest - DEEP; keep.lo = lo; keep.w = w; }
  while (keep.newest! < newest) {
    const line = new Float32Array(POINTS), more = new Float32Array(POINTS), ms = ++keep.newest! * span;
    strengths(r, ms, lo, w, line);
    strengths(r, ms - ROW_MS, lo, w, more);
    for (let i = 0; i < POINTS; i++) line[i] = Math.min(1, Math.max(0, (line[i]! + more[i]!) / 2 - .06) * 1.35); // each has POINTS, here and below
    // Soften the grain of the noise, so hills look like hills.
    ridges.unshift(line.map((v, i) => (line[Math.max(0, i - 1)]! + 2 * v + line[Math.min(POINTS - 1, i + 1)]!) / 4));
  }
  ridges.length = Math.min(ridges.length, DEEP);
  clear(p);
  const part = p.ms / span - newest, horizon = H * .2, front = H * .97, tall = H * .72;
  const glow = c.createLinearGradient(0, 0, 0, horizon * 2);
  glow.addColorStop(0, k.at(.0)); glow.addColorStop(.5, k.at(.3, .35)); glow.addColorStop(1, k.at(0, 0));
  c.fillStyle = glow;
  c.fillRect(0, 0, W, horizon * 2);
  c.lineJoin = 'round';
  for (let i = ridges.length - 1; i >= 0; i--) {
    const depth = (i + part) / DEEP, size = 1 / (1 + depth * 2.4), y0 = horizon + (front - horizon) * (size - .294) / .706, x0 = W / 2 * (1 - size);
    const grown = i ? 1 : part, seen = Math.min(1, (1 - depth) * 1.6), line = ridges[i]!, path = new Path2D();
    for (let n = 0; n < POINTS; n++) path.lineTo(x0 + n / (POINTS - 1) * W * size, y0 - line[n]! * tall * size * grown);
    const body = new Path2D(path);
    body.lineTo(W - x0, y0 + 14);
    body.lineTo(x0, y0 + 14);
    const paint = c.createLinearGradient(0, y0, 0, y0 - tall * size);
    for (const u of [0, .25, .5, .75, 1]) paint.addColorStop(u, k.at(.16 + u * .84, 1));
    c.globalAlpha = 1;
    c.fillStyle = k.at(.03);
    c.fill(body);
    c.globalAlpha = .3 * seen * grown;
    c.fillStyle = paint;
    c.fill(body);
    c.globalAlpha = seen * grown;
    c.strokeStyle = paint;
    c.lineWidth = .5 + 1.1 * size;
    c.stroke(path);
  }
  c.globalAlpha = 1;
}

function spectrum(p: Frame): void {
  const { r, c, W, H, lo, w, keep, k, left, right, since } = p, line = new Float32Array(Math.round(Math.min(256, W / 1.5))), n = line.length;
  if (keep.level?.length !== n || keep.lo !== lo || keep.w !== w) Object.assign(keep, { level: new Float32Array(n), peak: new Float32Array(n), lo, w } satisfies Partial<typeof keep>);
  strengths(r, p.ms, lo, w, line);
  const level = keep.level!, peak = keep.peak!, up = 1 - Math.exp(-since / 45), down = 1 - Math.exp(-since / 260);
  for (let x = 0; x < n; x++) {
    const v = (line[Math.max(0, x - 1)]! + line[x]! * 2 + line[Math.min(n - 1, x + 1)]!) / 4; // all three have `n` places
    level[x]! += (v - level[x]!) * (v > level[x]! ? up : down);
    peak[x] = Math.max(level[x]!, peak[x]! - since * .00012);
  }
  clear(p);
  c.fillStyle = k.at(.35, .16);
  c.fillRect(left * W, 0, (right - left) * W, H);
  c.fillStyle = 'rgba(255,255,255,.07)';
  for (let db = 10; db < 42; db += 10) c.fillRect(0, y(db / 42 + .07), W, 1);
  function y(v: number) { return H - 3 - clamp((v - .04) / .9, 0, 1) * (H - 8); }
  const trace = (from: Float32Array) => { const path = new Path2D(); for (let x = 0; x < n; x++) path.lineTo(x / (n - 1) * W, y(from[x]!)); return path; };
  const top = trace(level), body = new Path2D(top), paint = c.createLinearGradient(0, H, 0, 0);
  body.lineTo(W, H); body.lineTo(0, H);
  for (const u of [0, .3, .6, 1]) paint.addColorStop(u, k.at(.2 + u * .75, .25 + u * .6));
  c.fillStyle = paint;
  c.fill(body);
  c.lineJoin = 'round';
  c.lineWidth = 1;
  c.strokeStyle = k.at(.9, .45);
  c.stroke(trace(peak));
  c.lineWidth = 1.6;
  c.strokeStyle = k.at(.8);
  c.stroke(top);
}

// ---------- from the sound ----------
/** Where the wave first rises through zero, so the picture stands still. */
function rise(samples: Float32Array, limit: number): number {
  let best = 0, steep = 0;
  for (let i = 1; i < limit; i++) if (samples[i - 1]! <= 0 && samples[i]! > 0 && samples[i]! - samples[i - 1]! > steep) { steep = samples[i]! - samples[i - 1]!; best = i; } // `limit` lies inside
  return best;
}
/** A smooth line through points given as x, y, x, y. */
function curve(points: number[]): Path2D {
  const path = new Path2D(), n = points.length;
  path.moveTo(points[0]!, points[1]!); // there are always some, and two for each
  for (let i = 2; i < n - 2; i += 2) path.quadraticCurveTo(points[i]!, points[i + 1]!, (points[i]! + points[i + 2]!) / 2, (points[i + 1]! + points[i + 3]!) / 2);
  return path;
}
/** A trace that glows, on a screen that remembers it for a moment. */
function glowing(c: CanvasRenderingContext2D, path: Path2D, k: Colors, color: number, strong = 1): void {
  c.lineJoin = c.lineCap = 'round';
  for (const [width, alpha, t] of [[9, .05, color], [4, .14, color], [1.5, .95, color + .12]] as const) { c.lineWidth = width; c.strokeStyle = k.at(t, alpha * strong); c.stroke(path); }
}
const fading = (p: Frame, slow: number) => clear(p, p.keep.fresh ? 1 : clamp(1 - Math.exp(-p.since / slow), .05, 1));

function scope(p: Frame): void {
  const { r, c, W, H, k, now } = p, wave = p.keep.wave ??= new Float32Array(360), on = sound(r, .03, wave, now);
  fading(p, 28);
  c.fillStyle = 'rgba(255,255,255,.03)';
  for (let i = 1; i < 8; i++) c.fillRect(Math.round(i / 8 * W), 0, 1, H);
  c.fillRect(0, Math.round(H / 2), W, 1);
  const shown = 240, from = on ? rise(wave, wave.length - shown) : 0, points: number[] = [];
  for (let i = 0; i < shown; i++) points.push(i / (shown - 1) * W, H / 2 - (on ? wave[from + i]! : 0) * H * .43);
  glowing(c, curve(points), k, .7);
}

function ribbons(p: Frame): void {
  const { r, c, W, H, k, now, keep } = p, every = 55, most = 26, shown = 160;
  keep.layers ??= []; keep.next ??= now;
  if (now - keep.next > 500) keep.next = now;
  while (now >= keep.next) {
    const wave = new Float32Array(260), on = sound(r, .02, wave, now), from = on ? rise(wave, wave.length - shown) : 0;
    keep.layers.unshift(on ? wave.slice(from, from + shown) : new Float32Array(shown));
    keep.next += every;
  }
  keep.layers.length = Math.min(keep.layers.length, most);
  clear(p);
  const part = clamp(1 - (keep.next - now) / every, 0, 1), across = W * .26, down = H * .52, wide = W * .7;
  c.lineJoin = 'round';
  for (let i = keep.layers.length - 1; i >= 0; i--) {
    const depth = (i + part) / most, x0 = W * .02 + across * depth, y0 = H * .76 - down * depth, tall = H * .22, wave = keep.layers[i]!, path = new Path2D();
    for (let n = 0; n < shown; n++) path.lineTo(x0 + n / (shown - 1) * wide, y0 - wave[n]! * tall * Math.sin(Math.PI * n / (shown - 1)) ** .5);
    const body = new Path2D(path), seen = (1 - depth) * (i ? 1 : part);
    body.closePath();
    c.fillStyle = k.at(.05 + .3 * (1 - depth), .3 * seen);
    c.fill(body);
    c.strokeStyle = k.at(.28 + .7 * (1 - depth), .1 + .85 * seen);
    c.lineWidth = i ? 1 : 1.8;
    c.stroke(path);
  }
}

function orbit(p: Frame): void {
  const { r, c, W, H, k, now, keep } = p, wave = keep.wave ??= new Float32Array(420), on = sound(r, .035, wave, now), late = 5; // 0.4 ms, a quarter turn at 600 Hz
  fading(p, 170);
  if (!on) return;
  // Fill the picture by how loud it is on the whole, so a single click doesn't shrink everything.
  let power = 0;
  for (const v of wave) power += v * v;
  const want = .4 / Math.max(.12, Math.sqrt(power / wave.length));
  keep.size = (keep.size ?? want) + (want - (keep.size ?? want)) * .1;
  const high = H * .4 * keep.size, wide = Math.min(W * .3, H * .75) * keep.size, points: number[] = [];
  const at = (i: number) => (wave[i - 1]! + 2 * wave[i]! + wave[i + 1]!) / 4, inside = (v: number) => v / Math.sqrt(1 + v * v * .5);
  for (let i = late + 1; i < wave.length - 1; i++) {
    const x = at(i), y = at(i - late);
    points.push(W / 2 + inside((x - y) * 1.1) * wide, H / 2 - inside((x + y) * .75) * high);
  }
  // Older turns are darker, so the figure has depth.
  const parts = 4, size = Math.floor(points.length / 2 / parts) * 2;
  for (let n = 0; n < parts; n++) glowing(c, curve(points.slice(n * size, (n + 1) * size + 4)), k, .3 + .5 * n / parts, .35 + .5 * n / parts);
}
