// The shapes of the map: read from files that tools/map-data.py made, tile by tile and only when
// they are drawn. The world comes with the page; around the station there may be more.
import type { MapAnswer } from './protocol-types.js';
import type { Bent } from './map-flat.js';

/** The lines or areas of one kind in one tile: `points` holds x and y in turn, `ends` where each line ends in it. What is
 *  made of them to be drawn stays with them. */
export type Shapes = { points: Int32Array, ends: number[], path?: Path2D, coast?: Path2D, bent?: Bent };
/** A country (0), a state (1) or a town (2) with its name. Those of a lower `rank` are more important. `u` and `v` go from 0 to 1
 *  across the world. */
export type Name = { sort: number, rank: number, name: string, u: number, v: number };
/** Where a tile lies in its file, and what was read from it. */
type Tile = { bytes: Uint8Array, at: number, end: number, shapes?: Shapes, places?: Name[] };
type Reader = { bytes: Uint8Array, at: number };

export const LAND = 0, LAKE = 1, COUNTRY = 2, STATE = 3, COUNTY = 4, MAIN = 5, SECOND = 6, PLACE = 7;
export const EXTENT = 4096, NEAR = 10, CELL = 7; // units across a tile, the level around the station, and of its files
const EDGE = 32, LONGEST_NAME = 80, AGAIN = 30_000;
const tiles = new Map<string, Tile>(), cells = new Map<string, { name: string, version: string }>(), coasts = new Set<string>(), letters = new TextDecoder();
const demo = new URLSearchParams(location.search).has('demo');
let changed: () => void = () => {};
/** Goes up whenever there is more to draw. */
export let news = 0;
export const station: { grid: string | null, lon: number, lat: number, markers: string | null } = { grid: null, lon: 0, lat: 0, markers: null }; // the last is the version of the owner's markers
export function onMapData(fn: () => void): void { changed = fn; }

async function load(url: string | URL): Promise<void> {
  const reply = await fetch(url);
  if (!reply.ok) throw new Error(`${reply.status} for ${url}`);
  const bytes = new Uint8Array(await new Response(reply.body!.pipeThrough(new DecompressionStream('gzip'))).arrayBuffer()); // one that went well has a body
  if (letters.decode(bytes.subarray(0, 4)) !== 'CQM1') throw new Error(`${url} is not a map`);
  const r: Reader = { bytes, at: 4 };
  while (r.at < bytes.length) {
    const z = number(r), kind = number(r), x = number(r), y = number(r), size = number(r);
    tiles.set(keyOf(z, kind, x, y), { bytes, at: r.at, end: Math.min(bytes.length, r.at + size) });
    if (z === NEAR && kind === LAND) coasts.add(`${x >> NEAR - CELL} ${y >> NEAR - CELL}`);
    r.at += size;
  }
  news++;
}
const keyOf = (z: number, kind: number, x: number, y: number): string => `${z} ${kind} ${x} ${y}`;
function number(r: Reader): number {
  let n = 0;
  for (let k = 1; ; k *= 128) {
    const b = r.bytes[r.at++] ?? 0; // a damaged file may end anywhere
    n += (b & 127) * k;
    if (!(b > 127) || k > 1e9) return n;
  }
}
const signed = (n: number): number => n % 2 ? -(n + 1) / 2 : n / 2;

/** A part of the world map is loaded the first time it is of use. A failure is tried again later. */
const parts: Record<string, { state: 'new' | 'loading' | 'here' | 'failed', at: ClockMs }> = {};
function part(name: string, make: () => Promise<void>): boolean {
  const p = parts[name] ??= { state: 'new', at: 0 };
  if (p.state === 'new' || p.state === 'failed' && performance.now() - p.at > AGAIN) {
    p.state = 'loading';
    make().then(() => { p.state = 'here'; changed(); }, () => { p.state = 'failed'; p.at = performance.now(); });
  }
  return p.state === 'here';
}
export const haveWorld = (): boolean => part('world', () => load(new URL('map-world.bin', import.meta.url)));
export const haveDetail = (): boolean => part('detail', () => load(new URL('map-detail.bin', import.meta.url)));

/** Where the station is, and what more there is around it. */
export async function askAbout(): Promise<void> {
  let told: Partial<MapAnswer> = {};
  try { const reply = await fetch('/api/map'); if (reply.ok) told = await reply.json() as MapAnswer; /* the types are made from the server's own */ } catch { /* the world map still works */ }
  const grid = demo ? 'FN42' : told.grid ?? '';
  station.grid = /^[A-R]{2}\d\d$/.test(grid) ? grid : null;
  if (station.grid) {
    const c = [...grid].map((l) => l.charCodeAt(0)); // four, as was just seen
    station.lon = (c[0]! - 65) * 20 + (c[2]! - 48) * 2 - 179;
    station.lat = (c[1]! - 65) * 10 + (c[3]! - 48) - 89.5;
  }
  if (told.markers !== undefined) station.markers = typeof told.markers === 'string' ? told.markers : null;
  for (const [name, version] of Object.entries(told.detail ?? {})) {
    if (/^7-\d{1,3}-\d{1,3}$/.test(name) && /^[0-9a-f]{12}$/.test(version) && !cells.has(name)) cells.set(name, { name, version });
  }
  changed();
}
export const hasCells = (): boolean => cells.size > 0;
/** True when the detailed map of this square is here; asks for it if there is one. */
export function haveCell(x: number, y: number): boolean {
  const c = cells.get(`7-${x}-${y}`);
  return !!c && part(c.name, () => load(`/map/${c.name}.bin?v=${c.version}`));
}

/** Whether the detailed map of a square has its own land; otherwise that of the world shows through. */
export const hasLand = (x: number, y: number): boolean => coasts.has(`${x} ${y}`);

/** The lines or areas of one kind in one tile, or null if there are none. */
export function shapes(z: number, kind: number, x: number, y: number): Shapes | null {
  const t = tiles.get(keyOf(z, kind, x, y));
  if (!t) return null;
  if (t.shapes) return t.shapes;
  const r: Reader = { bytes: t.bytes, at: t.at }, points: number[] = [], ends: number[] = [];
  let px = 0, py = 0;
  while (r.at < t.end) {
    let n = number(r);
    if (n > t.end - r.at) break; // damaged
    while (n--) { px += signed(number(r)); py += signed(number(r)); points.push(px, py); }
    ends.push(points.length);
  }
  return t.shapes = { points: Int32Array.from(points), ends };
}
/** Where a coast was only cut at the edge of a tile there is no coast. */
export const isCut = (x: number, y: number, x2: number, y2: number): boolean => x === x2 && (x <= -EDGE || x >= EXTENT + EDGE) || y === y2 && (y <= -EDGE || y >= EXTENT + EDGE);

/** Ready to be drawn. `coast` gives the outline of areas instead. The places in `points` are those `ends` tells, so none lies outside. */
export function path(z: number, kind: number, x: number, y: number, coast?: boolean): Path2D | null {
  const s = shapes(z, kind, x, y);
  if (!s) return null;
  const known = coast ? 'coast' : 'path';
  if (s[known]) return s[known];
  const out = new Path2D(), p = s.points;
  let from = 0;
  for (const end of s.ends) {
    if (coast) {
      for (let i = from, last = end - 2, pen = false; i < end; last = i, i += 2) {
        if (isCut(p[last]!, p[last + 1]!, p[i]!, p[i + 1]!)) { pen = false; continue; }
        if (!pen) out.moveTo(p[last]!, p[last + 1]!);
        out.lineTo(p[i]!, p[i + 1]!);
        pen = true;
      }
    } else {
      out.moveTo(p[from]!, p[from + 1]!);
      for (let i = from + 2; i < end; i += 2) out.lineTo(p[i]!, p[i + 1]!);
      if (kind === LAND || kind === LAKE) out.closePath();
    }
    from = end;
  }
  return s[known] = out;
}

/** Countries, states and towns of one tile. */
export function places(z: number, x: number, y: number): Name[] {
  const t = tiles.get(keyOf(z, PLACE, x, y));
  if (!t) return [];
  if (t.places) return t.places;
  const r: Reader = { bytes: t.bytes, at: t.at }, out: Name[] = [];
  while (r.at < t.end) {
    const sort = number(r), rank = number(r), px = number(r), py = number(r), size = number(r);
    if (size > LONGEST_NAME || r.at + size > t.end) break;
    out.push({ sort, rank, name: letters.decode(r.bytes.subarray(r.at, r.at + size)), u: (x + px / EXTENT) / 2 ** z, v: (y + py / EXTENT) / 2 ** z });
    r.at += size;
  }
  return t.places = out;
}
