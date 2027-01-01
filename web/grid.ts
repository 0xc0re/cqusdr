// The squares amateurs tell their place with: "FN", in it "FN42", and in that "FN42ll". Closer by they
// get finer. A square somebody was heard from in the last day has a tint.
import { playhead } from './clock.js';
import { contacts, DAY, placeOf, version } from './day.js';
import { ballOf, cam, placeAt, project, projectBall, RAD, upOf, wrap } from './map-view.js';
import { clamp, FONT } from './util.js';
import type { Ball, LatLon } from './map-view.js';

type Level = { w: number, h: number, from: number, line: string };
/** The columns and rows from the first to the last. */
type Range = { x1: number, x2: number, y1: number, y2: number };

/** Degrees across and up, the least pixels for a radian to show them, and how they look. */
const LEVELS: Level[] = [
  { w: 20, h: 10, from: 0, line: 'rgba(226,240,240,.42)' },
  { w: 2, h: 1, from: 1200, line: 'rgba(226,240,240,.25)' },
  { w: 1 / 12, h: 1 / 24, from: 24_000, line: 'rgba(226,240,240,.17)' },
];
const ACROSS = 180, UP = 180;       // squares around the world and from pole to pole
const TINT = 'rgb(140,240,218)', AGAIN = 2000, OLDER = 60_000;
const BEND = 5;                     // degrees: a line on the globe is drawn in steps of this
const letter = (n: number, first = 65): string => String.fromCharCode(first + n);

/** What a square is called, from its column and row on that level. */
export function nameOf(level: number, col: number, row: number): string {
  if (level === 0) return letter(col) + letter(row);
  if (level === 1) return nameOf(0, Math.floor(col / 10), Math.floor(row / 10)) + col % 10 + row % 10;
  return nameOf(1, Math.floor(col / 24), Math.floor(row / 24)) + letter(col % 24, 97) + letter(row % 24, 97);
}
/** The square of four characters that a place is in. */
export const squareOf = ({ lat, lon }: LatLon): string => nameOf(1, clamp(Math.floor((lon + 180) / 2), 0, ACROSS - 1), clamp(Math.floor(lat) + 90, 0, UP - 1));
/** The middle of a square of four or six characters, or null. */
export function middleOf(grid: string): LatLon | null {
  if (!/^[A-R]{2}\d\d([A-X]{2})?$/i.test(grid)) return null;
  const c = [...grid.toUpperCase()].map((l, i) => l.charCodeAt(0) - (i === 2 || i === 3 ? 48 : 65)), fine = c.length === 6; // and otherwise 4
  return { lon: c[0]! * 20 + c[2]! * 2 - 180 + (fine ? (c[4]! + .5) / 12 : 1), lat: c[1]! * 10 + c[3]! - 90 + (fine ? (c[5]! + .5) / 24 : .5) };
}

let squares: { corners: [Ball, Ball, Ball, Ball] }[] = [], known = -1, knownAt: ClockMs = -Infinity;
/** The squares heard from in the last day. There are 32,400 at most. */
export function heardSquares(): typeof squares {
  const now = performance.now();
  if (version === known ? now - knownAt < OLDER : now - knownAt < AGAIN) return squares;
  known = version;
  knownAt = now;
  const oldest = playhead() - DAY, all = new Set<number>();
  for (const r of contacts()) {
    const p = r.last >= oldest && (r.place ?? placeOf(r.call));
    if (p) all.add(clamp(Math.floor(p.lat) + 90, 0, UP - 1) * ACROSS + clamp(Math.floor((p.lon + 180) / 2), 0, ACROSS - 1));
  }
  squares = [...all].map((n) => { const lon = n % ACROSS * 2 - 180, lat = Math.floor(n / ACROSS) - 90; return { corners: [ballOf(lon, lat), ballOf(lon + 2, lat), ballOf(lon + 2, lat + 1), ballOf(lon, lat + 1)] }; });
  return squares;
}

/** `plays` while the day is played: the squares of all of it would give away what comes. */
export function drawGrid(c: CanvasRenderingContext2D, plays: boolean): void {
  if (!plays) drawHeard(c);
  // While it bends only the large ones show, so the finer ones come in once it is flat.
  const seen = LEVELS.map(({ from }) => from && clamp(2 * Math.min(Math.log2(cam.M / from), cam.beyond), 0, 1) || +!from);
  c.lineWidth = 1;
  c.font = '600 13px ' + FONT;
  c.textBaseline = 'middle';
  if (cam.flat < 1) { bent(c); nameBent(c); } else {
    const all = LEVELS.map((level, n) => seen[n]! > 0 && inView(level)); // each of these lists has one for each level
    // A line that is also one of a larger square is drawn once more over it, which makes it stronger.
    for (const [n, v] of all.entries()) if (v) lines(c, LEVELS[n]!, v, seen[n]!);
    const fits = all.map((v, n) => v ? seen[n]! * clamp((LEVELS[n]!.w * RAD * cam.M - 34 - n * 14) / 8, 0, 1) : 0);
    for (const [n, v] of all.entries()) if (v) names(c, LEVELS[n]!, n, v, fits[n]! * (1 - (fits[n + 1] ?? 0)));
  }
  c.globalAlpha = 1;
  c.textBaseline = 'alphabetic';
}

function drawHeard(c: CanvasRenderingContext2D): void {
  c.fillStyle = TINT;
  // Close by one square fills the screen, and what is on the map counts more.
  c.globalAlpha = .2 - .13 * clamp(Math.log2(cam.M / 8000) / 2.5, 0, 1);
  c.beginPath();
  if (cam.flat === 1) {
    const w = 2 * RAD * cam.M;
    for (const { corners: [a, , b] } of heardSquares()) {
      // Around the middle of the square, so that one across the date line stays whole.
      const x = cam.x + wrap(a[3] + 1 - cam.lon) * RAD * cam.M - w / 2, y = cam.y - (b[4] - cam.up) * cam.M, h = (b[4] - a[4]) * cam.M;
      if (x < cam.W && x + w > 0 && y < cam.H && y + h > 0) c.rect(x, y, w, h);
    }
  } else {
    for (const { corners: [p0, q0, r0, s0] } of heardSquares()) {
      const p = projectBall(p0), q = projectBall(q0), r = projectBall(r0), s = projectBall(s0);
      if (!p.on || !q.on || !r.on || !s.on) continue;
      c.moveTo(p.x, p.y); c.lineTo(q.x, q.y); c.lineTo(r.x, r.y); c.lineTo(s.x, s.y); c.closePath();
    }
  }
  c.fill();
  c.globalAlpha = 1;
}

// ---------- on the globe ----------
// They end where the last field does, so that they don't all meet in the pole.
const steps = (from: number, to: number, at: (degrees: number) => Ball): Ball[] => Array.from({ length: (to - from) / BEND + 1 }, (_, i) => at(from + i * BEND));
const LINES = [
  ...Array.from({ length: 18 }, (_, n) => steps(-80, 80, (lat) => ballOf(n * 20 - 180, lat))),
  ...Array.from({ length: 17 }, (_, n) => steps(-180, 180, (lon) => ballOf(lon, n * 10 - 80))),
];
function bent(c: CanvasRenderingContext2D): void {
  c.strokeStyle = LEVELS[0]!.line;
  c.beginPath();
  for (const line of LINES) {
    let pen = false;
    for (const at of line) {
      const p = projectBall(at);
      if (p.on && pen) c.lineTo(p.x, p.y); else c.moveTo(p.x, p.y);
      pen = p.on;
    }
  }
  c.stroke();
}
function nameBent(c: CanvasRenderingContext2D): void {
  const { O } = cam.axes;
  for (let row = 1; row < 17; row++) {
    const lat = row * 10 - 85, C = Math.cos(lat * RAD), S = Math.sin(lat * RAD), up = upOf(lat);
    if (C * 20 * RAD * cam.R < 30) continue;
    for (let col = 0; col < 18; col++) {
      const lon = col * 20 - 170, faces = C * Math.cos(lon * RAD) * O[0] + C * Math.sin(lon * RAD) * O[1] + S * O[2];
      if (faces < .35) continue;
      const middle = project(lon, lat, up), corner = project(lon - 10, lat + 5), t = cam.flat;
      word(c, nameOf(0, col, row), middle.x - 9 + (corner.x + 15 - middle.x) * t, middle.y + (corner.y + 12 - middle.y) * t, .85 * clamp((faces - .35) * 4, 0, 1));
    }
  }
}

// ---------- on the flat map ----------
/** The columns and rows on the screen. Columns go on beyond the date line. */
function inView({ w, h }: Level): Range {
  // On the flat map there is a place under every point.
  const left = cam.lon - cam.x / cam.M / RAD, top = placeAt(cam.x, 0)!.lat, bottom = placeAt(cam.x, cam.H)!.lat;
  return { x1: Math.floor((left + 180) / w), x2: Math.floor((left + cam.W / cam.M / RAD + 180) / w), y1: Math.max(0, Math.floor((bottom + 90) / h)), y2: Math.min(180 / h - 1, Math.floor((top + 90) / h)) };
}
const across = (lon: number): number => Math.round(cam.x + (lon - cam.lon) * RAD * cam.M) + .5;
const down = (lat: number): number => Math.round(cam.y - (upOf(lat) - cam.up) * cam.M) + .5;
function lines(c: CanvasRenderingContext2D, { w, h, line }: Level, { x1, x2, y1, y2 }: Range, alpha: number): void {
  c.globalAlpha = alpha;
  c.strokeStyle = line;
  c.beginPath();
  for (let i = x1; i <= x2; i++) { const x = across(i * w - 180); c.moveTo(x, 0); c.lineTo(x, cam.H); }
  for (let j = y1; j <= y2; j++) { const y = down(j * h - 90); c.moveTo(0, y); c.lineTo(cam.W, y); }
  c.stroke();
}
/** In the upper left of each, or of what can be seen of it. */
function names(c: CanvasRenderingContext2D, { w, h }: Level, level: number, { x1, x2, y1, y2 }: Range, alpha: number): void {
  if (alpha < .02) return;
  const around = 360 / w, wide = 18 + level * 17;
  for (let j = y1; j <= y2; j++) {
    const high = down((j + 1) * h - 90), low = down(j * h - 90), y = Math.min(Math.max(high, 0) + 12, low - 9);
    for (let i = x1; i <= x2; i++) {
      const x0 = across(i * w - 180), x = Math.min(Math.max(x0, cam.left ? cam.left + 6 : 0) + 6, across((i + 1) * w - 180) - wide);
      word(c, nameOf(level, ((i % around) + around) % around, j), x, y, alpha * .85);
    }
  }
}
function word(c: CanvasRenderingContext2D, words: string, x: number, y: number, alpha: number): void {
  c.globalAlpha = alpha;
  c.fillStyle = 'rgba(5,14,18,.85)';
  c.fillText(words, x + 1, y + 1);
  c.fillStyle = 'rgba(206,226,226,.9)';
  c.fillText(words, x, y);
}
