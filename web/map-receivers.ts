// Receivers of other people on the map, to pick one and hear it: the layer, the line
// under the map and the card. The server gets the lists, and only when the layer is switched on or
// a button of the line is pressed; see crates/server/src/elsewhere/directory/web.rs.
import { taped } from './audio.js';
import { isLive } from './clock.js';
import { aboutPlaces, allPlaces, changePlaces, endOf, fits, forgetEnd, heardSites, leavePlace, listed, loadPlaces, mostAtOnce, onCard, onNever, siteOf, staying, stillHeard, trade, useOf, usePlace, wordsOf } from './elsewhere.js';
import { shareSite } from './elsewhere-visitors.js';
import { endReplay } from './link.js';
import { kilometers, show, shown } from './map-items.js';
import { station as home } from './map-data.js';
import { chosen, whereFrom } from './map-panel.js';
import { ballOf, cam, project, RAD, upOf, wrap } from './map-view.js';
import { coverMarkers } from './markers.js';
import { receivers, redrawWindows, selected } from './receivers.js';
import { bring, lifted } from './sheet.js';
import { endHold } from './hold.js';
import { sides } from './windows.js';
import { hasElsewhere, isOwner, station } from './state.js';
import { likewise } from './together.js';
import { $, clamp, el, FONT, keysOf, lying, mhz, say, small, text, toast, isThing } from './util.js';
import type { Use } from './elsewhere.js';
import type { Spot } from './map-items.js';
import type { Chosen } from './map-panel.js';
import type { Ball, Direction, LatLon, Placed } from './map-view.js';
import type { Marker } from './markers.js';
import type { ElsewherePlace, MapSource, Play, ReceiverKind } from './protocol-types.js';
import type { Band } from './state.js';

/** A receiver of somebody else on the map. The server's MapReceiver, checked. */
export type SiteThere = Placed & {
  layer: 'receivers', id: string, name: string, kind: ReceiverKind, host: string, port: number, secure: boolean,
  /** Its address as people write it, and as a link. */
  address: string, link: string,
  /** Places that were free, and all it has, if the list says both. */
  free: number | null, most: number | null,
  /** What its owner says of it, and whether it is on this station's list. */
  note: string, kept: boolean,
  /** Whether it is on our band, or null if nobody knows. */
  onBand: boolean | null,
  /** Pixels its name takes: it has none on the map. */
  wide: number,
  /** From this station. */
  km?: number,
  /** This station doesn't use it any more. */
  never?: boolean,
  /** Those that are at the same place, and where it is on the globe. */
  mates?: Unit, ball?: Ball,
};
/** Those that not even the closest zoom parts. */
type Unit = [SiteThere, ...SiteThere[]];
/** What stands as one ring at this zoom, for `n` receivers: the one it shows, and the units. */
export type Ring = { item: SiteThere, units: Unit[], n: number };
/** A ring on the screen: in the color of the receiver that hears it, and with its number at a corner. */
export type RingSpot = Spot<SiteThere> & { ring: Ring, color: string | undefined, near: number, aside: number, corner?: Corner };
type Corner = [x: number, y: number];
/** A list of receivers: how old it is `since` a moment here, or null if there is none, and when it may be asked `again`. */
type List = { id: unknown, name: string, link: string, state: unknown, since: ClockMs | null, why: string, again: ClockMs | null };
/** The band that receivers are for. */
type For = Pick<Band, 'lo' | 'hi' | 'name'>;
/** Words with lists in them, which become links. */
type Words = (string | List)[];
/** What the map does for this. */
type Hooks = { choose: (p: SiteThere | null) => void, fly: (p: LatLon) => void, redraw: () => void };

const MINUTE = 60_000, HOUR = 60 * MINUTE, DAY = 24 * HOUR;
const MOST = 3000, NEARBY = 3000;    // places taken from an answer; kilometers
const APART = 17, TOUCHING = 9;      // pixels between two rings, and at the closest zoom, where all have to show
const RING = 3.4, NAMED = 7000;      // pixels; pixels per radian from which they say their names
const PATIENCE = 120_000;            // milliseconds. The server waits for the lists and gives up before that
const REST = 2 * MINUTE, LONG = MINUTE; // until one may be tried again, and until the old one may be left by hand
const KINDS: Record<ReceiverKind, { name: string, list: MapSource }> = { kiwisdr: { name: 'KiwiSDR', list: 'linkfanel' }, openwebrx: { name: 'OpenWebRX', list: 'receiverbook' } };
const WAYS: Record<Play, string> = { beside: 'Ours on the left, this one on the right.', best: 'With ours: whichever is clearer now.', blend: 'With ours: made into one.' };
const number = (n: number): string => n.toLocaleString('en');

let every: SiteThere[] = [], places: SiteThere[] = [], byId = new Map<string, SiteThere>(), order: SiteThere[] = [], lists: List[] = [], turn = 0; // of the last answer, in the order of "Next"
let band: For | null = null, busy: For | null = null, failed: (() => Words) | null = null; // the band they are for, the question that is on its way, and what to say of the last if it came to nothing
let onlyNow = false; // whether only those are shown that are on this band for sure
let hooks: Hooks = { choose() {}, fly() {}, redraw() {} };
const mayPick = hasElsewhere;
export const isShown = (): boolean => mayPick() && shown('receivers');
export const isPlace = (p: SiteThere): boolean => isShown() && byId.get(p.id) === p;
export const countPlaces = (): number => places.length;

// ---------- the lists ----------
const isText = (s: unknown): s is string => typeof s === 'string', isNumber = (n: unknown): n is number => typeof n === 'number' && Number.isFinite(n), isCount = (n: unknown): n is number => isNumber(n) && Number.isInteger(n) && n >= 0;
const isKind = (v: unknown): v is ReceiverKind => isText(v) && Object.hasOwn(KINDS, v);
/** Everything the server says is checked again: it comes from strangers. */
function readPlace(p: unknown): SiteThere | null {
  if (!isThing(p)) return null;
  const { id, kind, lat, lon, host, port, free, most } = p, secure = p.secure === true, counted = isCount(free) && isCount(most) && most > 0;
  if (!isText(id) || !/^at:[0-9a-f]{16}$/.test(id) || !isKind(kind) || !isText(host) || !/^[a-z0-9.:-]{1,253}$/i.test(host) || !isCount(port) || port < 1 || port > 65535) return null;
  if (!isNumber(lat) || !isNumber(lon) || Math.abs(lat) > 90 || Math.abs(lon) > 180) return null;
  const address = `${secure ? 'https://' : ''}${host.includes(':') ? `[${host}]` : host}${port === (secure ? 443 : 80) ? '' : `:${port}`}`;
  return {
    layer: 'receivers', id, kind, lat, lon, host, port, secure, address, link: `${secure ? '' : 'http://'}${address}/`, name: (isText(p.name) && p.name.trim().slice(0, 60)) || host,
    free: counted ? free : null, most: counted ? most : null, note: isText(p.note) ? p.note.trim().slice(0, 120) : '', kept: p.kept === true, onBand: typeof p.on_band === 'boolean' ? p.on_band : null, up: upOf(lat), wide: 0,
  };
}
function readList(l: unknown, now: unknown, at: ClockMs): List[] {
  if (!isThing(l) || !isText(l.name) || !isText(l.link) || !/^https?:\/\//.test(l.link)) return [];
  // Without the station's clock nobody knows how old it is.
  return [{
    id: l.id, name: l.name.slice(0, 40), link: l.link, state: l.state, since: isNumber(l.at_ms) && isNumber(now) ? at - Math.max(0, now - l.at_ms) : null,
    why: isText(l.why) ? l.why.slice(0, 120) : '', again: isNumber(l.again_ms) && isNumber(now) ? at + l.again_ms - now : null,
  }];
}
const ageOf = (list: List | undefined): number => list?.since == null ? Infinity : performance.now() - list.since;
const ageFor = (p: SiteThere): number => ageOf(lists.find((l) => l.id === KINDS[p.kind].list));

/** Ask the server for the receivers of our band. */
async function ask(): Promise<void> {
  const now = station.band && { lo: station.band.lo, hi: station.band.hi, name: station.band.name };
  if (!now || !mayPick() || busy && isSame(busy, now)) return;
  const mine = busy = now;
  let reply: Record<string, unknown> | null = null, why = '';
  fillLine();
  loadPlaces(); // for the names the owner gave them, and which are on the list
  try {
    const answer = await fetch('/api/elsewhere/map', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ low_hz: now.lo * 1000, high_hz: now.hi * 1000 }), signal: AbortSignal.timeout(PATIENCE) });
    if (answer.ok) { const said = await answer.json(); reply = isThing(said) ? said : null; } else why = `This station answered HTTP ${answer.status}.`;
  } catch (e) { why = causeOf(e); }
  if (busy !== mine) return;
  busy = null;
  if (!mayPick()) return;
  const at = performance.now(), told = reply && Array.isArray(reply.lists) ? reply.lists.slice(0, 4).flatMap((l) => readList(l, reply?.now_ms, at)) : [];
  failed = told.some((l) => l.since != null) ? null : () => why ? [why] : told.length ? sources(told) : [UNREADABLE];
  // What there is stays when nothing better came for the same band.
  if (failed && every.length && band && isSame(band, now)) failed = null; else take(failed ? [] : reply?.places, told, now);
  fillLine();
  say(`${head.textContent}. ${rest.textContent}`);
}
const UNREADABLE = 'This station\'s answer can\'t be read.';
const causeOf = (e: unknown): string => e instanceof DOMException && e.name === 'TimeoutError' ? `This station didn't answer within ${PATIENCE / 1000} s.` : e instanceof SyntaxError ? UNREADABLE : 'No connection to this station.';
const isSame = (a: Pick<Band, 'lo' | 'hi'>, b: Pick<Band, 'lo' | 'hi'>): boolean => a.lo === b.lo && a.hi === b.hi;
/** The one that the card is about. */
const picked = (): SiteThere | null => { const p = chosen(); return p?.layer === 'receivers' ? p : null; };
function take(all: unknown, told: List[], now: For): void {
  const open = picked()?.id;
  const good = new Map((Array.isArray(all) ? all.slice(0, MOST) : []).map(readPlace).filter((p) => !!p).map((p): [string, SiteThere] => [p.id, p]));
  lists = told;
  band = now;
  every = [...good.values()];
  if (home.grid) for (const p of every) p.km = kilometers(home, p);
  every.sort((a, b) => (a.km ?? 0) - (b.km ?? 0) || a.name.localeCompare(b.name));
  sift();
  if (open) hooks.choose(byId.get(open) ?? null);
}
/** Leave out those that may be on another band, or show all again. */
export function showOnlyNow(on: boolean): void {
  const open = picked();
  onlyNow = on;
  sift();
  if (open && !byId.has(open.id)) hooks.choose(null);
  fillLine();
  say(head.textContent);
}
export const isOnlyNow = (): boolean => onlyNow;
/** What is shown of them. Those that are heard now stay. */
function sift(): void {
  places = onlyNow ? every.filter((p) => p.onBand || useOf(p, selected)) : every;
  byId = new Map(places.map((p) => [p.id, p]));
  changed();
}
function changed(): void { turn++; unitsFor = 0; coverMarkers(isCovered); hooks.redraw(); }
/** The same receiver as a marker of the owner's would only be there twice. */
const isCovered = (m: Marker): boolean => isShown() && m.kind === 'receiver' && places.some((p) => Math.abs(p.lat - m.lat) < .01 && kilometers(p, m) < 1);
function forget(): void {
  every = []; places = []; byId = new Map(); order = []; lists = [];
  band = busy = failed = null;
  changed();
}
/** The layer is switched on or off by hand. */
export function showReceivers(on: boolean): void {
  show('receivers', on);
  if (on) ask(); else if (picked()) hooks.choose(null);
  changed();
  fillLine();
}

// ---------- which of them have a ring at this zoom ----------
let units: Unit[] = [], unitsFor = 0, rings: Ring[] = [], ringsFor = '', drawn: RingSpot[] = [];
/** Put together what lies nearer to each other than `apart`. The first ones of `all` stay where they are. */
function gather<T>(all: T[], apart: number, at: (one: T) => Direction): { x: number, y: number, z: number, all: [T, ...T[]] }[] {
  type Heap = { x: number, y: number, z: number, all: [T, ...T[]] };
  const cells = new Map<number, Heap[]>(), out: Heap[] = [], key = (x: number, y: number, z: number) => x * 73856093 ^ y * 19349663 ^ z * 83492791;
  for (const one of all) {
    const [x, y, z] = at(one), i = Math.floor(x / apart), j = Math.floor(y / apart), k = Math.floor(z / apart);
    let best: Heap | null = null, least = apart;
    for (let a = i - 1; a <= i + 1; a++) for (let b = j - 1; b <= j + 1; b++) for (let c = k - 1; c <= k + 1; c++) {
      for (const g of cells.get(key(a, b, c)) ?? []) { const far = Math.hypot(g.x - x, g.y - y, g.z - z); if (far < least) { least = far; best = g; } }
    }
    if (best) { best.all.push(one); continue; }
    const g: Heap = { x, y, z, all: [one] }, there = cells.get(key(i, j, k));
    out.push(g);
    if (there) there.push(g); else cells.set(key(i, j, k), [g]);
  }
  return out;
}
/** On the flat map, in pixels at a scale. Its seam lies where no receiver is, so that neighbors stay neighbors. */
const flatAt = (p: SiteThere, scale: number): Direction => [(p.lon < -169 ? p.lon + 360 : p.lon) * RAD * scale, p.up * scale, 0];
const ballAt = (p: SiteThere, scale: number): Direction => { const [x, y, z] = p.ball ??= ballOf(p.lon, p.lat); return [x * scale, y * scale, z * scale]; };
/** Those that not even the closest zoom parts are one unit, wherever they are drawn. */
function unite(): void {
  if (unitsFor === cam.most) return;
  unitsFor = cam.most;
  units = gather(places, TOUCHING, (p) => flatAt(p, cam.most)).map((g) => g.all);
  for (const all of units) for (const p of all) p.mates = all;
  order = units.flat();
  turn++;
}
/** A unit and the one of it that is shown. */
type Front = { unit: Unit, item: SiteThere };
/** The rings of this zoom. They depend on nothing else, so none comes and goes while the map is moved. */
function thin(item: SiteThere | null, heard: Map<string, string | undefined>): Ring[] {
  unite();
  const flat = cam.flat >= .5, scale = flat ? cam.M : cam.R, step = Math.floor(Math.log2(scale) * 2 + 1e-6), closest = cam.flat === 1 && cam.M > cam.most * .97;
  const key = `${turn} ${flat} ${closest || step} ${item?.id} ${[...heard.keys()]}`;
  if (key === ringsFor) return rings;
  ringsFor = key;
  const front = (all: Unit) => all.find((p) => p === item) ?? all.find((p) => heard.has(siteOf(p))) ?? all[0], quantum = 2 ** (step / 2);
  const all = units.map((unit) => ({ unit, item: front(unit) })), first = (u: Front) => u.item === item ? 0 : heard.has(siteOf(u.item)) ? 1 : 2;
  const sorted = item || heard.size ? all.sort((a, b) => first(a) - first(b)) : all;
  const groups: { all: [Front, ...Front[]] }[] = closest ? sorted.map((u) => ({ all: [u] })) : gather(sorted, APART, (u) => flat ? flatAt(u.item, quantum) : ballAt(u.item, quantum));
  rings = groups.map((g) => ({ item: g.all[0].item, units: g.all.map((u) => u.unit), n: g.all.reduce((n, u) => n + u.unit.length, 0) }));
  return rings;
}
/** Where to look so that what shares a ring parts, or nothing if it never does. `M` is the scale of the flat map. */
export function partsAt({ units: all }: Pick<Ring, 'units'>): LatLon & { M: number } | null {
  const [first] = all;
  if (!first || all.length < 2) return null;
  const [{ lon: lon0, up: up0 }] = first, at = all.map(([p]): Corner => [wrap(p.lon - lon0) * RAD, p.up - up0]); // the short way, also over the edge of the map
  const xs = at.map(([x]) => x), ys = at.map(([, y]) => y), wide = Math.max(...xs) - Math.min(...xs), high = Math.max(...ys) - Math.min(...ys);
  // Rings are chosen in steps of the zoom, so this is more than they have to be apart.
  const part = APART * 1.5 / Math.max(...at.map(([x, y]) => Math.hypot(x, y)), 1e-9), fill = Math.min((cam.W - cam.left) / Math.max(wide, 1e-9), cam.H / Math.max(high, 1e-9)) * .4;
  const up = up0 + (Math.max(...ys) + Math.min(...ys)) / 2, lon = wrap(lon0 + (Math.max(...xs) + Math.min(...xs)) / 2 / RAD);
  return { lon, lat: Math.atan(Math.sinh(up)) / RAD, M: Math.min(cam.most, Math.max(part, fill)) };
}

/** Where its number stands: above at the right, or at another corner if another ring is there. */
function cornerFor({ x, y, ring }: RingSpot, isChosen: boolean): Corner {
  const w = 6 * String(ring.n).length, out = isChosen ? 9 : 5, high = isChosen ? 10 : 6, corners: [Corner, ...Corner[]] = [[out, -high], [-out - w, -high], [out, high], [-out - w, high]];
  const isFree = ([a, b]: Corner) => !drawn.some((o) => o.ring !== ring && o.x > x + a - 5 && o.x < x + a + w + 5 && Math.abs(o.y - y - b) < 10);
  return corners.find(isFree) ?? corners[0];
}
const isFull = (p: SiteThere): boolean => p.free === 0 && ageFor(p) <= HOUR, isFaint = (p: SiteThere): boolean => p.never || isFull(p);
/** Draws them and gives where each is, to be clicked on. */
export function drawReceivers(c: CanvasRenderingContext2D, any: Chosen | null): RingSpot[] {
  const item = any?.layer === 'receivers' ? any : null;
  drawn = [];
  if (shown('receivers') && !mayPick()) { show('receivers', false); forget(); hooks.choose(null); }
  if (!isShown() || !places.length) return drawn;
  const heard = heardSites((id) => byId.get(id));
  for (const ring of thin(item, heard)) {
    const { item: p, n } = ring, { x, y, on } = project(p.lon, p.lat, p.up);
    if (!on || x < -60 || y < -30 || x > cam.W + 30 || y > cam.H + 30) continue;
    drawn.push({ x, y, item: p, ring, color: heard.get(siteOf(p)), close: cam.flat === 1 && cam.M > NAMED, near: Math.hypot(x - cam.x, y - cam.y), aside: n > 1 ? 2 + 6 * String(n).length : 0 });
  }
  for (const d of drawn) if (d.ring.n > 1) d.corner = cornerFor(d, d.item === item);
  c.strokeStyle = '#e9efe9';
  c.font = `600 10px ${FONT}`;
  c.textBaseline = 'middle';
  for (const { x, y, item: p, ring, color, corner } of drawn) {
    const is = p === item;
    c.globalAlpha = is || color ? 1 : ring.units.every((u) => u.every(isFaint)) ? .3 : .72;
    c.lineWidth = 1.4;
    c.fillStyle = color ?? '#04090cb0';
    c.beginPath(); c.arc(x, y, color ? 4.8 : RING, 0, 7); c.fill(); c.stroke();
    if (corner) { c.fillStyle = '#e9efe9'; c.fillText(String(ring.n), x + corner[0], y + corner[1]); }
    if (!is) continue;
    c.lineWidth = 1.5;
    c.strokeStyle = '#f2c14e';
    c.beginPath(); c.arc(x, y, 9, 0, 7); c.stroke();
    c.strokeStyle = '#e9efe9';
  }
  c.globalAlpha = 1;
  return drawn;
}
/** What is on the map now: where, which one, and for how many it stands. */
export const ringsNow = (): { x: number, y: number, id: string, n: number, parts: number }[] => drawn.map(({ x, y, item, ring }) => ({ x, y, id: item.id, n: ring.n, parts: ring.units.length }));
/** In a few words, for whoever points at a ring. */
export const hintOf = ({ item: p, ring }: Pick<RingSpot, 'item' | 'ring'>): [title: string, words: string] => ring.units.length > 1 ? [`${ring.n} receivers`, 'zoom in to part them'] : [nameOf(p), [KINDS[p.kind].name, whereFrom(p), ring.n > 1 ? `one of ${ring.n} here` : ''].filter(Boolean).join(', ')];
const nameOf = (p: SiteThere): string => listed(p)?.name || p.name;

// ---------- the line under the map ----------
const line = el('div'), told = el('div'), head = el('b'), rest = el('span'), act = text('button', '');
line.id = 'rxline';
line.hidden = true;
told.append(head, rest);
line.append(told, act);
let lineIs = '', tall = 0;
function howLong(ms: number): string {
  const [n, unit] = ms < MINUTE ? [0, ''] : ms < 90 * MINUTE ? [Math.round(ms / MINUTE), 'minute'] : ms < 36 * HOUR ? [Math.round(ms / HOUR), 'hour'] : [Math.round(ms / DAY), 'day'];
  return n ? `${n} ${unit}${n === 1 ? '' : 's'}` : 'less than a minute';
}
/** In words like those for a receiver. */
function nextTry(l: List): string {
  const s = l.again == null ? 0 : (l.again - performance.now()) / 1000;
  return s <= 0 ? '' : ` Next attempt possible in ${s < 6000 ? `${Math.ceil(s / 60)} min` : `${Math.ceil(s / 3600)} h`}.`;
}
/** Where the receivers are from. A list is in there as itself, to become a link. */
function sources(all = lists): Words {
  const old = (l: List) => `${howLong(ageOf(l))} old`, late = all.filter((l) => l.state === 'old' && l.since != null), good = all.filter((l) => l.state !== 'old' && l.state !== 'never' && l.since != null);
  const out: Words[] = late.map((l) => [l, `${l.why ? `: ${l.why}` : ' can\'t be asked for a new list yet'}, so that list is ${old(l)}.${nextTry(l)}`]);
  if (good.length) out.push([...(late.length ? [] : ['From ']), ...good.flatMap((l, i) => [...(i ? [', and '] : []), l, `, ${old(l)}`])]);
  for (const l of all) {
    if (l.state === 'never') out.push([l, ` is on ${isOwner() ? 'your' : 'this station\'s'} list “Never use”, so it isn't asked.${l.since == null ? '' : ` That list is ${old(l)}.`}`]);
    else if (l.since == null) out.push([`The list from `, l, `${l.state === 'later' ? ` can't be asked for yet${l.why && '. Last time'}` : ' didn\'t come'}${l.why && `: ${l.why}`}.${nextTry(l)}`]);
  }
  return out.flatMap((s, i) => i ? [String(out[i - 1]?.at(-1)).endsWith('.') ? ' ' : '. ', ...s] : s);
}
/** The band the radio is on now, if the receivers are for another one. */
const movedTo = (): Band | null => band && station.band && !isSame(band, station.band) ? station.band : null;
/** What the line says, and what its button does. */
function lineNow(): [what: string, from: Words, name?: string, press?: () => void] {
  if (busy) return ['Getting the lists of receivers…', []];
  const now = movedTo();
  if (band && now) return [`These receivers are for ${band.name}`, [`${isOwner() ? 'Your' : 'The'} radio is on ${now.name} now.`], `Get ${now.name}`, ask];
  if (failed || !band) return ['The lists of receivers didn\'t come.', [...(failed ? [...failed(), ' '] : []), isOwner() ? 'Those you kept are under Elsewhere in a receiver\'s window.' : 'Those the owner shares are under Elsewhere in a receiver\'s window.'], 'Try again', ask];
  if (!every.length) return [`No receivers for ${band.name} are on the lists.`, sources()];
  const near = home.grid ? places.filter((p) => p.km != null && p.km <= NEARBY).length : 0, count = onlyNow ? `${number(places.length)} of ${number(every.length)} are on ${band.name} for sure` : `${number(places.length)} receiver${places.length === 1 ? '' : 's'} for ${band.name}`;
  if (!home.grid || !places.length) return [count, sources()];
  return [`${count}, ${near ? number(near) : 'none'} within ${number(NEARBY)} km`, sources(), 'Nearest', () => { unite(); const [nearest] = order; if (nearest) go(nearest); card.focus({ preventScroll: true }); }];
}
export function fillLine(): void {
  writeLine();
  // Windows leave as much room as it takes.
  if (tall !== line.offsetHeight) { tall = line.offsetHeight; redrawWindows(); }
}
function writeLine(): void {
  hide(line, !isShown());
  const day = document.getElementById('dayline');
  if (day) hide(day, !line.hidden);
  if (line.hidden) return;
  // Then a low phone leaves out where they are from, for the sake of the map.
  line.classList.toggle('good', !busy && !movedTo() && !failed && !!places.length && lists.every((l) => l.state === 'good'));
  const [what, from, name, press] = lineNow(), key = JSON.stringify([what, from.map((f) => isText(f) ? f : f.name), name, onlyNow, every.length]);
  if (key === lineIs) return;
  lineIs = key;
  head.textContent = joined(what);
  rest.replaceChildren(...from.map((f) => { if (isText(f)) return f; const a = text('a', f.name); Object.assign(a, { href: f.link, target: '_blank', rel: 'noopener noreferrer' }); return a; }));
  rest.hidden = !from.length;
  act.hidden = !name;
  act.textContent = name ?? '';
  act.onclick = press ?? null;
}

// ---------- the card ----------
export const card = el('section');
const name = el('b'), kind = el('small'), where = el('small'), exact = el('small'), about = el('p'), mine = el('div', 'for'), whose = el('i'), whom = el('span'), first = el('p', 'now'), second = el('p', 'soft'), two = el('div', 'two'), why = el('p', 'soft why'), facts = el('div', 'facts'), foot = el('footer');
const button = (id: string, words: string, cls = ''): HTMLButtonElement => { const b = text('button', words, cls); b.dataset.id = id; return b; };
const buttons = { with: button('with', 'With ours', 'go'), only: button('only', 'Instead of ours'), off: button('off', 'Turn off'), keep: button('keep', 'Keep'), again: button('again', 'Try again'), trade: button('trade', '') };
const page = text('a', 'Open its page'), next = text('button', 'Next');
let toldAs = '';
const hide = (e: HTMLElement, is: boolean): void => { if (e.hidden !== is) e.hidden = is; };
/** A number and its unit stay on one line. */
const joined = (words: string): string => words.replace(/(\d) (m|cm|km|MHz|dB)\b/g, '$1\u00a0$2');
const put = (e: HTMLElement, all: string): void => { const words = all && joined(all); hide(e, !words); if (e.textContent !== words) e.textContent = words; };

export function setupReceivers(all: Hooks): [card: HTMLElement, line: HTMLElement] {
  hooks = all;
  card.id = 'rx';
  card.hidden = true;
  card.tabIndex = -1;
  card.setAttribute('aria-label', 'A receiver elsewhere');
  const top = el('header'), shut = text('button', '×', 'cl');
  shut.setAttribute('aria-label', 'Close');
  shut.onclick = () => { hooks.choose(null); $('world').focus({ preventScroll: true }); };
  top.append(name, shut);
  mine.append(whose, whom);
  two.append(...Object.values(buttons));
  Object.assign(page, { target: '_blank', rel: 'noopener noreferrer' });
  foot.append(page, next);
  facts.append(kind, where, exact, about);
  card.append(top, facts, mine, first, second, two, why, foot);
  const press = (only: boolean) => { const p = picked(), l = selected; if (!p || !l) return; if (l.replaying) { endReplay(l); l.replaying = 0; } asked.set(p.id, only); usePlace(l, p, only).then(refill); refill(); };
  buttons.with.onclick = () => press(false);
  buttons.only.onclick = () => press(true);
  buttons.again.onclick = () => press(asked.get(picked()?.id ?? '') ?? false);
  const used = () => { const p = picked(); return p && useOf(p, selected); };
  buttons.off.onclick = () => { const u = used(); if (u) leavePlace(u.l, u.id); refill(); };
  buttons.trade.onclick = () => { const u = used(); if (u?.old) trade(u.l); refill(); };
  buttons.keep.onclick = () => { const p = picked(); if (p) keep(p); };
  next.onclick = () => { const is = picked(), p = order[(order.findIndex((q) => q === is) + 1) % order.length]; if (p) go(p); };
  // The next answer leaves them out. Until then they are shown as what they are.
  onNever((hosts) => { for (const p of places) p.never = hosts.some((h) => p.host === h || p.host.endsWith(`.${h}`)); refill(); });
  onCard((p) => !!p && !card.hidden && picked()?.id === p.id, refill);
  return [card, line];
}
const asked = new Map<string, boolean>(); // how each was asked for, for "Try again"
function refill(): void { if (picked()) fillCard(); hooks.redraw(); }
function go(p: SiteThere): void { hooks.choose(p); hooks.fly(p); }
async function keep(p: SiteThere): Promise<void> {
  if (!aboutPlaces()) await loadPlaces();
  const known = aboutPlaces();
  if (!known) return toast('Your list of other receivers didn\'t come. Try again.');
  const most = known.most ?? 20, { host, port, secure } = p, one: ElsewherePlace = { id: '', name: nameOf(p), kind: p.kind, host, port, ...(secure && { secure }) };
  if (listed(p)) return refill();
  if (allPlaces().length >= most) return toast(`There is room for ${most}. Remove one first.`);
  // It is public already, so visitors go on seeing it on their map.
  changePlaces((all) => all.some((o) => siteOf(o) === siteOf(one)) ? all : [...all, one], `${one.name} is on your list now.`, { back: (was, now) => (all) => likewise(now, was, all) }).then((done) => { refill(); if (done) shareSite(one); });
  refill();
}

/** What is in the way of hearing it, if anything is. */
function whyNot(p: SiteThere): string {
  const l = selected;
  if (p.never) return 'Its address is on this station\'s list “Never use”.';
  const now = movedTo();
  if (now) return `Get the receivers for ${now.name} first.`;
  if (!l || !fits(l)) return 'Open a receiver on USB, LSB, AM or SAM first.';
  if (!l.running) return 'This station\'s radio isn\'t running right now.';
  const others = staying(l).length;
  if (others >= mostAtOnce()) return `This receiver has ${['no', 'one', 'two', 'three'][others] ?? others} other place${others === 1 ? '' : 's'} already. Leave one first.`;
  if (taped(l.rid) != null) return 'Stop the recording first. Only what this station hears can be recorded.';
  return isLive() ? '' : 'Go back to live first. Other places can only be heard live.';
}
/** What is known of it before anybody asks it. */
function aboutPlace(p: SiteThere): string {
  if (p.kind === 'openwebrx') return p.onBand ? `Is on ${band?.name}, as far as this station knows.` : p.onBand === false ? 'Was on another band when this station last looked.' : `Has ${band?.name}, but may be on another band now.`;
  const age = ageFor(p), note = p.note && `${p.note}${/[.!?]$/.test(p.note) ? '' : '.'}`;
  if (p.free == null || age > DAY) return note;
  if (isFull(p)) return `${p.most === 1 ? 'Its only place was' : `All ${p.most} places were`} taken ${howLong(age)} ago.`;
  return `${p.free} of ${p.most} place${p.most === 1 ? '' : 's'} free ${howLong(age)} ago. ${note}`.trim();
}
/** Coordinates are what the owner of the receiver wrote, and often rounded. */
function howExact({ lat, lon }: LatLon): string {
  const digits = Math.max(...[lat, lon].map((v) => String(v).split('.')[1]?.length ?? 0));
  return digits > 2 ? '' : `About here: coordinates rounded to ${['1', '0.1', '0.01'][digits]}°, ${['100 km', '10 km', '1 km'][digits]}.`;
}
/** How it goes with one that was asked for, in two lines. */
function goes({ wish, heard, id }: Use, now: NonNullable<Use['now']>): [string, string] {
  const words = wordsOf(now, wish), going = heard ? `You go on hearing ${heard}` : 'You hear ours', more = now.why ? `${now.why} ` : '';
  const head = words.charAt(0).toUpperCase() + words.slice(1);
  if (now.state === 'connecting') return [head, `${more}${going} until it plays.`];
  if (now.state === 'waiting') return [head, now.why ?? ''];
  if (wish.only === id) return [head, 'Instead of ours. The waterfall is still ours.'];
  if (now.state === 'lining_up') return [head, now.why ? `${more}${going} until then.` : `${going} until somebody is heard at both places.`];
  if (now.state !== 'ready') return [head, more.trim()];
  return [head, wish.only ? `You hear only ${wish.only === 'ours' ? 'ours' : heard ?? 'another place'} now.` : WAYS[wish.play] ?? ''];
}
/** Only words change, so a button is never replaced under a finger. */
export function fillCard(): void {
  const p = picked();
  if (!p) return;
  const use = useOf(p, selected), now = use?.now, end = !use && endOf(p), mates = p.mates ?? [p], away = whereFrom(p);
  const l = (use && receivers.find((r) => r === use.l)) ?? selected, no = use ? '' : whyNot(p), full = !use && !end && !p.never && isFull(p), waits = !!end && performance.now() - end.at < REST;
  put(name, nameOf(p));
  put(kind, [KINDS[p.kind].name, away && (away.startsWith('near') ? away : `${away} of this station`)].filter(Boolean).join(', '));
  put(where, p.address);
  put(exact, [mates.length > 1 ? `${mates.indexOf(p) + 1} of ${mates.length} here.` : '', howExact(p)].filter(Boolean).join(' '));
  put(about, use || end ? '' : aboutPlace(p));
  hide(mine, !!end || !l || !fits(l));
  if (l && !mine.hidden) { mine.style.setProperty('--c', l.color); put(whose, l.id); put(whom, `For ${mhz(l.f)} MHz ${l.mode}`); }
  const [one, other] = use && now ? goes(use, now) : end ? [end.why, (selected ? stillHeard(selected) : 'You hear ours.').replace(/^You still/, 'We left it. You still').replace(/^You hear/, 'We left it, and you hear')] : ['', ''];
  put(first, one);
  put(second, other);
  const onList = !!listed(p), slow = !!use?.old && now?.state === 'lining_up' && use.since != null && performance.now() - use.since > LONG;
  for (const b of [buttons.with, buttons.only, buttons.again]) b.disabled = !!no || full;
  buttons.keep.textContent = onList ? 'On your list' : 'Keep';
  buttons.keep.disabled = onList;
  if (slow) buttons.trade.textContent = `Leave ${use?.old}`;
  const may = { with: !use && !end, only: !use && !end, off: use, keep: use && isOwner(), again: end && !waits, trade: slow }, there = keysOf(may).filter((id) => may[id]).map((id) => buttons[id]), held = document.activeElement;
  hide(two, !there.length);
  for (const b of there) hide(b, false);
  // The keyboard doesn't fall out of the card with a button that goes, so it is given on before that.
  if (two.contains(held) && !there.some((b) => b === held && !b.disabled)) (there.find((b) => !b.disabled) ?? card).focus({ preventScroll: true });
  for (const b of Object.values(buttons)) if (!there.includes(b)) hide(b, true);
  card.classList.toggle('asked', !!use || !!end);
  put(why, two.hidden || full && !movedTo() ? '' : no);
  if (page.title !== p.link) Object.assign(page, { href: p.link, title: p.link });
  hide(next, order.length < 2);
  const state = use ? `${p.id} ${now?.state} ${one.replace(/^\d+ dB,? ?/, '')}` : end ? `${p.id} ${end.why}` : p.id;
  if (state !== toldAs) { toldAs = state; say([...card.querySelectorAll<HTMLElement>(':scope>*')].filter((e) => !e.hidden && e !== two && e !== foot).map((e) => e === card.firstChild ? name.textContent : e.textContent).join('. ')); }
}
/** Open the card about a place, or close it with null. */
export function openCard(p: SiteThere | null): void {
  card.hidden = !p;
  line.style.visibility = '';
  if (!p) return void (toldAs = '');
  const end = endOf(p);
  if (end && performance.now() - end.at > REST) forgetEnd(p);
  if (isLow() && lifted() > 0) { if (selected) bring(selected); else { endHold(); sides.find((s) => s.on)?.close(); } }
  fillCard();
  lay();
}
/** A phone has a place of its own for the card: at the bottom, or at the left when it is held sideways. */
function lay(): void { card.classList.toggle('low', isLow()); card.classList.toggle('side', isSide()); }
let height = 0;
/** After the card was put where it belongs, with its place on the map at `at`: nothing else is half under it, and it doesn't grow over its place. */
export function cardIsAt(at: { y: number } | null): void {
  lay();
  const box = card.getBoundingClientRect(), old = line.getBoundingClientRect(), grew = card.offsetHeight - height;
  line.style.visibility = box.left < old.right && old.left < box.right && box.bottom > old.top && box.top < old.bottom ? 'hidden' : '';
  height = card.offsetHeight;
  if (isLow() && at && grew > 0 && at.y > card.offsetTop - 12 && at.y < card.offsetTop + grew) { const p = picked(); if (p) hooks.fly(p); }
}
const isLow = (): boolean => small.matches && !lying.matches, isSide = (): boolean => lying.matches;
export const hasPlace = (): boolean => isLow() || isSide();
/** Where on the map a place is seen best, with the card open. */
export function clearSpot(): { x: number, y: number } {
  if (!hasPlace() || card.hidden) return { x: cam.x, y: cam.y };
  const all = $('globe').getBoundingClientRect(), bar = document.getElementById('mapbar'), top = bar?.checkVisibility({ visibilityProperty: true }) ? bar.getBoundingClientRect().bottom - all.top : 0, box = card.getBoundingClientRect();
  if (isSide()) {
    // The globe may be smaller than what is free, and only its middle can be turned to any place.
    const right = box.right - all.left, x = cam.flat < 1 ? Math.min(right + 36, cam.x + cam.R * .8) : Math.min((right + cam.W) / 2, cam.W - 20), high = cam.flat < 1 ? Math.sqrt(Math.max(0, (cam.R * .9) ** 2 - (x - cam.x) ** 2)) : cam.H;
    return { x, y: clamp((top + cam.H) / 2, cam.y - high, cam.y + high) };
  }
  const bottom = box.top - all.top;
  return { x: cam.x, y: clamp((top + bottom) / 2, 20, cam.H - 20) };
}
