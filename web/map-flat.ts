// Draws the land. While the globe flattens every shape is bent anew for each picture; the flat map
// is kept in square sheets, so moving it costs almost nothing however much is on it.
import * as data from './map-data.js';
import { cam, placeAt, round, wrap } from './map-view.js';
import { FONT, clamp } from './util.js';
import type { Name, Shapes } from './map-data.js';
import type { Direction } from './map-view.js';
import type { Rgb } from './ramps.js';

/** Points of a tile on the round and on the flat Earth, three and two numbers for each. */
export type Bent = { ball: Float32Array, flat: Float32Array, points: number[], ends: number[] };
/** The flat map at one scale, in square sheets by their column and row. `used` is when one was last on the screen. */
type Sheets = { M: number, dense: number, news: number, all: Map<string, { canvas: HTMLCanvasElement, used: ClockMs }>, done: boolean };
/** A name as it is drawn, and how much room it takes. */
type Sprite = { canvas: HTMLCanvasElement, w: number, h: number };

const { LAND, LAKE, COUNTRY, STATE, COUNTY, MAIN, SECOND, EXTENT, NEAR, CELL } = data;
const TAU = 2 * Math.PI, SHEET = 512, MOST_SHEETS = 70, WORK_MS = 6, SETTLED_MS = 130;
const FAR = 3, MIDDLE = 5, CLOSE = 6;       // levels of the world map
const FROM_MIDDLE = 2600, FROM_CLOSE = 11_000, FROM_NEAR = 26_000; // pixels per radian where each starts
const GLOBE_SEA: Rgb = [14, 46, 64], GLOBE_LAND: Rgb = [118, 130, 86], SEA: Rgb = [11, 32, 43], GROUND: Rgb = [38, 53, 50];
const rgb = (a: Rgb, b: Rgb, t: number): string => `rgb(${a.map((v, i) => Math.round(v + (b[i]! - v) * t))})`;
const COAST = '#6f9c90';
const LINES: [kind: number, color: string, farOut: number, closeBy: number][] = [[COUNTY, 'rgba(220,235,225,.17)', .8, 1], [STATE, 'rgba(225,238,228,.36)', 1, 1.5], [SECOND, 'rgba(214,190,140,.34)', .6, 1.8], [MAIN, 'rgba(236,196,120,.62)', .8, 3], [COUNTRY, 'rgba(240,244,232,.66)', 1.2, 2]];

// ---------- while it bends ----------
// `ends` tells where the lines end in `points`, so no place that is read here lies outside.
/** Where a tile was cut its edge is one long straight line, which has to follow the round Earth. */
function closer({ points: p, ends }: Shapes): Pick<Bent, 'points' | 'ends'> {
  const points: number[] = [], cuts: number[] = [], step = EXTENT / 16;
  let from = 0;
  for (const end of ends) {
    for (let i = from; i < end; i += 2) {
      points.push(p[i]!, p[i + 1]!);
      const next = i + 2 < end ? i + 2 : from, dx = p[next]! - p[i]!, dy = p[next + 1]! - p[i + 1]!;
      if (!data.isCut(p[i]!, p[i + 1]!, p[next]!, p[next + 1]!)) continue;
      for (let k = 1, n = Math.ceil(Math.hypot(dx, dy) / step); k < n; k++) points.push(Math.round(p[i]! + dx * k / n), Math.round(p[i + 1]! + dy * k / n));
    }
    cuts.push(points.length);
    from = end;
  }
  return { points, ends: cuts };
}
/** The map ends at 85 degrees south, but the land there does not. */
function southPole(c: CanvasRenderingContext2D): void {
  if (cam.axes.O[2] > .3) return;
  const t = cam.flat, x0 = cam.x, y0 = cam.y, N = 48, edge = -Math.asinh(Math.tan(85.06 / 180 * Math.PI)), middle = cam.lon / 180 * Math.PI;
  const to = (across: number, up: number): [number, number] => {
    const C = 1 / Math.cosh(up), p = round(C * Math.cos(middle + across), C * Math.sin(middle + across), Math.tanh(up));
    return [x0 + p.x + (across * cam.M - p.x) * t, y0 - p.y - ((up - cam.up) * cam.M - p.y) * t];
  };
  c.beginPath();
  for (let i = 0; i <= N; i++) c.lineTo(...to((i / N - .5) * TAU, edge + .02));
  c.lineTo(...to(Math.PI, -9));
  c.lineTo(...to(-Math.PI, -9));
  c.fill();
}
/** Points of a tile on the round and on the flat Earth. */
function bent(s: Shapes, z: number, tx: number, ty: number): Bent {
  if (s.bent) return s.bent;
  const { points, ends } = closer(s), n = points.length / 2, ball = new Float32Array(n * 3), flat = new Float32Array(n * 2);
  for (let i = 0; i < n; i++) {
    const lon = ((tx + points[i * 2]! / EXTENT) / 2 ** z - .5) * TAU, up = (.5 - (ty + points[i * 2 + 1]! / EXTENT) / 2 ** z) * TAU, c = 1 / Math.cosh(up);
    ball[i * 3] = c * Math.cos(lon); ball[i * 3 + 1] = c * Math.sin(lon); ball[i * 3 + 2] = Math.tanh(up);
    flat[i * 2] = lon; flat[i * 2 + 1] = up;
  }
  return s.bent = { ball, flat, points, ends };
}
/** Read the shapes for this a few at a time beforehand, so that the first zoom doesn't stumble over it. */
export function warmUp(next = 0): void {
  if (!data.haveWorld()) return;
  for (const until = performance.now() + 4; next < 4 * 4 ** FAR && performance.now() < until; next++) {
    const kind = next >> 2 * FAR, x = next & 2 ** FAR - 1, y = next >> FAR & 2 ** FAR - 1, s = data.shapes(FAR, kind, x, y);
    if (s) bent(s, FAR, x, y);
  }
  if (next < 4 * 4 ** FAR) setTimeout(() => warmUp(next), 30);
}
function bend(c: CanvasRenderingContext2D, kind: number, coast?: boolean): void {
  const n = 2 ** FAR, t = cam.flat, lon0 = cam.lon / 180 * Math.PI, x0 = cam.x, y0 = cam.y, { O } = cam.axes;
  c.beginPath();
  for (let ty = 0; ty < n; ty++) {
    for (let tx = 0; tx < n; tx++) {
      const lon = ((tx + .5) / n - .5) * TAU, up = (.5 - (ty + .5) / n) * TAU, far = 1 / Math.cosh(up);
      if (far * Math.cos(lon) * O[0] + far * Math.sin(lon) * O[1] + Math.tanh(up) * O[2] < -.3) continue;
      const s = data.shapes(FAR, kind, tx, ty);
      if (!s) continue;
      const { ball, flat, points, ends } = bent(s, FAR, tx, ty), { M, up: up0 } = cam, turn = wrap((lon - lon0) / Math.PI * 180) / 180 * Math.PI - lon;
      let from = 0;
      for (const end of ends) {
        for (let i = from / 2; i < end / 2; i++) {
          const p = round(ball[i * 3]!, ball[i * 3 + 1]!, ball[i * 3 + 2]!);
          const x = x0 + p.x + ((flat[i * 2]! + turn) * M - p.x) * t, y = y0 - p.y - ((flat[i * 2 + 1]! - up0) * M - p.y) * t;
          if (i * 2 === from || coast && data.isCut(points[i * 2 - 2]!, points[i * 2 - 1]!, points[i * 2]!, points[i * 2 + 1]!)) c.moveTo(x, y); else c.lineTo(x, y);
        }
        if (!coast && kind <= LAKE) c.closePath();
        from = end;
      }
    }
  }
}
function drawBent(c: CanvasRenderingContext2D): void {
  const t = cam.flat, sea = rgb(GLOBE_SEA, SEA, t);
  c.save();
  c.globalAlpha = cam.drawn;
  c.fillStyle = sea;
  c.fillRect(0, 0, cam.W, cam.H);
  c.fillStyle = rgb(GLOBE_LAND, GROUND, t);
  bend(c, LAND); c.fill();
  southPole(c);
  c.fillStyle = sea;
  bend(c, LAKE); c.fill();
  c.lineJoin = 'round';
  c.strokeStyle = COAST; c.lineWidth = 1;
  bend(c, LAND, true); c.stroke();
  for (const [kind, color, w] of LINES) if (kind === STATE || kind === COUNTRY) { c.strokeStyle = color; c.lineWidth = w; bend(c, kind); c.stroke(); }
  c.restore();
}

// ---------- flat ----------
let sheets: Sheets | null = null, before: Sheets | null = null, zoomedAt: ClockMs = 0, lastM = 0;
const newSheets = (): Sheets => ({ M: cam.M, dense: dense(), news: data.news, all: new Map(), done: false });
export const dense = (): number => Math.min(2, devicePixelRatio || 1);
const levelFor = (M: number): number => M > FROM_CLOSE && data.haveDetail() ? CLOSE : M > FROM_MIDDLE ? MIDDLE : FAR;

/** Which sheets the screen shows, `more` around it. */
function range(s: Sheets, more = 0) {
  const k = cam.M / s.M, size = SHEET / s.dense * k, left = (cam.lon / 360 + .5) * TAU * cam.M - cam.x, top = (.5 - cam.up / TAU) * TAU * cam.M - cam.y;
  return { size, left, top, x1: Math.floor(left / size) - more, x2: Math.floor((left + cam.W) / size) + more, y1: Math.floor(top / size) - more, y2: Math.floor((top + cam.H) / size) + more };
}
function put(c: CanvasRenderingContext2D, s: Sheets): boolean {
  const r = range(s);
  let whole = true;
  for (let y = r.y1; y <= r.y2; y++) {
    for (let x = r.x1; x <= r.x2; x++) {
      const sheet = s.all.get(`${x} ${y}`);
      if (!sheet) { whole = false; continue; }
      sheet.used = performance.now();
      if (s.M === cam.M || Math.abs(s.M / cam.M - 1) < 1e-6) {
        // On whole pixels, so that lines stay sharp.
        const px = (v: number): number => Math.round(v * s.dense) / s.dense;
        c.drawImage(sheet.canvas, px(x * r.size - r.left), px(y * r.size - r.top), r.size, r.size);
      } else c.drawImage(sheet.canvas, x * r.size - r.left, y * r.size - r.top, r.size + .5, r.size + .5);
    }
  }
  return whole;
}
/** Draw what is missing, the middle first, but not longer than a picture may take. */
function work(s: Sheets): boolean {
  const until = performance.now() + WORK_MS;
  for (const more of [0, 1]) {
    const r = range(s, more), todo: [x: number, y: number, far: number][] = [];
    for (let y = r.y1; y <= r.y2; y++) for (let x = r.x1; x <= r.x2; x++) if (!s.all.has(`${x} ${y}`)) todo.push([x, y, Math.hypot((x + .5) * r.size - r.left - cam.x, (y + .5) * r.size - r.top - cam.y)]);
    todo.sort((a, b) => a[2] - b[2]);
    for (const [x, y] of todo) {
      if (performance.now() > until) return false;
      s.all.set(`${x} ${y}`, { canvas: drawSheet(s, x, y), used: performance.now() });
    }
  }
  if (s.all.size > MOST_SHEETS) for (const [key] of [...s.all].sort((a, b) => a[1].used - b[1].used).slice(0, s.all.size - MOST_SHEETS)) s.all.delete(key);
  return true;
}

function drawSheet(s: Sheets, sx: number, sy: number): HTMLCanvasElement {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = SHEET;
  const c = canvas.getContext('2d', { alpha: false })!, world = TAU * s.M * s.dense, ox = sx * SHEET, oy = sy * SHEET, level = levelFor(s.M);
  const near: [x: number, y: number, col: number][] = []; // the squares with a better map; `col` goes on beyond the date line
  if (level === CLOSE && s.M > FROM_NEAR && data.hasCells()) each(CELL, (x, y, col) => { if (data.haveCell(x, y)) near.push([x, y, col]); });
  c.lineJoin = c.lineCap = 'round';
  c.fillStyle = rgb(SEA, SEA, 0);
  c.fillRect(0, 0, SHEET, SHEET);

  function each(z: number, fn: (x: number, y: number, col: number) => void): void {
    const n = 2 ** z, size = world / n, over = 2 * 32 / EXTENT;
    for (let y = Math.max(0, Math.floor(oy / size - over)); y <= Math.min(n - 1, (oy + SHEET) / size + over); y++) {
      for (let col = Math.floor(ox / size - over); col <= (ox + SHEET) / size + over; col++) fn(((col % n) + n) % n, y, col);
    }
  }
  /** Draw one kind of shape from one level, `use` being what to do with each path. */
  function all(z: number, kind: number, coast: boolean, use: (p: Path2D, k: number) => void, wanted: (col: number, y: number) => boolean = () => true): void {
    const size = world / 2 ** z, k = size / EXTENT;
    each(z, (x, y, col) => {
      if (!wanted(col, y)) return;
      const p = data.path(z, kind, x, y, coast);
      if (!p) return;
      c.setTransform(k, 0, 0, k, col * size - ox, y * size - oy);
      use(p, k);
    });
    c.setTransform(1, 0, 0, 1, 0, 0);
  }
  const fill = (p: Path2D): void => c.fill(p), stroke = (w: number) => (p: Path2D, k: number): void => { c.lineWidth = w * s.dense / k; c.stroke(p); };
  const inNear = (col: number, y: number): boolean => near.some(([, ny, ncol]) => col >> NEAR - CELL === ncol && y >> NEAR - CELL === ny);
  /** The world map stops where there is a better one. */
  function outside(fn: () => void): void {
    if (!near.length) return fn();
    c.save();
    c.beginPath();
    c.rect(0, 0, SHEET, SHEET);
    const size = world / 2 ** CELL;
    for (const [, y, col] of near) c.rect(col * size - ox, y * size - oy, size, size);
    c.clip('evenodd');
    fn();
    c.restore();
  }

  c.fillStyle = rgb(GROUND, GROUND, 0);
  all(level, LAND, false, fill);
  c.fillStyle = rgb(SEA, SEA, 0);
  all(level, LAKE, false, fill);
  c.strokeStyle = COAST;
  all(level, LAND, true, stroke(1));
  const land = near.filter(([x, y]) => data.hasLand(x, y));
  if (land.length) {
    const size = world / 2 ** CELL;
    c.save();
    c.beginPath();
    for (const [, y, col] of land) c.rect(col * size - ox, y * size - oy, size, size);
    c.clip();
    c.fillRect(0, 0, SHEET, SHEET);
    c.fillStyle = rgb(GROUND, GROUND, 0);
    all(NEAR, LAND, false, fill, inNear);
    all(NEAR, LAND, true, stroke(1), inNear);
    c.restore();
  }
  if (near.length) all(NEAR, LAKE, false, fill, inNear);
  const close = clamp(Math.log2(s.M / FROM_CLOSE) / 5, 0, 1);
  for (const [kind, color, thin, thick] of LINES) {
    c.strokeStyle = color;
    const line = stroke(thin + (thick - thin) * close);
    outside(() => all(level, kind, false, line));
    if (near.length) all(NEAR, kind, false, line, inNear);
  }
  return canvas;
}

/** Draws the land under everything else. True when it wants to go on with the next picture. */
export function drawLand(c: CanvasRenderingContext2D, now: ClockMs): boolean {
  if (!data.haveWorld()) return false;
  if (cam.flat < 1) { sheets = before = null; lastM = 0; drawBent(c); drawNight(c); return false; }
  if (Math.abs(cam.M / lastM - 1) > 1e-6) { if (lastM) zoomedAt = now; lastM = cam.M; }
  const ratio = sheets ? cam.M / sheets.M : 1, off = Math.abs(ratio - 1) > 1e-6;
  // While zooming, the last sheets are stretched; they are drawn anew once it stops, or when they get too coarse.
  if (!sheets || sheets.dense !== dense() || sheets.news !== data.news || off && (now - zoomedAt > SETTLED_MS || ratio > 1.8 || ratio < .6)) {
    if (sheets && (!before || sheets.done)) before = sheets;
    sheets = newSheets();
  }
  const ready = off && now - zoomedAt <= SETTLED_MS && sheets.done || work(sheets);
  let r = range(sheets), here = true;
  for (let y = r.y1; y <= r.y2; y++) for (let x = r.x1; x <= r.x2; x++) here &&= sheets.all.has(`${x} ${y}`);
  if (!here && !(before && put(c, before))) drawBent(c);
  if (!here && before) put(c, before);
  put(c, sheets);
  if (here) { sheets.done = true; before = null; }
  drawNight(c);
  return !ready || off;
}

// ---------- night ----------
const dusk = document.createElement('canvas');
let sunAt: () => Direction = () => [1, 0, 0];
export function setSun(fn: () => Direction): void { sunAt = fn; }
/** Half the world is dark: nearly as much as on the globe at first, and softly on the flat map.
 *  Close by, it only would make the map hard to read. */
function drawNight(c: CanvasRenderingContext2D): void {
  const dark = cam.drawn * (.82 - .42 * cam.flat) * clamp(1 - Math.log2(cam.M / 3000) / 3, 0, 1);
  if (dark < .01) return;
  const W = 48, H = 27, bends = cam.flat < 1;
  if (dusk.width !== W) { dusk.width = W; dusk.height = H; }
  const s = sunAt(), x = dusk.getContext('2d')!, picture = x.createImageData(W, H), d = picture.data;
  for (let j = 0, o = 0; j < H; j++) {
    const y = (j + .5) / H * cam.H, up = cam.up + (cam.y - y) / cam.M;
    for (let i = 0; i < W; i++, o += 4) {
      const across = (i + .5) / W * cam.W, p = bends ? placeAt(across, y) : null;
      const lon = p ? p.lon / 180 * Math.PI : cam.lon / 180 * Math.PI + (across - cam.x) / cam.M, sin = p ? Math.sin(p.lat / 180 * Math.PI) : Math.tanh(up), cos = Math.sqrt(1 - sin * sin);
      const t = clamp((cos * Math.cos(lon) * s[0] + cos * Math.sin(lon) * s[1] + sin * s[2] + .1) / .3, 0, 1);
      d[o] = 3; d[o + 1] = 9; d[o + 2] = 18;
      d[o + 3] = 255 * (1 - t * t * (3 - 2 * t));
    }
  }
  x.putImageData(picture, 0, 0);
  c.globalAlpha = dark;
  c.drawImage(dusk, 0, 0, cam.W, cam.H);
  c.globalAlpha = 1;
}

// ---------- names ----------
const words = new Map<string, Sprite>();
let names: (Name & { s: Sprite, town: boolean })[] = [], named = { M: NaN, lon: NaN, up: NaN, news: -1, dense: 0 }; // for which part of the map they were chosen, none at first
const LOOKS: [font: string, color: string][] = [['600 14px ', 'rgba(236,240,226,.92)'], ['500 13px ', 'rgba(214,226,214,.62)'], ['500 13px ', 'rgba(224,232,222,.88)'], ['600 14px ', 'rgba(236,240,230,.95)']];
/** Letters with a dark edge take long to draw, so each name is drawn once. */
function sprite(name: string, look: number): Sprite {
  const key = `${look} ${dense()} ${name}`;
  let s = words.get(key);
  if (s) return s;
  if (words.size > 900) words.clear();
  const canvas = document.createElement('canvas'), c = canvas.getContext('2d')!, d = dense(), font = LOOKS[look]![0] + FONT; // there is one for each kind of name
  c.font = font;
  const w = Math.ceil(c.measureText(name).width) + 6;
  canvas.width = w * d; canvas.height = 20 * d;
  c.scale(d, d);
  c.font = font;
  c.textBaseline = 'middle';
  c.lineJoin = 'round';
  c.lineWidth = 3;
  c.strokeStyle = 'rgba(8,20,24,.85)';
  c.strokeText(name, 3, 10.5);
  c.fillStyle = LOOKS[look]![1];
  c.fillText(name, 3, 10.5);
  words.set(key, s = { canvas, w, h: 20 });
  return s;
}
/** Choose the names that fit, the important ones first. They stay while the map only moves a little. */
function choose(): void {
  const M = cam.M, world = TAU * M, u0 = cam.lon / 360 + .5, v0 = .5 - cam.up / TAU, half: [number, number] = [(Math.max(cam.x, cam.W - cam.x) + cam.W / 4) / world, cam.H * .75 / world];
  const near = M > FROM_NEAR && data.hasCells(), level = M > FROM_CLOSE && data.haveDetail() ? CLOSE : M > FROM_MIDDLE ? MIDDLE : FAR, found: Name[] = [];
  const collect = (z: number, wanted: (p: Name) => boolean): void => {
    const n = 2 ** z;
    for (let y = Math.max(0, Math.floor((v0 - half[1]) * n)); y <= Math.min(n - 1, (v0 + half[1]) * n); y++) {
      for (let col = Math.floor((u0 - half[0]) * n); col <= (u0 + half[0]) * n; col++) {
        const x = ((col % n) + n) % n;
        for (const p of data.places(z, x, y)) if (wanted(p)) found.push(p.u + (col - x) / n === p.u ? p : { ...p, u: p.u + (col - x) / n });
      }
    }
  };
  const inCell = (p: Name): boolean => near && data.haveCell(Math.floor(((p.u % 1) + 1) % 1 * 2 ** CELL), Math.floor(p.v * 2 ** CELL));
  const most = Math.log2(M / 1200) + .6;
  const fits = (p: Name): boolean => p.sort === 0 ? M < 7000 && p.rank <= most + 2 : p.sort === 1 ? M > 1900 && M < 30_000 : p.rank <= most;
  collect(level, (p) => fits(p) && !(p.sort === 2 && inCell(p)));
  if (near) collect(NEAR, fits);
  found.sort((a, b) => a.sort === b.sort || a.sort && b.sort && M > 9000 ? a.rank - b.rank : a.sort - b.sort);
  names = [];
  const grid = new Map<string, { x: number, y: number, w: number }[]>();
  for (const p of found) {
    const town = p.sort === 2, s = sprite(p.name, town && p.rank <= 2 ? 3 : p.sort), x = p.u * world - (town ? -4 : s.w / 2), y = p.v * world - 10, spots: [key: string, there: { x: number, y: number, w: number }[]][] = [];
    let free = true;
    for (let gx = Math.floor((x - 10) / 120); gx <= Math.floor((x + s.w + 10) / 120); gx++) {
      for (let gy = Math.floor(y / 40); gy <= Math.floor((y + 24) / 40); gy++) {
        const key = `${gx} ${gy}`, there = grid.get(key) ?? [];
        spots.push([key, there]);
        free &&= !there.some((o) => x < o.x + o.w + 10 && x + s.w + 10 > o.x && y < o.y + 24 && y + 24 > o.y);
      }
    }
    if (!free) continue;
    for (const [key, there] of spots) grid.set(key, [...there, { x, y, w: s.w }]);
    names.push({ ...p, s, town });
  }
  named = { M, lon: cam.lon, up: cam.up, news: data.news, dense: dense() };
}
export function drawNames(c: CanvasRenderingContext2D, now: ClockMs): void {
  if (cam.flat < 1 || !data.haveWorld()) return;
  const zoomed = Math.abs(cam.M / named.M - 1) > 1e-6, moved = Math.max(Math.abs(wrap(cam.lon - named.lon)) / 180 * Math.PI * cam.M / cam.W, Math.abs(cam.up - named.up) * cam.M / cam.H);
  if (!(moved < .22) || named.news !== data.news || named.dense !== dense() || zoomed && (now - zoomedAt > SETTLED_MS || Math.abs(Math.log2(cam.M / named.M)) > .5)) choose();
  const world = TAU * cam.M, u0 = cam.lon / 360 + .5, v0 = .5 - cam.up / TAU;
  c.fillStyle = 'rgba(224,232,222,.8)';
  for (const n of names) {
    const across = n.u - u0, x = cam.x + (across - Math.round(across)) * world, y = cam.y + (n.v - v0) * world;
    if (x < -150 || x > cam.W + 150 || y < -20 || y > cam.H + 20) continue;
    if (n.town) c.fillRect(x - 1.5, y - 1.5, 3, 3);
    c.drawImage(n.s.canvas, Math.round(n.town ? x + 4 : x - n.s.w / 2), Math.round(y - 10), n.s.w, n.s.h);
  }
}
