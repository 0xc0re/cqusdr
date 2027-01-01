// What moves on the map: everything that told where it is, until it has been silent for too long.
import { playhead } from './clock.js';
import { station } from './map-data.js';
import { cam, project, RAD, upOf, wrap } from './map-view.js';
import { station as radio, store } from './state.js';
import { calm, clamp, FONT } from './util.js';
import type { LatLon, Placed } from './map-view.js';
import type { Heard } from './day.js';
import type { Told } from './words.js';

/** The layers of what tells its place by radio, and all there are. */
export type Moving = 'contacts' | 'aircraft' | 'aprs' | 'ships' | 'balloons' | 'small';
export type Layer = Moving | 'station' | 'receivers' | 'markers' | 'grid';
type Look = { name: string, color: string };
/** What was told from one place: where, from when until when, on which frequency and band, and the words. */
type Stay = Placed & { at: SignalMs, until: SignalMs, f: Khz, band: string | undefined, text: string, /** Feet. */ altitude: number | null, /** Kilometers. */ radius: number };
/** Something that tells its place. It has the last fields of the stay that was drawn, which is another one for whoever
 *  goes back in time. */
export type Item = Omit<Stay, 'until'> & {
  layer: Moving, decoder: string, key: string, name: string,
  /** Pixels its name takes, or 0 until that was measured, and whether it stood there in the last picture. */
  wide: number, named: boolean,
  /** Where it was, the first first, and which of these is drawn, or -1. */
  places: Stay[], n: number, last: SignalMs,
  /** From where it glides since when, and clockwise from north, in radians, where it goes. */
  from: Placed, movedAt: ClockMs, heading: number | null,
};
/** What can have its name beside it. */
export type Named = { name: string, wide: number, named?: boolean };
/** Where something is on the screen, to be clicked on. */
export type Spot<T> = {
  x: number, y: number, item: T,
  /** It was just heard; and how dim it is by its age, from 0 to 1. */
  fresh?: boolean, old?: number,
  /** Whether it says its name. Otherwise that depends on the zoom. */
  close?: boolean,
  /** Of receivers of others: the ring, how far that is from the middle, and how much room the number beside it takes. */
  ring?: object, near?: number, aside?: number,
};

const MINUTE = 60_000, HOUR = 60 * MINUTE, DAY = 24 * HOUR, MOST = 3000, TRAIL = 24, EASE = 900, FRESH = 9000, MOST_NAMES = 90, FASTEST_KMH = 3000, MOST_PLACES = 120, MOST_IN_ALL = 40_000, SPACED = 10_000, NUMBER = /^[0-9A-F]{6}$/;
/** What can be shown: its name, one of them, its color, and how long it stays after its last word. */
export const LAYERS: Record<Moving, Look & { one: string, stays: number, trail?: true }> & Record<Exclude<Layer, Moving>, Look> = {
  contacts: { name: 'Contacts', one: 'Amateur radio', color: '#8cf0da', stays: DAY },
  aircraft: { name: 'Aircraft', one: 'Aircraft', color: '#ffd35c', stays: 30 * MINUTE, trail: true },
  aprs: { name: 'APRS', one: 'APRS', color: '#ff9f6e', stays: 120 * MINUTE, trail: true },
  ships: { name: 'Ships', one: 'Ship', color: '#b5e655', stays: 60 * MINUTE, trail: true },
  balloons: { name: 'Weather balloons', one: 'Weather balloon', color: '#f3aef5', stays: 30 * MINUTE, trail: true },
  small: { name: 'Small radios', one: 'Small radio', color: '#a9c1ff', stays: 180 * MINUTE, trail: true },
  station: { name: 'This station', color: '#fff' },
  receivers: { name: 'Receivers', color: '#e9efe9' },
  markers: { name: 'Markers', color: '#f2efe6' },
  grid: { name: 'Grid squares', color: '#a9bfc0' },
};
const LAYER: Record<string, Moving> = {
  adsb: 'aircraft', uat: 'aircraft', hfdl: 'aircraft', vdl2: 'aircraft', acars: 'aircraft', aprs: 'aprs', packet: 'aprs', ais: 'ships', dsc: 'ships',
  rs41: 'balloons', dfm: 'balloons', m10: 'balloons', m20: 'balloons', mts01: 'balloons', meshtastic: 'small', meshcore: 'small', loraaprs: 'small', meshcom: 'small', fanet: 'small',
};
/** These tell their place all the time, so silence means that they are gone. */
const STAYS: Record<string, number> = { adsb: 3 * MINUTE, uat: 3 * MINUTE, fanet: 10 * MINUTE };
/** Nothing in these is for ears. */
const SILENT = new Set(['adsb', 'uat', 'ais', 'meshtastic', 'meshcore', 'meshcom', 'loraaprs', 'fanet']);

const items = new Map<string, Item>();
let seenAt = 0;
/** All but the grid show until they are switched off. Receivers only do after a press, and never by themselves the next time. */
let receivers = false;
export const shown = (layer: Layer): boolean => layer === 'receivers' ? receivers : layer === 'grid' ? store.layers?.grid === true : store.layers?.[layer] !== false;
export function show(layer: Layer, on: boolean): void { if (layer === 'receivers') receivers = on; else store.layers = { ...store.layers, [layer]: on }; }
export const audible = (item: Pick<Item, 'decoder'>): boolean => !SILENT.has(item.decoder);
/** How far back contacts are shown. They are kept for a day. */
let within = HOUR;
export function setWithin(ms: number): void { within = ms; }
const stays = (i: Item): number => i.layer === 'contacts' ? within : STAYS[i.decoder] ?? LAYERS[i.layer].stays;
/** The last hour is bright, and the rest of the day grows dim. */
const fading = (i: Item, ms: number): number => clamp(i.layer !== 'contacts' ? ms / stays(i) : ms < HOUR ? .25 * ms / HOUR : .35 + .4 * ms / DAY, 0, 1);
export const forget = (): void => items.clear();
/** Another band is on. Contacts stay where they are, and the rest is only known from there. */
export function forgetOthers(): void { for (const i of items.values()) if (i.layer !== 'contacts') items.delete(i.key); }
export const find = (decoder: string, name: string): Item | null => items.get(`${decoder} ${name}`) ?? null;
export const isHere = (item: Item): boolean => items.get(item.key) === item;
export function count(layer: Moving): number { const now = playhead(); let n = 0; for (const i of items.values()) if (i.layer === layer && now - i.last <= stays(i)) n++; return n; }

export function kilometers(a: LatLon, b: LatLon): number {
  const p = a.lat * RAD, q = b.lat * RAD;
  return 6371 * Math.acos(clamp(Math.sin(p) * Math.sin(q) + Math.cos(p) * Math.cos(q) * Math.cos((b.lon - a.lon) * RAD), -1, 1));
}
/** From one place to another, clockwise from north, in radians. */
export function bearing(a: LatLon, b: LatLon): number {
  const p = a.lat * RAD, q = b.lat * RAD, d = (b.lon - a.lon) * RAD;
  return Math.atan2(Math.sin(d) * Math.cos(q), Math.cos(p) * Math.sin(q) - Math.sin(p) * Math.cos(q) * Math.cos(d));
}

/** A new one, which is at `p`. That is not among its places yet. */
const itemAt = (p: Stay, layer: Moving, decoder: string, key: string, name: string): Item => ({
  layer, decoder, key, name, wide: 0, named: false, places: [], n: -1, last: -Infinity, movedAt: 0, from: p, heading: null,
  lat: p.lat, lon: p.lon, up: p.up, at: p.at, f: p.f, band: p.band, text: p.text, altitude: p.altitude, radius: p.radius,
});
/** Take a decoded message that says where its sender is. Gives the item, and whether it is new. */
export function heard({ f, name, text, decoder, position: p, at_ms }: Omit<Told, 'earlier'>): { item: Item, isNew: boolean } | null {
  const lat = p.lat, lon = p.lon;
  if (!Number.isFinite(lat) || !Number.isFinite(lon) || Math.abs(lat) > 90 || Math.abs(lon) > 180 || !name) return null;
  name = String(name).slice(0, 40);
  const layer = LAYER[decoder] ?? 'contacts', key = `${decoder} ${decoder === 'ais' ? name.match(/\d{9}$/)?.[0] ?? name : name}`, now = performance.now();
  const place: Stay = { lat, lon, up: upOf(lat), at: at_ms, until: at_ms, f, band: radio.band?.name, text: String(text ?? '').slice(0, 300), altitude: p.altitude_ft, radius: p.radius_km || 0 };
  if (decoder === 'ais' && !name.startsWith('Ship ')) name = name.replace(/ \d{9}$/, '');
  let i = items.get(key);
  const isNew = !i;
  // A ship keeps its number, and tells its name when it likes.
  if (i && i.name !== name) Object.assign(i, { name, wide: 0 } satisfies Partial<typeof i>);
  if (!i) {
    // An aircraft gives its name only now and then. Until then it had a number, but another number is another aircraft.
    // Whatever is among the items has a place.
    i = decoder === 'adsb' && !NUMBER.test(name) ? [...items.values()].find((o) => o.decoder === 'adsb' && NUMBER.test(o.name) && Math.abs(o.last - at_ms) < 30_000 && kilometers(o.places.at(-1)!, place) < 3) : undefined;
    if (i) { items.delete(i.key); Object.assign(i, { key, name, wide: 0 } satisfies Partial<typeof i>); } else i = itemAt(place, layer, decoder, key, name);
  }
  const { places } = i, latest = at_ms >= i.last, n = places.findLastIndex((q) => q.at <= at_ms), before = places[n];
  if (!latest && before && before.until >= at_ms - 300) return null; // decoded once more after going back
  const { lon: x, lat: y, up: z } = now_(i, now), was = latest && i.n >= 0 ? { lon: x, lat: y, up: z } : null, least = Math.max(.05, place.radius);
  if (before && kilometers(before, place) <= least) {
    // It is still there.
    Object.assign(before, { until: at_ms } satisfies Partial<typeof before>, latest && { f, band: place.band, text: place.text, altitude: place.altitude });
  } else {
    // One place every few seconds is enough to go back to.
    if (latest && places.length > 2 && at_ms - places.at(-2)!.at < SPACED) places.pop();
    places.splice(latest ? places.length : n + 1, 0, place);
    if (places.length > MOST_PLACES) places.shift();
  }
  if (!latest) return null;
  i.last = at_ms;
  settle(i, at_ms);
  i.from = !was || calm.matches || kilometers(was, i) > 500 ? place : was;
  i.movedAt = now;
  items.delete(key); // the latest is last
  items.set(key, i);
  // Several receivers of the same frequency may tell the same; the oldest silent ones go first.
  if (items.size > MOST) items.delete(items.keys().next().value!);
  return { item: i, isNew };
}
/** Take in what the station heard while nobody looked: records as in day.ts, each with a place. */
export function remember(records: (Heard & { place: object })[]): void {
  for (const { call: name, decoder, f, band, first, last, place: { lat, lon, radius } } of records) {
    const key = `${decoder} ${name}`, p: Stay = { lat, lon, up: upOf(lat), at: first, until: last, f, band, text: '', altitude: null, radius };
    const i = items.get(key) ?? itemAt(p, 'contacts', decoder, key, name);
    const same = i.places.find((q) => q.at <= last && q.until >= first && kilometers(q, p) <= Math.max(.05, radius));
    if (same) Object.assign(same, { at: Math.min(same.at, first), until: Math.max(same.until, last) } satisfies Partial<typeof same>); else i.places.push(p);
    i.places.sort((a, b) => a.at - b.at);
    if (i.places.length > MOST_PLACES) i.places.shift();
    i.last = Math.max(i.last, last);
    i.n = -1; // its places have moved
    settle(i, i.last);
    items.delete(key);
    items.set(key, i);
  }
  if (records.length < 2 && items.size <= MOST) return;
  // The latest are last, and the first ones go.
  const all = [...items.values()].sort((a, b) => a.last - b.last).slice(-MOST);
  items.clear();
  for (const i of all) items.set(i.key, i);
}
/** Nothing flies this fast, so it was a mistake or somebody else, and no line joins the two. */
const leaps = (a: Stay, b: Stay): boolean => { const far = kilometers(a, b); return far > 20 && far / Math.max(1, b.at - a.at) * 60 * MINUTE > FASTEST_KMH; };
/** Make a thing what it was at a time: `n` is its place then, or -1 if it had not been heard yet. */
function settle(i: Item, time: SignalMs): boolean {
  const n = i.places.findLastIndex((p) => p.at <= time), p = i.places[n];
  if (p) {
    const back = i.places[n - 1];
    if (n !== i.n || p.lat !== i.lat || p.lon !== i.lon) Object.assign(i, { lat: p.lat, lon: p.lon, up: p.up, from: p, heading: back && !leaps(back, p) ? bearing(back, p) : null } satisfies Partial<typeof i>);
    Object.assign(i, { f: p.f, band: p.band, text: p.text, altitude: p.altitude, radius: p.radius, at: Math.min(p.until, Math.max(p.at, time)) } satisfies Partial<typeof i>);
  }
  i.n = n;
  return n >= 0;
}
/** Take away what has been silent for too long, also while nobody looks at the map, and with very many the first half of their ways. */
export function tidyItems(time: SignalMs = playhead()): void {
  let all = 0;
  for (const i of items.values()) if (time - i.last > (STAYS[i.decoder] ?? LAYERS[i.layer].stays)) items.delete(i.key); else all += i.places.length;
  if (all > MOST_IN_ALL) for (const i of items.values()) { i.places.splice(0, i.places.length >> 1); i.n = -1; }
}
/** Where it is drawn: it glides from its last place to the new one. */
function now_(i: Item, now: ClockMs): Placed {
  const u = (now - i.movedAt) / EASE;
  if (u >= 1 || i.from === i) return i;
  const k = 1 - (1 - u) ** 3, across = wrap(i.lon - i.from.lon);
  return { lon: wrap(i.from.lon + across * k), lat: i.from.lat + (i.lat - i.from.lat) * k, up: i.from.up + (i.up - i.from.up) * k };
}
export const age = (i: Pick<Item, 'at'>): number => Math.max(0, playhead() - i.at);

const PLANE = new Path2D('M0 -9L1.6 -6L1.6 -2L9 3L9 5L1.6 2.8L1.2 6.5L3.6 8.4L3.6 9.6L0 8.6L-3.6 9.6L-3.6 8.4L-1.2 6.5L-1.6 2.8L-9 5L-9 3L-1.6 -2L-1.6 -6Z');
const BALLOON = new Path2D('M0 -9A5.500 5.500 0 0 1 2.200 1.600L0 4L-2.200 1.600A5.500 5.500 0 0 1 0 -9ZM-1.500 6H1.500V9H-1.500Z');
const SHIP = new Path2D('M0 -8.500L4 -2V6.500H-4V-2Z'), DIAMOND = new Path2D('M0 -5.500L5.500 0L0 5.500L-5.500 0Z'), SQUARE = new Path2D('M-4 -4H4V4H-4Z');
const DOT = new Path2D(), BIG_DOT = new Path2D(), MAST = new Path2D('M0 -8L6 8M0 -8L-6 8M-3.700 2H3.700M-9 -11A7 7 0 0 0 -9 -2M9 -11A7 7 0 0 1 9 -2');
DOT.arc(0, 0, 3.5, 0, 7); BIG_DOT.arc(0, 0, 5, 0, 7);
const SHAPES: { [layer in Moving]?: Path2D } = { aircraft: PLANE, aprs: DIAMOND, ships: SHIP, balloons: BALLOON, small: SQUARE };
const shapeOf = (i: Item, fresh: boolean): Path2D => i.layer === 'aircraft' && i.heading == null ? DOT : SHAPES[i.layer] ?? (fresh ? BIG_DOT : DOT);

type ItemSpot = Spot<Item> & { fresh: boolean, old: number };
/** `beside` are spots of other things, whose names need room, too.
 *  Draws them all, or `share` of them while the day that was played fades. Gives where each is, to be clicked on, and whether something is still moving. */
export function drawItems(c: CanvasRenderingContext2D, now: ClockMs, chosen: unknown, share = 1, beside: Spot<Named>[] = []): { spots: ItemSpot[], moving: boolean } {
  const spots: ItemSpot[] = [], time = playhead(), dense = c.getTransform().a, scale = dense * (.6 + .4 * cam.flat), close = cam.flat === 1 && cam.M > 5000, trails = new Map<Moving, Path2D>();
  let moving = false;
  if (time - seenAt > 1000 || time < seenAt) {
    seenAt = time;
    tidyItems(time);
  }
  for (const i of items.values()) {
    // What is heard live is a little ahead of the playhead.
    if (!shown(i.layer) || !settle(i, time + 5000) || time - i.at > stays(i)) continue;
    const where = now_(i, now), p = project(where.lon, where.lat, where.up);
    moving ||= now - i.movedAt < EASE && i.from !== i;
    if (!p.on || p.x < -60 || p.y < -60 || p.x > cam.W + 60 || p.y > cam.H + 60) continue;
    spots.push({ x: p.x, y: p.y, item: i, fresh: i.at > time - FRESH, old: fading(i, time - i.at) });
    if (LAYERS[i.layer].trail && i.n > 0 && cam.R > 1500) {
      let t = trails.get(i.layer);
      if (!t) trails.set(i.layer, t = new Path2D());
      let pen = false, last: Stay | null = null;
      for (const here of i.places.slice(Math.max(0, i.n - TRAIL), i.n)) {
        const q = project(here.lon, here.lat, here.up);
        if (last && pen && q.on && !leaps(last, here)) t.lineTo(q.x, q.y); else t.moveTo(q.x, q.y);
        pen = q.on;
        last = here;
      }
      if (last && leaps(last, i.places[i.n]!)) t.moveTo(p.x, p.y);
      t.lineTo(p.x, p.y);
    }
  }
  c.lineJoin = 'round';
  c.lineWidth = 1.5;
  c.globalAlpha = .5 * share;
  for (const [layer, t] of trails) { c.strokeStyle = LAYERS[layer].color; c.stroke(t); }
  c.strokeStyle = 'rgba(6,16,20,.75)';
  for (const { x, y, item: i, fresh, old } of spots) {
    c.globalAlpha = share * (1 - .65 * old);
    c.fillStyle = fresh && i.layer === 'contacts' ? '#ffec96' : LAYERS[i.layer].color;
    const turn = (i.layer === 'aircraft' || i.layer === 'ships') && i.heading != null ? i.heading : 0, C = Math.cos(turn) * scale, S = Math.sin(turn) * scale, shape = shapeOf(i, fresh);
    c.setTransform(C, S, -S, C, x * dense, y * dense);
    c.lineWidth = 2;
    c.stroke(shape);
    c.fill(shape);
  }
  c.setTransform(dense, 0, 0, dense, 0, 0);
  c.globalAlpha = 1;
  const at = spots.find((s) => s.item === chosen);
  if (at) { c.strokeStyle = '#fff'; c.lineWidth = 2; c.beginPath(); c.arc(at.x, at.y, 14, 0, 7); c.stroke(); }
  if (share === 1) drawLabels(c, [...beside, ...spots], close, chosen);
  return { spots, moving };
}
function drawLabels(c: CanvasRenderingContext2D, spots: Spot<Named>[], close: boolean, chosen: unknown): void {
  c.font = '600 13px ' + FONT;
  c.textBaseline = 'middle';
  const used = new Map<number, { x: number, y: number, w: number }[]>(), rings = spots.filter((s) => s.ring), wanted = spots.filter((s) => s.fresh || (s.close ?? close) || s.item === chosen && s.near == null);
  // Names that were there stay there, so that they don't flicker; then the latest come first. Receivers are last, from the middle outward.
  wanted.reverse().sort((a, b) => +(b.item === chosen) - +(a.item === chosen) || (a.near ?? -1) - (b.near ?? -1) || +!!b.item.named - +!!a.item.named);
  for (const s of spots) s.item.named = false;
  let n = 0;
  for (const { x, y, item: i, ring, aside = 0 } of wanted) {
    if (n >= MOST_NAMES) break;
    i.wide ||= c.measureText(i.name).width + 10;
    const left = x + 10 + aside, row = Math.floor(y / 20);
    let free = true;
    for (let r = row - 1; r <= row + 1 && free; r++) free = !used.get(r)?.some((o) => left < o.x + o.w && left + i.wide > o.x && Math.abs(y - o.y) < 20);
    // The name of one receiver never hides where another is.
    if (!free || ring && rings.some((o) => o.ring !== ring && o.x > left - 5 && o.x < left + i.wide + 5 && Math.abs(o.y - y) < 14)) continue;
    used.set(row, [...used.get(row) ?? [], { x: left, y, w: i.wide }]);
    i.named = true;
    n++;
    c.fillStyle = 'rgba(5,14,18,.72)';
    c.fillRect(left, y - 9, i.wide, 18);
    c.fillStyle = '#e8f4ea';
    c.fillText(i.name, left + 5, y + .5);
  }
}
/** Only the grid square is told, so close by the square is shown rather than a point. */
export function drawStation(c: CanvasRenderingContext2D): void {
  if (!station.grid || !shown('station')) return;
  const { lon, lat } = station, p = project(lon, lat);
  if (!p.on) return;
  c.strokeStyle = '#fff';
  if (cam.flat === 1 && cam.M > 3000) {
    const a = project(lon - 1, lat + .5), b = project(lon + 1, lat - .5);
    c.lineWidth = 1.5;
    c.globalAlpha = .5;
    c.setLineDash([6, 5]);
    c.strokeRect(a.x, a.y, b.x - a.x, b.y - a.y);
    c.setLineDash([]);
    c.globalAlpha = 1;
  }
  c.save();
  c.translate(p.x, p.y);
  for (const [color, w] of [['rgba(6,16,20,.8)', 4], ['#fff', 1.6]] as const) { c.strokeStyle = color; c.lineWidth = w; c.stroke(MAST); }
  c.restore();
}
